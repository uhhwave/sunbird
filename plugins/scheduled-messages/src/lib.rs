//! Schedules a message for later with `/schedule <when> <text>`.
//!
//! Port of Equicord's ScheduledMessages (GPL-3.0). Phoenix gives a wasm plugin
//! no timer handle, so the plugin keeps one deferred task alive and re-arms it
//! after each sleep.

use std::cell::RefCell;

use exports::sunbird::plugin::commands_handler::Outcome;
use sunbird::plugin::{
   commands::{
      Command,
      register_with_options,
   },
   discord_write::{
      Write,
      WriteMethod,
      send as post,
   },
   host::{
      defer,
      now,
      sleep,
   },
   json::{
      Kind,
      Value,
   },
   storage,
   types::Place,
};

const PREFIX: &str = "job:";
const TICK_MS: u32 = 30_000;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Run,
   Tick,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

fn quoted(text: &str) -> String {
   let mut out = String::from("\"");
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

struct Job {
   key:     String,
   at:      u64,
   channel: u64,
   text:    String,
}

fn job(key: &str) -> Option<Job> {
   let raw = storage::get(key)?;
   let value = Value::parse(&raw)?;
   Some(Job {
      key:     key.to_owned(),
      at:      value.get("at")?.unsigned()?,
      channel: value.get("channel")?.unsigned()?,
      text:    value.get("text")?.text()?.to_owned(),
   })
}

fn jobs() -> Vec<Job> {
   let mut found = storage::keys()
      .into_iter()
      .filter(|key| key.starts_with(PREFIX))
      .filter_map(|key| job(&key))
      .collect::<Vec<_>>();
   found.sort_by_key(|job| job.at);
   found
}

fn left(ms: u64) -> String {
   let total = ms.div_ceil(1000);
   let parts = [
      (total / 86_400, 'd'),
      (total % 86_400 / 3600, 'h'),
      (total % 3600 / 60, 'm'),
      (total % 60, 's'),
   ];
   let Some(first) = parts.iter().position(|(value, _)| *value > 0) else {
      return "now".to_owned();
   };
   parts[first..parts.len().min(first + 2)]
      .iter()
      .filter(|(value, _)| *value > 0)
      .map(|(value, unit)| format!("{value}{unit}"))
      .collect::<Vec<_>>()
      .join(" ")
}

/// `10m`, `2h`, `30s`, `1d`, or a bare number of minutes.
fn parse_when(text: &str) -> Option<u64> {
   let text = text.trim();
   if text.is_empty() {
      return None;
   }
   let (number, unit) = match text.chars().last()? {
      's' | 'S' => (&text[..text.len() - 1], 1_000),
      'm' | 'M' => (&text[..text.len() - 1], 60_000),
      'h' | 'H' => (&text[..text.len() - 1], 3_600_000),
      'd' | 'D' => (&text[..text.len() - 1], 86_400_000),
      _ => (text, 60_000),
   };
   let value = number.trim().parse::<f64>().ok()?;
   if !value.is_finite() || value <= 0.0 {
      return None;
   }
   Some((value * unit as f64) as u64)
}

async fn run_due() {
   let at = now();
   for job in jobs() {
      if job.at > at {
         break;
      }
      let body = format!("{{\"content\":{}}}", quoted(&job.text));
      let result = post(Write {
         method: WriteMethod::Post,
         path:   format!("/channels/{}/messages", job.channel),
         body:   Some(body),
      })
      .await;
      if result.is_ok_and(|response| (200..300).contains(&response.status)) {
         storage::delete(&job.key);
      }
      sleep(250).await;
   }
}

struct ScheduledMessages;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [discord_write],
   description: "Schedules a message for later with /schedule <when> <text>",
   version: "0.1.0",
   author: "OpenCode, port of Equicord ScheduledMessages",
   badge: "Ported",
)]
impl Plugin for ScheduledMessages {
   async fn init() -> Result<(), String> {
      let command = register_with_options(
         Hook::Run.into(),
         "schedule",
         "Send a message later",
         &sunbird_sdk::command_options![
            "when" => "How far ahead, like 10m, 2h or 1d", text;
            "text" => "The message to send", text;
            "cancel" => "Id of a scheduled message to cancel", text;
         ],
         None,
      )
      .map_err(|err| format!("schedule command: {}", err.name()))?;
      COMMAND.set(Some(command));
      defer(Hook::Tick.into(), 0);
      Ok(())
   }

