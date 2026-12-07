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
   log::{
      Level,
      write,
   },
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

/// How a linked message draws: the compact automod embed, or the full
/// rich card.
#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum CardKind {
   #[choice(value = "automod", label = "Automod (compact)")]
   Automod,
   #[choice(value = "rich", label = "Rich card")]
   Rich,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "style",
      title = "Preview style",
      description = "Compact automod embeds, or the full rich card with the picture below",
      default = CardKind::Automod
   )]
   style: CardKind,
   #[setting(
      key = "scale",
      title = "Card size",
      description = "Scales link cards and their pictures, from 0.4 to 2",
      default = 1.0
   )]
   scale: f64,
   #[setting(
      key = "gradientFrom",
      title = "Gradient top color",
      description = "ARGB hex for the top of the card gradient, RRGGBB also works",
      default = "33FFFFFF"
   )]
   gradient_from: String,
   #[setting(
      key = "gradientTo",
      title = "Gradient bottom color",
      description = "ARGB hex for the bottom of the card gradient, RRGGBB also works",
      default = "14FFFFFF"
   )]
   gradient_to: String,
   #[setting(
      key = "borderColor",
      title = "Border color",
      description = "ARGB hex for the card border, RRGGBB also works",
      default = "33FFFFFF"
   )]
   border_color: String,
   #[setting(
      key = "radius",
      title = "Corner radius",
      description = "Card corner radius in pixels, before the size scale",
      default = 10.0
   )]
   radius: f64,
   #[setting(
      key = "padding",
      title = "Padding",
      description = "Card inner padding in pixels, before the size scale",
      default = 6.0
   )]
   padding: f64,
   #[setting(
      key = "borderWidth",
      title = "Border width",
      description = "Card border width in pixels",
      default = 1.0
   )]
   border_width: f64,
   #[setting(
      key = "width",
      title = "Card width",
      description = "Widest a card draws in pixels, before the size scale",
      default = 128.0
   )]
   width: f64,
   #[setting(
      key = "gradientAngle",
      title = "Gradient angle",
      description = "Gradient direction in degrees: 90 is top to bottom, 0 is left to right",
      default = 90.0
   )]
   gradient_angle: f64,
   #[setting(
      key = "thumbSize",
      title = "Picture size",
      description = "Widest a preview picture draws in pixels, before the size scale",
      default = 96.0
   )]
   thumb_size: f64,
   #[setting(
      key = "bodyChars",
      title = "Text length",
      description = "How much of the linked message text a card carries",
      default = 500.0
   )]
   body_chars: f64,
   #[setting(
      key = "authorColor",
      title = "Author color",
      description = "ARGB hex for the linked author name. Empty keeps the theme color",
      default = ""
   )]
   author_color: String,
   #[setting(
      key = "bodyColor",
      title = "Body text color",
      description = "ARGB hex for the linked message text. Empty keeps the theme color",
      default = ""
   )]
   body_color: String,
   #[setting(
      key = "mutedColor",
      title = "Muted text color",
      description = "ARGB hex for the channel and time line. Empty keeps the theme color",
      default = ""
   )]
   muted_color: String,
}

/// Parses an optional ARGB hex setting: empty or unparsable means none.
fn opt_argb(text: &str) -> Option<u32> {
   let text = text.trim().trim_start_matches('#');
   if text.is_empty() {
      return None;
   }
   u32::from_str_radix(text, 16).ok().map(|value| {
      if text.len() == 6 {
         value | 0xFF00_0000
      } else {
         value
      }
   })
}

