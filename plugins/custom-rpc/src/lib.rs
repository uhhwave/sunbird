//! Custom rich presence activities through libdiscord's `set_activity`
//! client command.
//!
//! Port of Vencord's CustomRPC (GPL-3.0). The command takes the request
//! shape `{"type":"set_activity","source":<string>,"activity":<object|null>}`
//! (the host flattens our args next to the type tag). `source` names the
//! activity's owner slot: setting an activity replaces only that slot's
//! activity, and `activity: null` under the same source clears it. The
//! activity object takes `type` (0 playing, 1 streaming, 2 listening,
//! 3 watching, 4 custom, 5 competing) and `kind` mirroring it, `name`,
//! `state`, `details`, an `emoji` object, `application_id`, `url`,
//! `timestamps` with `start`/`end` in milliseconds, `assets`, and
//! `buttons` as plain label strings with their URLs in
//! `metadata.button_urls`.
//!
//! The published type is the `type` field, not `kind`: kind alone always
//! reads back as playing, while type stores as sent for playing,
//! streaming, watching, custom, and competing. Listening (type 2) is
//! the exception: this build's handler drops it in every probed shape,
//! including sync_id, party, timestamps, and metadata in Spotify's
//! shape, so the Listening type shows no activity.

use std::cell::RefCell;

use exports::sunbird::plugin::commands_handler::Outcome;
use sunbird::plugin::{
   commands::{
      Command,
      register_with_options,
   },
   discord_write::command,
   host::{
      defer,
      now,
      sleep,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   types::Place,
};

/// The presence slot this plugin owns. Activities set under other
/// sources (Spotify, games) are untouched.
const SOURCE: &str = "sunbird-custom-rpc";

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Cmd,
   Start,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum ActivityKind {
   #[choice(value = "0", label = "Playing")]
   Playing,
   #[choice(value = "1", label = "Streaming")]
   Streaming,
   #[choice(value = "2", label = "Listening")]
   Listening,
   #[choice(value = "3", label = "Watching")]
   Watching,
   #[choice(value = "4", label = "Custom")]
   Custom,
   #[choice(value = "5", label = "Competing")]
   Competing,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "enabled",
      title = "Enable custom RPC",
      description = "Show the activity below, and keep it updated as settings change",
      default = false
   )]
   enabled: bool,
   #[setting(
      key = "kind",
      title = "Type",
      description = "Activity type (Listening is dropped by this build)",
      default = ActivityKind::Playing
   )]
   kind: ActivityKind,
   #[setting(
      key = "name",
      title = "Name",
      description = "Activity name. Empty uses Custom RPC",
      default = ""
   )]
   name: String,
   #[setting(
      key = "details",
      title = "Details",
      description = "First line of the activity details",
      default = ""
   )]
   details: String,
   #[setting(
      key = "state",
      title = "State",
      description = "Second line, or the status text for the Custom type",
      default = ""
   )]
   state: String,
   #[setting(
      key = "emojiName",
      title = "Emoji name",
      description = "Standard emoji name, or the name of a custom emoji",
      default = ""
   )]
   emoji_name: String,
   #[setting(
      key = "emojiId",
      title = "Emoji id",
      description = "Snowflake id when the emoji is a custom one. Empty for standard emoji",
      default = ""
   )]
   emoji_id: String,
   #[setting(
      key = "applicationId",
      title = "Application id",
      description = "Optional Discord application id the activity belongs to",
      default = ""
   )]
   application_id: String,
   #[setting(
      key = "streamUrl",
      title = "Stream URL",
      description = "Link shown for the Streaming type",
      default = ""
   )]
   stream_url: String,
   #[setting(
      key = "largeImage",
      title = "Large image",
      description = "Large image asset key",
      default = ""
   )]
   large_image: String,
   #[setting(
      key = "largeText",
      title = "Large text",
      description = "Tooltip text for the large image",
      default = ""
   )]
   large_text: String,
   #[setting(
      key = "smallImage",
      title = "Small image",
      description = "Small image asset key",
      default = ""
   )]
   small_image: String,
   #[setting(
      key = "smallText",
      title = "Small text",
      description = "Tooltip text for the small image",
      default = ""
   )]
   small_text: String,
   #[setting(
      key = "button1Label",
      title = "Button 1 label",
      description = "Label of the first button. Empty hides it",
      default = ""
   )]
   button1_label: String,
   #[setting(
      key = "button1Url",
      title = "Button 1 URL",
      description = "Link the first button points to",
      default = ""
   )]
   button1_url: String,
   #[setting(
      key = "button2Label",
      title = "Button 2 label",
      description = "Label of the second button. Empty hides it",
      default = ""
   )]
   button2_label: String,
   #[setting(
      key = "button2Url",
      title = "Button 2 URL",
      description = "Link the second button points to",
      default = ""
   )]
   button2_url: String,
   #[setting(
      key = "elapsed",
      title = "Show elapsed time",
      description = "Start the activity clock now, so it counts up from when applied",
      default = false
   )]
   elapsed: bool,
   #[setting(
      key = "durationMinutes",
      title = "Duration (minutes)",
      description = "When over 0, end the activity clock this many minutes after it starts",
      default = 0.0
   )]
   duration_minutes: f64,
}

