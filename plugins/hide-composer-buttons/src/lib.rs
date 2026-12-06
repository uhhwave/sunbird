#[derive(sunbird_sdk::Settings)]
#[expect(dead_code, reason = "the host reads these switches itself")]
struct Options {
   #[setting(
      key = "gift",
      title = "Hide Gift button",
      description = "Remove the Nitro Gift button from the chat composer",
      default = true,
      hide = "composer.gift"
   )]
   gift:    bool,
   #[setting(
      key = "gif",
      title = "Hide GIF button",
      description = "Remove the GIF picker button from the chat composer",
      default = true,
      hide = "composer.gif"
   )]
   gif:     bool,
   #[setting(
      key = "sticker",
      title = "Hide Sticker button",
      description = "Remove the sticker picker button from the chat composer",
      default = true,
      hide = "composer.sticker"
   )]
   sticker: bool,
   #[setting(
      key = "apps",
      title = "Hide Apps button",
      description = "Remove the apps button from the chat composer",
      default = true,
      hide = "composer.apps"
   )]
   apps:    bool,
   #[setting(
      key = "voice",
      title = "Hide Voice Message button",
      description = "Remove the Record Voice Message button from the chat composer",
      default = false,
      hide = "Record Voice Message"
   )]
   voice:   bool,
}

struct HideComposerButtons;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [],
   description: "Hides extra buttons in the message bar (Gift, GIF, Sticker, Apps, Voice Message)",
   version: "1.2.0",
   author: "mantikafasi",
)]
impl Plugin for HideComposerButtons {}
