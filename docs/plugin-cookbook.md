# Plugin cookbook

Copy-paste recipes for Rust WASM plugins. Each one is the smallest shape that works, with the
real API around it. `plugins/example` is the full tour, `docs/wasm-plugins.md` explains the model,
and `scripts/check-plugin.ts` checks the recipes below before you build.

## The loop

```sh
bun scripts/new-plugin.ts my-plugin "Does a thing" "you"
bun scripts/check-plugin.ts my-plugin          # fast static check
bun scripts/check-plugin.ts my-plugin --build  # also runs cargo check for wasm
bun scripts/watch-plugin.ts my-plugin          # rebuild and hot-reload on save
```

`check-plugin --all` checks every plugin, `--json` prints a machine-readable report, and
`--strict` treats warnings as errors. The debug shell must be running for `watch-plugin`; it is
started by `dev.ps1 -Desktop` with `SUNBIRD_DEVTOOLS=1`.

A plugin's manifest names the grants it needs. Keep them minimal:

| Grant | Gives |
| --- | --- |
| `gateway` | `subscribe`, read-only `stores.sql`, `Payload` |
| `rewrite` | `intercept` and `set_content`, before Discord sees an event |
| `discord_read` | `discord::get`, `observe`, `discord_response` |
| `discord_write` | `discord_write::send`, request/response interceptors, `command`, `authorize` |
| `http` | `http::fetch`, images and links from any host |
| `messages` | `send` hook, emoji/sticker picks, composer text, `show-local` |

## 1. Settings

`#[derive(Settings)]` turns a struct into a settings page. Every field needs `key`, `title` and
`default`. Types map to controls: `bool` is a switch, `String` is text, `f64` is a number, and a
`#[derive(Choice)]` enum is a select.

```rust
#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Mode {
   #[choice(value = "quiet", label = "Quiet")]
   Quiet,
   #[choice(value = "loud", label = "Loud")]
   Loud,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "enabled", title = "Enabled", default = true)]
   enabled: bool,
   #[setting(key = "count", title = "How many", default = 5.0)]
   count:   f64,
   #[setting(key = "mode", title = "Mode", default = Mode::Quiet)]
   mode:    Mode,
   #[setting(key = "token", title = "API token", default = "", secret)]
   token:   String,
}
```

Read it with `Options::load()`. React to a change with `setting_changed`:

```rust
async fn init() -> Result<(), String> {
   apply(Options::load());
   Ok(())
}

async fn setting_changed(_key: OptionsKey, options: Options) {
   apply(options);
}
```

A `secret` setting is masked in the UI and its value is scrubbed from the plugin's log lines. Use
it for every credential. `multiline` applies to `String`, `tweak` and `hide` apply to `bool`, and
neither works on other types.

## 2. Slash command with named options

Prefer named options over one free-form `args` string. Discord draws them in the `/` picker.

```rust
use exports::sunbird::plugin::commands_handler::Outcome;
use sunbird::plugin::{
   commands::{Command, register_with_options},
   json::{Kind, Value},
   types::Place,
};

async fn init() -> Result<(), String> {
   let command = register_with_options(
      Hook::Run.into(),
      "greet",
      "Greets someone",
      &sunbird_sdk::command_options![
         "who" => "Who to greet", text, required = true;
         "times" => "How many times", integer;
         "loud" => "Shout it", boolean;
      ],
      None,
   )
   .map_err(|err| format!("greet command: {}", err.name()))?;
   COMMAND.set(Some(command));
   Ok(())
}

async fn command(_tag: Hook, args: String, _place: Place) -> Outcome {
   let (who, times, loud) = match Value::parse(args.trim()) {
      Some(value) if value.kind() == Kind::Object => (
         value.get("who").and_then(|who| who.text()),
         value.get("times").and_then(|times| times.integer()).unwrap_or(1),
         value.get("loud").and_then(|loud| loud.boolean()).unwrap_or(false),
      ),
      _ => (None, 1, false),
   };
   let Some(who) = who else {
      return Outcome::Reply("Usage: /greet who:<name>".to_owned());
   };
   let mut text = format!("Hello {who}").repeat(times.max(1) as usize);
   if loud {
      text = text.to_uppercase();
   }
   Outcome::Reply(text)
}
```

