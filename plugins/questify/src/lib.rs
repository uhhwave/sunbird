//! A quest board that can enroll, progress and claim for you.
//!
//! Port of Equicord's Questify (GPL-3.0). Equicord drives Discord's internal
//! quest dispatcher; a Phoenix wasm plugin has no webpack access, so this port
//! uses the quest REST routes:
//!
//! - `POST /quests/{id}/enroll` with `{ "location": 1 }`
//! - `POST /quests/{id}/video-progress` with `{ "timestamp": seconds }`, ramped
//!   in roughly eight-second steps
//! - `POST /quests/{id}/heartbeat` with `{ "terminal": false, "application_id": id }`
//!   for play quests, then `{ "terminal": true }` once done
//! - `POST /quests/{id}/claim-reward` with `{ "platform": n, "location": 1 }`
//!
//! Achievement quests (`ACHIEVEMENT_IN_ACTIVITY`) go through the activity's own
//! quest proxy, the same path Equicord's native helper takes: `POST
//! /oauth2/authorize` for a code, `POST /applications/{id}/proxy-ticket` for a
//! ticket, then `/.proxy/acf/authorize` and `/.proxy/acf/quest/progress` on
//! `https://{app}.discordsays.com`. That signs the app into the account, so it
//! is behind the "Finish achievement quests" setting and the grant is revoked
//! afterwards when this run created it.
//!
//! Play quests still need Discord to see the game running for playtime to
//! credit; the heartbeat only reports while the client detects it.
//!
//! Automation is off by default and sends requests as the account.

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::{
   commands_handler::Outcome,
   ui_handler::Event,
};
use sunbird::plugin::{
   commands::{
      Command,
      register_with_options,
   },
   discord::get,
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
   http::{
      FetchError,
      Method as HttpMethod,
      Request as HttpRequest,
   },
   json::{
      Kind as JsonKind,
      Value,
   },
   log::{
      Level,
      write,
   },
   types::Place,
   ui::{
      Align,
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      open_page,
      toast,
   },
};

const ROOT: u32 = 0;
const REFRESH: u32 = 1;
const TICK: u32 = 2;
const ACTION_BASE: u32 = 10;
const TICK_MS: u32 = 5 * 60_000;
const BEAT_MS: u32 = 15_000;
const BEATS_PER_RUN: u32 = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
   Enroll,
   Complete,
   Claim,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
   Video,
   Achievement,
   Play,
   Other,
}

#[derive(Clone)]
struct Task {
   kind:         String,
   target:       f64,
   done:         f64,
   applications: Vec<String>,
}

#[derive(Clone)]
struct Quest {
   id:        String,
   name:      String,
   game:      String,
   expires:   u64,
   enrolled:  bool,
   completed: bool,
   claimed:   bool,
   tasks:     Vec<Task>,
   platforms: Vec<u32>,
}

impl Quest {
   /// The task the plugin should complete: video first, then an achievement,
   /// then desktop play for display.
   fn primary(&self) -> Option<&Task> {
      let find = |kind: Kind| self.tasks.iter().find(|task| kind_of(&task.kind) == kind);
      find(Kind::Video)
         .or_else(|| find(Kind::Achievement))
         .or_else(|| find(Kind::Play))
         .or_else(|| self.tasks.first())
   }

   fn claim_platform(&self) -> u32 {
      // PC (4) -> PS5/PlayStation (2) -> Xbox (1) -> Switch (3) -> cross-platform (0)
      const PRIORITY: [u32; 5] = [4, 2, 1, 3, 0];
      PRIORITY
         .iter()
         .copied()
         .find(|platform| self.platforms.contains(platform))
         .or_else(|| self.platforms.first().copied())
         .unwrap_or(0)
   }
}

fn kind_of(kind: &str) -> Kind {
   if kind.contains("VIDEO") {
      Kind::Video
   } else if kind.contains("ACHIEVEMENT") {
      Kind::Achievement
   } else if kind.contains("PLAY") {
      Kind::Play
   } else {
      Kind::Other
   }
}

/// A task amount with the unit the quest uses: video is seconds, play is
/// minutes, an achievement is a count.
fn amount(task: &Task, value: f64) -> String {
   match kind_of(&task.kind) {
      Kind::Video => format!("{value:.0}s"),
      Kind::Play => format!("{:.0}m", value / 60.0),
      Kind::Achievement | Kind::Other => format!("{value:.0}"),
   }
}

