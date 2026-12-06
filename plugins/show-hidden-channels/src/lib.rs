use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   types::{Icon, Place},
   ui::{
      Action,
      Align,
      Choice,
      Component,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      add_message_action,
      open_page,
   },
};
use sunbird_sdk::Event as GatewayEvent;
use sunbird_sdk::Tag;

const VIEW_CHANNEL: u64 = 1 << 10;
const MAX_ROWS: usize = 100;

#[derive(Clone, Copy, Tag)]
enum Hook {
   Guild,
   Open,
   Page,
}

#[derive(Clone)]
struct Hidden {
   guild:   String,
   channel: String,
}

thread_local! {
   static SUBSCRIPTION: RefCell<Option<Subscription>> = const { RefCell::new(None) };
   static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
   static PAGE: RefCell<Option<Mounted>> = const { RefCell::new(None) };
   static ROWS: RefCell<Vec<Hidden>> = const { RefCell::new(Vec::new()) };
}

fn text_node(value: String) -> Result<Node, String> {
   Node::create(
      Hook::Page.into(),
      &Component::Text(Text {
         value,
         style: TextStyle::Body,
         color: None,
      }),
   )
   .map_err(|err| err.name().to_owned())
}

struct ShowHiddenChannels;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [gateway],
   description: "Lists channels you cannot view, grouped by server",
   version: "0.1.0",
   author: "OpenCode, port of Vencord ShowHiddenChannels",
   badge: "Ported",
)]
impl Plugin for ShowHiddenChannels {
   async fn init() -> Result<(), String> {
      let subscription = subscribe(
         Hook::Guild.into(),
         GatewayEvent::GuildCreate.name(),
         Filter {
            channel: None,
            guild:   None,
            author:  None,
         },
      )?;
      SUBSCRIPTION.set(Some(subscription));
      let action = add_message_action(
         Hook::Open.into(),
         &sunbird::plugin::ui::MessageAction {
            row: Choice {
               label:  "Hidden channels".to_owned(),
               icon:   Some(Icon::Mana("ChatEye".to_owned())),
               danger: false,
            },
            priority: 0,
            conditional: false,
            children: Vec::new(),
         },
      )
      .map_err(|err| err.name().to_owned())?;
      ACTION.set(Some(action));
      Ok(())
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      if !matches!(tag, Hook::Guild) {
         return;
      }
      let json = payload.json();
      let Some(guild) = json.get("name").and_then(|value| value.text()) else {
         return;
      };
      let Some(channels) = json.get("channels") else {
         return;
      };
      for channel in channels.items() {
         let Some(permissions) = channel.get("permissions").and_then(|value| value.text()) else {
            continue;
         };
         let Ok(bits) = permissions.parse::<u64>() else {
            continue;
         };
         if bits & VIEW_CHANNEL != 0 {
            continue;
         }
         let name = channel
            .get("name")
            .and_then(|value| value.text())
            .unwrap_or_else(|| "No Access".to_owned());
         ROWS.with_borrow_mut(|rows| {
            if !rows.iter().any(|row| row.channel == name && row.guild == guild) {
               if rows.len() >= MAX_ROWS {
                  rows.remove(0);
               }
               rows.push(Hidden {
                  guild: guild.clone(),
                  channel: name.clone(),
               });
            }
         });
      }
   }

   async fn message_action(tag: Hook, _child: Option<u32>, _message: &sunbird::plugin::entities::Message) {
      if !matches!(tag, Hook::Open) {
         return;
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
         Err(err) => {
            sunbird::plugin::log::write(
               sunbird::plugin::log::Level::Warn,
               &format!("hidden channels page: {}", err.name()),
            );
            return;
         },
      };
      let mut rows = ROWS.with_borrow(|rows| rows.clone());
      if rows.is_empty() {
         rows.push(Hidden {
            guild:   "No hidden channels are known yet".to_owned(),
            channel: String::new(),
         });
      }
      for row in rows {
         let value = if row.channel.is_empty() {
            row.guild
         } else {
            format!("{}: {}", row.guild, row.channel)
         };
         if let Ok(node) = text_node(value) {
            root.insert(&node, None);
         }
      }
      if let Ok(mounted) = open_page("Hidden channels", &root) {
         PAGE.set(Some(mounted));
      }
   }

   async fn ui_event(tag: Hook, event: Event, _place: Place) {
      if matches!(tag, Hook::Page) && matches!(event, Event::Dismissed) {
         PAGE.set(None);
      }
   }
}
