use std::{
   cell::RefCell,
   collections::HashMap,
};

use sunbird::plugin::{
   discord::get,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::defer,
   json::Value,
   ui::{
      Decorator,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

const LIMIT: usize = 5;
const CACHE_LIMIT: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Create,
   Update,
   Renderer,
}

#[derive(Clone, sunbird_sdk::FromJson)]
struct Emoji {
   id:   Option<u64>,
   name: Option<String>,
}

#[derive(Clone, sunbird_sdk::FromJson)]
struct Reaction {
   emoji: Option<Emoji>,
   count: Option<u64>,
}

#[derive(Clone, sunbird_sdk::FromJson)]
struct Message {
   channel_id: Option<u64>,
   reactions:  Option<Vec<Reaction>>,
}

#[derive(Clone)]
struct Seen {
   channel:   u64,
   reactions: Vec<(String, u64)>,
   names:     Vec<String>,
   pending:   bool,
}

struct State {
   messages: HashMap<u64, Seen>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State { messages: HashMap::new() });
   static SUBSCRIPTIONS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
   static DECORATION: RefCell<Option<Decorator>> = const { RefCell::new(None) };
}

fn redraw(id: u64) {
   DECORATION.with_borrow(|decoration| {
      if let Some(decoration) = decoration {
         decoration.invalidate(Some(id));
      }
   });
}

fn emoji_key(emoji: &Emoji) -> Option<(String, String)> {
   let name = emoji.name.clone()?;
   let key = match emoji.id {
      Some(id) => format!("{name}:{id}"),
      None => name.clone(),
   };
   Some((key, name))
}

/// Discord expects the reaction emoji escaped as one path segment.
fn encode(text: &str) -> String {
   let mut out = String::new();
   for byte in text.bytes() {
      if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
         out.push(byte as char);
      } else {
         out.push_str(&format!("%{byte:02X}"));
      }
   }
   out
}

async fn load(id: u64) {
   let Some(seen) = STATE.with_borrow(|state| state.messages.get(&id).cloned()) else {
      return;
   };
   let mut names = Vec::new();
   for (key, _count) in seen.reactions.iter().take(LIMIT) {
      let path = format!(
         "/channels/{}/messages/{}/reactions/{}?limit=5",
         seen.channel,
         id,
         encode(key)
      );
      let Ok(response) = get(path).await else {
         continue;
      };
      if response.status < 200 || response.status >= 300 {
         continue;
      }
      let Some(json) = Value::parse(&response.body) else {
         continue;
      };
      for user in json.items() {
         let name = user
            .get("global_name")
            .and_then(|value| value.text())
            .or_else(|| user.get("username").and_then(|value| value.text()));
         if let Some(name) = name
            && !names.contains(&name)
         {
            names.push(name);
         }
      }
      if names.len() >= LIMIT {
         break;
      }
   }
   STATE.with_borrow_mut(|state| {
      if let Some(entry) = state.messages.get_mut(&id) {
         entry.names = names;
         entry.pending = false;
      }
   });
   redraw(id);
}

struct WhoReacted;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [gateway, discord_read],
   description: "Shows who reacted to a message beside its reaction counts",
   version: "0.1.0",
   author: "OpenCode, port of Vencord WhoReacted",
   badge: "Ported",
)]
impl Plugin for WhoReacted {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let subscriptions = vec![
         subscribe(Hook::Create.into(), Event::MessageCreate.name(), all)?,
         subscribe(Hook::Update.into(), Event::MessageUpdate.name(), all)?,
      ];
      SUBSCRIPTIONS.set(subscriptions);
      let decoration =
         decorate(Hook::Renderer.into(), Decoration::MessageContent.name(), 3)
            .map_err(|err| err.name().to_owned())?;
      DECORATION.set(Some(decoration));
      Ok(())
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let (Some(id), Some(message)) = (payload.id(), Message::from_json(payload.json())) else {
         return;
      };
      let Some(channel) = message.channel_id else {
         return;
      };
      let reactions = message
         .reactions
         .unwrap_or_default()
         .iter()
         .filter_map(|reaction| {
            let key = reaction.emoji.as_ref().and_then(emoji_key)?.0;
            Some((key, reaction.count.unwrap_or(0)))
         })
         .collect::<Vec<_>>();
      if reactions.is_empty() {
         return;
      }
      let (names, pending) = STATE.with_borrow_mut(|state| {
         if state.messages.len() >= CACHE_LIMIT
            && let Some(oldest) = state.messages.keys().next().copied()
         {
            state.messages.remove(&oldest);
         }
         let fresh = state
            .messages
            .get(&id)
            .is_none_or(|seen| seen.reactions != reactions);
         if fresh {
            state.messages.insert(
               id,
               Seen {
                  channel,
                  reactions: reactions.clone(),
                  names: Vec::new(),
                  pending: false,
               },
            );
         }
         let seen = &state.messages[&id];
         (seen.names.clone(), fresh || seen.pending)
      });
      if (names.is_empty() && pending) || tag == Hook::Update {
         defer(Hook::Renderer.into(), id);
      }
      redraw(id);
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let (names, counts, needs_load) = STATE.with_borrow_mut(|state| {
         let Some(seen) = state.messages.get_mut(&id) else {
            return (Vec::new(), Vec::new(), false);
         };
         let needs = seen.names.is_empty() && !seen.pending && !seen.reactions.is_empty();
         if needs {
            seen.pending = true;
         }
         (
            seen.names.clone(),
            seen.reactions.iter().take(LIMIT).cloned().collect::<Vec<_>>(),
            needs,
         )
      });
      if needs_load {
         defer(Hook::Renderer.into(), id);
      }
      if names.is_empty() {
         return None;
      }
      let mut text = names.join(", ");
      if let Some((_, count)) = counts.first()
         && *count > names.len() as u64
      {
         text.push_str(&format!(" (+{})", *count - names.len() as u64));
      }
      Some(Rendered {
         pieces: vec![Piece {
            text,
            color: None,
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }

   async fn deferred(_tag: Hook, id: u64) {
      load(id).await;
   }
}