fn needed(task: &Task) -> String {
   match kind_of(&task.kind) {
      Kind::Achievement => format!("{:.0} to earn", task.target),
      _ => amount(task, task.target),
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "auto-enroll",
      title = "Auto-enroll",
      description = "Accept new quests automatically",
      default = false
   )]
   auto_enroll: bool,
   #[setting(
      key = "auto-progress",
      title = "Auto-complete quests",
      description = "Report video progress, send activity heartbeats, and finish achievements. Discord may treat this as abuse.",
      default = false
   )]
   auto_progress: bool,
   #[setting(
      key = "auto-complete-achievements",
      title = "Finish achievement quests",
      description = "Authorize the quest's activity and report its achievement progress. This signs the app into your account briefly.",
      default = false
   )]
   auto_complete_achievements: bool,
   #[setting(
      key = "auto-claim",
      title = "Auto-claim",
      description = "Claim completed quest rewards automatically",
      default = false
   )]
   auto_claim: bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   static PAGE: RefCell<Option<Mounted>> = const { RefCell::new(None) };
   static QUESTS: RefCell<Vec<Quest>> = const { RefCell::new(Vec::new()) };
   static ACTIONS: RefCell<HashMap<u32, (String, Act)>> = RefCell::new(HashMap::new());
}

/// `2026-12-31T23:59:59.999000+00:00` as Unix ms. Discord sends UTC.
fn unix_ms(stamp: &str) -> Option<u64> {
   let number = |range: std::ops::Range<usize>| stamp.get(range)?.parse::<u64>().ok();
   let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
   let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
   let year = if month <= 2 { year - 1 } else { year };
   let era = year / 400;
   let of_era = year % 400;
   let shifted = if month > 2 { month - 3 } else { month + 9 };
   let of_year = (153 * shifted + 2) / 5 + day - 1;
   let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
   Some(((days * 24 + hour) * 60 + minute) * 60_000 + second * 1000)
}

fn left(ms: u64) -> String {
   let total = ms.div_ceil(1000);
   let parts = [
      (total / 86_400, 'd'),
      (total % 86_400 / 3600, 'h'),
      (total % 3600 / 60, 'm'),
   ];
   let Some(first) = parts.iter().position(|(value, _)| *value > 0) else {
      return "under a minute".to_owned();
   };
   parts[first..parts.len().min(first + 2)]
      .iter()
      .filter(|(value, _)| *value > 0)
      .map(|(value, unit)| format!("{value}{unit}"))
      .collect::<Vec<_>>()
      .join(" ")
}

