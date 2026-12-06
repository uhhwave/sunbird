//! Shows an in-client banner when someone mentions you.
//!
//! Port of Equicord's ToastNotifications (GPL-3.0), limited to mentions because
//! Phoenix plugins cannot tell whether Discord's window is focused.

use std::cell::RefCell;

use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::current_user,
   ui::notify,
};
use sunbird_sdk::Event;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Message,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "mentions",
      title = "Mentions",
      description = "Show a banner when a message mentions you",
      default = true
   )]
   mentions: bool,
}

thread_local! {
   static SUBSCRIPTION: RefCell<Option<Subscription>> = const { RefCell::new(None) };
}

fn truncate(text: &str, limit: usize) -> String {
   if text.chars().count() <= limit {
      return text.to_owned();
   }
   let mut cut = text.chars().take(limit).collect::<String>();
   cut.push('…');
   cut
}

fn author_name(payload: &Payload) -> String {
   let json = payload.json();
   let author = json.get("author");
   author
      .as_ref()
      .and_then(|author| author.get("global_name"))
      .and_then(|name| name.text())
      .filter(|name| !name.is_empty())
      .or_else(|| {
         author
            .as_ref()
            .and_then(|author| author.get("username"))
            .and_then(|name| name.text())
      })
      .unwrap_or_else(|| "Someone".to_owned())
}

struct ToastNotifications;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [gateway],
   settings: Options,
   description: "Shows an in-client banner when someone mentions you",
   version: "0.1.0",
   author: "OpenCode, port of Equicord ToastNotifications",
   badge: "Ported",
)]
impl Plugin for ToastNotifications {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let subscription = subscribe(Hook::Message.into(), Event::MessageCreate.name(), all)
         .map_err(|err| format!("{err:?}"))?;
      SUBSCRIPTION.set(Some(subscription));
      Ok(())
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      if tag != Hook::Message || !Options::load().mentions {
         return;
      }
      let Some(me) = current_user() else {
         return;
      };
      if payload.author() == Some(me) {
         return;
      }
      let content = payload.content().unwrap_or_default();
      if !content.contains(&format!("<@{me}>")) && !content.contains(&format!("<@!{me}>")) {
         return;
      }
      let channel = payload
         .channel()
         .map(|channel| format!(" in <#{channel}>"))
         .unwrap_or_default();
      let body = format!(
         "{}{channel}: {}",
         author_name(payload),
         truncate(&content, 140)
      );
      notify("Mention", Some(&body), false);
   }
}
