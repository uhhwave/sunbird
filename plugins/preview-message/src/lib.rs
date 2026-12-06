use std::cell::RefCell;

use exports::sunbird::plugin::{
   commands_handler::Outcome,
   ui_handler::Event,
};
use sunbird::plugin::{
   commands::{
      Command,
      register_with_options,
   },
   json::{
      Kind,
      Value,
   },
   types::Place,
   ui::{
      Align,
      Component,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      open_page,
   },
};
use sunbird_sdk::Tag;

#[derive(Clone, Copy, Tag)]
enum Hook {
   Preview,
   Page,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   static PAGE: RefCell<Option<Mounted>> = const { RefCell::new(None) };
}

struct PreviewMessage;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [],
   description: "Previews text in a page with /preview without sending it",
   version: "0.1.0",
   author: "OpenCode, port of Vencord PreviewMessage",
   badge: "Ported",
)]
impl Plugin for PreviewMessage {
   async fn init() -> Result<(), String> {
      let command = register_with_options(
         Hook::Preview.into(),
         "preview",
         "Preview text without sending it",
         &sunbird_sdk::command_options![
            "text" => "The message to preview", text, required = true;
         ],
         None,
      )
      .map_err(|err| err.name().to_owned())?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command(_tag: Hook, args: String, _place: Place) -> Outcome {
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
      let root = match Node::create(
         Hook::Page.into(),
         &Component::Column(Stack {
            gap:   Space::Md,
            align: Align::Start,
            wrap:  true,
         }),
      ) {
         Ok(root) => root,
         Err(err) => return Outcome::Reply(format!("Could not open preview: {}", err.name())),
      };
      if let Ok(body) = Node::create(
         Hook::Page.into(),
         &Component::Text(Text {
            value: text.to_owned(),
            style: TextStyle::Body,
            color: None,
         }),
      ) {
         root.insert(&body, None);
      }
      match open_page("Message preview", &root) {
         Ok(mounted) => {
            PAGE.set(Some(mounted));
            Outcome::None
         },
         Err(err) => Outcome::Reply(format!("Could not open preview: {}", err.name())),
      }
   }

   async fn ui_event(tag: Hook, event: Event, _place: Place) {
      if matches!(tag, Hook::Page) && matches!(event, Event::Dismissed) {
         PAGE.set(None);
      }
   }
}
