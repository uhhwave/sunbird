//! `ui.add-message-card`: cards wasm plugins draw under a message's
//! content, asked for per message by the platforms' drawing workers.

use std::sync::{
   Mutex,
   Weak,
   atomic::{
      AtomicU64,
      Ordering,
   },
};

use wasmtime::component::Resource;

use crate::{
   CardNode,
   CardPlacement,
   CardStyle,
   TextStyle,
   WasmCard,
   wasm::{
      Guest,
      bindings::sunbird::plugin::ui,
      imports::{
         next_id,
         refusal,
      },
      lock,
      session::Session,
   },
};

struct Registration {
   card:    WasmCard,
   session: Weak<Session>,
   tag:     u32,
}

static REGISTRATIONS: Mutex<Vec<Registration>> = Mutex::new(Vec::new());
static COUNT: AtomicU64 = AtomicU64::new(0);

/// A plugin's message card registration, which it takes down when dropped.
pub struct MessageCard(WasmCard);

impl Drop for MessageCard {
   fn drop(&mut self) {
      lock(&REGISTRATIONS).retain(|registration| registration.card.id != self.0.id);
      COUNT.fetch_sub(1, Ordering::AcqRel);
      if let Some(platform) = crate::platform() {
         platform.card_removed(&self.0);
      }
   }
}

impl Guest {
   pub(crate) fn add_card(
      &mut self,
      tag: u32,
      placement: CardPlacement,
   ) -> Result<Resource<MessageCard>, ui::UiError> {
      let card = WasmCard {
         id: next_id(),
         plugin: self.plugin.name.clone(),
         placement,
      };
      if let Some(platform) = crate::platform() {
         platform.card_added(&card).map_err(refusal)?;
      }
      let resource = self
         .table
         .push(MessageCard(card.clone()))
         .map_err(|_| ui::UiError::Failed)?;
      COUNT.fetch_add(1, Ordering::AcqRel);
      lock(&REGISTRATIONS).push(Registration {
         session: self.session.clone(),
         tag,
         card,
      });
      Ok(resource)
   }
}

impl ui::HostMessageCard for Guest {
   fn invalidate(&mut self, card: Resource<MessageCard>, id: Option<u64>) {
      if let Ok(card) = self.table.get(&card)
         && let Some(platform) = crate::platform()
      {
         platform.recard(&card.0, id);
      }
   }

   fn drop(&mut self, card: Resource<MessageCard>) -> wasmtime::Result<()> {
      self.table.delete(card)?;
      Ok(())
   }
}

/// Whether any plugin currently draws message cards.
#[must_use]
pub fn active() -> bool {
   COUNT.load(Ordering::Acquire) > 0
}

/// What each registered card draws for message `id`, in registration order.
#[must_use]
#[expect(
   clippy::needless_collect,
   reason = "plugins may register or drop cards, so the lock goes before calling them"
)]
pub fn render(id: u64) -> Vec<(CardPlacement, CardNode)> {
   let cards = lock(&REGISTRATIONS)
      .iter()
      .map(|registration| {
         (
            registration.session.clone(),
            registration.tag,
            registration.card.placement,
         )
      })
      .collect::<Vec<_>>();
   cards
      .into_iter()
      .filter_map(|(session, tag, placement)| {
         let drawn = session.upgrade()?.blocking(async |accessor, exports| {
            match exports.cards.as_ref() {
               Some(handler) => handler.call_render_card(accessor, tag, id).await,
               None => Ok(None),
            }
         })??;
         convert(&drawn).map(|node| (placement, node))
      })
      .collect()
}

/// Rebuilds the tree a flat pre-order item list describes, or `None` when
/// the depths do not form one root.
fn convert(items: &[ui::CardItem]) -> Option<CardNode> {
   fn build(items: &[ui::CardItem], at: &mut usize, depth: u32) -> Option<CardNode> {
      let item = items.get(*at)?;
      if item.depth != depth {
         return None;
      }
      *at += 1;
      match &item.node {
         ui::CardLeaf::Row(container) | ui::CardLeaf::Column(container) => {
            let row = matches!(item.node, ui::CardLeaf::Row(_));
            let style = CardStyle {
               padding:      container.style.padding,
               background:   container.style.background,
               border_color: container.style.border_color,
               border_width: container.style.border_width,
               radius:       container.style.radius,
               max_width:    container.style.max_width,
               gradient:     match (container.style.gradient_from, container.style.gradient_to) {
                  (Some(from), Some(to)) => Some((from, to)),
                  _ => None,
               },
               gradient_angle: container.style.gradient_angle,
            };
            let mut children = Vec::new();
            while items.get(*at).is_some_and(|next| next.depth > depth) {
               children.push(build(items, at, depth + 1)?);
            }
            if row {
               Some(CardNode::Row {
                  gap:      container.stack.gap.into(),
                  align:    container.stack.align.into(),
                  wrap:     container.stack.wrap,
                  style,
                  children,
               })
            } else {
               Some(CardNode::Column {
                  gap:      container.stack.gap.into(),
                  align:    container.stack.align.into(),
                  style,
                  children,
               })
            }
         },
         ui::CardLeaf::Text(text) => Some(CardNode::Text {
            text:  text.value.clone(),
            style: match text.style {
               ui::TextStyle::Body => TextStyle::Body,
               ui::TextStyle::Muted => TextStyle::Muted,
               ui::TextStyle::Heading => TextStyle::Heading,
               ui::TextStyle::Label => TextStyle::Label,
               ui::TextStyle::Code => TextStyle::Code { highlight: false },
            },
            color: text.color,
         }),
         ui::CardLeaf::Image(image) => {
            (image.width > 0 && image.height > 0).then_some(CardNode::Image {
               url:    image.url.clone(),
               width:  image.width,
               height: image.height,
            })
         },
         ui::CardLeaf::Divider => Some(CardNode::Divider),
      }
   }
   let mut at = 0;
   let root = build(items, &mut at, 0)?;
   (at == items.len()).then_some(root)
}
