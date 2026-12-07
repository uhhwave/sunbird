use std::{
   cell::RefCell,
   collections::BTreeMap,
};

use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   json::Value,
   ui::{
      Align,
      CardContainer,
      CardItem,
      CardLeaf,
      CardStyle,
      Image as UiImage,
      MessageCard,
      Space,
      Stack,
      Text as UiText,
      TextStyle,
      add_message_card,
   },
};
use sunbird_sdk::Event;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Card,
}

/// How many links in one message become cards.
const MAX_LINKS: usize = 3;
/// How much of the linked message's text a card carries.
const BODY_MAX: usize = 500;
/// The default widest a preview picture draws, in pixels.
const IMAGE_MAX_WIDTH: u32 = 96;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "scale",
      title = "Card size",
      description = "Scales link cards and their pictures, from 0.4 to 2",
      default = 1.0
   )]
   scale: f64,
}

fn scale() -> f64 {
   Options::load().scale.clamp(0.4, 2.0)
}

/// A Discord message link found in `text`: its guild, channel, message
/// and the text as written.
struct Link {
   guild:   Option<u64>,
   channel: u64,
   message: u64,
}

fn links(text: &str) -> Vec<Link> {
   let mut found = Vec::new();
   for (at, _) in text.match_indices("discord.com/channels/") {
      found.extend(parse_link(&text[at..]));
   }
   for (at, _) in text.match_indices("discordapp.com/channels/") {
      found.extend(parse_link(&text[at..]));
   }
   found.sort_by_key(|link| link.message);
   found.dedup_by(|a, b| a.message == b.message && a.channel == b.channel);
   found.truncate(MAX_LINKS);
   found
}

fn parse_link(text: &str) -> Option<Link> {
   let written: String = text
      .chars()
      .take_while(|char| !char.is_whitespace() && *char != '<')
      .collect();
   let mut parts = written.split('/');
   // host, channels, guild, channel, message
   let _host = parts.next()?;
   if parts.next()? != "channels" {
      return None;
   }
   let guild = parts.next()?.parse().ok();
   let channel: u64 = parts.next()?.parse().ok()?;
   let message: u64 = parts.next()?.parse().ok()?;
   Some(Link {
      guild,
      channel,
      message,
   })
}

fn truncate(text: &str, limit: usize) -> String {
   if text.chars().count() <= limit {
      return text.to_owned();
   }
   let mut cut = text.chars().take(limit).collect::<String>();
   cut.push('…');
   cut
}

fn text_of(value: &Value, key: &str) -> Option<String> {
   value.get(key).and_then(|field| field.text())
}

fn avatar_url(author: &Value) -> Option<String> {
   let id = author.get("id")?.unsigned()?;
   match text_of(author, "avatar") {
      Some(hash) if !hash.is_empty() => {
         let extension = if hash.starts_with("a_") { "gif" } else { "png" };
         Some(format!(
            "https://cdn.discordapp.com/avatars/{id}/{hash}.{extension}?size=128"
         ))
      },
      _ => Some(format!(
         "https://cdn.discordapp.com/embed/avatars/{}.png",
         (id >> 22) % 6
      )),
   }
}

/// The first picture `message` carries: its URL and measured size.
fn first_image(message: &Value) -> Option<(String, u32, u32)> {
   fn sized(media: &Value) -> Option<(String, u32, u32)> {
      let url = text_of(media, "proxy_url")
         .filter(|url| !url.is_empty())
         .or_else(|| text_of(media, "url"))?;
      let width = u32::try_from(media.get("width")?.unsigned()?).ok()?;
      let height = u32::try_from(media.get("height")?.unsigned()?).ok()?;
      (width > 0 && height > 0).then_some((url, width, height))
   }
   for attachment in message.get("attachments").map_or_else(Vec::new, |list| list.items()) {
      if let Some(found) = sized(&attachment) {
         return Some(found);
      }
   }
   for embed in message.get("embeds").map_or_else(Vec::new, |list| list.items()) {
      for key in ["image", "thumbnail"] {
         if let Some(found) = embed.get(key).and_then(|media| sized(&media)) {
            return Some(found);
         }
      }
   }
   None
}

