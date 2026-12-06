//! Lets you tag a friend from any message they sent, and draws the tag after
//! their name in the member and DM lists.
//!
//! Port of Equicord's FriendTags (GPL-3.0), reworked around a message action
//! because Phoenix plugins cannot reach the settings UI directly.

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   entities::Message,
   json::Value,
   storage,
   types::Place,
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Decorator,
      Icon,
      Input,
      InputStyle,
      MessageAction,
      Mounted,
      Node,
      Piece,
      Rendered,
      Space,
      Stack,
      Text,
      TextStyle,
      add_message_action,
      decorate,
      open_page,
      toast,
   },
};
use sunbird_sdk::Decoration;

const ACCENT: u32 = 0xFF5865F2;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Root,
   Input,
   Clear,
   Author,
   Member,
}

thread_local! {
   static PAGE: RefCell<Option<Mounted>> = const { RefCell::new(None) };
   static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
   static AUTHOR: RefCell<Option<Decorator>> = const { RefCell::new(None) };
   static MEMBER: RefCell<Option<Decorator>> = const { RefCell::new(None) };
   static TARGET: Cell<u64> = const { Cell::new(0) };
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

fn key(id: u64) -> String {
   format!("friend-tag:{id}")
}

fn tag_of(id: u64) -> Option<String> {
   let raw = storage::get(&key(id))?;
   let value = Value::parse(&raw)?;
   value.text().filter(|text| !text.is_empty())
}

fn remember(id: u64, text: &str) {
   let text = text.trim();
   if text.is_empty() {
      storage::delete(&key(id));
   } else {
      let _ = storage::set(&key(id), &quoted(text));
   }
   AUTHOR.with_borrow(|decorator| {
      if let Some(decorator) = decorator {
         decorator.invalidate(Some(id));
      }
   });
   MEMBER.with_borrow(|decorator| {
      if let Some(decorator) = decorator {
         decorator.invalidate(Some(id));
      }
   });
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

fn show(user: u64, username: &str) -> Result<(), String> {
   TARGET.set(user);
   let root = Node::create(u32::from(Hook::Root), &Component::Column(stack(Space::Md, Align::Stretch)))
      .map_err(|err| err.name().to_owned())?;
   root.insert(&text("Friend tag", TextStyle::Heading, 100)?, None);
   root.insert(
      &text(
         &format!("Shown after {username}'s name in member and DM lists."),
         TextStyle::Muted,
         101,
      )?,
      None,
   );
   let input = Node::create(
      u32::from(Hook::Input),
      &Component::Input(Input {
         initial:     tag_of(user).unwrap_or_default(),
         placeholder: "A short tag, then Enter".to_owned(),
         style:       InputStyle::Plain,
         multiline:   false,
      }),
   )
   .map_err(|err| err.name().to_owned())?;
   root.insert(&input, None);
   let clear = Node::create(
      u32::from(Hook::Clear),
      &Component::Button(Button {
         label:    "Clear tag".to_owned(),
         icon:     None,
         style:    ButtonStyle::Ghost,
         active:   false,
         disabled: false,
      }),
   )
   .map_err(|err| err.name().to_owned())?;
   root.insert(&clear, None);
   let mounted = open_page(&format!("Tag {username}"), &root).map_err(|err| err.name().to_owned())?;
   PAGE.set(Some(mounted));
   Ok(())
}

struct FriendTags;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [],
   description: "Adds a personal tag after a friend's name in member and DM lists",
   version: "0.1.0",
   author: "OpenCode, port of Equicord FriendTags",
   badge: "Ported",
)]
impl Plugin for FriendTags {
   async fn init() -> Result<(), String> {
      let action = add_message_action(
         u32::from(Hook::Root),
         &MessageAction {
            row:         Choice {
               label:  "Tag this friend".to_owned(),
               icon:   Some(Icon::Mana("TextUser".to_owned())),
               danger: false,
            },
            priority:    40,
            conditional: false,
            children:    vec![],
         },
      )
      .map_err(|err| err.name().to_owned())?;
      ACTION.set(Some(action));
      let author = decorate(u32::from(Hook::Author), Decoration::AuthorName.name(), 0)
         .map_err(|err| err.name().to_owned())?;
      AUTHOR.set(Some(author));
      let member = decorate(u32::from(Hook::Member), Decoration::MemberName.name(), 0)
         .map_err(|err| err.name().to_owned())?;
      MEMBER.set(Some(member));
      Ok(())
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let tag = tag_of(id)?;
      Some(Rendered {
         pieces: vec![Piece {
            text:  format!(" {tag}"),
            color: Some(ACCENT),
            icons: vec![],
         }],
         tint:   None,
      })
   }

   async fn message_action(tag: Hook, _child: Option<u32>, message: &Message) {
      if tag != Hook::Root {
         return;
      }
      let Some(author) = message.author() else {
         toast("This message has no author to tag");
         return;
      };
      let (Some(id), username) = (author.id(), author.username().unwrap_or_default()) else {
         toast("This message has no author to tag");
         return;
      };
      let username = if username.is_empty() {
         format!("user {id}")
      } else {
         username
      };
      if let Err(err) = show(id, &username) {
         toast(&format!("Could not open the tag editor: {err}"));
      }
   }

   async fn ui_event(tag: Hook, event: Event, _place: Place) {
      match (tag, event) {
         (Hook::Root, Event::Dismissed) => PAGE.set(None),
         (Hook::Input, Event::Submit(text)) => {
            let id = TARGET.get();
            if id != 0 {
               remember(id, &text);
               toast(if text.trim().is_empty() {
                  "Tag cleared"
               } else {
                  "Tag saved"
               });
            }
         },
         (Hook::Clear, Event::Press) => {
            let id = TARGET.get();
            if id != 0 {
               remember(id, "");
               toast("Tag cleared");
            }
         },
         _ => {},
      }
   }
}
