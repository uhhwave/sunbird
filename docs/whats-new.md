# What's new in this fork

This fork (`uhhwave/sunbird`) tracks upstream `sunbird-tools/sunbird` and adds
testable WASM plugins, a customizable message-card system, and developer
tooling on top. It is synced with upstream through v0.7.2. Plugins ported from
Vencord or Equicord carry a **Port** badge on their card in Sunbird settings.
Per-plugin status lives in `docs/port-status.md`; install steps are in
`docs/install.md`.

## New in the fork

### CustomRPC (`plugins/custom-rpc`)

Custom rich presence from a settings page or the `/customrpc` command:
type (playing, streaming, listening, watching, custom, competing), name,
details, state, emoji, application id, stream URL, large and small images
with hover text, two buttons with URLs, and an elapsed or timed clock.

Two facts found by probing the client command (`set_activity`):

- The working type is the activity's `type` field. `kind` alone always
  reads back as playing, so the plugin sends both, with `type` mirroring
  the selection. Every type stores as sent except Listening (2), which
  this Discord build drops in every probed shape, including Spotify's
  sync_id, party, timestamps, and metadata shape. The Type setting says
  so; the other five types work.
- The command needs a top-level `source` string naming the activity slot.
  Without it every call fails with the same `source: invalid type: null`
  error regardless of the activity shape. This plugin uses the stable
  source `sunbird-custom-rpc`, so it only ever replaces its own activity,
  and clearing is the same call with `activity: null`.

The first apply at startup used to race the client's command layer not
being ready yet and silently skip. It now defers and retries for a few
seconds until the client is kept.

### GifPaste sends attachments, not links (`plugins/gif-paste`)

Sending a message that is only a GIF page link (Tenor, Giphy, Klipy, or a
direct `.gif`) used to be dropped and put back in the composer, so it
could never send at all. It now resolves the page's media file, downloads
it, and posts it as a real attachment, which matters in servers whose
link filters block page links (Discord answers those with Clyde's
"message could not be delivered"). If the fetch or upload fails, the link
goes back in the composer with a toast, and sending it again posts it as
a plain link. Failures are logged with the reason.

### Message cards (`ui.add-message-card`)

Plugins can draw a styled card above or below any message, tint message
text, and add badges. Cards are built from a small component vocabulary
(rows, columns, text, images, dividers) with per-container style: padding,
corner radius, border width and color, width, solid or gradient
background with angle, and a size scale. Both the plugin and the end user
can tune them from settings. The host draws them through the message
accessory path and caches them, invalidating when underlying data changes.

Built on it:

- **MessageLoggerEnhanced** (`plugins/message-logger-enhanced`): deleted
  messages stay visible with a red card and tinted text, edited messages
  get a yellow card listing every earlier version (up to 25, wrapping
  text, 90-character cap with ellipsis). Records persist locally and
  replay on start, colors are customizable per part, and a "Remove
  locally" action deletes the kept copy. Only one delete-keeper plugin
  should be enabled at a time (gateway rewrite hooks take the first drop).
- **MessageLinkEmbeds** (`plugins/message-link-embeds`): a message that
  links another message draws the linked message as a card instead of a
  bare quote. Defaults to a compact layout like Discord embeds, with a
  rich card style available, frosted or gradient backgrounds, and size,
  radius, padding, and text color settings.
- **Custom Playground** (`plugins/sunbird-custom-playground`): a
  developer-only surface tester with a settings page, a `/playground`
  command, message actions, completions, a user panel widget, the chat
  bar button, and a shortcut. It exists to exercise every UI element and
  the card, tint, and badge surfaces. It makes no network requests and
  has no purpose outside development.

### CharacterCounter (`plugins/character-counter`)

A live character count drawn inside the chat bar, colored by threshold
(muted under 75%, yellow at 75%, orange at 90%, red at the limit). It
reads Discord's own count from its render wrappers, so it stays correct
while typing, and hides the native Nitro upsell that replaced the count.

