# Port status

Every plugin considered for porting, where it comes from, and how far the port
got. Update this when a port lands. The commit each upstream list was read at is
in `docs/upstream.md`; `bun scripts/upstream-diff.ts` shows what changed since.

Legend: **ported** means the behaviour is in this tree and builds. **partial**
means the useful part works but a host capability is missing. **skipped** means
it cannot work here, with the reason. Ported plugins carry `badge: "Port"` in
their manifest, which draws a label on the plugin's card in Sunbird's settings
page.

## Requested ports

| Plugin | Upstream | Status | Notes |
| --- | --- | --- | --- |
| SilentTyping | Vencord `silentTyping` | ported | `plugins/silent-typing`, wasm |
| BetterGifPicker | Vencord `betterGifPicker` | ported | `plugins/better-gif-picker`, wasm |
| FakeNitro | Vencord `fakeNitro` | ported | `plugins/fakenitro`, wasm |
| FixSpotifyEmbeds | Vencord `fixSpotifyEmbeds` | skipped | Needs Electron's `webFrameMain` to run JavaScript inside Spotify's embed frame; the native client has no equivalent, and the volume is set inside that cross-origin frame |
| FixImageQuality | Vencord `fixImageQuality` | ported | `plugins/fix-image-quality`, wasm |
| GameActivityToggle | Vencord `gameActivityToggle` | ported | `plugins/game-activity-toggle`, wasm |
| GifPaste | Vencord `gifPaste` | ported | `plugins/gif-paste`, wasm |
| ImageZoom | Vencord `imageZoom` | ported | `plugins/image-zoom`, wasm |
| MemberCount | Vencord `memberCount` | ported | `plugins/member-count`, wasm |
| ReadAllNotificationsButton | Vencord `readAllNotificationsButton` | ported | `plugins/read-all`, wasm |
| RelationshipNotifier | Vencord `relationshipNotifier` | ported | `plugins/relationship-notifier`, wasm |
| PreviewMessage | Vencord `previewMessage` | ported | `plugins/preview-message`, wasm |
| PlatformIndicators | Vencord `platformIndicators` | ported | `plugins/platform-indicators`, wasm |
| ShowHiddenChannels | Vencord `showHiddenChannels` | ported | `plugins/show-hidden-channels`, wasm |
| ValidUser | Vencord `validUser` | ported | `plugins/valid-user`, wasm |
| WhoReacted | Vencord `whoReacted` | ported | `plugins/who-reacted`, wasm |
| Questify | Equicord `questify` | partial | `plugins/questify`, wasm, v0.3.0. A quest board with per-quest Enroll, Complete and Claim buttons, progress bars, expiry and refresh. Auto-enroll, gradual video-progress, play heartbeats and `claim-reward` work over the quest REST endpoints. Achievement quests use the activity proxy flow when "Finish achievement quests" is on. Play still needs the game running for Discord to credit playtime. Automation is off by default. |

## Additional ports

| Plugin | Upstream | Status | Notes |
| --- | --- | --- | --- |
| SplitLargeMessages | Vencord `splitLargeMessages` | ported | `plugins/split-large-messages`, wasm |
| PinIcon | Vencord `pinIcon` | ported | `plugins/pin-icon`, wasm |
| FriendTags | Equicord `friendTags` | ported | `plugins/friend-tags`, wasm, tag edited from a message action |
| StatusPresets | Equicord `statusPresets` | ported | `plugins/status-presets`, wasm |
| ScheduledMessages | Equicord `scheduledMessages` | ported | `plugins/scheduled-messages`, wasm |
| ToastNotifications | Equicord `toastNotifications` | ported | `plugins/toast-notifications`, wasm, mentions only |
| CustomFolderIcons | Equicord `customFolderIcons` | ported | `plugins/custom-folder-icons`, wasm |
| VoiceDownload | Vencord `voiceDownload` | ported | `plugins/voice-download`, wasm, message action that opens an audio attachment in the browser or copies its link |
| VoiceMessages | Vencord `voiceMessages` | partial | `plugins/voice-message`, wasm, desktop only. Picks an audio file, uploads it, and sends it with the voice-message flag, duration and waveform. Recording needs a microphone and `MediaRecorder`, which wasm plugins do not get; files that are not OggOpus may not play on iOS. |
| CustomIdle | Vencord `customIdle` | partial | `plugins/custom-idle`, wasm, desktop only. Polls the host's input idle time and sets the account status through the settings endpoint. Discord's native timer still runs underneath, so timeouts above ten minutes change nothing, 0 cannot disable native idle, and activity can still bring you online underneath a remain-idle setting. |
| KeepEverything | Equicord `keepEverything` | ported | `plugins/keep-everything`, wasm, drops delete events locally so received messages stay visible on this client |
| ForceDownload | Vencord `forceDownload` | ported | `plugins/force-download`, wasm, message action that opens or copies attachment links with the download flag |
| MessageLinkEmbeds | Equicord `messageLinkEmbeds` | ported | `plugins/message-link-embeds`, wasm, fetches linked messages and enqueues them as embeds on the posting message |
| MessageLoggerEnhanced | Equicord `messageLoggerEnhanced` | ported | `plugins/message-logger-enhanced`, wasm, deleted and edited messages kept with cards, tint, and a local-remove action; replaces the external message-logger when enabled |

## Skipped

Nothing in the requested list is skipped outright. Questify's one remaining gap
is play quests: Discord credits playtime from its own game detector, so a wasm
plugin can send heartbeats but the game still has to be running. Achievement
quests use the activity's own quest proxy (the same path Equicord's native helper
takes), which authorizes the app against the account, so it is opt-in.

## Slash commands

Commands that used to expose one free-form `args` string now declare named
options with `register_with_options` and `sunbird_sdk::command_options!`, so
Discord's `/` picker shows labelled fields and choices. Ported: `status-presets`,
`preview-message`, `custom-folder-icons`, `scheduled-messages`,
`game-activity-toggle` and `questify`. `phoenix.commands.list()` reports each
command's options for agents. See `docs/wasm-plugins.md`.

## Licences

Sunbird is EUPL-1.2. Vencord and Equicord are GPL-3.0, which is compatible. A
port that copies their source keeps a GPL-3.0 header; a port that reimplements
behaviour uses the repository licence. Every port credits the original in its
manifest author field.
