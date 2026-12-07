//! `phoenix.commands` in Discord's own `/` list. Desktop draws that list from
//! the application command index, so plugin commands join the index as the
//! commands of a Sunbird app, and the interaction Discord sends for one runs
//! the plugin instead of reaching Discord.

use std::{
   borrow::Cow,
   sync::{
      Mutex,
      PoisonError,
   },
   time::{
      Duration,
      SystemTime,
      UNIX_EPOCH,
   },
};

use phoenix_runtime::discord::{
   InFlight,
   RequestAction,
   api_path,
   watch_rewritten,
};
use serde::{
   Deserialize,
   Serialize,
};
use serde_json::value::RawValue;

use crate::js;

/// The Sunbird app's id. Discord has no app with it, and the index only needs
/// a snowflake.
const APP_ID: &str = "1";

/// A plugin command as the index lists it.
#[derive(Clone)]
pub struct Entry {
   pub name:        String,
   pub description: String,
   pub plugin:      String,
   pub options:     Vec<OptionSpec>,
}

/// One named option a plugin command declared.
#[derive(Clone)]
pub struct OptionSpec {
   pub name:        String,
   pub description: String,
   pub kind:        OptionKind,
   pub required:    bool,
   pub choices:     Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OptionKind {
   Text,
   Integer,
   Boolean,
   Number,
   User,
   Channel,
}

impl OptionKind {
   const fn of(kind: phoenix_runtime::WasmOptionKind) -> Self {
      use phoenix_runtime::WasmOptionKind as Wasm;
      match kind {
         Wasm::Text => Self::Text,
         Wasm::Integer => Self::Integer,
         Wasm::Boolean => Self::Boolean,
         Wasm::Number => Self::Number,
         Wasm::User => Self::User,
         Wasm::Channel => Self::Channel,
      }
   }

   /// Discord's application-command option type.
   const fn discord(self) -> u8 {
      match self {
         Self::Text => 3,
         Self::Integer => 4,
         Self::Boolean => 5,
         Self::User => 6,
         Self::Channel => 7,
         Self::Number => 10,
      }
   }

   /// The option kind for `phoenix.commands.list()`, so agents can read a
   /// command's shape without opening the `/` picker.
   pub const fn name(self) -> &'static str {
      match self {
         Self::Text => "text",
         Self::Integer => "integer",
         Self::Boolean => "boolean",
         Self::User => "user",
         Self::Channel => "channel",
         Self::Number => "number",
      }
   }
}

static ENTRIES: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
static WASM_ENTRIES: Mutex<Vec<(u64, Entry)>> = Mutex::new(Vec::new());

pub fn sync(entries: Vec<Entry>) {
   *ENTRIES.lock().unwrap_or_else(PoisonError::into_inner) = entries;
}

/// Registers a wasm plugin's slash command for Discord's `/` list.
pub fn add_wasm(
   command: &phoenix_runtime::WasmCommand,
) -> Result<(), phoenix_runtime::CommandRefusal> {
   let js = ENTRIES.lock().unwrap_or_else(PoisonError::into_inner);
   let mut wasm = WASM_ENTRIES.lock().unwrap_or_else(PoisonError::into_inner);
   if js.iter().any(|entry| entry.name == command.name)
      || wasm.iter().any(|(_, entry)| entry.name == command.name)
   {
      return Err(phoenix_runtime::CommandRefusal::Taken);
   }
   drop(js);
   wasm.push((
      command.id,
      Entry {
         name:        command.name.clone(),
         description: command.description.clone(),
         plugin:      command.plugin.clone(),
         options:     command
            .options
            .iter()
            .map(|option| OptionSpec {
               name:        option.name.clone(),
               description: option.description.clone(),
               kind:        OptionKind::of(option.kind),
               required:    option.required,
               choices:     option.choices.clone(),
            })
            .collect(),
      },
   ));
   drop(wasm);
   Ok(())
}

pub fn remove_wasm(id: u64) {
   WASM_ENTRIES
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .retain(|(entry_id, _)| *entry_id != id);
}