/// The linked channel's name from the channel cache, for the card header.
async fn channel_name(link: &Link) -> Option<String> {
   let guild = link.guild?;
   let key = format!("{:020}:{:020}", guild, link.channel);
   let rows = sunbird::plugin::stores::sql(
      "SELECT CAST(v AS TEXT) AS v FROM channels WHERE k = ?".to_owned(),
      vec![key],
   )
   .await
   .ok()?;
   let text = match rows.rows.first()?.first()? {
      sunbird::plugin::stores::Cell::Text(text) => text.clone(),
      sunbird::plugin::stores::Cell::Blob(bytes) => String::from_utf8(bytes.clone()).ok()?,
      _ => return None,
   };
   Value::parse(&text)?.get("name")?.text()
}

fn plain() -> CardStyle {
   CardStyle {
      padding: 0,
      background: None,
      border_color: None,
      border_width: 0,
      radius: 0,
      max_width: None,
      gradient_from: None,
      gradient_to: None,
   }
}

fn container(gap: Space, align: Align, style: CardStyle) -> CardContainer {
   CardContainer {
      stack: Stack {
         gap,
         align,
         wrap: false,
      },
      style,
   }
}

/// The card's own chrome: a light translucent gradient wash with a pale
/// edge, fading top to bottom like frosted acrylic.
fn card_style(scale: f64) -> CardStyle {
   CardStyle {
      padding: (6.0 * scale).round() as u32,
      background: None,
      border_color: Some(0x33FF_FFFF),
      border_width: 1,
      radius: 10,
      max_width: Some((128.0 * scale).round() as u32),
      gradient_from: Some(0x33FF_FFFF),
      gradient_to: Some(0x14FF_FFFF),
   }
}

/// The card for `target`: author and channel up top, their text, then
/// their picture, as a flat pre-order item list.
fn card_for(target: &Value, channel: Option<&str>, scale: f64) -> Option<Vec<CardItem>> {
   let author = target.get("author");
   let name = author
      .as_ref()
      .and_then(|author| text_of(author, "global_name").filter(|name| !name.is_empty()))
      .or_else(|| author.as_ref().and_then(|author| text_of(author, "username")))
      .unwrap_or_else(|| "Unknown".to_owned());
   let image = first_image(target);
   let body = text_of(target, "content").unwrap_or_default();
   if body.trim().is_empty() && image.is_none() {
      return None;
   }
   let mut items = vec![CardItem {
      depth: 0,
      node: CardLeaf::Column(container(Space::Xs, Align::Start, card_style(scale))),
   }];
   items.push(CardItem {
      depth: 1,
      node: CardLeaf::Row(container(Space::Xs, Align::Center, plain())),
   });
   if let Some(avatar) = author.as_ref().and_then(avatar_url) {
      items.push(CardItem {
         depth: 2,
         node: CardLeaf::Image(UiImage {
            url: avatar,
            width: 28,
            height: 28,
         }),
      });
   }
   items.push(CardItem {
      depth: 2,
      node: CardLeaf::Column(container(Space::Xs, Align::Start, plain())),
   });
   items.push(CardItem {
      depth: 3,
      node: CardLeaf::Text(UiText {
         value: name,
         style: TextStyle::Heading,
         color: None,
      }),
   });
   if let Some(channel) = channel {
      items.push(CardItem {
         depth: 3,
         node: CardLeaf::Text(UiText {
            value: format!("#{channel}"),
            style: TextStyle::Muted,
            color: None,
         }),
      });
   }
   for line in truncate(body.trim(), BODY_MAX).lines() {
      items.push(CardItem {
         depth: 1,
         node: CardLeaf::Text(UiText {
            value: line.to_owned(),
            style: TextStyle::Body,
            color: None,
         }),
      });
   }
   if let Some((url, width, height)) = image {
      let cap = (f64::from(IMAGE_MAX_WIDTH) * scale).round() as u32;
      let (width, height) = if width > cap {
         (
            cap,
            (u64::from(height) * u64::from(cap) / u64::from(width)) as u32,
         )
      } else {
         (width, height)
      };
      items.push(CardItem {
         depth: 1,
         node: CardLeaf::Image(UiImage { url, width, height }),
      });
   }
   Some(items)
}

