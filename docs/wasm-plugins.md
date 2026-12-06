# Writing a WASM plugin

Most bundled plugins are Rust components built with `plugin-pack`. They coexist with the older
QuickJS plugins: both live in `plugins/`, share settings and the debug shell, and a `.wasm` file
overrides a `.js` file of the same name. Prefer wasm for new plugins.

## Setup

Install the target and the bundler once:

```sh
rustup target add wasm32-unknown-unknown
cargo install --path crates/plugin-pack
```

`wasm-opt` from binaryen must be on `PATH`. The `plugins/` directory is its own workspace
(`plugins/Cargo.toml`), so a new crate needs to be added to its `members` list. The scaffold
command does both the directory and the workspace entry:

```sh
bun scripts/new-plugin.ts my-plugin "Does a thing" "you"
```

It writes a minimal `Cargo.toml` and `src/lib.rs` with the manifest macro already in place, then
prints the check and bundle commands. Add a grant to the macro attribute when the plugin needs one.
`bun scripts/check-plugin.ts <name>` validates the manifest fields, grants, platforms, settings,
workspace membership and slash-command options before a build; `--build` also runs
`cargo check --target wasm32-unknown-unknown`, `--all` checks every plugin, and `--json` prints a
machine-readable report. `docs/plugin-cookbook.md` has copy-paste recipes for each surface.

## Smallest plugin

`plugins/no-haptics` is the minimum shape:

```toml
[package]
name = "my-plugin"
version = "0.1.0"
edition.workspace = true
publish.workspace = true

[lib]
crate-type = ["cdylib"]

[dependencies]
sunbird-sdk = { workspace = true }
```

```rust
use std::cell::RefCell;
use sunbird::plugin::log::{Level, write};
use sunbird_sdk::Tweak;

thread_local! {
   static HELD: RefCell<Option<sunbird::plugin::tweaks::Held>> = const { RefCell::new(None) };
}

struct MyPlugin;

#[sunbird_sdk::plugin(
   platform: "mobile",
   grants: [],
   description: "Does one small thing",
   version: "0.1.0",
   author: "you",
)]
impl Plugin for MyPlugin {
   async fn init() -> Result<(), String> {
      write(Level::Info, "hello from a wasm plugin");
      Ok(())
   }
}
```

The macro generates the component world from `grants`. Only the handlers you implement are
exported, and a handler whose grant is missing fails at compile time.

Manifest extras are optional: `platform` limits a plugin to `desktop` or `mobile`, `warning`
shows a note before install, `unlisted` keeps a dev build off the site and out of updates, and
`badge` draws a short label on the plugin's card in Sunbird's settings page, like
`badge: "Port"`.

## Grants

A grant is an import in the compiled component, so the component's imports are the permission
declaration. The shorthand names are `gateway`, `discord`, `http`, `messages` and `hooks`
(`crates/runtime/phoenix.d.ts:1145-1151`, expanded in
`crates/runtime/src/permissions.rs:125-145`). Internally they become `Gateway`, `Rewrite`,
`DiscordRead`, `DiscordWrite`, `Http`, `Messages` and `Hooks`.

- `gateway` gives gateway subscriptions and read-only `stores.sql`.
- `rewrite` adds before-Discord hooks and message content edits.
- `discord` gives REST reads and request/response observation; writes need the SDK's
  `discord_write` grant.
- `messages` gives send hooks, emoji/sticker picks, composer text, and `show-local` for messages
  drawn in chat without sending them.
- `http` allows arbitrary `fetch` plus images and links off Discord's own hosts.
- `hooks` is the escape hatch for host modules and the raw view tree, and implies every grant.

A missing grant usually shows up as a clear compile error from the macro, or as a runtime error
naming the permission. Secrets must be settings of kind `secret`: the UI masks them and the
runtime redacts their values from logs.

## Settings, tags and handlers

`plugins/more-quick-reactions/src/lib.rs` shows settings and a tweak:

```rust
#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "count", title = "Quick reactions", default = 5.0)]
   count: f64,
}

#[sunbird_sdk::plugin(platform: "desktop", settings: Options, grants: [], ...)]
impl Plugin for MyPlugin {
   async fn init() -> Result<(), String> {
      apply(Options::load().count);
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      apply(options.count);
   }
}
```

Handlers take a tag derived with `#[derive(sunbird_sdk::Tag)]` as their first argument. That tag
routes events from several subscriptions of the same kind to one handler. Keep every subscription,
decoration, mounted node and interceptor in a `RefCell<Option<Held>>`: dropping it unregisters it,
and the macro's unload path drops the thread-local for you.

`plugins/example/src/lib.rs` is the full tour: gateway rewrite, settings, header and composer
buttons, message decorations and actions, a profile section, a slash command, a send hook and
regex. Start there when adding a new surface.

## Slash commands

