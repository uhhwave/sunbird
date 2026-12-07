//! A live playground for customizing messages: any message containing
//! the word `cardplayground` gets a content tint and badge, a card above
//! it, and sample cards under it, all rebuilt from this plugin's settings
//! whenever they change. Send yourself a test message with the trigger
//! word, stir the settings, and watch every surface restyle.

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
      Decorator,
      Image as UiImage,
      MessageCard,
      Piece,
      Rendered,
      Space,
      Stack,
      Text as UiText,
      TextStyle,
      add_message_card,
      decorate,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Card,
   Above,
   Tint,
}

/// The word that turns one of your own messages into a sample.
const TRIGGER: &str = "cardplayground";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "scale",
      title = "Card size",
      description = "Scales sample cards and their pictures, from 0.4 to 2",
      default = 1.0
   )]
   scale: f64,
   #[setting(
      key = "width",
      title = "Card width",
      description = "Widest a card draws in pixels, before the size scale",
      default = 128.0
   )]
   width: f64,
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
      key = "borderColor",
      title = "Border color",
      description = "ARGB hex for the card border. RRGGBB also works",
      default = "33FFFFFF"
   )]
   border_color: String,
   #[setting(
      key = "gradientFrom",
      title = "Gradient top color",
      description = "ARGB hex for the start of the card gradient. Empty uses a plain translucent fill",
      default = "33FFFFFF"
   )]
   gradient_from: String,
   #[setting(
      key = "gradientTo",
      title = "Gradient bottom color",
      description = "ARGB hex for the end of the card gradient. Empty uses a plain translucent fill",
      default = "14FFFFFF"
   )]
   gradient_to: String,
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
      description = "Widest the sample picture draws in pixels, before the size scale",
      default = 96.0
   )]
   thumb_size: f64,
   #[setting(
      key = "authorColor",
      title = "Author color",
      description = "ARGB hex for the sample author name. Empty keeps the theme color",
      default = ""
   )]
   author_color: String,
   #[setting(
      key = "bodyColor",
      title = "Body text color",
      description = "ARGB hex for the sample text. Empty keeps the theme color",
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
   #[setting(
      key = "authorName",
      title = "Sample author",
      description = "The name the sample cards show",
      default = "wave"
   )]
   author_name: String,
   #[setting(
      key = "sampleText",
      title = "Sample text",
      description = "The lines the sample cards show",
      default = "cardplayground sample text\nsecond line shows wrapping and newlines",
      multiline
   )]
   sample_text: String,
   #[setting(
      key = "imageUrl",
      title = "Sample picture URL",
      description = "The picture the sample cards show. Empty draws text only",
      default = "https://picsum.photos/240/160"
   )]
   image_url: String,
   #[setting(
      key = "tintColor",
      title = "Content tint color",
      description = "ARGB hex the host paints a trigger message's own text in. Empty keeps the theme colors",
      default = ""
   )]
   tint_color: String,
   #[setting(
      key = "badgeText",
      title = "Content badge",
      description = "Extra text the decoration appends to a trigger message. Empty draws none",
      default = " · playground"
   )]
   badge_text: String,
   #[setting(
      key = "badgeColor",
      title = "Badge color",
      description = "ARGB hex for the content badge. Empty keeps the theme color",
      default = ""
   )]
   badge_color: String,
}