/// Parses an ARGB hex setting, falling back when it does not parse.
fn argb(text: &str, fallback: u32) -> u32 {
   let text = text.trim().trim_start_matches('#');
   u32::from_str_radix(text, 16).map_or(fallback, |value| {
      if text.len() == 6 {
         value | 0xFF00_0000
      } else {
         value
      }
   })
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

/// The linked message's clock time, read out of its ISO timestamp.
fn clock_of(message: &Value) -> String {
   text_of(message, "timestamp")
      .and_then(|stamp| stamp.get(11..16).map(ToOwned::to_owned))
      .unwrap_or_default()
}

/// What a contentless linked message carries, in Equicord's wording.
fn no_content(message: &Value) -> String {
   let attachments = message.get("attachments").map_or(0, |list| list.items().len());
   let embeds = message.get("embeds").map_or(0, |list| list.items().len());
   match (attachments, embeds) {
      (0, 0) => String::new(),
      (count, 0) => format!("[no content, {count} attachment{}]", if count == 1 { "" } else { "s" }),
      (0, count) => format!("[no content, {count} embed{}]", if count == 1 { "" } else { "s" }),
      (a, e) => format!(
         "[no content, {a} attachment{} and {e} embed{}]",
         if a == 1 { "" } else { "s" },
         if e == 1 { "" } else { "s" },
      ),
   }
}

/// `width` by `height` fitted inside a `cap` square, aspect kept.
fn fitted(width: u32, height: u32, cap: u32) -> (u32, u32) {
   if width <= cap && height <= cap {
      return (width, height);
   }
   if width >= height {
      (cap, (u64::from(height) * u64::from(cap) / u64::from(width)) as u32)
   } else {
      ((u64::from(width) * u64::from(cap) / u64::from(height)) as u32, cap)
   }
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
      gradient_angle: 0.0,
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

/// The card's own chrome: a translucent gradient wash fading top to
/// bottom like frosted acrylic, in the configured colors.
fn card_style(scale: f64) -> CardStyle {
   let options = Options::load();
   CardStyle {
      padding: (options.padding * scale).round() as u32,
      background: None,
      border_color: Some(argb(&options.border_color, 0x33FF_FFFF)),
      border_width: options.border_width.round() as u32,
      radius: (options.radius * scale).round() as u32,
      max_width: Some((options.width * scale).round() as u32),
      gradient_from: Some(argb(&options.gradient_from, 0x33FF_FFFF)),
      gradient_to: Some(argb(&options.gradient_to, 0x14FF_FFFF)),
      gradient_angle: options.gradient_angle as f32,
   }
}

/// The compact automod embed for `target`: author and channel on one
/// line, their text beside a small thumbnail.
fn automod_card(
   name: &str,
   avatar: Option<String>,
   channel: Option<&str>,
   clock: &str,
   body: &str,
   image: Option<(String, u32, u32)>,
   scale: f64,
) -> Vec<CardItem> {
   let options = Options::load();
   let mut items = vec![CardItem {
      depth: 0,
      node: CardLeaf::Column(container(Space::Xs, Align::Start, card_style(scale))),
   }];
   items.push(CardItem {
      depth: 1,
      node: CardLeaf::Row(container(Space::Xs, Align::Center, plain())),
   });
   if let Some(avatar) = avatar {
      let size = (20.0 * scale).round() as u32;
      items.push(CardItem {
         depth: 2,
         node: CardLeaf::Image(UiImage {
            url: avatar,
            width: size,
            height: size,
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
         value: name.to_owned(),
         style: TextStyle::Heading,
         color: opt_argb(&options.author_color),
      }),
   });
   let mut sub = match channel {
      Some(channel) => format!("#{channel}"),
      None => "Message".to_owned(),
   };
   if !clock.is_empty() {
      sub.push_str(" · ");
      sub.push_str(clock);
   }
   items.push(CardItem {
      depth: 3,
      node: CardLeaf::Text(UiText {
         value: sub,
         style: TextStyle::Muted,
         color: opt_argb(&options.muted_color),
      }),
   });
   let limit = ((options.body_chars / 3.0) as usize).max(40);
   let text = truncate(&body.replace('\n', " "), limit);
   if !text.is_empty() || image.is_some() {
      items.push(CardItem {
         depth: 1,
         node: CardLeaf::Row(container(Space::Xs, Align::Start, plain())),
      });
      if !text.is_empty() {
         items.push(CardItem {
            depth: 2,
            node: CardLeaf::Text(UiText {
               value: text,
               style: TextStyle::Body,
               color: opt_argb(&options.body_color),
            }),
         });
      }
      if let Some((url, width, height)) = image {
         let cap = (options.thumb_size * scale * 0.5).round() as u32;
         let (width, height) = fitted(width, height, cap);
         items.push(CardItem {
            depth: 2,
            node: CardLeaf::Image(UiImage { url, width, height }),
         });
      }
   }
   items
}

/// The card for `target`: author and channel up top, their text, then
/// their picture, as a flat pre-order item list.
fn card_for(
   target: &Value,
   channel: Option<&str>,
   scale: f64,
   kind: CardKind,
) -> Option<Vec<CardItem>> {
   let author = target.get("author");
   let name = author
      .as_ref()
      .and_then(|author| text_of(author, "global_name").filter(|name| !name.is_empty()))
      .or_else(|| author.as_ref().and_then(|author| text_of(author, "username")))
      .unwrap_or_else(|| "Unknown".to_owned());
   let image = first_image(target);
   let mut body = text_of(target, "content").unwrap_or_default();
   if body.trim().is_empty() && image.is_none() {
      body = no_content(target);
   }
   if body.trim().is_empty() && image.is_none() {
      return None;
   }
   if kind == CardKind::Automod {
      let avatar = author.as_ref().and_then(avatar_url);
      let clock = clock_of(target);
      return Some(automod_card(
         &name,
         avatar,
         channel,
         &clock,
         body.trim(),
         image,
         scale,
      ));
   }
   let options = Options::load();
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
         color: opt_argb(&options.author_color),
      }),
   });
   if let Some(channel) = channel {
      items.push(CardItem {
         depth: 3,
         node: CardLeaf::Text(UiText {
            value: format!("#{channel}"),
            style: TextStyle::Muted,
            color: opt_argb(&options.muted_color),
         }),
      });
   }
   let limit = (options.body_chars as usize).max(1);
   for line in truncate(body.trim(), limit).lines() {
      items.push(CardItem {
         depth: 1,
         node: CardLeaf::Text(UiText {
            value: line.to_owned(),
            style: TextStyle::Body,
            color: opt_argb(&options.body_color),
         }),
      });
   }
   if let Some((url, width, height)) = image {
      let cap = (options.thumb_size * scale).round() as u32;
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

fn invalidate(id: u64) {
   CARD.with_borrow(|card| {
      if let Some(card) = card.as_ref() {
         card.invalidate(Some(id));
      }
   });
}

/// Fetches and draws a card for each link in `content`.
async fn build_cards(content: &str, own_id: u64) -> Vec<Vec<CardItem>> {
   let mut cards = Vec::new();
   for link in links(content) {
      if link.message == own_id {
         continue;
      }
      let path = format!(
         "/channels/{}/messages?limit=1&around={}",
         link.channel, link.message
      );
      let response = match sunbird::plugin::discord::get(path).await {
         Ok(response) if (200..300).contains(&response.status) => response,
         Ok(response) => {
            write(
               Level::Warn,
               &format!(
                  "message-link-embeds: fetch for {}/{} answered {}",
                  link.channel, link.message, response.status
               ),
            );
            continue;
         },
         Err(err) => {
            write(
               Level::Warn,
               &format!(
                  "message-link-embeds: fetch for {}/{} failed: {err:?}",
                  link.channel, link.message
               ),
            );
            continue;
         },
      };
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
      let options = Options::load();
      if let Some(card) = card_for(&target, channel_name.as_deref(), scale(), options.style) {
         cards.push(card);
      }
   }
   cards
}

/// Stacks `cards` under one root column, caches them for `id`, and asks the
/// host to redraw that message.
fn store_cards(id: u64, cards: Vec<Vec<CardItem>>) {
   let count = cards.len();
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
   write(
      Level::Info,
      &format!("message-link-embeds: drew {count} preview(s) for {id}"),
   );
   invalidate(id);
}

/// Draws previews for link messages already in the local store, so pasted
/// links preview when their channel opens instead of only for messages
/// arriving after this plugin loaded.
async fn backfill() {
   let Ok(rows) = sunbird::plugin::stores::sql(
      "SELECT CAST(v AS TEXT) AS v FROM messages ORDER BY k DESC LIMIT 2000".to_owned(),
      Vec::new(),
   )
   .await
   else {
      return;
   };
   let mut drawn = 0;
   for row in rows.rows {
      let Some(cell) = row.first() else {
         continue;
      };
      let text = match cell {
         sunbird::plugin::stores::Cell::Text(text) => text.clone(),
         sunbird::plugin::stores::Cell::Blob(bytes) => {
            String::from_utf8(bytes.clone()).unwrap_or_default()
         },
         _ => continue,
      };
      if !text.contains("channels/") {
         continue;
      }
      let Some(json) = Value::parse(&text) else {
         continue;
      };
      let (Some(content), Some(id)) = (
         text_of(&json, "content"),
         json.get("id").and_then(|id| id.unsigned()),
      ) else {
         continue;
      };
      if CARDS.with_borrow(|cards| cards.contains_key(&id)) {
         continue;
      }
      let cards = build_cards(&content, id).await;
      if !cards.is_empty() {
         store_cards(id, cards);
         drawn += 1;
      }
   }
   if drawn > 0 {
      write(
         Level::Info,
         &format!("message-link-embeds: backfilled {drawn} previews"),
      );
   }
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
      backfill().await;
      Ok(())
   }

   fn render_card(_tag: Hook, id: u64) -> Option<Vec<CardItem>> {
      CARDS.with_borrow(|cards| cards.get(&id).cloned())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      // Cached cards keep the style, scale, and colors they were fetched
      // with, so a change redraws every posting message from scratch.
      CARDS.with_borrow_mut(|cards| cards.clear());
      backfill().await;
      CARD.with_borrow(|card| {
         if let Some(card) = card.as_ref() {
            card.invalidate(None);
         }
      });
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
      let cards = build_cards(&content, id).await;
      if !cards.is_empty() {
         store_cards(id, cards);
      }
   }
}
