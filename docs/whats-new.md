# What's new in this fork

This fork (`uhhwave/sunbird`) tracks upstream `sunbird-tools/sunbird` and
adds testable WASM plugins, a customizable message-card system, and
developer tooling on top. It is synced with upstream through v0.7.2,
including upstream's update channels, per-channel Discord pins, the
`declare` slash-command API, and its in-tree GameActivityToggle.

Plugins ported from Vencord or Equicord carry a **Port** badge on their
card in Sunbird settings. Per-plugin port status lives in
`docs/port-status.md`; install steps per platform are in
`docs/install.md`. Everything below is fork work or fork-specific
behavior unless a section says upstream.

## Headline features

### CustomRPC (`plugins/custom-rpc`)

Custom rich presence, ported from Vencord's CustomRPC, set from a
settings page or with `/customrpc` (actions: `set`, `clear`, `status`).

Settings:

| Setting | What it does |
| --- | --- |
| Enable custom RPC | Show the activity; it reapplies when settings change and clears when turned off |
| Type | Playing, Streaming, Listening, Watching, Custom, or Competing |
| Name | Activity name (empty uses "Custom RPC") |
| Details | First details line |
| State | Second line, or the status text for the Custom type |
| Emoji name / Emoji id | Standard emoji by name, or a custom emoji by snowflake id |
| Application id | Optional Discord application the activity belongs to |
| Stream URL | Link shown for the Streaming type |
| Large image / Large text | Large asset key and its hover text |
| Small image / Small text | Small asset key and its hover text |
| Button 1 / Button 2 label and URL | Up to two presence buttons |
| Show elapsed time | Start the clock at apply time so it counts up |
| Duration (minutes) | When over 0, set the clock end this many minutes out |

Two facts found by probing lib discord's `set_activity` command, both of
which cost hours:

- The request needs a top-level `source` string naming the activity
  slot. Without it, every call fails with `source: invalid type: null,
  expected a string at line 1 column 4` no matter what the activity
  looks like, because the error names the missing field. This plugin
  uses the stable source `sunbird-custom-rpc`: a set replaces only its
  own activity, `activity: null` under the same source clears it, and
  Spotify or game activities under other sources are untouched.
- The published type is the activity's `type` field, not `kind`.
  Sending only `kind` always reads back as playing, which is why
  Streaming appeared to do nothing. Sending `type` stores as sent for
  playing (0), streaming (1), watching (3), custom (4), and competing
  (5). Listening (2) is the exception: this Discord build drops it in
  every probed shape, including sync_id, party, timestamps, and
  metadata in Spotify's shape, so the Listening option currently shows
  no activity. The plugin sends `type` and `kind` mirroring each other.

Buttons are plain label strings; their URLs travel in
`metadata.button_urls`. Emoji is an object (`name`, `id`, `animated`).
Timestamps are `start`/`end` in milliseconds.

Applying at startup used to race the client's command layer not being
kept yet, which silently dropped the saved activity. The first apply now
defers and retries for a few seconds until the client is ready.

### Message cards

Plugins can draw styled content above or below any message, tint the
message text, and add badges. The surface is `ui.add-message-card` with a
synchronous `card-handler.render-card` that must answer from cache:
fetch in the gateway handler, store by message id, then invalidate. Cards
travel as a flat pre-order list with depths because WIT types cannot
recurse.

Every container carries its own style: padding, corner radius, border
width and color, max width, solid or gradient background (with angle),
and the whole card has a size scale setting. Both plugins and end users
tune these from settings, and the defaults are deliberately small. Text
leaves shrink and wrap inside rows instead of clipping past the card
edge at their single-line width.

Built on cards:

- **MessageLoggerEnhanced** keeps deleted messages visible with a red
  card, accent border, and tinted text, and edited messages with a
  yellow card listing every earlier version (up to 25 versions, compact
  rows, 90-character cap with ellipsis per version). Deleted cards also
  carry the edit history. Records persist in plugin storage and replay
  on start and on channel open, landing in their original timeline
  slots. Colors are split into separate settings for the deleted
  accent/border, the deleted text (both card and tint), and the edit
  accent, plus radius, padding, border width, and size scale. A
  "Remove locally" action on a kept message deletes the saved copy.
  Only one delete-keeper plugin should be enabled at a time: gateway
  rewrite hooks run in registration order and the first drop wins, so
  KeepEverything silently starves every other delete interceptor.
- **MessageLinkEmbeds** draws a message that links another message as a
  card under the posting message. The default style is a compact layout
  like Discord's own embeds (small thumbnail, fewer lines); a rich card
  style is available. Missing content shows a
  `[no content, N attachments/embeds]` placeholder. Settings cover
  gradient from/to colors and angle, border color, radius, padding,
  border width, card width, thumbnail size, body character cap, and the
  author, body, and muted text colors, plus a size scale from 0.4 to 2.
  Existing link messages are backfilled from the local store on load, so
  previews appear for older messages too, not just new arrivals.