fn scale() -> f64 {
   Options::load().scale.clamp(0.4, 2.0)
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

fn card_style(options: &Options, scale: f64) -> CardStyle {
   let (from, to) = (opt_argb(&options.gradient_from), opt_argb(&options.gradient_to));
   CardStyle {
      padding: (options.padding * scale).round() as u32,
      background: if from.is_none() && to.is_none() {
         Some(0x24FF_FFFF)
      } else {
         None
      },
      border_color: opt_argb(&options.border_color),
      border_width: options.border_width.round() as u32,
      radius: (options.radius * scale).round() as u32,
      max_width: Some((options.width * scale).round() as u32),
      gradient_from: from,
      gradient_to: to,
      gradient_angle: options.gradient_angle as f32,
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

fn text_item(depth: u32, value: String, style: TextStyle, color: Option<u32>) -> CardItem {
   CardItem {
      depth,
      node: CardLeaf::Text(UiText { value, style, color }),
   }
}

/// The compact sample: author and channel on one line, text beside a
/// small thumbnail.
fn automod_sample(options: &Options, scale: f64) -> Vec<CardItem> {
   let mut items = vec![CardItem {
      depth: 0,
      node: CardLeaf::Column(container(
         Space::Xs,
         Align::Start,
         card_style(options, scale),
      )),
   }];
   items.push(CardItem {
      depth: 1,
      node: CardLeaf::Row(container(Space::Xs, Align::Center, plain())),
   });
   let avatar = (20.0 * scale).round() as u32;
   items.push(CardItem {
      depth: 2,
      node: CardLeaf::Image(UiImage {
         url: "https://cdn.discordapp.com/embed/avatars/0.png".to_owned(),
         width: avatar,
         height: avatar,
      }),
   });
   items.push(CardItem {
      depth: 2,
      node: CardLeaf::Column(container(Space::Xs, Align::Start, plain())),
   });
   items.push(text_item(
      3,
      options.author_name.clone(),
      TextStyle::Heading,
      opt_argb(&options.author_color),
   ));
   items.push(text_item(
      3,
      "#general · 21:15".to_owned(),
      TextStyle::Muted,
      opt_argb(&options.muted_color),
   ));
   items.push(CardItem {
      depth: 1,
      node: CardLeaf::Row(container(Space::Xs, Align::Start, plain())),
   });
   let body = options.sample_text.replace('\n', " ");
   if !body.trim().is_empty() {
      items.push(text_item(
         2,
         body,
         TextStyle::Body,
         opt_argb(&options.body_color),
      ));
   }
   if !options.image_url.trim().is_empty() {
      let cap = (options.thumb_size * scale * 0.5).round() as u32;
      let (width, height) = fitted(240, 160, cap);
      items.push(CardItem {
         depth: 2,
         node: CardLeaf::Image(UiImage {
            url: options.image_url.clone(),
            width,
            height,
         }),
      });
   }
   items
}

/// The full sample: author and channel up top, text, then the picture.
fn rich_sample(options: &Options, scale: f64) -> Vec<CardItem> {
   let mut items = vec![CardItem {
      depth: 0,
      node: CardLeaf::Column(container(
         Space::Xs,
         Align::Start,
         card_style(options, scale),
      )),
   }];
   items.push(CardItem {
      depth: 1,
      node: CardLeaf::Row(container(Space::Xs, Align::Center, plain())),
   });
   items.push(CardItem {
      depth: 2,
      node: CardLeaf::Image(UiImage {
         url: "https://cdn.discordapp.com/embed/avatars/0.png".to_owned(),
         width: 28,
         height: 28,
      }),
   });
   items.push(CardItem {
      depth: 2,
      node: CardLeaf::Column(container(Space::Xs, Align::Start, plain())),
   });
   items.push(text_item(
      3,
      options.author_name.clone(),
      TextStyle::Heading,
      opt_argb(&options.author_color),
   ));
   items.push(text_item(
      3,
      "#general".to_owned(),
      TextStyle::Muted,
      opt_argb(&options.muted_color),
   ));
   for line in options.sample_text.lines() {
      items.push(text_item(
         1,
         line.to_owned(),
         TextStyle::Body,
         opt_argb(&options.body_color),
      ));
   }
   if !options.image_url.trim().is_empty() {
      let cap = (options.thumb_size * scale).round() as u32;
      let (width, height) = fitted(240, 160, cap);
      items.push(CardItem {
         depth: 1,
         node: CardLeaf::Image(UiImage {
            url: options.image_url.clone(),
            width,
            height,
         }),
      });
   }
   items
}

/// The above-message sample: one banner line over the content.
fn above_sample(options: &Options, scale: f64) -> Vec<CardItem> {
   vec![
      CardItem {
         depth: 0,
         node: CardLeaf::Column(container(
            Space::Xs,
            Align::Start,
            card_style(options, scale),
         )),
      },
      CardItem {
         depth: 1,
         node: CardLeaf::Row(container(Space::Xs, Align::Center, plain())),
      },
      CardItem {
         depth: 2,
         node: CardLeaf::Text(UiText {
            value: options.author_name.clone(),
            style: TextStyle::Heading,
            color: opt_argb(&options.author_color),
         }),
      },
      CardItem {
         depth: 2,
         node: CardLeaf::Text(UiText {
            value: "above card".to_owned(),
            style: TextStyle::Muted,
            color: opt_argb(&options.muted_color),
         }),
      },
   ]
}

/// Both samples stacked under one root column, divided between them.
fn sample_cards() -> Vec<CardItem> {
   let options = Options::load();
   let scale = scale();
   let mut items = vec![CardItem {
      depth: 0,
      node: CardLeaf::Column(container(
         Space::Xs,
         Align::Start,
         card_style(&options, scale),
      )),
   }];
   for (index, card) in [automod_sample(&options, scale), rich_sample(&options, scale)]
      .into_iter()
      .enumerate()
   {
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
   items
}

thread_local! {
   static SUBSCRIPTIONS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
   static CARD: RefCell<Option<MessageCard>> = const { RefCell::new(None) };
   static ABOVE: RefCell<Option<MessageCard>> = const { RefCell::new(None) };
   static TINTER: RefCell<Option<Decorator>> = const { RefCell::new(None) };
   /// Sample cards by the id of the message carrying the trigger word.
   static SAMPLES: RefCell<BTreeMap<u64, Vec<CardItem>>> = const { RefCell::new(BTreeMap::new()) };
   static ABOVES: RefCell<BTreeMap<u64, Vec<CardItem>>> = const { RefCell::new(BTreeMap::new()) };
}

fn redraw(id: u64) {
   invalidate(id);
   ABOVE.with_borrow(|card| {
      if let Some(card) = card.as_ref() {
         card.invalidate(Some(id));
      }
   });
   TINTER.with_borrow(|decorator| {
      if let Some(decorator) = decorator.as_ref() {
         decorator.invalidate(Some(id));
      }
   });
}

fn store_sample(id: u64) {
   let options = Options::load();
   let scale = scale();
   SAMPLES.with_borrow_mut(|samples| {
      if samples.len() >= 64 {
         samples.clear();
      }
      samples.insert(id, sample_cards());
   });
   ABOVES.with_borrow_mut(|samples| {
      samples.insert(id, above_sample(&options, scale));
   });
   redraw(id);
}

/// Draws samples under trigger messages already in the local store, so a
/// reload keeps the playground where you left it.
async fn backfill() {
   let Ok(rows) = sunbird::plugin::stores::sql(
      "SELECT CAST(v AS TEXT) AS v FROM messages ORDER BY k DESC LIMIT 2000".to_owned(),
      Vec::new(),
   )
   .await
   else {
      return;
   };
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
      if !text.contains(TRIGGER) {
         continue;
      }
      let Some(json) = Value::parse(&text) else {
         continue;
      };
      let (Some(content), Some(id)) = (
         json.get("content").and_then(|content| content.text()),
         json.get("id").and_then(|id| id.unsigned()),
      ) else {
         continue;
      };
      if !content.contains(TRIGGER) {
         continue;
      }
      store_sample(id);
   }
}

fn invalidate(id: u64) {
   CARD.with_borrow(|card| {
      if let Some(card) = card.as_ref() {
         card.invalidate(Some(id));
      }
   });
}

struct CardPlayground;

/// Send a message containing `cardplayground` (to yourself, anywhere) and
/// the sample cards draw under it. Every setting rebuilds them live.
#[sunbird_sdk::plugin(
   platform: "desktop",
   tags: Hook,
   settings: Options,
   grants: [gateway],
   description: "Live playground for customizing messages: send yourself a message containing cardplayground",
   version: "0.1.0",
   author: "uhhwave"
)]
impl Plugin for CardPlayground {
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
      match add_message_card(Hook::Above.into(), "above") {
         Ok(card) => ABOVE.set(Some(card)),
         Err(err) => {
            return Err(format!("message cards unavailable: {err:?}"));
         },
      }
      match decorate(Hook::Tint.into(), Decoration::MessageContent.name(), 0) {
         Ok(decorator) => TINTER.set(Some(decorator)),
         Err(err) => {
            return Err(format!("message decoration unavailable: {err:?}"));
         },
      }
      backfill().await;
      Ok(())
   }

   fn render_card(tag: Hook, id: u64) -> Option<Vec<CardItem>> {
      match tag {
         Hook::Above => ABOVES.with_borrow(|samples| samples.get(&id).cloned()),
         _ => SAMPLES.with_borrow(|samples| samples.get(&id).cloned()),
      }
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      if !SAMPLES.with_borrow(|samples| samples.contains_key(&id)) {
         return None;
      }
      let options = Options::load();
      let pieces = if options.badge_text.trim().is_empty() {
         Vec::new()
      } else {
         vec![Piece {
            text: options.badge_text.clone(),
            color: opt_argb(&options.badge_color),
            icons: Vec::new(),
         }]
      };
      let tint = opt_argb(&options.tint_color);
      if pieces.is_empty() && tint.is_none() {
         None
      } else {
         Some(Rendered { pieces, tint })
      }
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      let ids: Vec<u64> = SAMPLES.with_borrow(|samples| samples.keys().copied().collect());
      for id in ids {
         store_sample(id);
      }
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      let json = payload.json();
      let (Some(content), Some(id)) = (
         json.get("content").and_then(|content| content.text()),
         json.get("id").and_then(|id| id.unsigned()),
      ) else {
         return;
      };
      if !content.contains(TRIGGER) {
         return;
      }
      store_sample(id);
   }
}
