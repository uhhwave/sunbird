//! A character counter for the chat input, coloured as the limit nears.
//!
//! Port of Equicord's CharacterCounter (GPL-3.0). Equicord reads the editor
//! directly; here the host exposes the channel's saved draft instead, so the
//! count follows that with the same lag Discord's own draft saving has, and
//! there is no selected-text count. The limit is a setting because the host
//! does not say whether the account is premium.

use std::cell::RefCell;

use sunbird::plugin::{
   host::{
      defer,
      sleep,
   },
   log::{
      Level,
      write,
   },
   ui::{
      Component,
      Mounted,
      Node,
      Text,
      TextStyle,
      composer_text,
      mount,
   },
};
use sunbird_sdk::Slot;

const TICK_MS: u32 = 250;
const YELLOW: u32 = 0xFFF5C542;
const ORANGE: u32 = 0xFFE67E22;
const RED: u32 = 0xFFED4245;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "color",
      title = "Colour effects",
      description = "Turn the counter yellow, then orange, then red as you approach the limit",
      default = true
   )]
   color: bool,
   #[setting(
      key = "max",
      title = "Character limit",
      description = "The limit to count against (2000 normally, 4000 with premium)",
      default = 2000.0
   )]
   max: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Tick,
}

/// The counter node and the mount keeping it drawn.
struct Counter {
   node:    Node,
   _mounted: Mounted,
   last:    String,
}

thread_local! {
   static COUNTER: RefCell<Option<Counter>> = const { RefCell::new(None) };
}

fn component(label: String, colorize: bool, count: u64, max: u64) -> Component {
   let (style, color) = if !colorize || count * 2 < max {
      (TextStyle::Muted, None)
   } else if count * 4 < max * 3 {
      (TextStyle::Body, Some(YELLOW))
   } else if count * 10 < max * 9 {
      (TextStyle::Body, Some(ORANGE))
   } else {
      (TextStyle::Body, Some(RED))
   };
   Component::Text(Text {
      value: label,
      style,
      color,
   })
}

fn step(options: &Options) {
   let text = composer_text().unwrap_or_default();
   // JavaScript lengths count UTF-16 code units, so an astral character
   // counts twice here too.
   let count = u64::try_from(text.encode_utf16().count()).unwrap_or(u64::MAX);
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped to 1..=100000 first"
   )]
   let max = options.max.round().clamp(1.0, 100_000.0) as u64;
   let label = if count == 0 {
      String::new()
   } else {
      format!("{count}/{max}")
   };
   COUNTER.with_borrow_mut(|counter| {
      let Some(counter) = counter.as_mut() else {
         return;
      };
      if counter.last == label {
         return;
      }
      counter.last.clone_from(&label);
      let _ = counter.node.update(&component(label, options.color, count, max));
   });
}

struct CharacterCounter;

#[sunbird_sdk::plugin(
   platform: "desktop",
   tags: Hook,
   settings: Options,
   grants: [],
   description: "Adds a character counter to the chat input",
   version: "0.1.0",
   author: "uhhwave, port of Equicord CharacterCounter",
   badge: "Port",
)]
impl Plugin for CharacterCounter {
   async fn init() -> Result<(), String> {
      let node = Node::create(
         0,
         &Component::Text(Text {
            value: String::new(),
            style: TextStyle::Muted,
            color: None,
         }),
      )
      .map_err(|err| err.name().to_owned())?;
      match mount(Slot::ComposerActions.name(), &node) {
         Ok(mounted) => {
            COUNTER.set(Some(Counter {
               node,
               _mounted: mounted,
               last: String::new(),
            }));
         },
         Err(err) => write(Level::Info, &format!("no character counter: {}", err.name())),
      }
      defer(Hook::Tick.into(), 0);
      Ok(())
   }

   async fn deferred(tag: Hook, _id: u64) {
      if tag != Hook::Tick {
         return;
      }
      sleep(TICK_MS).await;
      step(&Options::load());
      defer(Hook::Tick.into(), 0);
   }
}