- **Sunbird Custom Playground** (`plugins/sunbird-custom-playground`) is
  a developer-only tester for every surface: a settings page with knobs,
  a chat-bar button and page with all elements (text styles, button
  states, inputs, toggles, images, icons, alignment, gaps, wrap,
  dividers, scrolling columns), message actions (toast, notify, copy,
  insert, open URL, pick file, code highlight), a `/playground` command,
  `:` completions, a user panel widget, a `Ctrl+Shift+P` shortcut, and
  trigger-word demos for tint, badge, and cards above and below
  messages. It carries a visible notice that it is dev-only tooling with
  no real purpose, makes no network requests, and can be deleted without
  losing anything.

### GifPaste (`plugins/gif-paste`)

Sending a message that is only a GIF page link (Tenor, Giphy, Klipy, or
a direct `.gif` URL) now posts the GIF as a real attachment instead of
the link. The plugin resolves the page's media file from its og:image
(or the first direct media URL on the page), downloads it, and uploads
it as a multipart attachment message. This matters in servers whose
link filters block page links: Discord answers those with Clyde's
"Your message could not be delivered", while attachments are not links
and go through.

If the page fetch, media fetch, or upload fails, the link goes back in
the composer with a toast explaining, the failure reason is logged, and
sending it again posts the plain link so the user is never stuck. An
earlier build of this plugin instead dropped the send and reinserted
the text, which made gif links unsendable entirely; that behavior is
gone.

### CharacterCounter (`plugins/character-counter`)

A live character count drawn inside the chat bar at the right edge,
colored by how close you are to the limit: muted under 75%, yellow at
75%, orange at 90%, red at the limit. The count is captured live from
Discord's own count slot during render (counted in UTF-16 code units,
like Discord), with the composer draft as fallback, and the native
Nitro upsell that replaced the count is patched out. The limit and the
color thresholds are host parameters, not plugin settings.

### CustomIdle (`plugins/custom-idle`)

Sets your account status to idle after a configurable input-idle
timeout, by polling the host's input-idle time and patching presence
through the settings endpoint, with `/customidle` actions to go online,
idle, or read status. This is a partial port: Discord's native idle
timer still runs underneath, so timeouts above ten minutes change
nothing, 0 cannot disable the native timer, and activity can still
bring you back online under a remain-idle setting.

### HideComposerButtons (`plugins/hide-composer-buttons`)

Hides selected chat-bar buttons (gift, GIF, sticker, apps) while keeping
emoji. Implemented by clearing the buttons' show flags in host detours.

### PreviewMessage (`plugins/preview-message`)

Shows a message in chat as yourself without sending it, by building an
ephemeral local message through the host.

## Plugin catalog

### Ported from Vencord

- **SilentTyping**: sends messages without the typing indicator.
- **BetterGifPicker**: a provider switcher (Tenor, Giphy, Klipy) beside
  the GIF picker's search bar.
- **FakeNitro**: makes the emoji picker and composer offer the full
  emoji set regardless of Nitro availability. Note that Phoenix hides
  custom emojis from its picker scope without the availability flip, so
  this hook is also what makes custom emoji show and send.
- **FixImageQuality**: stops Discord from downscaling pasted images.
- **GifPaste**: described above.
- **ImageZoom**: zoom image attachments in place.
- **MemberCount**: shows the member count in the channel list.
- **ReadAllNotificationsButton** (`read-all`): a read-all button in the
  server list. The older menu-item variant exists as a separate plugin
  and only adds a "Read all notifications" menu entry.
- **RelationshipNotifier**: toasts when relationships change.
- **PreviewMessage**: described above.
- **PlatformIndicators**: platform icons next to names.
- **ShowHiddenChannels**: lists channels you cannot access.
- **ValidUser**: marks invalid or deleted users.
- **WhoReacted**: shows who reacted to a message.
- **SplitLargeMessages**: splits over-long messages across sends.
- **PinIcon**: a pin icon affordance on messages.
- **VoiceDownload**: message action to open or copy an audio attachment
  link with the download flag.
- **VoiceMessages** (partial): picks an audio file, uploads it, and
  sends it as a voice message with duration and waveform. Recording is
  not possible from wasm (no microphone or MediaRecorder), and files
  that are not OggOpus may not play on iOS.
- **CustomIdle** (partial): described above.
- **ForceDownload**: message action to open or copy attachment links
  with the download flag.
- **CustomRPC**: described above.

Skipped: **FixSpotifyEmbeds**. It needs to run script inside Spotify's
cross-origin embed frame through Electron's `webFrameMain`, and the
native client has no equivalent.