Kinds are `text`, `integer`, `boolean`, `number`, `user` and `channel`. `choices = [...]` only
affects `text`, `integer` and `number`. Command and option names must be lowercase letters, digits,
`-` or `_`, 1 to 32 characters. A command registered with `commands::register` keeps the plain
`args` string; a handler can accept both by parsing JSON and falling back to the raw string.

## 3. Message action

A row in the long-press menu. Add `children` to make it a submenu on desktop; phones show the
parent row and press it.

```rust
use sunbird::plugin::{
   entities::Message,
   ui::{Action, Choice, MessageAction, add_message_action, copy, toast},
};

fn install() -> Result<Action, String> {
   add_message_action(
      Hook::Menu.into(),
      &MessageAction {
         row: Choice {
            label:  "Copy as quote".to_owned(),
            icon:   None,
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      },
   )
   .map_err(|err| err.name().to_owned())
}

fn action_visible(_tag: Hook, message: &Message) -> bool {
   message.content().is_some()
}

async fn message_action(_tag: Hook, _child: Option<u32>, message: &Message) {
   if let Some(content) = message.content() {
      copy(&format!("> {}", content.replace('\n', "\n> ")));
      toast("Copied as a quote");
   }
}
```

`action_visible` only runs for a `conditional` action. `_child` is the submenu index when the
user presses a child, otherwise `None`.

## 4. Decorate a message or user

`decorate` draws through `render` for each id it covers. The place names come from
`Decoration`.

```rust
use sunbird_sdk::Decoration;
use sunbird::plugin::ui::{Decorator, Piece, Rendered, decorate};

fn install() -> Result<Decorator, String> {
   decorate(Hook::Badge.into(), Decoration::MessageHeader.name(), 0)
      .map_err(|err| err.name().to_owned())
}

fn render(tag: Hook, id: u64) -> Option<Rendered> {
   match tag {
      Hook::Badge => Some(Rendered {
         pieces: vec![Piece {
            text:  format!("#{id}"),
            color: None,
            icons: Vec::new(),
         }],
         tint: None,
      }),
      _ => None,
   }
}
```

Common places are `Decoration::MessageContent.name()`, `MessageHeader`, `MemberName`,
`AuthorName`, `ChannelStart`, `ChannelEnd` and `ServerTooltip`. `id` is the message id, user id, or
whatever the place covers. Call `decorator.invalidate(None)` to redraw everything, or
`invalidate(Some(id))` for one item.

## 5. Header and composer buttons

Build a node, mount it in a `Slot`, and answer `ui_event`.

```rust
use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   types::Place,
   ui::{Button, ButtonStyle, Component, Mounted, Node, Slot, insert_composer, mount},
};
use sunbird_sdk::Slot;

fn install() -> Result<(Node, Mounted), String> {
   let node = Node::create(
      Hook::Button.into(),
      &Component::Button(Button {
         label:    "Shrug".to_owned(),
         icon:     None,
         style:    ButtonStyle::Icon,
         active:   false,
         disabled: false,
      }),
   )
   .map_err(|err| err.name().to_owned())?;
   let mounted = mount(Slot::ComposerActions.name(), &node)
      .map_err(|err| err.name().to_owned())?;
   Ok((node, mounted))
}

async fn ui_event(tag: Hook, event: Event, _place: Place) {
   if matches!(tag, Hook::Button) && matches!(event, Event::Press) {
      let _ = insert_composer(r"¯\_(ツ)_/¯");
   }
}
```

`Slot::HeaderActions` is the top bar, `ComposerActions` is the row above the message box. Keep the
returned `Mounted` alive; dropping it removes the button.

## 6. Gateway events

`subscribe` runs after Discord's handler. `intercept` runs before it. Both take a `Filter`; an
empty filter matches everything.

```rust
use sunbird::plugin::{
   gateway::{Filter, Payload, Subscription, subscribe},
   log::{Level, write},
};
use sunbird_sdk::Event;

fn install() -> Result<Subscription, String> {
   subscribe(
      Hook::Create.into(),
      Event::MessageCreate.name(),
      Filter { channel: None, guild: None, author: None },
   )
   .map_err(|err| err.name().to_owned())
}

async fn gateway_event(tag: Hook, payload: &Payload) {
   if !matches!(tag, Hook::Create) {
      return;
   }
   let Some(message) = payload.message() else {
      return;
   };
   let Some(content) = message.content() else {
      return;
   };
   write(Level::Info, &format!("saw {content}"));
}
```

