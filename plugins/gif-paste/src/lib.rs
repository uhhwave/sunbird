use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler::Verdict;
use sunbird::plugin::{
   messages::{
      SendHook,
      hook_send,
   },
   types::Place,
   ui::insert_composer,
};
use sunbird_sdk::Tag;

#[derive(Clone, Copy, Tag)]
enum Hook {
   Send,
}

thread_local! {
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
}

fn is_gif(text: &str) -> bool {
   let lower = text.to_ascii_lowercase();
   if !lower.starts_with("http") {
      return false;
   }
   lower.contains("tenor.com")
      || lower.contains("giphy.com")
      || lower.contains("klipy.com")
      || lower.split(['?', '#']).next().is_some_and(|url| url.ends_with(".gif"))
}

struct GifPaste;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [messages],
   description: "Puts a pasted GIF link back in the message box instead of sending it",
   version: "0.1.0",
   author: "OpenCode, port of Vencord GifPaste",
   badge: "Ported",
)]
impl Plugin for GifPaste {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(hook_send(Hook::Send.into())));
      Ok(())
   }

   fn send(_tag: Hook, text: String, _place: Place) -> Verdict {
      if !is_gif(text.trim()) {
         return Verdict::Keep;
      }
      let _ = insert_composer(&format!("{} ", text.trim()));
      Verdict::Drop
   }
}
