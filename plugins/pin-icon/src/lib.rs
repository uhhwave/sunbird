//! Draws a pin beside messages Discord has pinned.
//!
//! Port of Vencord's PinIcon (GPL-3.0). The message is read from the client's
//! cache, since a decorator only receives an id.

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use sunbird::plugin::{
   host::defer,
   json::Value,
   stores::{
      Cell,
      sql,
   },
   ui::{
      Decorator,
      Glyph,
      GlyphArt,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::Decoration;

const PIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill-rule="evenodd" d="M16 2l6 6-3 1-4 4 1 5-2 2-4-4-5 5-1-1 5-5-4-4 2-2 5 1 4-4 1-3z"/></svg>"#;
const MUTED: u32 = 0xFFB5BAC1;

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Pin,
}

thread_local! {
   static DECORATOR: RefCell<Option<Decorator>> = const { RefCell::new(None) };
   static PINNED: RefCell<HashMap<u64, bool>> = RefCell::new(HashMap::new());
   static PENDING: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
}

async fn read_pinned(id: u64) -> Option<bool> {
   let rows = sql(
      "SELECT CAST(v AS TEXT) FROM messages WHERE k LIKE ? LIMIT 1".to_owned(),
      vec![format!("%:{id:020}")],
   )
   .await
   .ok()?;
   let text = match rows.rows.into_iter().next()?.into_iter().next()? {
      Cell::Text(text) => text,
      Cell::Blob(bytes) => String::from_utf8(bytes).ok()?,
      _ => return None,
   };
   let message = Value::parse(&text)?;
   message.get("pinned").and_then(|value| value.boolean())
}

struct PinIcon;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [gateway],
   description: "Shows a pin icon beside messages that are pinned in a channel",
   version: "0.1.0",
   author: "OpenCode, port of Vencord PinIcon",
   badge: "Ported",
)]
impl Plugin for PinIcon {
   async fn init() -> Result<(), String> {
      let decorator = decorate(Hook::Pin.into(), Decoration::MessageContent.name(), 0)
         .map_err(|err| err.name().to_owned())?;
      DECORATOR.set(Some(decorator));
      Ok(())
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let known = PINNED.with_borrow(|pinned| pinned.get(&id).copied());
      let Some(pinned) = known else {
         let first = PENDING.with_borrow_mut(|pending| pending.insert(id));
         if first {
            defer(Hook::Pin.into(), id);
         }
         return None;
      };
      if !pinned {
         return None;
      }
      Some(Rendered {
         pieces: vec![Piece {
            text:  String::new(),
            color: None,
            icons: vec![Glyph {
               art:   GlyphArt::Svg(PIN.to_owned()),
               color: Some(MUTED),
               uri:   None,
            }],
         }],
         tint:   None,
      })
   }

   async fn deferred(_tag: Hook, id: u64) {
      let pinned = read_pinned(id).await.unwrap_or(false);
      PINNED.with_borrow_mut(|known| known.insert(id, pinned));
      PENDING.with_borrow_mut(|pending| pending.remove(&id));
      DECORATOR.with_borrow(|decorator| {
         if let Some(decorator) = decorator {
            decorator.invalidate(Some(id));
         }
      });
   }
}