Payload getters include `event()`, `id()`, `channel()`, `guild()`, `author()`, `content()`,
`message()`, `channels()` and `json()`. Subscribe to a name the running build lacks and you get
`not-in-this-build`; log it and leave the feature off.

## 7. Rewrite a message before Discord sees it

`rewrite` needs the `rewrite` grant. Return `Verdict::Drop` to hide the event, and call
`set_content` to change what Discord receives.

```rust
use exports::sunbird::plugin::rewrite_handler::Verdict;
use sunbird::plugin::{
   gateway::{Filter, Payload, Subscription, intercept},
   rewrite::set_content,
};
use sunbird_sdk::Event;

fn install() -> Result<Subscription, String> {
   intercept(
      Hook::Create.into(),
      Event::MessageCreate.name(),
      Filter { channel: None, guild: None, author: None },
   )
   .map_err(|err| err.name().to_owned())
}

fn rewrite(tag: Hook, payload: &Payload) -> Verdict {
   if !matches!(tag, Hook::Create) {
      return Verdict::Keep;
   }
   if let Some(content) = payload.content() {
      let _ = set_content(payload, &content.replace("teh", "the"));
   }
   Verdict::Keep
}
```

`enqueue(event, json)` feeds Discord an event no plugin sees, and `enqueue_update(&message)` sends
a `MESSAGE_UPDATE` with the message as it is now.

## 8. Discord REST

Reads need `discord_read`; writes need `discord_write`. Requests go out as the signed-in user.

```rust
use sunbird::plugin::discord::get;
use sunbird::plugin::discord_write::{Write, WriteMethod, send};

async fn whoami() -> Result<String, String> {
   let response = get("/users/@me".to_owned()).await.map_err(|err| format!("{err:?}"))?;
   Ok(response.body)
}

async fn set_status(text: &str) -> Result<(), String> {
   let body = format!(r#"{{"custom_status":{{"text":"{text}"}}}}"#);
   let response = send(Write {
      method: WriteMethod::Patch,
      path:   "/users/@me/settings".to_owned(),
      body:   Some(body),
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   if (200..300).contains(&response.status) {
      Ok(())
   } else {
      Err(format!("Discord answered {}", response.status))
   }
}
```

Use the `Api` names where the host knows the route, and a `Pattern` path otherwise. `observe` sees
the client's own requests without changing them. Never point a write at a real account while
testing; use a path that returns 404.

`send_bytes` sends a body that is not JSON, such as a multipart upload, with the `Content-Type` you
give it. Pair it with `ui::pick_file`, which opens the native picker and returns the chosen file's
name and bytes, or `None` when the user cancels:

```rust
use sunbird::plugin::discord_write::{RawWrite, WriteMethod, send_bytes};

async fn upload(channel: u64, boundary: &str, body: Vec<u8>) -> Result<String, String> {
   let response = send_bytes(RawWrite {
      method:       WriteMethod::Post,
      path:         format!("/channels/{channel}/attachments"),
      content_type: format!("multipart/form-data; boundary={boundary}"),
      body,
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   Ok(response.body)
}

async fn pick_audio() -> Option<(String, Vec<u8>)> {
   let file = sunbird::plugin::ui::pick_file("audio".to_owned()).await?;
   Some((file.name, file.bytes))
}
```

`pick_file` accepts `"audio"`, `"image"`, `"js"` or `"any"`; desktop filters the picker by kind,
and mobile shows its own picker.

## 9. External HTTP

Needs the `http` grant.

```rust
use sunbird::plugin::http::{FetchError, Method, Request, fetch};

async fn fetch_json(url: &str) -> Result<String, String> {
   let response = fetch(Request {
      method:  Method::Get,
      url:     url.to_owned(),
      headers: vec![("accept".to_owned(), "application/json".to_owned())],
      body:    None,
   })
   .await
   .map_err(|err: FetchError| format!("{err:?}"))?;
   Ok(String::from_utf8_lossy(&response.body).into_owned())
}
```

Parse the body with `sunbird::plugin::json::Value::parse(&body)`. A plugin that only rewrites
links or image URLs can call `http::require_grant()` so the grant stays in its imports without
fetching.

## 10. Storage