fn truncate(text: &str, limit: usize) -> String {
   if text.chars().count() <= limit {
      return text.to_owned();
   }
   let mut cut = text.chars().take(limit).collect::<String>();
   cut.push('.');
   cut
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

fn pick(value: &Value, names: &[&str]) -> Option<Value> {
   names.iter().find_map(|name| value.get(name))
}

fn string(value: &Value, names: &[&str]) -> Option<String> {
   pick(value, names).and_then(|found| found.text())
}

fn number(value: &Value, names: &[&str]) -> Option<f64> {
   pick(value, names).and_then(|found| found.number())
}

fn parse_quest(value: &Value) -> Option<Quest> {
   let id = value.get("id")?.text()?;
   let config = value.get("config")?;
   let messages = pick(&config, &["messages"]);
   let name = messages
      .as_ref()
      .and_then(|messages| string(messages, &["questName", "quest_name"]))
      .unwrap_or_else(|| "Quest".to_owned());
   let game = messages
      .as_ref()
      .and_then(|messages| string(messages, &["gameTitle", "game_title"]))
      .unwrap_or_default();
   let expires = string(&config, &["expiresAt", "expires_at"])
      .and_then(|expires| unix_ms(&expires))
      .unwrap_or(0);
   let status = pick(value, &["userStatus", "user_status"]);
   let enrolled = status
      .as_ref()
      .and_then(|status| pick(status, &["enrolledAt", "enrolled_at"]))
      .and_then(|at| at.text())
      .is_some();
   let completed = status
      .as_ref()
      .and_then(|status| pick(status, &["completedAt", "completed_at"]))
      .and_then(|at| at.text())
      .is_some();
   let claimed = status
      .as_ref()
      .and_then(|status| pick(status, &["claimedAt", "claimed_at"]))
      .and_then(|at| at.text())
      .is_some();
   let progress = status
      .as_ref()
      .and_then(|status| pick(status, &["progress"]))
      .map(|progress| progress.entries())
      .unwrap_or_default();
   let platforms = pick(&config, &["rewardsConfig", "rewards_config"])
      .and_then(|rewards| pick(&rewards, &["platforms"]))
      .map(|platforms| {
         platforms
            .items()
            .into_iter()
            .filter_map(|platform| platform.unsigned().map(|value| value as u32))
            .collect()
      })
      .unwrap_or_default();
   let tasks = pick(&config, &["taskConfigV2", "task_config_v2"])
      .and_then(|config| pick(&config, &["tasks"]))
      .map(|tasks| {
         tasks
            .entries()
            .into_iter()
            .map(|(key, task)| {
               let kind = task
                  .get("type")
                  .and_then(|kind| kind.text())
                  .unwrap_or(key);
               let target = number(&task, &["target"]).unwrap_or(0.0);
               let done = progress
                  .iter()
                  .find(|(name, _)| name == &kind)
                  .and_then(|(_, entry)| number(entry, &["value"]))
                  .unwrap_or(0.0);
               let applications = task
                  .get("applications")
                  .map(|applications| {
                     applications
                        .items()
                        .into_iter()
                        .filter_map(|application| application.get("id").and_then(|id| id.text()))
                        .collect()
                  })
                  .unwrap_or_default();
               Task {
                  kind,
                  target,
                  done,
                  applications,
               }
            })
            .collect()
      })
      .unwrap_or_default();
   Some(Quest {
      id,
      name,
      game,
      expires,
      enrolled,
      completed,
      claimed,
      tasks,
      platforms,
   })
}

async fn fetch() -> Result<Vec<Quest>, String> {
   let response = get("/quests/@me".to_owned())
      .await
      .map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Discord answered {}", response.status));
   }
   let body = Value::parse(&response.body).ok_or("the quest list is not JSON")?;
   let list = if body.kind() == JsonKind::Array {
      body.items()
   } else {
      body.get("quests")
         .map(|quests| quests.items())
         .unwrap_or_default()
   };
   Ok(list.iter().filter_map(parse_quest).collect())
}

async fn send_json(path: String, body: String) -> Result<Value, String> {
   let response = post(Write {
      method: WriteMethod::Post,
      path,
      body: Some(body),
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!(
         "Discord answered {} {}",
         response.status,
         truncate(&response.body, 160)
      ));
   }
   Ok(Value::parse(&response.body).unwrap_or_else(|| Value::parse("{}").expect("empty object")))
}

async fn enroll(id: &str) -> Result<(), String> {
   send_json(format!("/quests/{id}/enroll"), "{\"location\":1}".to_owned())
      .await
      .map(|_| ())
}

async fn claim(quest: &Quest) -> Result<(), String> {
   send_json(
      format!("/quests/{}/claim-reward", quest.id),
      format!(
         "{{\"platform\":{},\"location\":1}}",
         quest.claim_platform()
      ),
   )
   .await
   .map(|_| ())
}

async fn report_video(id: &str, seconds: f64) -> Result<(), String> {
   send_json(
      format!("/quests/{id}/video-progress"),
      format!("{{\"timestamp\":{}}}", seconds.max(0.0)),
   )
   .await
   .map(|_| ())
}

/// Reports video progress in chunks of six to eight seconds with a short pause
/// between them, so the account's watch history ramps instead of jumping from
/// zero to the target in one request.
async fn complete_video(id: &str, task: &Task) -> Result<(), String> {
   let target = task.target.max(1.0);
   let mut value = task.done.clamp(0.0, target);
   while value < target {
      let chunk = 6.0 + f64::from((now() % 3) as u8);
      value = (value + chunk).min(target);
      report_video(id, value).await?;
      if value < target {
         sleep(900).await;
      }
   }
   Ok(())
}