fn escaped(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   for char in text.chars() {
      match char {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         char if char.is_control() => {
            out.push_str(&format!("\\u{:04x}", u32::from(char)));
         },
         char => out.push(char),
      }
   }
   out
}

fn push_field(out: &mut String, first: &mut bool, key: &str, value: &str) {
   if value.is_empty() {
      return;
   }
   if !*first {
      out.push(',');
   }
   *first = false;
   out.push_str(&format!("\"{key}\":\"{}\"", escaped(value)));
}

/// The `set_activity` args for `options`, as JSON text.
fn activity_args(options: &Options) -> String {
   let kind = match options.kind.as_str() {
      "1" => 1,
      "2" => 2,
      "3" => 3,
      "4" => 4,
      "5" => 5,
      _ => 0,
   };
   let name = options.name.trim();
   let name = if name.is_empty() { "Custom RPC" } else { name };
   let mut activity = format!("\"name\":\"{}\",\"kind\":{kind},\"type\":{kind}", escaped(name));
   if !options.details.trim().is_empty() {
      activity.push_str(&format!(",\"details\":\"{}\"", escaped(options.details.trim())));
   }
   if !options.state.trim().is_empty() {
      activity.push_str(&format!(",\"state\":\"{}\"", escaped(options.state.trim())));
   }
   let emoji_id = options.emoji_id.trim();
   let emoji_name = options.emoji_name.trim();
   if !emoji_id.is_empty() || !emoji_name.is_empty() {
      let id = if emoji_id.is_empty() {
         "null".to_owned()
      } else {
         format!("\"{}\"", escaped(emoji_id))
      };
      activity.push_str(&format!(
         ",\"emoji\":{{\"name\":\"{}\",\"id\":{id},\"animated\":false}}",
         escaped(emoji_name)
      ));
   }
   if !options.application_id.trim().is_empty() {
      activity.push_str(&format!(
         ",\"application_id\":\"{}\"",
         escaped(options.application_id.trim())
      ));
   }
   if !options.stream_url.trim().is_empty() {
      activity.push_str(&format!(
         ",\"url\":\"{}\"",
         escaped(options.stream_url.trim())
      ));
   }
   if options.elapsed || options.duration_minutes > 0.0 {
      let start = now();
      activity.push_str(&format!(",\"timestamps\":{{\"start\":{start}"));
      if options.duration_minutes > 0.0 {
         let end = start.saturating_add((options.duration_minutes * 60_000.0) as u64);
         activity.push_str(&format!(",\"end\":{end}"));
      }
      activity.push('}');
   }
   let mut assets = String::new();
   let mut first = true;
   push_field(&mut assets, &mut first, "large_image", options.large_image.trim());
   push_field(&mut assets, &mut first, "large_text", options.large_text.trim());
   push_field(&mut assets, &mut first, "small_image", options.small_image.trim());
   push_field(&mut assets, &mut first, "small_text", options.small_text.trim());
   if !assets.is_empty() {
      activity.push_str(&format!(",\"assets\":{{{assets}}}"));
   }
   let mut labels: Vec<String> = Vec::new();
   let mut urls: Vec<String> = Vec::new();
   for (label, url) in [
      (options.button1_label.trim(), options.button1_url.trim()),
      (options.button2_label.trim(), options.button2_url.trim()),
   ] {
      if !label.is_empty() {
         labels.push(format!("\"{}\"", escaped(label)));
         urls.push(format!("\"{}\"", escaped(url)));
      }
   }
   if !labels.is_empty() {
      activity.push_str(&format!(",\"buttons\":[{}]", labels.join(",")));
      if urls.iter().any(|url| url != "\"\"") {
         activity.push_str(&format!(",\"metadata\":{{\"button_urls\":[{}]}}", urls.join(",")));
      }
   }
   format!("{{\"source\":\"{SOURCE}\",\"activity\":{{{activity}}}}}")
}

