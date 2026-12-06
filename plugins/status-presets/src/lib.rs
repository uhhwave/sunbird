//! Saved custom statuses, applied with one command.
//!
//! Port of Equicord's StatusPresets (GPL-3.0), using Discord's settings
//! endpoint because Phoenix exposes no status store to plugins.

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
      send,
   },
   json::{
      Kind,
      Value,
   },
   storage,
   types::Place,
};

const PREFIX: &str = "status-preset:";

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Run,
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

fn key(name: &str) -> String {
   format!("{PREFIX}{}", name.to_lowercase())
}

fn names() -> Vec<String> {
   let mut found = storage::keys()
      .into_iter()
      .filter_map(|key| key.strip_prefix(PREFIX).map(str::to_owned))
      .collect::<Vec<_>>();
   found.sort();
   found
}

fn text_of(name: &str) -> Option<String> {
   let raw = storage::get(&key(name))?;
   let value = sunbird::plugin::json::Value::parse(&raw)?;
   value.text()
}

async fn apply(text: Option<&str>) -> Result<(), String> {
   let body = match text {
      Some(text) => format!(
         "{{\"custom_status\":{{\"text\":{}}}}}",
         quoted(text)
      ),
      None => "{\"custom_status\":null}".to_owned(),
   };
   let response = send(Write {
      method: WriteMethod::Patch,
      path:   "/users/@me/settings".to_owned(),
      body:   Some(body),
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   if (200..300).contains(&response.status) {
      Ok(())
   } else {
      Err(format!("Discord answered {}", response.status))
   }
}

fn help() -> String {
   [
      "Status presets:",
      "  /statuspreset action:save name:<name> text:<text>",
      "  /statuspreset action:apply name:<name>",
      "  /statuspreset action:list",
      "  /statuspreset action:delete name:<name>",
      "  /statuspreset action:clear",
      "Typing the old form still works: /statuspreset save <name> <text>",
   ]
   .join("\n")
}

/// The named options Discord collected, when the command was picked from `/`.
fn option<'a>(value: &'a Value, name: &str) -> Option<String> {
   value.get(name).and_then(|field| field.text())
}

struct StatusPresets;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [discord_write],
   description: "Saves custom statuses and applies them with /statuspreset",
   version: "0.1.0",
   author: "OpenCode, port of Equicord StatusPresets",
   badge: "Ported",
)]
impl Plugin for StatusPresets {
   async fn init() -> Result<(), String> {
      let command = register_with_options(
         Hook::Run.into(),
         "statuspreset",
         "Save, apply and list custom status presets",
         &sunbird_sdk::command_options![
            "action" => "What to do with a preset", text, required = true,
               choices = ["save", "apply", "list", "delete", "clear"];
            "name" => "Preset name, for save, apply and delete", text;
            "text" => "Status text, for save", text;
         ],
         None,
      )
      .map_err(|err| format!("statuspreset command: {}", err.name()))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command(_tag: Hook, args: String, _place: Place) -> Outcome {
      let (action, name, text) = match Value::parse(args.trim()) {
         Some(value) if value.kind() == Kind::Object => (
            option(&value, "action").unwrap_or_default().to_lowercase(),
            option(&value, "name").unwrap_or_default(),
            option(&value, "text").unwrap_or_default(),
         ),
         _ => {
            // `/statuspreset save work "at lunch"` typed by hand, or an old
            // client that only sent a plain args string.
            let mut parts = args.trim().splitn(2, char::is_whitespace);
            let first = parts.next().unwrap_or("").to_lowercase();
            let rest = parts.next().unwrap_or("").trim();
            match first.as_str() {
               "save" => {
                  let mut save = rest.splitn(2, char::is_whitespace);
                  (
                     first,
                     save.next().unwrap_or("").trim().to_owned(),
                     save.next().unwrap_or("").trim().to_owned(),
                  )
               },
               "delete" | "remove" | "clear" | "list" | "help" => {
                  (first, rest.to_owned(), String::new())
               },
               "" => (first, String::new(), String::new()),
               // A bare name applies that preset.
               _ => ("apply".to_owned(), first, String::new()),
            }
         },
      };
      match action.as_str() {
         "" | "help" => Outcome::Reply(help()),
         "list" => {
            let found = names();
            Outcome::Reply(if found.is_empty() {
               "No status presets saved".to_owned()
            } else {
               format!("Status presets: {}", found.join(", "))
            })
         },
         "save" => {
            let name = name.trim();
            let text = text.trim();
            if name.is_empty() || text.is_empty() {
               return Outcome::Reply(
                  "Give a name and text: /statuspreset action:save name:<name> text:<text>"
                     .to_owned(),
               );
            }
            match storage::set(&key(name), &quoted(text)) {
               Ok(()) => Outcome::Reply(format!("Saved status preset \"{name}\"")),
               Err(err) => Outcome::Reply(format!("Could not save: {err:?}")),
            }
         },
         "delete" | "remove" => {
            let name = name.trim();
            if name.is_empty() {
               return Outcome::Reply(
                  "Name the preset to delete: /statuspreset action:delete name:<name>"
                     .to_owned(),
               );
            }
            if text_of(name).is_none() {
               return Outcome::Reply(format!("No status preset named \"{name}\""));
            }
            storage::delete(&key(name));
            Outcome::Reply(format!("Deleted status preset \"{name}\""))
         },
         "clear" => match apply(None).await {
            Ok(()) => Outcome::Reply("Custom status cleared".to_owned()),
            Err(err) => Outcome::Reply(format!("Could not clear your status: {err}")),
         },
         "apply" => {
            let name = name.trim();
            let Some(text) = text_of(name) else {
               return Outcome::Reply(format!(
                  "No status preset named \"{name}\". Try /statuspreset action:list"
               ));
            };
            match apply(Some(&text)).await {
               Ok(()) => Outcome::Reply(format!("Status set to \"{text}\"")),
               Err(err) => Outcome::Reply(format!("Could not set your status: {err}")),
            }
         },
         _ => Outcome::Reply(help()),
      }
   }
}