fn heartbeat_state(body: Option<&Value>, kind: &str) -> (f64, bool) {
   let Some(body) = body else {
      return (0.0, false);
   };
   let completed = body
      .get("completed_at")
      .and_then(|at| at.text())
      .is_some()
      || body
         .get("completedAt")
         .and_then(|at| at.text())
         .is_some();
   let progress = body
      .get("progress")
      .and_then(|progress| {
         progress
            .get(kind)
            .or_else(|| progress.get("PLAY_ACTIVITY"))
            .or_else(|| progress.get("ACHIEVEMENT_IN_ACTIVITY"))
      })
      .and_then(|entry| number(&entry, &["value"]))
      .unwrap_or(0.0);
   (progress, completed)
}

/// Sends play heartbeats until the server says the quest is done or this run's
/// beat budget runs out. The next tick resumes from server-side progress. The
/// game has to be running for Discord to credit the playtime.
async fn complete_play(id: &str, task: &Task) -> Result<(), String> {
   let Some(application) = task.applications.first() else {
      return Err("this quest has no application id".to_owned());
   };
   let mut progress = task.done;
   for beat in 0..BEATS_PER_RUN {
      let body = format!(
         "{{\"terminal\":false,\"application_id\":{}}}",
         quoted(application)
      );
      let response = send_json(format!("/quests/{id}/heartbeat"), body).await?;
      let (next, completed) = heartbeat_state(Some(&response), &task.kind);
      progress = progress.max(next);
      if completed || progress >= task.target.max(1.0) {
         let terminal = format!(
            "{{\"terminal\":true,\"application_id\":{}}}",
            quoted(application)
         );
         let _ = send_json(format!("/quests/{id}/heartbeat"), terminal).await;
         return Ok(());
      }
      if beat + 1 < BEATS_PER_RUN {
         sleep(BEAT_MS).await;
      }
   }
   Err(format!(
      "no playtime credited yet ({:.0}/{:.0}); launch the game and the next run resumes",
      progress,
      task.target
   ))
}

/// Fetches `url` and parses a JSON object, for the activity host.
async fn http_json(
   url: String,
   headers: Vec<(String, String)>,
   body: String,
) -> Result<Value, String> {
   let response = sunbird::plugin::http::fetch(HttpRequest {
      method: HttpMethod::Post,
      url,
      headers,
      body: Some(body.into_bytes()),
   })
   .await
   .map_err(|err| match err {
      FetchError::BadUrl => "bad activity URL".to_owned(),
      FetchError::Timeout => "the activity timed out".to_owned(),
      FetchError::TooLarge => "the activity sent too much".to_owned(),
      FetchError::Network(reason) => reason,
   })?;
   let text = String::from_utf8_lossy(&response.body).into_owned();
   if !(200..300).contains(&response.status) {
      return Err(format!(
         "the activity answered {} {}",
         response.status,
         truncate(&text, 160)
      ));
   }
   Ok(Value::parse(&text).unwrap_or_else(|| Value::parse("{}").expect("empty object")))
}

fn query_param(url: &str, name: &str) -> Option<String> {
   let query = url.split_once('?')?.1.split('#').next()?;
   query.split('&').find_map(|pair| {
      let (key, value) = pair.split_once('=')?;
      (key == name).then(|| value.replace("%20", " "))
   })
}

/// Percent-encodes a value the way `URLSearchParams` does, so a proxy ticket
/// survives inside the activity referrer.
fn encoded(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for byte in text.bytes() {
      if byte.is_ascii_alphanumeric()
         || matches!(
            byte,
            b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
         )
      {
         out.push(char::from(byte));
      } else {
         out.push_str(&format!("%{byte:02X}"));
      }
   }
   out
}

/// The authorization grant id for `application`, when the account has already
/// authorized it.
async fn grant_id(application: &str) -> Option<String> {
   let response = get("/oauth2/tokens".to_owned()).await.ok()?;
   if !(200..300).contains(&response.status) {
      return None;
   }
   let body = Value::parse(&response.body)?;
   if body.kind() != JsonKind::Array {
      return None;
   }
   for grant in body.items() {
      let matches = grant
         .get("application")
         .and_then(|app| app.get("id"))
         .and_then(|id| id.text())
         .is_some_and(|id| id == application);
      if matches
         && let Some(id) = grant.get("id").and_then(|id| id.text())
      {
         return Some(id);
      }
   }
   None
}