/// The plugins' commands, and `/debug` unless a plugin took its name.
pub fn entries() -> Vec<Entry> {
   let mut entries = ENTRIES
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone();
   for (_, entry) in WASM_ENTRIES
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .iter()
   {
      if !entries.iter().any(|existing| existing.name == entry.name) {
         entries.push(entry.clone());
      }
   }
   entries.sort_by(|left, right| left.name.cmp(&right.name));
   if !entries
      .iter()
      .any(|entry| entry.name == phoenix_runtime::debug::COMMAND)
   {
      entries.push(Entry {
         name:        phoenix_runtime::debug::COMMAND.to_owned(),
         description: phoenix_runtime::debug::DESCRIPTION.to_owned(),
         plugin:      "Sunbird".to_owned(),
         options:     Vec::new(),
      });
   }
   entries
}

/// The index response to `method url`, when the plugin commands belong in it.
pub fn watch(method: &str, url: &str) -> Option<InFlight> {
   let path = api_path(url)?;
   let index = method.eq_ignore_ascii_case("GET")
      && path
         .split('?')
         .next()
         .is_some_and(|path| path.ends_with("/application-command-index"));
   if !index {
      return None;
   }
   watch_rewritten(method, url, add_entries)
}

#[derive(Deserialize, Serialize)]
struct Index {
   applications:         Vec<Box<RawValue>>,
   application_commands: Vec<Box<RawValue>>,
   #[serde(flatten)]
   rest:                 serde_json::Map<String, serde_json::Value>,
}

#[derive(Serialize)]
struct App {
   id:          &'static str,
   name:        &'static str,
   description: &'static str,
   icon:        Option<&'static str>,
   flags:       &'static str,
}

#[derive(Serialize)]
struct Command<'a> {
   id:                         String,
   #[serde(rename = "type")]
   kind:                       u8,
   application_id:             &'static str,
   version:                    &'static str,
   name:                       &'a str,
   description:                &'a str,
   default_member_permissions: Option<&'static str>,
   dm_permission:              bool,
   integration_types:          [u8; 2],
   contexts:                   [u8; 3],
   options:                    Vec<CommandOption<'a>>,
}

/// A plugin command's option, as Discord's application command index takes it.
#[derive(Serialize)]
struct CommandOption<'a> {
   #[serde(rename = "type")]
   kind:        u8,
   name:        &'a str,
   description: &'a str,
   required:    bool,
   #[serde(skip_serializing_if = "Vec::is_empty")]
   choices:     Vec<CommandChoice<'a>>,
}

#[derive(Serialize)]
struct CommandChoice<'a> {
   name:  &'a str,
   value: &'a str,
}

const CHAT_INPUT: u8 = 1;
const ARGS: &str = "args";

fn options_of(entry: &Entry) -> Vec<CommandOption<'_>> {
   if entry.options.is_empty() {
      return vec![CommandOption {
         kind:        3,
         name:        ARGS,
         description: "Arguments",
         required:    false,
         choices:     Vec::new(),
      }];
   }
   entry
      .options
      .iter()
      .map(|option| CommandOption {
         kind:        option.kind.discord(),
         name:        &option.name,
         description: &option.description,
         required:    option.required,
         choices:     option
            .choices
            .iter()
            .map(|choice| CommandChoice {
               name:  choice,
               value: choice,
            })
            .collect(),
      })
      .collect()
}

fn add_entries(body: Vec<u8>) -> Vec<u8> {
   let Ok(mut index) = serde_json::from_slice::<Index>(&body) else {
      return body;
   };
   let app = App {
      id:          APP_ID,
      name:        "Sunbird",
      description: "",
      icon:        None,
      flags:       "0",
   };
   let entries = entries();
   let commands = entries.iter().enumerate().map(|(at, entry)| {
      Command {
         id:                         (at + 2).to_string(),
         kind:                       CHAT_INPUT,
         application_id:             APP_ID,
         version:                    "1",
         name:                       &entry.name,
         description:                if entry.description.is_empty() {
            &entry.plugin
         } else {
            &entry.description
         },
         default_member_permissions: None,
         dm_permission:              true,
         integration_types:          [0, 1],
         contexts:                   [0, 1, 2],
         options:                    options_of(entry),
      }
   });
   let added = commands
      .map(|command| serde_json::value::to_raw_value(&command))
      .collect::<Result<Vec<_>, _>>();
   let (Ok(app), Ok(mut added)) = (serde_json::value::to_raw_value(&app), added) else {
      return body;
   };
   index.applications.push(app);
   index.application_commands.append(&mut added);
   serde_json::to_vec(&index).unwrap_or(body)
}