Values are JSON text, per plugin. Keep the key names stable so a rename does not lose data.

```rust
use sunbird::plugin::storage;

fn bump() -> Result<u64, String> {
   let count = storage::get("count")
      .and_then(|json| json.parse::<u64>().ok())
      .unwrap_or(0)
      + 1;
   storage::set("count", &count.to_string()).map_err(|err| format!("{err:?}"))?;
   Ok(count)
}
```

`storage::keys()` lists this plugin's keys and `storage::delete(key)` removes one.

## 11. Pages and choices

`open_page` shows a node tree as its own window. `choose` is a quick picker.

```rust
use sunbird::plugin::ui::{
   Align, Choice, Component, Mounted, Node, Space, Stack, Text, TextStyle, choose, open_page,
};

async fn show() -> Result<Mounted, String> {
   let root = Node::create(
      Hook::Page.into(),
      &Component::Column(Stack { gap: Space::Md, align: Align::Start, wrap: true }),
   )
   .map_err(|err| err.name().to_owned())?;
   let body = Node::create(
      Hook::Page.into(),
      &Component::Text(Text {
         value: "Hello from a page".to_owned(),
         style: TextStyle::Body,
         color: None,
      }),
   )
   .map_err(|err| err.name().to_owned())?;
   root.insert(&body, None);
   open_page("My page", &root).map_err(|err| err.name().to_owned())
}

async fn pick() -> Option<u32> {
   choose(
      Some("Pick one".to_owned()),
      None,
      vec![
         Choice { label: "First".to_owned(), icon: None, danger: false },
         Choice { label: "Second".to_owned(), icon: None, danger: false },
      ],
   )
   .await
}
```

Components are `Row`, `Column`, `Text`, `Button`, `Input`, `Scroll`, `Image`, `Icon`, `Toggle` and
`Divider`. The page root's tag gets `Event::Dismissed` when the user closes it.

## 12. Share a service with another plugin

Publish JSON text under a name; another plugin reads it. The host stores it once for both engines.

```rust
use sunbird::plugin::services;

fn publish() -> Result<(), String> {
   services::provide("my-plugin.state", r#"{"ready":true}"#)
      .map_err(|err| format!("{err:?}"))
}

fn read() -> Option<String> {
   services::require("other-plugin.state")
}
```

`services::names()` lists what is published. A service belongs to its provider and disappears when
that plugin unloads. For a TypeScript consumer, declare `requires: ["other-plugin"]` in
`manifest.ts` so the provider is evaluated first.

## 13. Notifications and links

```rust
use sunbird::plugin::ui::{copy, notify, open_url, toast};

toast("Saved");
notify("My plugin", Some("Finished the thing"), false);
copy("text for the clipboard");
let _ = open_url("https://example.com");
```

`notify` shows a banner inside Discord, or a system notification where Discord shows none. It
closes after a few seconds unless the third argument is `true`. `open_url` needs the `http` grant.

## 14. Platform limits

The manifest's `platform` decides where a plugin loads. Some surfaces exist only on one host:

- `add_profile_section` draws nothing on desktop; `add_profile_tab` falls back to a message action
  that opens the tab as a page.
- `add_user_panel`, `set_folder_icon` and `add_shortcut` are desktop only.
- `open_page` and `choose` work on both, but the page chrome differs.
- iOS runs wasm through an interpreter, so keep heavy loops off the main path.

A name the running build lacks returns `not-in-this-build` or `not-found-in-this-build`. Log it
and leave that feature off instead of hardcoding an address or offset.

## Agent checklist

- Start from `bun scripts/new-plugin.ts`, then `bun scripts/check-plugin.ts <name>`.
- Declare the smallest grant list that works; a missing grant is a compile error or a runtime error
  naming the permission.
- Hold every subscription, mounted node, decorator, action and interceptor in a thread-local
  `RefCell<Option<_>>`; dropping it unregisters.
- Use the SDK names (`Event`, `Tweak`, `Slot`, `Decoration`, `Api`) instead of string literals.
- Put credentials in `secret` settings, never in source or logs.
- Prefer `register_with_options` over the plain `args` command.
- Run `check-plugin --build` before bundling, then `cargo run -p plugin-pack -- plugins/<name> --out web/plugins`.
- Never send account-mutating requests or inject fake messages while testing.