async fn delete_json(path: String) -> Result<Value, String> {
   let response = post(Write {
      method: WriteMethod::Delete,
      path,
      body: None,
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   Ok(Value::parse(&response.body).unwrap_or_else(|| Value::parse("{}").expect("empty object")))
}

async fn proxy_ticket(application: &str) -> Option<String> {
   let body = send_json(format!("/applications/{application}/proxy-ticket"), "{}".to_owned())
      .await
      .ok()?;
   body.get("ticket").and_then(|ticket| ticket.text())
}

/// Finishes an achievement quest the way Equicord's native helper does:
/// authorize the quest's activity through Discord, then report the target
/// through the activity's own quest proxy. Needs the `auto-complete-achievements`
/// setting because it authorizes the app against the account.
async fn complete_achievement(quest: &Quest, task: &Task) -> Result<(), String> {
   if !Options::load().auto_complete_achievements {
      return Err("turn on \"Finish achievement quests\" to complete this one".to_owned());
   }
   let Some(application) = task.applications.first().cloned() else {
      return Err("this quest has no application id".to_owned());
   };
   let had_grant = grant_id(&application).await.is_some();
   let authorize = format!(
      "/oauth2/authorize?client_id={application}&response_type=code&\
       scope=identify%20applications.entitlements&state="
   );
   let response = send_json(authorize, "{\"authorize\":true}".to_owned()).await?;
   let location = response
      .get("location")
      .and_then(|location| location.text())
      .unwrap_or_default();
   let Some(code) = query_param(&location, "code") else {
      return Err("Discord did not return an authorization code".to_owned());
   };
   let ticket = proxy_ticket(&application).await;
   let origin = format!("https://{application}.discordsays.com");
   let referrer = ticket.map(|ticket| {
      format!(
         "{origin}/?instance_id=example-cl-instance&platform=desktop&discord_proxy_ticket={}",
         encoded(&ticket)
      )
   });
   let headers = |token: &str| {
      let mut headers = vec![
         ("Content-Type".to_owned(), "application/json".to_owned()),
         ("X-Auth-Token".to_owned(), token.to_owned()),
         ("X-Discord-Quest-ID".to_owned(), quest.id.clone()),
      ];
      if let Some(referrer) = &referrer {
         headers.push(("Referer".to_owned(), referrer.clone()));
      }
      headers
   };
   let auth = http_json(
      format!("{origin}/.proxy/acf/authorize"),
      headers(""),
      format!("{{\"code\":{}}}", quoted(&code)),
   )
   .await?;
   let token = auth
      .get("token")
      .and_then(|token| token.text())
      .ok_or("the activity did not return a token")?;
   let progress = http_json(
      format!("{origin}/.proxy/acf/quest/progress"),
      headers(&token),
      format!(
         "{{\"progress\":{},\"quest_id\":{}}}",
         task.target.max(1.0),
         quoted(&quest.id)
      ),
   )
   .await?;
   let accepted = progress
      .get("status")
      .and_then(|status| status.text())
      .is_none_or(|status| status == "ok");
   if !had_grant
      && let Some(grant) = grant_id(&application).await
   {
      let _ = delete_json(format!("/oauth2/tokens/{grant}")).await;
   }
   if accepted {
      Ok(())
   } else {
      Err("the activity did not accept the progress".to_owned())
   }
}

async fn ensure_enrolled(quest: &Quest) -> Result<(), String> {
   if quest.enrolled || quest.completed {
      return Ok(());
   }
   enroll(&quest.id).await?;
   sleep(900).await;
   Ok(())
}

/// Completes the quest's primary task, enrolling first when needed.
async fn complete_quest(quest: &Quest) -> Result<String, String> {
   let Some(task) = quest.primary() else {
      return Err("this quest has no task to complete".to_owned());
   };
   ensure_enrolled(quest).await?;
   match kind_of(&task.kind) {
      Kind::Video => {
         complete_video(&quest.id, task).await?;
         Ok(format!("Reported video progress for {}", quest.name))
      },
      Kind::Achievement => {
         complete_achievement(quest, task).await?;
         Ok(format!("Finished the activity for {}", quest.name))
      },
      Kind::Play => {
         complete_play(&quest.id, task).await?;
         Ok(format!("Credited playtime for {}", quest.name))
      },
      Kind::Other => Err(format!("{} quests are not supported yet", task.kind)),
   }
}

fn percent(task: &Task) -> f64 {
   if task.target <= 0.0 {
      0.0
   } else {
      (task.done / task.target).clamp(0.0, 1.0)
   }
}

fn bar(task: &Task) -> String {
   let filled = (percent(task) * 10.0).round() as usize;
   format!(
      "{}{}",
      "█".repeat(filled),
      "░".repeat(10usize.saturating_sub(filled))
   )
}

fn status_text(quest: &Quest, at: u64) -> String {
   if quest.claimed {
      return "Claimed".to_owned();
   }
   if quest.completed {
      return "Ready to claim".to_owned();
   }
   if quest.expires != 0 && quest.expires <= at {
      return "Expired".to_owned();
   }
   if let Some(task) = quest.primary() {
      let kind = match kind_of(&task.kind) {
         Kind::Video => "Watch",
         Kind::Achievement => "Achievement",
         Kind::Play => "Play",
         Kind::Other => "Task",
      };
      if quest.enrolled {
         let left = if quest.expires == 0 {
            String::new()
         } else {
            format!(" · ends in {}", left(quest.expires - at))
         };
         return format!(
            "{kind} {} {:>3.0}%  ({}/{}){left}",
            bar(task),
            percent(task) * 100.0,
            amount(task, task.done),
            amount(task, task.target)
         );
      }
      return format!(
         "{kind} {} · not enrolled{}",
         needed(task),
         if quest.expires == 0 {
            String::new()
         } else {
            format!(" · ends in {}", left(quest.expires - at))
         }
      );
   }
   if quest.enrolled {
      "In progress".to_owned()
   } else if quest.expires == 0 {
      "Not enrolled".to_owned()
   } else {
      format!("Not enrolled · ends in {}", left(quest.expires - at))
   }
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn text(value: &str, style: TextStyle, tag: u32) -> Result<Node, String> {
   Node::create(
      tag,
      &Component::Text(Text {
         value: value.to_owned(),
         style,
         color: None,
      }),
   )
   .map_err(|err| err.name().to_owned())
}

fn button(label: &str, tag: u32, style: ButtonStyle) -> Result<Node, String> {
   Node::create(
      tag,
      &Component::Button(Button {
         label:    label.to_owned(),
         icon:     None,
         style,
         active:   false,
         disabled: false,
      }),
   )
   .map_err(|err| err.name().to_owned())
}

fn build(quests: &[Quest]) -> Result<Node, String> {
   let at = now();
   let root = Node::create(ROOT, &Component::Column(stack(Space::Lg, Align::Stretch)))
      .map_err(|err| err.name().to_owned())?;
   root.insert(&text("Quests", TextStyle::Heading, 2)?, None);
   let ready = quests
      .iter()
      .filter(|quest| quest.completed && !quest.claimed)
      .count();
   let active = quests
      .iter()
      .filter(|quest| !quest.claimed && !quest.completed && (quest.expires == 0 || quest.expires > at))
      .count();
   root.insert(
      &text(
         &if quests.is_empty() {
            "No quests right now.".to_owned()
         } else {
            format!("{active} active · {ready} ready to claim")
         },
         TextStyle::Muted,
         3,
      )?,
      None,
   );
   root.insert(&button("Refresh", REFRESH, ButtonStyle::Secondary)?, None);
   let mut actions = HashMap::new();
   for (index, quest) in quests.iter().enumerate() {
      let card = Node::create(
         100 + index as u32,
         &Component::Column(stack(Space::Xs, Align::Stretch)),
      )
      .map_err(|err| err.name().to_owned())?;
      let title = if quest.game.is_empty() || quest.game == quest.name {
         quest.name.clone()
      } else {
         format!("{}  ·  {}", quest.name, quest.game)
      };
      card.insert(
         &text(&title, TextStyle::Label, 200 + index as u32)?,
         None,
      );
      card.insert(
         &text(&status_text(quest, at), TextStyle::Muted, 300 + index as u32)?,
         None,
      );
      let row = Node::create(
         400 + index as u32,
         &Component::Row(Stack {
            wrap: true,
            ..stack(Space::Sm, Align::Center)
         }),
      )
      .map_err(|err| err.name().to_owned())?;
      let base = ACTION_BASE + index as u32 * 10;
      if !quest.enrolled
         && !quest.completed
         && !quest.claimed
         && (quest.expires == 0 || quest.expires > at)
      {
         row.insert(&button("Enroll", base, ButtonStyle::Secondary)?, None);
         actions.insert(base, (quest.id.clone(), Act::Enroll));
      }
      if quest.enrolled
         && !quest.completed
         && quest
            .primary()
            .is_some_and(|task| kind_of(&task.kind) != Kind::Other)
      {
         row.insert(&button("Complete", base + 1, ButtonStyle::Primary)?, None);
         actions.insert(base + 1, (quest.id.clone(), Act::Complete));
      }
      if quest.completed && !quest.claimed {
         row.insert(&button("Claim reward", base + 2, ButtonStyle::Primary)?, None);
         actions.insert(base + 2, (quest.id.clone(), Act::Claim));
      }
      card.insert(&row, None);
      root.insert(&card, None);
   }
   ACTIONS.with_borrow_mut(|known| *known = actions);
   Ok(root)
}

async fn refresh() -> Result<(), String> {
   let quests = fetch().await?;
   QUESTS.with_borrow_mut(|known| *known = quests.clone());
   let root = build(&quests)?;
   PAGE.set(None);
   let mounted = open_page("Quests", &root).map_err(|err| err.name().to_owned())?;
   PAGE.set(Some(mounted));
   Ok(())
}

async fn run_action(id: &str, action: Act) -> Result<String, String> {
   let quest = QUESTS
      .with_borrow(|quests| quests.iter().find(|quest| quest.id == id).cloned())
      .ok_or_else(|| "that quest is no longer listed".to_owned())?;
   match action {
      Act::Enroll => {
         enroll(&quest.id).await?;
         Ok(format!("Enrolled in {}", quest.name))
      },
      Act::Complete => complete_quest(&quest).await,
      Act::Claim => {
         claim(&quest).await?;
         Ok(format!("Claimed the reward for {}", quest.name))
      },
   }
}

async fn tick() {
   let options = Options::load();
   if !options.auto_enroll && !options.auto_claim && !options.auto_progress {
      return;
   }
   let Ok(quests) = fetch().await else {
      return;
   };
   let at = now();
   for quest in quests {
      if quest.claimed || (quest.expires != 0 && quest.expires <= at) {
         continue;
      }
      if options.auto_enroll && !quest.enrolled && !quest.completed {
         match enroll(&quest.id).await {
            Ok(()) => sleep(1_100).await,
            Err(err) => {
               write(Level::Warn, &format!("questify: {}: {err}", quest.name));
               if err.contains("429") {
                  return;
               }
               continue;
            },
         }
      }
      let enrolled = quest.enrolled || options.auto_enroll;
      let kind = quest.primary().map(|task| kind_of(&task.kind));
      // Play quests need Discord's game detector, so auto mode leaves them to
      // the client instead of stalling the loop on heartbeats that cannot
      // credit playtime without the game running.
      let completable = matches!(kind, Some(Kind::Video))
         || (matches!(kind, Some(Kind::Achievement)) && options.auto_complete_achievements);
      if options.auto_progress && enrolled && !quest.completed && completable {
         match complete_quest(&quest).await {
            Ok(message) => {
               write(Level::Info, &format!("questify: {message}"));
               sleep(1_100).await;
            },
            Err(err) => {
               write(Level::Warn, &format!("questify: {}: {err}", quest.name));
               if err.contains("429") {
                  return;
               }
            },
         }
      }
      if options.auto_claim && quest.completed && !quest.claimed {
         match claim(&quest).await {
            Ok(()) => {
               toast(&format!("Quest reward claimed: {}", quest.name));
               sleep(1_100).await;
            },
            Err(err) => {
               write(Level::Warn, &format!("questify: {}: {err}", quest.name));
               if err.contains("429") {
                  return;
               }
            },
         }
      }
   }
}

fn find_quest(queries: &[Quest], needle: &str) -> Option<Quest> {
   let needle = needle.trim().to_lowercase();
   if needle.is_empty() {
      return None;
   }
   queries
      .iter()
      .find(|quest| quest.id == needle)
      .or_else(|| {
         queries.iter().find(|quest| {
            !quest.claimed
               && (quest.name.to_lowercase().contains(&needle)
                  || quest.game.to_lowercase().contains(&needle))
         })
      })
      .cloned()
}

fn option(value: &Value, name: &str) -> Option<String> {
   value.get(name).and_then(|field| field.text())
}

struct Questify;

#[sunbird_sdk::plugin(
   grants: [discord_read, discord_write, http],
   settings: Options,
   description: "Lists Discord quests and can enroll, progress and claim them",
   version: "0.3.0",
   author: "OpenCode, port of Equicord Questify",
   badge: "Ported",
   warning: "Quest automation sends enrollment, progress, achievement and claim requests as your account. Automated quest completion breaks Discord's terms and can get an account actioned. Automation is off by default.",
)]
impl Plugin for Questify {
   async fn init() -> Result<(), String> {
      let command = register_with_options(
         TICK,
         "quests",
         "Open the quest board, or act on one quest",
         &sunbird_sdk::command_options![
            "action" => "What to do; open shows the board", text,
               choices = ["open", "refresh", "enroll", "complete", "claim", "auto"];
            "quest" => "Quest name or id, for enroll, complete and claim", text;
         ],
         None,
      )
      .map_err(|err| format!("quests command: {}", err.name()))?;
      COMMAND.set(Some(command));
      defer(TICK, 0);
      Ok(())
   }

   async fn deferred(tag: u32, _id: u64) {
      if tag != TICK {
         return;
      }
      sleep(TICK_MS).await;
      tick().await;
      defer(TICK, 0);
   }

   async fn command(_tag: u32, args: String, _place: Place) -> Outcome {
      let parsed = Value::parse(args.trim());
      let action = parsed
         .as_ref()
         .and_then(|value| option(value, "action"))
         .unwrap_or_default()
         .to_lowercase();
      let needle = parsed
         .as_ref()
         .and_then(|value| option(value, "quest"))
         .unwrap_or_default();
      match action.as_str() {
         "" | "open" | "refresh" | "list" => match refresh().await {
            Ok(()) => Outcome::None,
            Err(err) => Outcome::Reply(format!("Could not load quests: {err}")),
         },
         "auto" => {
            tick().await;
            Outcome::Reply("Ran one quest automation pass".to_owned())
         },
         "enroll" | "complete" | "claim" => {
            let Ok(quests) = fetch().await else {
               return Outcome::Reply("Could not load quests".to_owned());
            };
            QUESTS.with_borrow_mut(|known| *known = quests.clone());
            let Some(quest) = find_quest(&quests, &needle) else {
               return Outcome::Reply(format!(
                  "No quest matches \"{needle}\". Try /quests to see the board."
               ));
            };
            let act = match action.as_str() {
               "enroll" => Act::Enroll,
               "complete" => Act::Complete,
               _ => Act::Claim,
            };
            match run_action(&quest.id, act).await {
               Ok(message) => Outcome::Reply(message),
               Err(err) => Outcome::Reply(err),
            }
         },
         other => Outcome::Reply(format!(
            "Unknown action \"{other}\". Use open, refresh, enroll, complete, claim or auto."
         )),
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match event {
         Event::Dismissed if tag == ROOT => {
            PAGE.set(None);
            ACTIONS.with_borrow_mut(|actions| actions.clear());
         },
         Event::Press if tag == REFRESH => {
            if let Err(err) = refresh().await {
               toast(&format!("Could not refresh quests: {err}"));
            }
         },
         Event::Press => {
            let Some((id, action)) = ACTIONS.with_borrow(|actions| actions.get(&tag).cloned()) else {
               return;
            };
            match run_action(&id, action).await {
               Ok(message) => {
                  toast(&message);
                  if let Err(err) = refresh().await {
                     toast(&format!("Could not refresh quests: {err}"));
                  }
               },
               Err(err) => toast(&err),
            }
         },
         _ => {},
      }
   }
}