#[derive(Deserialize)]
struct Interaction {
   application_id: Id,
   channel_id:     Id,
   data:           InteractionData,
}

/// A snowflake, which Discord writes as a string in the index but can send back
/// as a JSON number, so both parse and the reply always uses a string.
#[derive(Clone, Deserialize, Serialize)]
#[serde(untagged)]
enum Id {
   Text(String),
   Number(u64),
}

impl Id {
   fn as_str(&self) -> Cow<'_, str> {
      match self {
         Self::Text(text) => Cow::Borrowed(text),
         Self::Number(number) => Cow::Owned(number.to_string()),
      }
   }
}

#[derive(Deserialize)]
struct InteractionData {
   name:    String,
   #[serde(default)]
   options: Vec<InteractionOption>,
}

#[derive(Deserialize)]
struct InteractionOption {
   name:  String,
   value: serde_json::Value,
}

/// Runs the plugin command an interaction names and keeps the interaction from
/// Discord, which has no Sunbird app to deliver it to.
pub fn intercept(method: &str, path: &str, body: &[u8]) -> Option<RequestAction> {
   if !method.eq_ignore_ascii_case("POST") || path.split('?').next() != Some("/interactions") {
      return None;
   }
   let interaction = serde_json::from_slice::<Interaction>(body).ok()?;
   if &*interaction.application_id.as_str() != APP_ID {
      return None;
   }
   // Answer before doing anything else: Discord's client keeps a local
   // "waiting" placeholder for the command and clears it when the interaction
   // succeeds. Without an answer the channel shows "The application did not
   // respond" after a few seconds even though the plugin already ran.
   answer(body);
   let name = interaction.data.name;
   // A wasm command that declared options gets them as one JSON object, so a
   // plugin reads `{"action":"save","name":"work"}` rather than parsing words.
   let args = if phoenix_runtime::wasm::commands::has_options(&name) {
      let mut values = serde_json::Map::new();
      for option in interaction.data.options {
         values.insert(option.name, option.value);
      }
      serde_json::Value::Object(values).to_string()
   } else {
      interaction
         .data
         .options
         .into_iter()
         .find(|option| option.name == ARGS)
         .and_then(|option| option.value.as_str().map(str::to_owned))
         .unwrap_or_default()
   };
   let channel = interaction.channel_id.as_str().into_owned();
   std::thread::spawn(move || {
      match phoenix_runtime::wasm::commands::run(&name, &args, channel.parse().ok()) {
         Some(phoenix_runtime::CommandOutcome::Send(text)) => {
            let Ok(body) = serde_json::to_vec(&serde_json::json!({ "content": text })) else {
               return;
            };
            let headers = vec![("Content-Type".to_owned(), "application/json".to_owned())];
            if let Err(err) = crate::discord::send(
               "POST",
               &format!("/channels/{channel}/messages"),
               headers,
               body,
            ) {
               log::warn!("command send: {err}");
            }
         },
         Some(phoenix_runtime::CommandOutcome::Nothing) => {},
         None => js::commands::run_and_send(&name, &args, &channel),
      }
   });
   Some(RequestAction::Drop)
}

fn answer(body: &[u8]) {
   let Some(payload) = answered(body) else {
      return;
   };
   let Some(event) = phoenix_runtime::gateway::event("INTERACTION_SUCCESS") else {
      log::warn!("interaction: INTERACTION_SUCCESS not in this build's registry");
      return;
   };
   // Discord records the pending command after the send hook returns, so a
   // success event answered here can find nothing to clear and the channel
   // falls back to "The application did not respond". Answer a moment later,
   // and once more in case the first lands during the placeholder's redraw.
   // Dispatch goes through the gateway queue straight to the handler: a
   // frame handed to the receive stream without a sequence number is
   // dropped by the session before it ever reaches that handler.
   std::thread::spawn(move || {
      for delay in [Duration::from_millis(300), Duration::from_millis(1200)] {
         std::thread::sleep(delay);
         phoenix_runtime::gateway::enqueue(event, payload.to_string());
      }
   });
}