async fn apply(options: &Options) -> Result<(), String> {
   command(
      "set_activity".to_owned(),
      activity_args(options),
   )
   .await
   .map(|_| ())
}

async fn clear() -> Result<(), String> {
   command(
      "set_activity".to_owned(),
      format!("{{\"source\":\"{SOURCE}\",\"activity\":null}}"),
   )
   .await
   .map(|_| ())
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   /// Whether this plugin currently has an activity of its own up, so
   /// turning it off takes only its own activity down.
   static APPLIED: RefCell<bool> = const { RefCell::new(false) };
}

struct CustomRpc;

/// Custom rich presence: type, name, details, state, emoji, images,
/// buttons, and timestamps, set from the settings page or `/customrpc`.
#[sunbird_sdk::plugin(
   platform: "desktop",
   tags: Hook,
   settings: Options,
   grants: [discord_write],
   description: "Custom rich presence activity (type, name, details, state, emoji, images, buttons, timestamps) via Discord's set_activity command",
   version: "0.1.0",
   author: "uhhwave, port of Vencord CustomRPC",
   badge: "Port",
)]
impl Plugin for CustomRpc {
   async fn init() -> Result<(), String> {
      let command = register_with_options(
         Hook::Cmd.into(),
         "customrpc",
         "Set or clear your custom rich presence",
         &sunbird_sdk::command_options![
            "action" => "What to do", text, required = true,
               choices = ["set", "clear", "status"];
         ],
         None,
      )
      .map_err(|err| format!("customrpc command: {}", err.name()))?;
      COMMAND.set(Some(command));
      if Options::load().enabled {
         // At startup the client's command layer may not be kept yet, so
         // the first apply runs deferred and retries until it is.
         defer(Hook::Start.into(), 0);
      }
      Ok(())
   }

   async fn deferred(tag: Hook, _id: u64) {
      if tag != Hook::Start {
         return;
      }
      let options = Options::load();
      if !options.enabled {
         return;
      }
      for attempt in 0..10 {
         match apply(&options).await {
            Ok(()) => {
               APPLIED.with_borrow_mut(|applied| *applied = true);
               return;
            },
            Err(err) if attempt == 9 => {
               write(
                  Level::Warn,
                  &format!("custom-rpc: could not set activity at start: {err}"),
               );
            },
            Err(_) => sleep(1_000).await,
         }
      }
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      if options.enabled {
         match apply(&options).await {
            Ok(()) => APPLIED.with_borrow_mut(|applied| *applied = true),
            Err(err) => {
               write(Level::Warn, &format!("custom-rpc: {err}"));
            },
         }
      } else if APPLIED.with_borrow(|applied| *applied) {
         if clear().await.is_ok() {
            APPLIED.with_borrow_mut(|applied| *applied = false);
         }
      }
   }

   async fn command(_tag: Hook, args: String, _place: Place) -> Outcome {
      let parsed = Value::parse(args.trim());
      let field = |key: &str| {
         parsed
            .as_ref()
            .filter(|value| value.kind() == Kind::Object)
            .and_then(|value| value.get(key))
            .and_then(|value| value.text())
            .unwrap_or_default()
      };
      match field("action").as_str() {
         "clear" => match clear().await {
            Ok(()) => {
               APPLIED.with_borrow_mut(|applied| *applied = false);
               Outcome::Reply("Custom RPC cleared".to_owned())
            },
            Err(err) => Outcome::Reply(format!("Could not clear: {err}")),
         },
         "set" => match apply(&Options::load()).await {
            Ok(()) => {
               APPLIED.with_borrow_mut(|applied| *applied = true);
               Outcome::Reply("Custom RPC set".to_owned())
            },
            Err(err) => Outcome::Reply(format!("Could not set: {err}")),
         },
         _ => {
            let options = Options::load();
            Outcome::Reply(format!(
               "CustomRPC is {}: type={}, name={:?}, details={:?}, state={:?}. Use /customrpc action:set or action:clear.",
               if options.enabled { "on" } else { "off" },
               options.kind.as_str(),
               options.name,
               options.details,
               options.state,
            ))
         },
      }
   }
}
