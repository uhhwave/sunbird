//! Splits a message that is too long into several, at a paragraph or word
//! boundary when it can.
//!
//! Port of Vencord's SplitLargeMessages (GPL-3.0). The first piece goes out as
//! the user's send; the rest are posted after the handler returns, since a send
//! hook may only replace one message.

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::HashMap,
};

use exports::sunbird::plugin::messages_handler::Verdict;
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send as post,
   },
   host::{
      defer,
      sleep,
   },
   messages::{
      SendHook,
      hook_send,
   },
   types::Place,
};

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Send,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "limit",
      title = "Split at",
      description = "Longest piece, in characters. Discord's own limit is 2000.",
      default = 2000.0
   )]
   limit: f64,
}

thread_local! {
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
   static QUEUE: RefCell<HashMap<u64, (u64, Vec<String>)>> = RefCell::new(HashMap::new());
   static NEXT: Cell<u64> = const { Cell::new(1) };
}

/// Pieces of `text` no longer than `limit` characters, cut after a newline or a
/// space when one is close enough to the limit.
fn split(text: &str, limit: usize) -> Vec<String> {
   if limit == 0 {
      return vec![text.to_owned()];
   }
   let mut pieces = Vec::new();
   let mut rest = text;
   while rest.chars().count() > limit {
      let mut cut = rest.len();
      let mut newline = None;
      let mut space = None;
      for (seen, (index, ch)) in rest.char_indices().enumerate() {
         if seen == limit {
            cut = index;
            break;
         }
         if ch == '\n' {
            newline = Some(index + ch.len_utf8());
         } else if ch.is_whitespace() {
            space = Some(index + ch.len_utf8());
         }
      }
      // Prefer a paragraph, then a word, but not one so early that a tiny
      // piece would be followed by a huge one.
      let floor = limit / 2;
      let chosen = newline
         .filter(|at| rest[..*at].chars().count() >= floor)
         .or_else(|| space.filter(|at| rest[..*at].chars().count() >= floor))
         .unwrap_or(cut);
      let (head, tail) = rest.split_at(chosen);
      let head = head.trim_end();
      if !head.is_empty() {
         pieces.push(head.to_owned());
      }
      rest = tail.trim_start_matches([' ', '\t']);
      if rest.is_empty() {
         break;
      }
   }
   if !rest.is_empty() {
      pieces.push(rest.to_owned());
   }
   if pieces.is_empty() {
      pieces.push(String::new());
   }
   pieces
}

fn quoted(text: &str) -> String {
   let mut out = String::from("\"");
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

struct SplitLargeMessages;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [messages, discord_write],
   settings: Options,
   description: "Splits a message past Discord's length limit into several, at paragraph or word boundaries",
   version: "0.1.0",
   author: "OpenCode, port of Vencord SplitLargeMessages",
   badge: "Ported",
)]
impl Plugin for SplitLargeMessages {
   async fn init() -> Result<(), String> {
      let hook = hook_send(Hook::Send.into());
      HOOK.set(Some(hook));
      Ok(())
   }

   fn send(_tag: Hook, text: String, place: Place) -> Verdict {
      let limit = Options::load().limit.clamp(1.0, 2000.0) as usize;
      if text.chars().count() <= limit {
         return Verdict::Keep;
      }
      let Some(channel) = place.channel else {
         return Verdict::Keep;
      };
      let mut pieces = split(&text, limit);
      if pieces.len() < 2 {
         return Verdict::Keep;
      }
      let first = pieces.remove(0);
      let id = NEXT.get();
      NEXT.set(id.wrapping_add(1).max(1));
      QUEUE.with_borrow_mut(|queue| queue.insert(id, (channel, pieces)));
      defer(Hook::Send.into(), id);
      Verdict::Replace(first)
   }

   async fn deferred(_tag: Hook, id: u64) {
      let Some((channel, pieces)) = QUEUE.with_borrow_mut(|queue| queue.remove(&id)) else {
         return;
      };
      for (index, piece) in pieces.into_iter().enumerate() {
         if index > 0 {
            sleep(300).await;
         }
         let body = format!("{{\"content\":{}}}", quoted(&piece));
         let _ = post(Write {
            method: WriteMethod::Post,
            path:   format!("/channels/{channel}/messages"),
            body:   Some(body),
         })
         .await;
      }
   }
}
