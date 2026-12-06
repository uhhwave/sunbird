//! How long before your status turns idle, and whether activity brings it
//! back.
//!
//! Port of Vencord's CustomIdle (GPL-3.0). Phoenix exposes no idle manager
//! to plugins, so this watches the host's last-input time and sets the
//! account status itself through the settings endpoint, like StatusPresets
//! sets custom statuses. Discord's own idle timer still runs underneath:
//! timeouts above its ten minutes change nothing, and 0 only disables this
//! plugin's own changes.

use std::cell::RefCell;

use exports::sunbird::plugin::commands_handler::Outcome;
use sunbird::plugin::{
   commands::{
      Command,
      register_with_options,
   },
   discord::input_idle_ms,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
      defer,
      sleep,
   },
   json::{
      Kind,
      Value,
   },
   types::Place,
};

const TICK_MS: u32 = 15_000;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Run,
   Tick,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "timeout",
      title = "Idle timeout (minutes)",
      description = "Minutes without input before your status turns idle (set 0 to disable; values above Discord's own 10 change nothing)",
      default = 10.0
   )]
   timeout: f64,
   #[setting(
      key = "remain",
      title = "Remain idle",
      description = "When you come back, stay idle until you set yourself online with /customidle action:online",
      default = true
   )]
   remain: bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   /// Whether this plugin was the one that set the idle status.
   static WE_SET_IDLE: RefCell<bool> = const { RefCell::new(false) };
}

async fn set_status(status: &str) -> Result<(), String> {
   let response = send(Write {
      method: WriteMethod::Patch,
      path:   "/users/@me/settings".to_owned(),
      body:   Some(format!("{{\"status\":\"{status}\"}}")),
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   if (200..300).contains(&response.status) {
      Ok(())
   } else {
      Err(format!("Discord answered {}", response.status))
   }
}

fn timeout_ms(options: &Options) -> u64 {
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped to 0..=600 minutes first"
   )]
   let ms = (options.timeout.round().clamp(0.0, 600.0) * 60_000.0) as u64;
   ms
}

async fn step(options: &Options) {
   let Some(idle) = input_idle_ms() else {
      return;
   };
   let limit = timeout_ms(options);
   let we_idle = WE_SET_IDLE.with_borrow(|flag| *flag);
   if limit > 0 && idle >= limit && !we_idle {
      if set_status("idle").await.is_ok() {
         WE_SET_IDLE.with_borrow_mut(|flag| *flag = true);
      }
   } else if we_idle && !options.remain && idle < 2_000 {
      if set_status("online").await.is_ok() {
         WE_SET_IDLE.with_borrow_mut(|flag| *flag = false);
      }
   }
}

struct CustomIdle;

#[sunbird_sdk::plugin(
   platform: "desktop",
   tags: Hook,
   settings: Options,
   grants: [discord_read, discord_write],
   description: "Set how long before Discord shows you idle, and whether activity brings you back online",
   version: "0.1.0",
   author: "uhhwave, port of Vencord CustomIdle",
   badge: "Port",
)]
impl Plugin for CustomIdle {
   async fn init() -> Result<(), String> {
      let command = register_with_options(
         Hook::Run.into(),
         "customidle",
         "Set your status now (online or idle), or check the current input idle time",
         &sunbird_sdk::command_options![
            "action" => "What to do", text, required = true,
               choices = ["online", "idle", "status"];
         ],
         None,
      )
      .map_err(|err| format!("customidle command: {}", err.name()))?;
      COMMAND.set(Some(command));
      defer(Hook::Tick.into(), 0);
      Ok(())
   }

   async fn deferred(tag: Hook, _id: u64) {
      if tag != Hook::Tick {
         return;
      }
      sleep(TICK_MS).await;
      step(&Options::load()).await;
      defer(Hook::Tick.into(), 0);
   }

   async fn command(_tag: Hook, args: String, _place: Place) -> Outcome {
      let action = match Value::parse(args.trim()) {
         Some(value) if value.kind() == Kind::Object => value
            .get("action")
            .and_then(|action| action.text())
            .unwrap_or_default()
            .to_lowercase(),
         _ => args.trim().to_lowercase(),
      };
      match action.as_str() {
         "online" => match set_status("online").await {
            Ok(()) => {
               WE_SET_IDLE.with_borrow_mut(|flag| *flag = false);
               Outcome::Reply("You are online again".to_owned())
            },
            Err(err) => Outcome::Reply(format!("Could not go online: {err}")),
         },
         "idle" => match set_status("idle").await {
            Ok(()) => {
               WE_SET_IDLE.with_borrow_mut(|flag| *flag = true);
               Outcome::Reply("You are idle now".to_owned())
            },
            Err(err) => Outcome::Reply(format!("Could not go idle: {err}")),
         },
         "status" => match input_idle_ms() {
            Some(idle) => Outcome::Reply(format!(
               "No input for {} minutes; this plugin turns you idle after {} minutes",
               idle / 60_000,
               timeout_ms(&Options::load()) / 60_000
            )),
            None => Outcome::Reply("This host cannot measure input idle time".to_owned()),
         },
         _ => Outcome::Reply(
            "Usage: /customidle action:online, action:idle or action:status".to_owned(),
         ),
      }
   }
}
