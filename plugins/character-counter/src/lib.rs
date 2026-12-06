//! A character counter for the chat input, coloured as the limit nears.
//!
//! Port of Equicord's CharacterCounter (GPL-3.0). Equicord reads the editor
//! directly; here the host draws the counter inside the chat bar and counts
//! against the channel's saved draft, so the number follows draft saving
//! with the same lag, and there is no selected-text count. The limit is a
//! setting because the host does not say whether the account is premium.

use std::cell::RefCell;

use sunbird::plugin::{
   log::{
      Level,
      write,
   },
   tweaks::{
      Held,
      take,
   },
};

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

thread_local! {
   static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
}

fn apply(options: &Options) {
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped to 1..=100000 first"
   )]
   let max = options.max.round().clamp(1.0, 100_000.0) as u32;
   match take(&sunbird_sdk::character_counter(max, options.color)) {
      Ok(held) => {
         HELD.set(Some(held));
      },
      Err(err) => write(Level::Warn, &format!("character counter: {}", err.name())),
   }
}

struct CharacterCounter;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Adds a character counter to the chat input",
   version: "0.1.0",
   author: "uhhwave, port of Equicord CharacterCounter",
   badge: "Port",
)]
impl Plugin for CharacterCounter {
   async fn init() -> Result<(), String> {
      apply(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      apply(&options);
   }
}
