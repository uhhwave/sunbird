use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler::Verdict;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   json::Value,
   rewrite::{
      intercept,
      set_raw_json,
   },
};
use sunbird_sdk::Event;

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Create,
   Update,
}

thread_local! {
   static SUBSCRIPTIONS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

const HOSTS: [&str; 2] = [
   "https://cdn.discordapp.com/attachments/",
   "https://media.discordapp.net/attachments/",
];

fn original(url: &str) -> Option<String> {
   if !HOSTS.iter().any(|host| url.starts_with(host)) || url.contains("animated=") {
      return None;
   }
   let separator = if url.contains('?') { '&' } else { '?' };
   Some(format!("{url}{separator}animated=true"))
}

struct FixImageQuality;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [rewrite],
   description: "Loads Discord attachment images animated and at their original quality",
   version: "0.1.0",
   author: "OpenCode, port of Vencord FixImagesQuality",
   badge: "Ported",
)]
impl Plugin for FixImageQuality {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let subscriptions = vec![
         intercept(Hook::Create.into(), Event::MessageCreate.name(), all)?,
         intercept(Hook::Update.into(), Event::MessageUpdate.name(), all)?,
      ];
      SUBSCRIPTIONS.set(subscriptions);
      Ok(())
   }

   fn rewrite(_tag: Hook, payload: &Payload) -> Verdict {
      let Some(root) = Value::parse(&payload.json().to_text()) else {
         return Verdict::Keep;
      };
      let Some(attachments) = root.get("attachments") else {
         return Verdict::Keep;
      };
      let mut changed = false;
      for attachment in attachments.items() {
         for key in ["url", "proxy_url"] {
            let Some(value) = attachment.get(key).and_then(|value| value.text()) else {
               continue;
            };
            if let Some(url) = original(&value) {
               changed |= attachment.set(key, &format!("\"{url}\""));
            }
         }
      }
      if changed {
         let _ = set_raw_json(payload, &root.to_text());
      }
      Verdict::Keep
   }
}