/// The `INTERACTION_SUCCESS` payload that clears the message the client drew
/// for a slash command.
///
/// The event parses as `InteractionDispatch`, which carries only id, nonce and
/// `reason_code`, while the body is an `InteractionRequest` with many more
/// fields. The client matches the message by nonce, so that is what the payload
/// keeps; id shares the nonce when the request has none of its own, because the
/// client has no server-assigned id to match yet.
fn answered(body: &[u8]) -> Option<serde_json::Value> {
   const DISCORD_EPOCH_MS: u128 = 1_420_070_400_000;

   let request = serde_json::from_slice::<serde_json::Value>(body).ok()?;
   let field = |key: &str| {
      request
         .get(key)
         .filter(|value| !value.is_null())
         .cloned()
   };
   let nonce = field("nonce");
   let id = field("id");
   // A pending command only clears when the nonce matches the message the
   // client drew, so say which correlation the request offered: an unhappy
   // answer here means Discord sent neither field and no reply can match.
   let describe = |value: &Option<serde_json::Value>| match value {
      Some(serde_json::Value::String(text)) => format!("string:{text}"),
      Some(serde_json::Value::Number(number)) => format!("number:{number}"),
      Some(_) => "other".to_owned(),
      None => "none".to_owned(),
   };
   log::info!(
      "interaction: answering with nonce={} id={}",
      describe(&nonce),
      describe(&id)
   );
   let nonce = nonce.or_else(|| id.clone()).unwrap_or_else(|| {
      let now = SystemTime::now()
         .duration_since(UNIX_EPOCH)
         .map_or(0, |since| since.as_millis());
      serde_json::Value::String((now.saturating_sub(DISCORD_EPOCH_MS) << 22).to_string())
   });
   // The dispatch the client clears pending commands on carries the id as
   // a string snowflake and the nonce as a number, whatever shape the
   // request sent them in.
   let nonce_text = match &nonce {
      serde_json::Value::String(text) => text.clone(),
      other => other.to_string(),
   };
   let nonce = nonce_text
      .parse::<u64>()
      .map_or_else(|_| nonce, |value| serde_json::json!(value));
   let id = match id {
      Some(serde_json::Value::String(text)) => serde_json::Value::String(text),
      Some(other) => serde_json::Value::String(other.to_string()),
      None => serde_json::Value::String(nonce_text),
   };
   Some(serde_json::json!({
      "id": id,
      "nonce": nonce,
      "reason_code": serde_json::Value::Null,
   }))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn answered_keeps_the_nonce_the_request_sent() {
      let payload = answered(
         br#"{"application_id":"1","channel_id":"2","nonce":"9007199254740993",
              "data":{"name":"preview"}}"#,
      )
      .expect("a JSON request answers");
      assert_eq!(payload["nonce"], serde_json::json!(9_007_199_254_740_993_u64));
      assert_eq!(payload["id"], "9007199254740993");
   }

   #[test]
   fn answered_keeps_a_numeric_nonce_numeric() {
      let payload = answered(br#"{"nonce":9007199254740993}"#).expect("a JSON request answers");
      assert_eq!(payload["nonce"], serde_json::json!(9_007_199_254_740_993_u64));
   }

   #[test]
   fn answered_uses_the_id_when_there_is_no_nonce() {
      let payload = answered(br#"{"id":"42"}"#).expect("a JSON request answers");
      assert_eq!(payload["id"], "42");
      assert_eq!(payload["nonce"], serde_json::json!(42));
   }

   #[test]
   fn answered_invents_a_snowflake_without_id_or_nonce() {
      let payload = answered(br#"{"data":{}}"#).expect("a JSON request answers");
      let nonce = payload["nonce"].as_u64().expect("a numeric snowflake");
      assert!(nonce > 0);
      assert_eq!(payload["id"].as_str(), Some(nonce.to_string().as_str()));
   }

   #[test]
   fn answered_ignores_a_body_that_is_not_json() {
      assert!(answered(b"").is_none());
      assert!(answered(b"not json").is_none());
   }
}