`commands::register(tag, name, description, handler)` adds a command with a single free-form
`args` string. Prefer `commands::register_with_options`, which declares named options that Discord
draws in the `/` picker, including choices:

```rust
use sunbird::plugin::commands::register_with_options;

let command = register_with_options(
   Hook::Run.into(),
   "statuspreset",
   "Save, apply and list custom status presets",
   &sunbird_sdk::command_options![
      "action" => "save, apply, list or delete", text, required = true,
         choices = ["save", "apply", "list", "delete"];
      "name" => "Preset name", text;
      "text" => "Status text, for save", text;
   ],
   None,
)
.map_err(|err| format!("statuspreset command: {}", err.name()))?;
```

Kinds are `text`, `integer`, `boolean`, `number`, `user` and `channel`. `required = true` marks an
option mandatory; `choices = [...]` restricts a text option to the listed values. The handler
receives the options as one JSON object string, so `save name:work text:At lunch` arrives as
`{"action":"save","name":"work","text":"At lunch"}`. Parse it with `Value::parse(args)` and read
each field by name. A command registered without options keeps the old plain-string `args`, so a
handler can support both: parse JSON, and fall back to the raw string when parsing fails.

`phoenix.commands.list()` (JS) and the debug shell's `GET /status` show each command's options, so
an agent can read a command's shape without opening Discord.

## Sharing between plugins

Every component can import `sunbird:plugin/services`. Publish JSON text with
`sunbird::plugin::services::provide(name, json)` and read another plugin's with `require(name)`;
the host stores it once for both engines, so a JS plugin can consume a wasm service and the other
way around. `names()` lists published services. A service belongs to its provider and is removed
when that plugin unloads; a second plugin cannot overwrite its name.

For load order, a TypeScript manifest can declare `requires: ["other-plugin"]`, emitted as
`// @requires other-plugin`. Those bundles are evaluated after their dependencies, so services
are already published when `init` runs. Missing or disabled dependencies are ignored, and a cycle
falls back to name order.

## Names, not constants

Events, tweaks, slots, decorations and API endpoints are strings so the WIT never has to change.
Use the SDK's typed names instead of literals:

```rust
use sunbird_sdk::{Api, Decoration, Event, Slot, Tweak};

Event::MessageCreate.name()       // "MESSAGE_CREATE"
Decoration::MessageContent.name() // "message-content"
Slot::ComposerActions.name()      // "composer-actions"
Api::Messages.into()              // endpoint for /channels/{channel}/messages
sunbird_sdk::quick_reactions(5)    // "quick-reactions-5"
```

A name the running Discord build does not expose returns `not-in-this-build` (or a tweak
`not-found` error). Log it and leave that feature off. Never hardcode an address or offset.

## Build and test

```sh
# static check: manifest, grants, settings, command options, workspace membership
bun scripts/check-plugin.ts my-plugin

# the same, then the real compiler for the wasm target
bun scripts/check-plugin.ts my-plugin --build

# release bundle, written to web/plugins/<name>.wasm
cargo run -p plugin-pack -- plugins/my-plugin --out web/plugins

# dev bundle keeps panic messages and function names, ~38 KB larger
cargo run -p plugin-pack -- --dev plugins/my-plugin --out web/plugins

# make sure a WIT change is not breaking
cargo run -p plugin-pack -- wit-check <released wit dir> wit
```

For a fast loop, inject the `.wasm` with the debug shell instead of restarting Discord:

```sh
curl -X PUT --data-binary @web/plugins/my-plugin.wasm \
  -H "Content-Type: application/wasm" \
  -H "X-Sunbird-Token: $(cat "$LOCALAPPDATA/DiscordPhoenix/sunbird/debug-shell-token")" \
  http://127.0.0.1:4242/plugins/my-plugin
```

`.\scripts\dev.ps1 -HotReload my-plugin` does the same for both formats on Windows. For an
edit-and-save loop, run `bun scripts/watch-plugin.ts my-plugin`: it rebuilds on every source change
and PUTs the result to the debug shell. It needs that shell to be running. `GET /plugins` shows each
plugin's enabled state and load error; `GET /logs` shows traps and startup failures.

## Traps and platform limits

A trap drops the guest store, then the host restarts the plugin with 1 s, 5 s, 30 s backoff and
finally turns it off (`crates/runtime/src/wasm/mod.rs:970-1031`). Release builds strip names and
panic messages, so use `--dev` while debugging. The shared executor limits a blocking hook to
100 ms CPU and 20 ms store wait, and an async export to 5 s; use `host.defer` for work that would
otherwise hold the store (`wit/host.wit`, `crates/runtime/src/wasm/session.rs:72-93`).

Check `platform` in the manifest. `mobile`, `desktop`, `windows`, `macos`, `linux`, `android` and
`ios` are valid, with CPU suffixes for x86-64 and arm64 builds. A component built for the wrong
platform installs as Unsupported. iOS uses the Pulley interpreter, so a component that works on
other platforms can still be much slower there.