thread_local! {
   static SUBSCRIPTIONS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
   static CARD: RefCell<Option<MessageCard>> = const { RefCell::new(None) };
   /// Cards by the id of the message carrying the link.
   static CARDS: RefCell<BTreeMap<u64, Vec<CardItem>>> = const { RefCell::new(BTreeMap::new()) };
}

struct MessageLinkEmbeds;

/// Pasted Discord message links gain a custom card previewing the linked
/// message, drawn under the posting message. Targets are fetched through
/// the channel list around the message id because the single-message
/// endpoint is bot-only.
#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [gateway, rewrite, discord_read],
   description: "Draws linked Discord messages as cards under the posting message",
   version: "0.1.0",
   author: "uhhwave, port of Equicord MessageLinkEmbeds",
   badge: "Port",
)]
impl Plugin for MessageLinkEmbeds {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild: None,
         author: None,
      };
      let subscriptions = vec![
         subscribe(Hook::Card.into(), Event::MessageCreate.name(), all)
            .map_err(|err| format!("{err:?}"))?,
         subscribe(Hook::Card.into(), Event::MessageUpdate.name(), all)
            .map_err(|err| format!("{err:?}"))?,
      ];
      SUBSCRIPTIONS.set(subscriptions);
      match add_message_card(Hook::Card.into(), "below") {
         Ok(card) => CARD.set(Some(card)),
         Err(err) => {
            return Err(format!("message cards unavailable: {err:?}"));
         },
      }
      Ok(())
   }

   fn render_card(_tag: Hook, id: u64) -> Option<Vec<CardItem>> {
      CARDS.with_borrow(|cards| cards.get(&id).cloned())
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      let json = payload.json();
      let (Some(content), Some(id)) = (
         text_of(&json, "content"),
         json.get("id").and_then(|id| id.unsigned()),
      ) else {
         return;
      };
      if !content.contains("channels/") {
         return;
      }
      let mut cards: Vec<Vec<CardItem>> = Vec::new();
      for link in links(&content) {
         if link.message == id {
            continue;
         }
         let path = format!(
            "/channels/{}/messages?limit=1&around={}",
            link.channel, link.message
         );
         let Ok(response) = sunbird::plugin::discord::get(path).await else {
            continue;
         };
         if !(200..300).contains(&response.status) {
            continue;
         }
         let Some(page) = Value::parse(&response.body) else {
            continue;
         };
         let Some(target) = page
            .items()
            .into_iter()
            .find(|item| item.get("id").and_then(|id| id.unsigned()) == Some(link.message))
         else {
            continue;
         };
         let channel_name = channel_name(&link).await;
         if let Some(card) = card_for(&target, channel_name.as_deref(), scale()) {
            cards.push(card);
         }
      }
      if cards.is_empty() {
         return;
      }
      // Sibling cards stack under one root column, divided between them.
      let mut items = vec![CardItem {
         depth: 0,
         node: CardLeaf::Column(container(Space::Xs, Align::Start, card_style(scale()))),
      }];
      for (index, card) in cards.into_iter().enumerate() {
         if index > 0 {
            items.push(CardItem {
               depth: 1,
               node: CardLeaf::Divider,
            });
         }
         items.extend(card.into_iter().map(|mut item| {
            item.depth += 1;
            item
         }));
      }
      CARDS.with_borrow_mut(|cards| {
         if cards.len() >= 1024 {
            cards.clear();
         }
         cards.insert(id, items);
      });
      CARD.with_borrow(|card| {
         if let Some(card) = card.as_ref() {
            card.invalidate(Some(id));
         }
      });
   }
}
