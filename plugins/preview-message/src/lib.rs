use std::cell::RefCell;

use exports::sunbird::plugin::commands_handler::Outcome;
use sunbird::plugin::{
   commands::{
      Command,
      register_with_options,
   },
   json::{
      Kind,
      Value,
   },
   messages::{
      LocalAuthor,
      show_local,
   },
   types::Place,
};
use sunbird_sdk::Tag;

#[derive(Clone, Copy, Tag)]
enum Hook {
   Preview,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

struct PreviewMessage;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [messages],
   description: "Shows a message in chat as you, with /preview, without sending it",
   version: "0.3.0",
   author: "OpenCode, port of Vencord PreviewMessage",
   badge: "Port",
)]
impl Plugin for PreviewMessage {
   async fn init() -> Result<(), String> {
      let command = register_with_options(
         Hook::Preview.into(),
         "preview",
         "Preview a message in chat without sending it",
         &sunbird_sdk::command_options![
            "text" => "The message to preview", text, required = true;
         ],
         None,
      )
      .map_err(|err| err.name().to_owned())?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command(_tag: Hook, args: String, place: Place) -> Outcome {
      let text = match Value::parse(args.trim()) {
         Some(value) if value.kind() == Kind::Object => value
            .get("text")
            .and_then(|text| text.text())
            .unwrap_or_default(),
         _ => args.trim().to_owned(),
      };
      let text = text.trim();
      if text.is_empty() {
         return Outcome::Reply("Usage: /preview text:<text>".to_owned());
      }
      let Some(channel) = place.channel else {
         return Outcome::Reply("Open a channel before previewing a message.".to_owned());
      };
      match show_local(channel, text, &LocalAuthor::User, "[]") {
         Ok(_) => Outcome::None,
         Err(err) => Outcome::Reply(format!("Could not preview the message: {err}")),
      }
   }
}
