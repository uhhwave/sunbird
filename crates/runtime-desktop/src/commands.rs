//! `phoenix.commands` and wasm plugin commands, as Discord's `/` list shows
//! them. [`crate::builtins`] lists them among Discord's built-ins and runs
//! them there; nothing about them reaches Discord.

use std::sync::{
   Mutex,
   PoisonError,
   atomic::{
      AtomicU64,
      Ordering,
   },
};

use phoenix_runtime::arguments::{
   Parameter,
   Subcommand,
};

/// A plugin command as Discord lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
   pub name:        String,
   pub description: String,
   pub plugin:      String,
   pub options:     Vec<OptionSpec>,
   /// Listed as the command's options, none for a command declaring none or
   /// declaring subcommands.
   pub parameters:  Vec<Parameter>,
   /// Listed as the command's subcommands and groups, none for a command
   /// declaring none.
   pub subcommands: Vec<Subcommand>,
}

/// One named option a plugin command declared.
#[derive(Clone, Debug, PartialEq)]
pub struct OptionSpec {
   pub name:        String,
   pub description: String,
   pub kind:        OptionKind,
   pub required:    bool,
   pub choices:     Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionKind {
   Text,
   Integer,
   Boolean,
   Number,
   User,
   Channel,
   Role,
   Mentionable,
   Attachment,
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
         Wasm::Role => Self::Role,
         Wasm::Mentionable => Self::Mentionable,
         Wasm::Attachment => Self::Attachment,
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
         Self::Role => 8,
         Self::Mentionable => 9,
         Self::Attachment => 11,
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
         Self::Role => "role",
         Self::Mentionable => "mentionable",
         Self::Attachment => "attachment",
      }
   }
}

static ENTRIES: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
static WASM_ENTRIES: Mutex<Vec<(u64, Entry)>> = Mutex::new(Vec::new());
/// Counts changes to the commands, so listings rebuild only after one.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Which change to the commands [`entries`] reflects.
pub fn generation() -> u64 {
   GENERATION.load(Ordering::Acquire)
}

pub fn sync(entries: Vec<Entry>) {
   *ENTRIES.lock().unwrap_or_else(PoisonError::into_inner) = entries;
   GENERATION.fetch_add(1, Ordering::AcqRel);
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
   wasm.push((command.id, Entry {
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
      parameters:  command.parameters.clone().unwrap_or_default(),
      subcommands: command.subcommands.clone(),
   }));
   drop(wasm);
   GENERATION.fetch_add(1, Ordering::AcqRel);
   Ok(())
}

pub fn remove_wasm(id: u64) {
   WASM_ENTRIES
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .retain(|(entry_id, _)| *entry_id != id);
   GENERATION.fetch_add(1, Ordering::AcqRel);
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
         parameters:  Vec::new(),
         subcommands: Vec::new(),
      });
   }
   entries
}