### CustomIdle (`plugins/custom-idle`)

Sets your status to idle after a configurable input-idle timeout by
polling the host's input-idle time and patching presence. Partial port:
Discord's native idle timer still runs underneath, so timeouts above ten
minutes change nothing, and a value of 0 cannot disable the native timer.

### Composer icon hider (`plugins/hide-composer-buttons`)

Hides the gift, GIF, sticker, and apps buttons from the chat bar while
keeping emoji.

### Ported plugins

Beyond the requested list in `docs/port-status.md`, the fork ships ports
of SplitLargeMessages, PinIcon, FriendTags, StatusPresets,
ScheduledMessages, ToastNotifications, CustomFolderIcons, VoiceDownload,
VoiceMessages (file upload only; recording needs a microphone wasm
plugins do not get), KeepEverything, and ForceDownload. FixSpotifyEmbeds
is the one skipped port: it needs to run script inside Spotify's
cross-origin embed frame, which the native client cannot do.

Two ports changed hands during the upstream sync. GameActivityToggle is
now upstream's own plugin (a settings button using the `set_setting`
command) and replaced the fork port. GifNames moved to upstream's
registration API and its command is now `/namedgif` with a name parameter
(was `/gif`).

### Slash commands with named options

Fork plugins can register commands whose fields Discord draws as named
options (`register_with_options` with `sunbird_sdk::command_options!`),
instead of one free-form args string. These now live beside upstream's
newer `declare` parameters API; both are supported by the runtime and the
desktop intercept, and option commands receive their values as one JSON
object. `phoenix.commands.list()` reports each command's shape.

### Developer experience

- `bun scripts/new-plugin.ts <name>` scaffolds a plugin, `bun
  scripts/watch-plugin.ts <name>` rebuilds and hot-loads it into the
  desktop dev client, and `bun scripts/check-plugin.ts <name>` (or
  `--all`) validates manifests, settings, commands, icons, and workspace
  membership before a build.
- `docs/wasm-plugins.md` is the authoring guide and
  `docs/plugin-cookbook.md` has a recipe per surface.
- Fast loop: `dev.ps1 -Desktop -SkipPlugins` rebuilds only the host;
  `dev-fast` is the default desktop profile. The debug shell on
  `127.0.0.1:4242` only exists in the dev-injected instance, a Discord
  started from the installed shortcut runs older code without it.

### Host fixes carried by the fork

- Client commands are polled until their reply lands (about 2 second
  deadline) instead of once, which is what makes async commands such as
  `set_activity` work at all through `phoenix.discord.command`.
- Card text leaves shrink and wrap inside rows instead of clipping past
  the card edge at their single-line width.
- Plugin slash commands list under app id 4194303, which Phoenix leaves
  free, and are answered with a 204 plus a local pending-row removal and
  a streamed success, so the "thinking" placeholder clears.

## Distribution

- Fork site: `https://uhhwave.github.io/sunbird` (`version.json`, loaders,
  launchers, and the typed plugin catalog it serves).
- Fork releases: `https://github.com/uhhwave/sunbird/releases`. The
  Windows launcher and the runtime catalog have the fork URLs baked in;
  `SUNBIRD_SITE` still overrides the launcher.
- Installing a locally built desktop build pins `auto_update=false`, so
  the official catalog cannot replace it. See `docs/install.md`.

## Known limitations

- CustomRPC Listening (type 2) shows no activity on the pinned Discord
  build, for the reason above.
- CustomIdle cannot exceed Discord's native ten-minute timer behavior.
- Questify play quests still need the game running for Discord to credit
  playtime; heartbeats and reward claims work.
- Voice messages send picked audio files only. There is no microphone
  recording from wasm, and non-OggOpus files may not play on iOS.
- GifPaste conversion needs network fetches to the provider page and its
  media host. If either fails, it falls back to posting the link as text.