GameActivityToggle was originally ported here, but upstream now ships
its own implementation in-tree, and the sync took upstream's version.

### Ported from Equicord

- **Questify** (partial): a quest board with per-quest Enroll, Complete,
  and Claim buttons, progress bars, expiry, and refresh. Auto-enroll,
  gradual video progress, play heartbeats, and reward claims work over
  the quest REST endpoints, and achievement quests use the activity
  proxy flow when that option is on. Playing still needs the game
  running for Discord to credit playtime, because credit comes from
  Discord's own game detector.
- **FriendTags**: tags on people, edited from a message action.
- **StatusPresets**: named presence presets.
- **ScheduledMessages**: schedule messages for later.
- **ToastNotifications**: toasts for mentions.
- **CustomFolderIcons**: custom icons for server folders.
- **KeepEverything**: drops delete events locally so received messages
  stay visible on this client. See the one-keeper warning under
  MessageLoggerEnhanced.
- **MessageLinkEmbeds** and **MessageLoggerEnhanced**: described above.

### Fork-original plugins

- **custom-rpc**: the CustomRPC port above (credited to Vencord in its
  manifest).
- **character-counter**: described above.
- **hide-composer-buttons**: described above.
- **sunbird-custom-playground**: described above.

### Bundled upstream plugins in this tree

These ship with upstream and are not fork work; listed so the catalog in
Settings is accounted for: always-expand-roles, anonymise-file-names,
block-keywords, blur-nsfw, call-timer, clear-urls, collapse-channels,
dearrow, desktop-themes, disable-call-idle, example, favorite-anything,
fix-embeds, font-changer, gif-names, gif-provider-switcher, global-badges,
message-latency, more-quick-reactions, new-guild-settings,
no-accidental-calls, no-animations, no-blocked-messages, no-f1, no-haptics,
no-pending-count, no-profile-themes, no-reply-mention, no-telemetry,
notification-volume, quick-delete, reverse-image-search, scroll-speed-fix,
send-and-forget, server-list-indicators, session-notifier,
show-me-your-name, show-timeout-duration, silent-message-toggle,
spoiler-mode, spotify-tweaks, taptap, text-replace, typing-indicator,
unsuppress-embeds, view-icons, view-raw, voice-indicator.

One rename to know: upstream's GifNames command is now `/namedgif` with
a required `name` parameter, registered through the `declare` API. The
fork's earlier `/gif` plain-args registration is gone.

## Slash commands, two APIs

Upstream added a `declare` API where a command lists typed parameters
and the handler receives them through `arguments-handler.run` (or as one
line of text through `commands-handler.run` for plugins without that
export). The fork's structured-options API (`register_with_options`
plus `sunbird_sdk::command_options!`) is still supported beside it:
Discord draws named fields and choices, and the handler receives one
JSON object such as `{"action":"save","name":"work"}`. Ported plugins
on the fork API include status-presets, preview-message,
custom-folder-icons, scheduled-messages, questify, and custom-rpc.
`phoenix.commands.list()` reports every command's name, description,
plugin, and options or parameters for agents.

Two host behaviors make picked commands feel native: plugin commands
list under app id 4194303 (the top of the range Phoenix leaves free, so
they never collide with built-in app-1 commands), and picking one is
answered with a 204, a local removal of the pending "thinking" row, and
a streamed `INTERACTION_SUCCESS`, instead of a placeholder that never
clears.

## Host and runtime changes

- Named client commands (`phoenix.discord.command`) are polled until
  their reply lands, with a short deadline, instead of a single poll.
  Async commands such as `set_activity` answer on Discord's runtime
  after the first poll, so they previously came back as pending.
- Card text leaves shrink and wrap inside rows (min-width 0, flex-shrink
  1) instead of clipping past the card edge.
- A sorted-receive detour forces timeline-ordered insertion when a
  replayed or fabricated message lands inside the loaded range, which
  is how Logger deletions and edit cards stay in their original slots.
- The fork site's URLs are baked into the Windows launcher and the
  runtime catalog (`uhhwave.github.io/sunbird` and the fork's GitHub
  releases), while `SUNBIRD_SITE` still overrides the launcher.

## Developer experience

- `bun scripts/new-plugin.ts <name> [description] [author]` scaffolds a
  wasm plugin and registers it in the workspace.
- `bun scripts/check-plugin.ts <name>` (or `--all`) validates manifest
  fields, grant and platform names, settings keys, slash-command
  shapes, mana icons, and workspace membership. `--build` also runs
  `cargo check` for the wasm target.
