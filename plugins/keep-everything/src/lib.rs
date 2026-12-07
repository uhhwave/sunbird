use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   rewrite::intercept,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "bulk",
      title = "Also keep bulk-deleted messages",
      description = "Keep messages deleted in bulk (for example by a raid cleanup) visible too",
      default = true
   )]
   bulk: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Delete,
   DeleteBulk,
}

thread_local! {
   static HOOKS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

struct KeepEverything;

/// Equicord's KeepEverything: deletions still happen on Discord's servers,
/// but this client keeps showing the messages it already received.
#[sunbird_sdk::plugin(
   grants: [rewrite],
   description: "Keeps deleted messages visible on this client",
   version: "0.1.0",
   author: "uhhwave, port of Equicord KeepEverything",
   badge: "Port",
   tags: Hook,
   settings: Options,
)]
impl Plugin for KeepEverything {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild: None,
         author: None,
      };
      let hooks = vec![
         intercept(Hook::Delete.into(), Event::MessageDelete.name(), all)?,
         intercept(Hook::DeleteBulk.into(), Event::MessageDeleteBulk.name(), all)?,
      ];
      HOOKS.set(hooks);
      Ok(())
   }

   fn rewrite(tag: Hook, _payload: &Payload) -> rewrite_handler::Verdict {
      match tag {
         Hook::Delete => rewrite_handler::Verdict::Drop,
         Hook::DeleteBulk if Options::load().bulk => rewrite_handler::Verdict::Drop,
         Hook::DeleteBulk => rewrite_handler::Verdict::Keep,
      }
   }
}
