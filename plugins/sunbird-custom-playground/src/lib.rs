//! Sunbird Custom Playground: a live demo of every customizable surface.
//! Its settings page holds the card and decoration knobs, the composer
//! Playground button opens a page showing every UI element, and any
//! message containing the word `cardplayground` gets a content tint and
//! badge, a card above it, and sample cards under it.

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::{
      BTreeMap,
      HashMap,
   },
};

use exports::sunbird::plugin::{
   commands_handler::Outcome,
   ui_handler::Event as UiEvent,
};
use sunbird::plugin::{
   commands::{
      Command,
      register_with_options,
   },
   entities::Message,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   json::{
      Kind,
      Value,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      CardContainer,
      CardItem,
      CardLeaf,
      CardStyle,
      Choice,
      Completion,
      Component,
      Completions,
      Decorator,
      Image as UiImage,
      Input,
      InputStyle,
      MessageAction,
      MessageCard,
      Mounted,
      Node,
      Panel,
      PanelButton,
      PanelProgress,
      PictureShape,
      Piece,
      Rendered,
      Scroll,
      Shortcut,
      Space,
      Stack,
      Text,
      Text as UiText,
      TextStyle,
      Toggle,
      UserPanel,
      add_completions,
      add_message_action,
      add_message_card,
      add_shortcut,
      add_user_panel,
      copy,
      decorate,
      insert_composer,
      mount,
      notify,
      notify_picture,
      open_page,
      open_url,
      pick_file,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
   Slot,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Card,
   Above,
   Tint,
   OpenPage,
   PlaygroundCmd,
   Act,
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
      key = "showBelow",
      title = "Sample cards below",
      description = "Draw the sample cards under trigger messages",
      default = true
   )]
   show_below: bool,
   #[setting(
      key = "showAbove",
      title = "Sample card above",
      description = "Draw the banner sample above trigger messages",
      default = true
   )]
   show_above: bool,
   #[setting(
      key = "showDecoration",
      title = "Content tint and badge",
      description = "Tint and badge trigger messages' own content",
      default = true
   )]
   show_decoration: bool,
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