- `bun scripts/watch-plugin.ts <name>` bundles on edit and hot-loads
  into the desktop dev client. To hot-load by hand, pack with
  `cargo run -p plugin-pack -- plugins/<name> --out web/plugins` and PUT
  the wasm to the debug shell at `http://127.0.0.1:4242/plugins/<name>`
  with the `X-Sunbird-Token` header from the token file next to it.
- `docs/wasm-plugins.md` is the authoring guide, `docs/plugin-cookbook.md`
  has a copy-paste recipe per surface, and `docs/upstream.md` plus
  `bun scripts/upstream-diff.ts` track what changed upstream since the
  last sync.
- Desktop dev loop: `.\scripts\dev.ps1 -Desktop` builds the fast
  `dev-fast` profile and restarts Discord through the injector.
  `-SkipPlugins` rebuilds only the host. `-Release` uses `release-fast`;
  `-Ship` is the exact fat-LTO build and is slow. Set
  `CARGO_TARGET_DIR` to this repo's `target` folder when invoking
  scripts from a shell that does not set it.
- The debug shell (`127.0.0.1:4242`) only exists in the dev-injected
  instance. A Discord started from the installed shortcut runs older
  installed code with no shell; check the process start time before
  debugging a "plugin not firing" report. When relaunching over a
  running plain instance, kill it and wait for it to exit first: the
  injector hands off to a running Discord instead of replacing it when
  one is still shutting down, which can leave you looking at an
  uninjected client on the access-gate screen. Never log out of that
  screen; restart injected instead.
- Cross-engine services: wasm plugins and TypeScript plugins share JSON
  services through `phoenix.provide`/`provide` and
  `sunbird::plugin::services`, with `@requires` ordering loads.

## Distribution

- Site: `https://uhhwave.github.io/sunbird` serves `version.json`, the
  loaders for every platform, the launchers, and the typed plugin
  catalog. The root URL itself returns 404; the files are the product.
- Releases: `https://github.com/uhhwave/sunbird/releases` carries the
  Windows launchers.
- CI: `build-site` builds one channel's `site.tar.gz` and attaches it to
  its release; `deploy-site` publishes the latest releases to GitHub
  Pages and builds nothing itself. A manual `build-site` run on `main`
  reattaches a fresh stable archive built at `main`'s head, and the next
  `deploy-site` run serves it.
- Installing a locally built desktop build with
  `scripts/install-desktop.ps1` (or `dev.ps1 -Desktop -Release -Install`)
  pins `auto_update=false` in `launcher.conf`, so the official catalog
  cannot replace the fork build. Updates then come from rebuilding and
  reinstalling, or from fork releases.
- Install steps for Windows, Linux, Android, and iOS are in
  `docs/install.md`.

## Upstream changes absorbed in the last sync

The fork is synced through upstream v0.7.2. Highlights from that range
that this fork now carries:

- Update channels with per-channel Discord pins (`discord.json` is read
  from the running channel, with a prerelease switch that holds until
  its Discord build is staged), and loaders kept for Discord builds the
  newest loader no longer runs on.
- A development build is never offered the site loader, and loader
  updates are no longer offered to development builds at all.
- The `declare` slash-command API with typed parameters and an
  `arguments-handler`, used by upstream plugins such as GifNames.
- Notifications with buttons and progress in ui-desktop.
- GameActivityToggle as an upstream in-tree plugin (settings button via
  the `set_setting` client command), replacing the fork port.
- `dev.nu` for the desktop dev loop alongside `dev.ps1`, CI checks of
  the pinned desktop Discord builds on locator changes, and flake
  checks for the CI gate.
- Locator work for newer builds: gif menu entries read from rep-movsb
  copies, gif bar copies told apart from builders, composer insertion
  and indexed mention inserts, and Linux arm64 stub following.

## Known limitations

- CustomRPC Listening (type 2) shows no activity on the pinned build.
- CustomIdle cannot exceed what Discord's native idle timer does.
- Questify play quests need the game running for playtime credit.
- Voice messages are file-upload only; no microphone recording exists
  from wasm, and non-OggOpus files may not play on iOS.
- GifPaste conversion needs network access to the provider page and its
  media host; on failure it falls back to posting the link as text.
- MessageLoggerEnhanced and KeepEverything must not be enabled together;
  only one delete-keeper wins.
- FixSpotifyEmbeds is skipped entirely (needs Electron frame access).

## Suggested testing pass

`docs/install.md` has the per-platform install steps. For a quick sweep
on desktop: enable CustomRPC and cycle Type through Streaming, Custom,
and Watching while watching your profile; send a Tenor link with
GifPaste enabled and confirm it arrives as an attachment; edit a long
message twice and confirm both versions wrap inside the card; open the
Playground page and the `/playground` command; then check
`phoenix.commands.list()` in the dev console for `customrpc` options and
`namedgif` parameters.
