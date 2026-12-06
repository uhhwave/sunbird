use std::cell::RefCell;

use exports::sunbird::plugin::commands_handler::Outcome;
use sunbird::plugin::{
   commands::{
      Command,
      register_with_options,
   },
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   json::Value,
   types::Place,
};
use sunbird_sdk::Tag;

#[derive(Clone, Copy, Tag)]
enum Hook {
   Toggle,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

async fn current() -> Option<bool> {
   let response = get("/users/@me/settings".to_owned()).await.ok()?;
   if !(200..300).contains(&response.status) {
      return None;
   }
   let json = Value::parse(&response.body)?;
   json.get("show_current_game").and_then(|value| value.boolean())
}

struct GameActivityToggle;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [discord_write],
   description: "Adds /gameactivity to toggle showing your current game as your status",
   version: "0.1.0",
   author: "OpenCode, port of Vencord GameActivityToggle",
   badge: "Ported",
)]
impl Plugin for GameActivityToggle {
   async fn init() -> Result<(), String> {
      let command = register_with_options(
         Hook::Toggle.into(),
         "gameactivity",
         "Show or hide your current game as your status",
         &sunbird_sdk::command_options![
            "state" => "Leave empty to toggle", text,
               choices = ["toggle", "on", "off"];
         ],
         None,
      )
      .map_err(|err| format!("gameactivity command: {}", err.name()))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command(_tag: Hook, args: String, _place: Place) -> Outcome {
      let Some(on) = current().await else {
         return Outcome::Reply("Couldn't read your activity settings".to_owned());
      };
      let state = Value::parse(args.trim())
         .and_then(|value| value.get("state").and_then(|state| state.text()))
         .unwrap_or_default();
      let next = match state.to_lowercase().as_str() {
         "on" => true,
         "off" => false,
         _ => !on,
      };
      let body = format!("{{\"show_current_game\":{next}}}");
      let result = send(Write {
         method: WriteMethod::Patch,
         path: "/users/@me/settings".to_owned(),
         body: Some(body),
      })
      .await;
      match result {
         Ok(response) if (200..300).contains(&response.status) => {
            Outcome::Reply(format!("Game activity {}", if next { "on" } else { "off" }))
         },
         Ok(response) => Outcome::Reply(format!("Discord answered {}", response.status)),
         Err(err) => Outcome::Reply(format!("Couldn't change game activity: {err:?}")),
      }
   }
}