fn truncate(text: &str, limit: usize) -> String {
   if text.chars().count() <= limit {
      return text.to_owned();
   }
   let mut cut = text.chars().take(limit).collect::<String>();
   cut.push('…');
   cut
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
   /// Every trigger message id, whichever surfaces are switched on.
   static TRIGGERED: RefCell<std::collections::BTreeSet<u64>> =
      const { RefCell::new(std::collections::BTreeSet::new()) };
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
   TRIGGERED.with_borrow_mut(|triggered| {
      triggered.insert(id);
   });
   if options.show_below {
      SAMPLES.with_borrow_mut(|samples| {
         if samples.len() >= 64 {
            samples.clear();
         }
         samples.insert(id, sample_cards());
      });
   } else {
      SAMPLES.with_borrow_mut(|samples| {
         samples.remove(&id);
      });
   }
   if options.show_above {
      ABOVES.with_borrow_mut(|samples| {
         samples.insert(id, above_sample(&options, scale));
      });
   } else {
      ABOVES.with_borrow_mut(|samples| {
         samples.remove(&id);
      });
   }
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

/// The open element page: its mount, root tag, log line, and what each
/// interactive element's tag is called.
struct PageState {
   _mounted:    Mounted,
   base:        u32,
   log:         Node,
   labels:      HashMap<u32, String>,
   plain_input: Option<Node>,
   code:        Option<Node>,
   code_on:     bool,
}

thread_local! {
   static PAGE: RefCell<Option<PageState>> = const { RefCell::new(None) };
   static OPEN_BUTTON: RefCell<Option<(Node, Mounted)>> = const { RefCell::new(None) };
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
   static COMPLETIONS: RefCell<Option<Completions>> = const { RefCell::new(None) };
   static PANEL: RefCell<Option<UserPanel>> = const { RefCell::new(None) };
   static SHORTCUT: RefCell<Option<Mounted>> = const { RefCell::new(None) };
}

/// Tags are never reused during a plugin session, including across page
/// opens, so a queued event cannot land on a reopened page's elements.
fn tags(count: u32) -> Option<u32> {
   thread_local! { static NEXT: Cell<u32> = const { Cell::new(16) }; }
   NEXT.with(|next| {
      let base = next.get();
      next.set(base.checked_add(count)?);
      Some(base)
   })
}

fn node(tag: u32, component: &Component) -> Option<Node> {
   Node::create(tag, component).ok()
}

const fn lay(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn label(value: &str, style: TextStyle, color: Option<u32>) -> Option<Node> {
   node(
      0,
      &Component::Text(Text {
         value: value.to_owned(),
         style,
         color,
      }),
   )
}

fn demo_button(
   tag: u32,
   text: &str,
   icon: Option<&str>,
   style: ButtonStyle,
   active: bool,
   disabled: bool,
) -> Option<Node> {
   node(
      tag,
      &Component::Button(Button {
         label: text.to_owned(),
         icon: icon.map(|icon| Icon::Mana(icon.to_owned())),
         style,
         active,
         disabled,
      }),
   )
}

/// Opens the element playground page: every component the wasm UI can
/// draw, with a log line narrating whatever you touch.
fn open_playground() {
   let Some(base) = tags(96) else {
      return;
   };
   let mut labels: HashMap<u32, String> = HashMap::new();
   let mut named = |offset: u32, name: &str| {
      labels.insert(base + offset, name.to_owned());
      base + offset
   };
   let Some(body) = node(0, &Component::Column(lay(Space::Md, Align::Stretch))) else {
      return;
   };
   let section = |body: &Node, title: &str| -> Option<()> {
      body.insert(&label(title, TextStyle::Heading, None)?, None);
      body.insert(&node(0, &Component::Divider)?, None);
      Some(())
   };
   let mut plain_input: Option<Node> = None;
   let mut code_node: Option<Node> = None;
   // Text in every style, plain and colored.
   let _ = section(&body, "Text");
   for (value, style, color) in [
      ("Body text", TextStyle::Body, None),
      ("Muted text", TextStyle::Muted, None),
      ("Heading text", TextStyle::Heading, None),
      ("Label text", TextStyle::Label, None),
      ("Code text", TextStyle::Code, None),
      ("Colored body", TextStyle::Body, Some(0x00FF_9D94)),
      ("Colored heading", TextStyle::Heading, Some(0x007D_D3FC)),
   ] {
      if let Some(text) = label(value, style, color) {
         body.insert(&text, None);
         if matches!(style, TextStyle::Code) {
            code_node = Some(text);
         }
      }
   }
   // Buttons in every style, plus active, disabled, and icon forms.
   let _ = section(&body, "Buttons");
   let buttons = node(
      0,
      &Component::Row(Stack {
         gap: Space::Sm,
         align: Align::Center,
         wrap: true,
      }),
   );
   if let Some(row) = &buttons {
      for (offset, text, icon, style, active, disabled) in [
         (1, "Primary", None, ButtonStyle::Primary, false, false),
         (2, "Secondary", None, ButtonStyle::Secondary, false, false),
         (3, "Ghost", None, ButtonStyle::Ghost, false, false),
         (4, "Pill", None, ButtonStyle::Pill, false, false),
         (5, "Danger", None, ButtonStyle::Danger, false, false),
         (6, "Active", None, ButtonStyle::Primary, true, false),
         (7, "Disabled", None, ButtonStyle::Primary, false, true),
         (8, "With icon", Some("CheckmarkLarge"), ButtonStyle::Primary, false, false),
         (9, "", Some("PuzzlePiecePlus"), ButtonStyle::Icon, false, false),
      ] {
         let tag = named(offset, text);
         if let Some(button) = demo_button(tag, text, icon, style, active, disabled) {
            row.insert(&button, None);
         }
      }
      body.insert(row, None);
   }
   // Inputs: plain, search, and multiline.
   let _ = section(&body, "Inputs");
   for (offset, name, initial, placeholder, style, multiline) in [
      (20, "plain input", "hello", "Plain input", InputStyle::Plain, false),
      (21, "search input", "", "Search the playground", InputStyle::Search, false),
      (22, "multiline input", "line one\nline two", "Multiline input", InputStyle::Plain, true),
   ] {
      let tag = named(offset, name);
      if let Some(input) = node(
         tag,
         &Component::Input(Input {
            initial: initial.to_owned(),
            placeholder: placeholder.to_owned(),
            style,
            multiline,
         }),
      ) {
         body.insert(&input, None);
         if offset == 20 {
            plain_input = Some(input);
         }
      }
   }
   // Toggles on and off.
   let _ = section(&body, "Toggles");
   let toggles = node(0, &Component::Row(lay(Space::Md, Align::Center)));
   if let Some(row) = &toggles {
      for (offset, name, on) in [(30, "toggle on", true), (31, "toggle off", false)] {
         let tag = named(offset, name);
         if let Some(toggle) = node(
            tag,
            &Component::Toggle(Toggle {
               label: name.to_owned(),
               on,
            }),
         ) {
            row.insert(&toggle, None);
         }
      }
      body.insert(row, None);
   }
   // Pictures and icons.
   let _ = section(&body, "Images and icons");
   let media = node(0, &Component::Row(lay(Space::Md, Align::Center)));
   if let Some(row) = &media {
      for (url, width, height) in [
         ("https://picsum.photos/240/160", 120, 80),
         ("https://cdn.discordapp.com/embed/avatars/0.png", 40, 40),
      ] {
         if let Some(image) = node(
            0,
            &Component::Image(sunbird::plugin::ui::Image {
               url: url.to_owned(),
               width,
               height,
            }),
         ) {
            row.insert(&image, None);
         }
      }
      for icon in ["PuzzlePiecePlus", "CheckmarkLarge", "AngleBrackets"] {
         if let Some(glyph) = node(0, &Component::Icon(Icon::Mana(icon.to_owned()))) {
            row.insert(&glyph, None);
         }
      }
      if let Some(glyph) = node(
         0,
         &Component::Icon(Icon::Svg(
            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100'><circle cx='50' cy='50' r='40' fill='#FF9D94'/></svg>"
               .to_owned(),
         )),
      ) {
         row.insert(&glyph, None);
      }
      body.insert(row, None);
   }
   // Layout: alignment, gaps, and wrapping.
   let _ = section(&body, "Layout");
   for (name, align) in [
      ("start", Align::Start),
      ("center", Align::Center),
      ("end", Align::End),
   ] {
      let row = node(0, &Component::Row(lay(Space::Sm, align)));
      if let Some(row) = &row {
         if let Some(text) = label(&format!("align {name}:"), TextStyle::Muted, None) {
            row.insert(&text, None);
         }
         if let Some(text) = label("one", TextStyle::Body, None) {
            row.insert(&text, None);
         }
         if let Some(text) = label("two", TextStyle::Body, None) {
            row.insert(&text, None);
         }
         body.insert(row, None);
      }
   }
   for (name, gap) in [
      ("none", Space::None),
      ("xs", Space::Xs),
      ("sm", Space::Sm),
      ("md", Space::Md),
      ("lg", Space::Lg),
      ("xl", Space::Xl),
   ] {
      let row = node(0, &Component::Row(lay(gap, Align::Center)));
      if let Some(row) = &row {
         if let Some(text) = label(&format!("gap {name}:"), TextStyle::Muted, None) {
            row.insert(&text, None);
         }
         for chip in ["a", "b", "c"] {
            if let Some(text) = label(chip, TextStyle::Body, None) {
               row.insert(&text, None);
            }
         }
         body.insert(row, None);
      }
   }
   let wrap_row = node(
      0,
      &Component::Row(Stack {
         gap: Space::Xs,
         align: Align::Center,
         wrap: true,
      }),
   );
   if let Some(row) = &wrap_row {
      if let Some(text) = label("wrapping row:", TextStyle::Muted, None) {
         row.insert(&text, None);
      }
      for chip in 0..10 {
         if let Some(text) = label(&format!("chip{chip}"), TextStyle::Label, None) {
            row.insert(&text, None);
         }
      }
      body.insert(row, None);
   }
   // Things buttons can do: toasts, notifications, clipboard, composer,
   // links, and the file picker.
   let _ = section(&body, "Actions");
   let actions = node(
      0,
      &Component::Row(Stack {
         gap: Space::Sm,
         align: Align::Center,
         wrap: true,
      }),
   );
   if let Some(row) = &actions {
      for (offset, text) in [
         (40, "Toast"),
         (41, "Notify"),
         (42, "Picture circle"),
         (43, "Picture square"),
         (44, "Copy text"),
         (45, "Insert trigger"),
         (46, "Open repo"),
         (47, "Pick a file"),
         (48, "Set input"),
         (49, "Toggle code highlight"),
      ] {
         let tag = named(offset, text);
         if let Some(button) = demo_button(tag, text, None, ButtonStyle::Secondary, false, false) {
            row.insert(&button, None);
         }
      }
      body.insert(row, None);
   }
   // Scrolling, one column and two.
   let _ = section(&body, "Scroll");
   let scroll = node(
      0,
      &Component::Scroll(Scroll {
         max_height: Some(120),
         columns: 1,
      }),
   );
   if let Some(scroll) = &scroll {
      let list = node(0, &Component::Column(lay(Space::Xs, Align::Start)));
      if let Some(list) = &list {
         for index in 0..10 {
            if let Some(text) = label(&format!("scroll row {index}"), TextStyle::Body, None) {
               list.insert(&text, None);
            }
         }
         scroll.insert(list, None);
      }
      body.insert(scroll, None);
   }
   let grid = node(
      0,
      &Component::Scroll(Scroll {
         max_height: Some(120),
         columns: 2,
      }),
   );
   if let Some(grid) = &grid {
      let list = node(0, &Component::Column(lay(Space::Xs, Align::Start)));
      if let Some(list) = &list {
         for index in 0..6 {
            if let Some(text) = label(&format!("grid cell {index}"), TextStyle::Body, None) {
               list.insert(&text, None);
            }
         }
         grid.insert(list, None);
      }
      body.insert(grid, None);
   }
   let Some(log) = label("Nothing yet. Tap an element.", TextStyle::Body, None) else {
      return;
   };
   let Some(root) = node(base, &Component::Column(lay(Space::Md, Align::Stretch))) else {
      return;
   };
   if let Some(title) = label("Sunbird Custom Playground", TextStyle::Heading, None) {
      root.insert(&title, None);
   }
   if let Some(intro) = label(
      "Every element the wasm UI can draw, live. The log narrates whatever you touch.",
      TextStyle::Muted,
      None,
   ) {
      root.insert(&intro, None);
   }
   if let Some(notice) = label(
      "Dev only. This playground has no real purpose except trying every element so real plugins don't have to.",
      TextStyle::Label,
      None,
   ) {
      root.insert(&notice, None);
   }
   if let Some(scroller) = node(
      0,
      &Component::Scroll(Scroll {
         max_height: None,
         columns: 1,
      }),
   ) {
      scroller.insert(&body, None);
      root.insert(&scroller, None);
   } else {
      root.insert(&body, None);
   }
   if let Some(divider) = node(0, &Component::Divider) {
      root.insert(&divider, None);
   }
   root.insert(&log, None);
   let Ok(mounted) = open_page("Sunbird Custom Playground", &root) else {
      return;
   };
   PAGE.with_borrow_mut(|page| {
      *page = Some(PageState {
         _mounted: mounted,
         base,
         log,
         labels,
         plain_input,
         code: code_node,
         code_on: false,
      });
   });
}

struct SunbirdCustomPlayground;

/// Send a message containing `cardplayground` (to yourself, anywhere) and
/// the sample cards draw under it. Every setting rebuilds them live.
#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, messages],
   description: "Dev-only Sunbird Custom Playground (no real purpose): every customizable element, live. Composer button opens the element page; a message containing cardplayground demos cards, tints, and badges",
   version: "0.1.0",
   author: "uhhwave"
)]
impl Plugin for SunbirdCustomPlayground {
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
      if let Ok(button) = Node::create(
         Hook::OpenPage.into(),
         &Component::Button(Button {
            label: "Playground".to_owned(),
            icon: Some(Icon::Mana("PuzzlePiecePlus".to_owned())),
            style: ButtonStyle::Icon,
            active: false,
            disabled: false,
         }),
      ) && let Ok(mounted) = mount(Slot::ComposerActions.name(), &button)
      {
         OPEN_BUTTON.set(Some((button, mounted)));
      }
      COMMAND.set(
         register_with_options(
            Hook::PlaygroundCmd.into(),
            "playground",
            "Dev-only playground command: transforms text and replies to you only",
            &sunbird_sdk::command_options![
               "text" => "The text to transform", text, required = true;
               "mode" => "How to transform it", text,
                  choices = ["echo", "upper", "reverse"];
            ],
            None,
         )
         .ok(),
      );
      ACTION.set(
         add_message_action(
            Hook::Act.into(),
            &MessageAction {
               row: Choice {
                  label: "Playground action".to_owned(),
                  icon: Some(Icon::Mana("PuzzlePiecePlus".to_owned())),
                  danger: false,
               },
               priority: 0,
               conditional: true,
               children: vec![
                  Choice {
                     label: "Toast".to_owned(),
                     icon: None,
                     danger: false,
                  },
                  Choice {
                     label: "Insert trigger".to_owned(),
                     icon: None,
                     danger: false,
                  },
               ],
            },
         )
         .ok(),
      );
      COMPLETIONS.set(
         add_completions(&[
            Completion {
               name: "playground".to_owned(),
               insert: "cardplayground ".to_owned(),
            },
            Completion {
               name: "pgtoast".to_owned(),
               insert: "cardplayground toast-it ".to_owned(),
            },
         ])
         .ok(),
      );
      if let Ok(panel) = add_user_panel(None) {
         panel.update(Some(&Panel {
            image: Some("https://cdn.discordapp.com/embed/avatars/0.png".to_owned()),
            title: "Sunbird Custom Playground".to_owned(),
            subtitle: "Dev only · no real purpose".to_owned(),
            progress: Some(PanelProgress {
               value: 0.42,
               start: "0:42".to_owned(),
               end: "1:00".to_owned(),
            }),
            buttons: vec![PanelButton {
               tag: u32::from(Hook::OpenPage),
               label: "Open page".to_owned(),
               icon: Some(Icon::Mana("PuzzlePiecePlus".to_owned())),
               active: false,
            }],
         }));
         PANEL.set(Some(panel));
      }
      if let Ok(held) = add_shortcut(
         u32::from(Hook::OpenPage),
         &Shortcut {
            key: "p".to_owned(),
            ctrl: true,
            shift: true,
            alt: false,
         },
      ) {
         SHORTCUT.set(Some(held));
      }
      backfill().await;
      Ok(())
   }

   fn render_card(tag: u32, id: u64) -> Option<Vec<CardItem>> {
      if tag == u32::from(Hook::Above) {
         ABOVES.with_borrow(|samples| samples.get(&id).cloned())
      } else {
         SAMPLES.with_borrow(|samples| samples.get(&id).cloned())
      }
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      let options = Options::load();
      if !options.show_decoration
         || !TRIGGERED.with_borrow(|triggered| triggered.contains(&id))
      {
         return None;
      }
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

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      if tag == u32::from(Hook::OpenPage) {
         if matches!(event, UiEvent::Press) {
            open_playground();
         }
         return;
      }
      let mut dismissed = false;
      PAGE.with_borrow_mut(|page| {
         let Some(page) = page.as_mut() else {
            return;
         };
         if matches!(event, UiEvent::Dismissed) && tag == page.base {
            dismissed = true;
            return;
         }
         let name = page.labels.get(&tag).cloned().unwrap_or_default();
         let shown = truncate(&name, 60);
         let message = match &event {
            UiEvent::Press => format!("Pressed: {shown}"),
            UiEvent::Input(text) => format!("Input {shown}: {}", truncate(text, 60)),
            UiEvent::Submit(text) => format!("Submitted {shown}: {}", truncate(text, 60)),
            UiEvent::Toggled(on) => format!("Toggled {shown}: {}", if *on { "on" } else { "off" }),
            UiEvent::Dismissed | UiEvent::Opened(_) => return,
         };
         let _ = page.log.update(&Component::Text(Text {
            value: message,
            style: TextStyle::Body,
            color: None,
         }));
         match tag.checked_sub(page.base) {
            Some(40) => toast("Sunbird Custom Playground says hi"),
            Some(41) => notify("Playground notification", Some("A sticky demo"), true),
            Some(42) => notify_picture(
               "Playground picture",
               Some("Circle shape"),
               false,
               "https://cdn.discordapp.com/embed/avatars/0.png",
               PictureShape::Circle,
            ),
            Some(43) => notify_picture(
               "Playground picture",
               Some("Square shape"),
               false,
               "https://picsum.photos/80/80",
               PictureShape::Square,
            ),
            Some(44) => copy("cardplayground"),
            Some(45) => {
               let _ = insert_composer("cardplayground ");
            },
            Some(46) => {
               let _ = open_url("https://github.com/uhhwave/sunbird");
            },
            Some(48) => {
               if let Some(input) = &page.plain_input {
                  input.set_input("set by button");
               }
            },
            Some(49) => {
               page.code_on = !page.code_on;
               if let Some(code) = &page.code {
                  let _ = code.set_code_highlight(page.code_on);
               }
            },
            _ => {},
         }
      });
      if dismissed {
         PAGE.with_borrow_mut(|page| *page = None);
      }
      let picking = PAGE.with_borrow(|page| {
         page.as_ref().is_some_and(|page| tag == page.base + 47)
      });
      if picking {
         let text = match pick_file("image".to_owned()).await {
            Some(file) => format!("Picked {} ({} bytes)", file.name, file.bytes.len()),
            None => "No file picked".to_owned(),
         };
         PAGE.with_borrow_mut(|page| {
            if let Some(page) = page.as_mut() {
               let _ = page.log.update(&Component::Text(Text {
                  value: text,
                  style: TextStyle::Body,
                  color: None,
               }));
            }
         });
      }
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      let ids: Vec<u64> = TRIGGERED.with_borrow(|triggered| triggered.iter().copied().collect());
      for id in ids {
         store_sample(id);
      }
   }

   async fn command(_tag: u32, args: String, _place: Place) -> Outcome {
      let parsed = Value::parse(args.trim());
      let field = |key: &str| {
         parsed
            .as_ref()
            .filter(|value| value.kind() == Kind::Object)
            .and_then(|value| value.get(key))
            .and_then(|value| value.text())
            .unwrap_or_default()
      };
      let text = field("text");
      let text = text.trim();
      if text.is_empty() {
         return Outcome::Reply(
            "Usage: /playground text:<text> mode:<echo|upper|reverse>. Dev only, no real purpose."
               .to_owned(),
         );
      }
      Outcome::Reply(match field("mode").as_str() {
         "upper" => text.to_uppercase(),
         "reverse" => text.chars().rev().collect(),
         _ => text.to_owned(),
      })
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      message
         .id()
         .is_some_and(|id| TRIGGERED.with_borrow(|triggered| triggered.contains(&id)))
   }

   async fn message_action(_tag: u32, child: Option<u32>, _message: &Message) {
      match child {
         Some(0) => toast("Playground action: toast"),
         Some(1) => {
            let _ = insert_composer("cardplayground ");
         },
         _ => {},
      }
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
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