   async fn deferred(tag: Hook, _id: u64) {
      if tag != Hook::Tick {
         return;
      }
      sleep(TICK_MS).await;
      run_due().await;
      defer(Hook::Tick.into(), 0);
   }

   async fn command(_tag: Hook, args: String, place: Place) -> Outcome {
      let parsed = Value::parse(args.trim());
      let (when, text, cancel) = match &parsed {
         Some(value) if value.kind() == Kind::Object => (
            value
               .get("when")
               .and_then(|when| when.text())
               .unwrap_or_default(),
            value
               .get("text")
               .and_then(|text| text.text())
               .unwrap_or_default(),
            value
               .get("cancel")
               .and_then(|cancel| cancel.text())
               .unwrap_or_default(),
         ),
         _ => {
            let args = args.trim();
            if args.is_empty() || args == "list" {
               (String::new(), String::new(), String::new())
            } else {
               let mut parts = args.splitn(2, char::is_whitespace);
               let first = parts.next().unwrap_or("").to_owned();
               let rest = parts.next().unwrap_or("").trim().to_owned();
               if first == "cancel" || first == "delete" {
                  (String::new(), String::new(), rest)
               } else {
                  (first, rest, String::new())
               }
            }
         },
      };
      if !cancel.trim().is_empty() {
         let id = cancel.trim();
         let key = format!("{PREFIX}{id}");
         if storage::get(&key).is_none() {
            return Outcome::Reply(format!("No scheduled message with id {id}"));
         }
         storage::delete(&key);
         return Outcome::Reply(format!("Cancelled scheduled message {id}"));
      }
      if when.trim().is_empty() && text.trim().is_empty() {
         let pending = jobs();
         return Outcome::Reply(if pending.is_empty() {
            "Nothing scheduled. Use /schedule when:10m text:<text>".to_owned()
         } else {
            let at = now();
            let mut lines = vec!["Scheduled:".to_owned()];
            for job in pending {
               lines.push(format!(
                  "  {}  in {}  {}",
                  job.key.trim_start_matches(PREFIX),
                  left(job.at.saturating_sub(at)),
                  truncate(&job.text, 60)
               ));
            }
            lines.join("\n")
         });
      }
      let when = when.trim();
      let text = text.trim();
      let Some(delay) = parse_when(&when) else {
         return Outcome::Reply(
            "Usage: /schedule when:<10m|2h|1d> text:<message>, or /schedule with no options to list"
               .to_owned(),
         );
      };
      let Some(channel) = place.channel else {
         return Outcome::Reply("Open a channel first".to_owned());
      };
      if text.is_empty() {
         return Outcome::Reply("Nothing to schedule: /schedule 10m <text>".to_owned());
      }
      let at = now().saturating_add(delay);
      let id = at;
      let key = format!("{PREFIX}{id}");
      let body = format!(
         "{{\"at\":{at},\"channel\":{channel},\"text\":{}}}",
         quoted(&text)
      );
      match storage::set(&key, &body) {
         Ok(()) => Outcome::Reply(format!("Scheduled in {}", left(delay))),
         Err(err) => Outcome::Reply(format!("Could not schedule: {err:?}")),
      }
   }
}

fn truncate(text: &str, limit: usize) -> String {
   if text.chars().count() <= limit {
      return text.to_owned();
   }
   let mut cut = text.chars().take(limit).collect::<String>();
   cut.push('…');
   cut
}
