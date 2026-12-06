//! `phoenix.commands` in Discord's own `/` list. Desktop draws that list from
//! the application command index, so plugin commands join the index as the
//! commands of a Sunbird app, and the interaction Discord sends for one runs
//! the plugin instead of reaching Discord.

use std::{
   sync::{
      Mutex,
      PoisonError,
   },
   time::{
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

use crate::{
   gateway_send,
   js,
};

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
   const fn of(kind: phoenix_runtime::wasm::imports::OptionKind) -> Self {
      use phoenix_runtime::wasm::imports::OptionKind as Wasm;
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

pub fn sync(entries: Vec<Entry>) {
   *ENTRIES.lock().unwrap_or_else(PoisonError::into_inner) = entries;
}

/// The plugins' commands, and `/debug` unless a plugin took its name.
pub fn entries() -> Vec<Entry> {
   let mut entries = ENTRIES
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone();
   entries.extend(
      phoenix_runtime::wasm::imports::command_specs()
         .into_iter()
         .map(|spec| Entry {
            name:        spec.name,
            description: spec.description,
            plugin:      spec.plugin,
            options:     spec
               .options
               .into_iter()
               .map(|option| OptionSpec {
                  name:        option.name,
                  description: option.description,
                  kind:        OptionKind::of(option.kind),
                  required:    option.required,
                  choices:     option.choices,
               })
               .collect(),
         }),
   );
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
   application_id: String,
   channel_id:     String,
   nonce:          Option<String>,
   data:           InteractionData,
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

/// What Discord would hear from an app that answered at once, so the client
/// clears the pending command.
#[derive(Serialize)]
struct Answered<'a> {
   id:    String,
   nonce: &'a str,
}

/// Runs the plugin command an interaction names and keeps the interaction from
/// Discord, which has no Sunbird app to deliver it to.
pub fn intercept(method: &str, path: &str, body: &[u8]) -> Option<RequestAction> {
   if !method.eq_ignore_ascii_case("POST") || path.split('?').next() != Some("/interactions") {
      return None;
   }
   let interaction = serde_json::from_slice::<Interaction>(body).ok()?;
   if interaction.application_id != APP_ID {
      return None;
   }
   if let Some(nonce) = &interaction.nonce {
      answer(nonce);
   }
   let name = interaction.data.name;
   // A wasm command that declared options gets them as one JSON object, so a
   // plugin reads `{"action":"save","name":"work"}` rather than parsing words.
   let args = if phoenix_runtime::wasm::imports::command_has_options(&name) {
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
   let channel = interaction.channel_id;
   if phoenix_runtime::wasm::imports::run_command(&name, &args, Some(&channel)) {
      return Some(RequestAction::Drop);
   }
   std::thread::spawn(move || js::commands::run_and_send(&name, &args, &channel));
   Some(RequestAction::Drop)
}

fn answer(nonce: &str) {
   const DISCORD_EPOCH_MS: u128 = 1_420_070_400_000;

   let now = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .map_or(0, |since| since.as_millis());
   let id = (now.saturating_sub(DISCORD_EPOCH_MS) << 22).to_string();
   let answered = Answered { id, nonce };
   for event in ["INTERACTION_CREATE", "INTERACTION_SUCCESS"] {
      gateway_send::inject(event, &answered);
   }
}
