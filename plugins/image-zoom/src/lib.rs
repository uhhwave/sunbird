use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   entities::Message,
   types::{Icon, Place},
   ui::{
      Action,
      Align,
      Choice,
      Component,
      Image,
      Mounted,
      Node,
      Space,
      Stack,
      add_message_action,
      open_page,
   },
};
use sunbird_sdk::Tag;

#[derive(Clone, Copy, Tag)]
enum Hook {
   Zoom,
   Page,
}

thread_local! {
   static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
   static PAGE: RefCell<Option<Mounted>> = const { RefCell::new(None) };
}

fn image_url(message: &Message) -> Option<String> {
   for attachment in message.attachments() {
      if attachment
         .content_type()
         .is_some_and(|kind| kind.starts_with("image/"))
         && let Some(url) = attachment.url()
      {
         return Some(url);
      }
   }
   for embed in message.embeds() {
      if let Some(url) = embed.image().and_then(|image| image.url()) {
         return Some(url);
      }
   }
   None
}

struct ImageZoom;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [],
   description: "Opens an image from a message in a full-screen viewer",
   version: "0.1.0",
   author: "OpenCode, port of Vencord ImageZoom",
   badge: "Ported",
)]
impl Plugin for ImageZoom {
   async fn init() -> Result<(), String> {
      let action = add_message_action(
         Hook::Zoom.into(),
         &sunbird::plugin::ui::MessageAction {
            row: Choice {
               label:  "Zoom image".to_owned(),
               icon:   Some(Icon::Mana("EyePlus".to_owned())),
               danger: false,
            },
            priority: 0,
            conditional: true,
            children: Vec::new(),
         },
      )
      .map_err(|err| err.name().to_owned())?;
      ACTION.set(Some(action));
      Ok(())
   }

   fn action_visible(_tag: Hook, message: &Message) -> bool {
      image_url(message).is_some()
   }

   async fn message_action(tag: Hook, _child: Option<u32>, message: &Message) {
      if !matches!(tag, Hook::Zoom) {
         return;
      }
      let Some(url) = image_url(message) else {
         return;
      };
      let root = match Node::create(
         Hook::Page.into(),
         &Component::Column(Stack {
            gap:   Space::Md,
            align: Align::Center,
            wrap:  false,
         }),
      ) {
         Ok(root) => root,
         Err(err) => {
            sunbird::plugin::log::write(
               sunbird::plugin::log::Level::Warn,
               &format!("image zoom page: {}", err.name()),
            );
            return;
         },
      };
      if let Ok(image) = Node::create(
         Hook::Page.into(),
         &Component::Image(Image {
            url,
            width: 800,
            height: 600,
         }),
      ) {
         root.insert(&image, None);
      }
      if let Ok(mounted) = open_page("Image zoom", &root) {
         PAGE.set(Some(mounted));
      }
   }

   async fn ui_event(tag: Hook, event: Event, _place: Place) {
      if matches!(tag, Hook::Page) && matches!(event, Event::Dismissed) {
         PAGE.set(None);
      }
   }
}
