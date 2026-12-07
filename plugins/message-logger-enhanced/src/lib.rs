//! Deleted and edited message history, drawn as cards under the message
//! itself. Port of Equicord's MessageLoggerEnhanced (GPL-3.0).

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::{
      BTreeMap,
      HashSet,
   },
};

use exports::sunbird::plugin::rewrite_handler;
use sunbird::plugin::{
   entities::Message,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
      now,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   rewrite::{
      enqueue,
      intercept,
   },
   storage,
   ui::{
      Align,
      CardItem,
      CardLeaf,
      CardStyle,
      Decorator,
      Image as UiImage,
      MessageCard,
      Space,
      Stack,
      Text as UiText,
      TextStyle,
      add_message_action,
      add_message_card,
      decorate,
      MessageAction,
      Choice,
      Action,
      Rendered,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "keepDeleted",
      title = "Keep deleted messages",
      description = "Keep deleted messages, marked in red",
      default = true
   )]
   keep_deleted: bool,
   #[setting(
      key = "keepEdits",
      title = "Keep edit history",
      description = "Show earlier versions under edited messages",
      default = true
   )]
   keep_edits: bool,
   #[setting(
      key = "ignoreBots",
      title = "Ignore bots",
      description = "Skip messages sent by bots",
      default = true
   )]
   ignore_bots: bool,
   #[setting(
      key = "ignoreSelf",
      title = "Ignore my messages",
      description = "Skip edits and deletes of messages you sent",
      default = false
   )]
   ignore_self: bool,
   #[setting(
      key = "ignoreUsers",
      title = "Ignored users",
      description = "User IDs separated by commas or spaces",
      default = ""
   )]
   ignore_users: String,
   #[setting(
      key = "ignoreChannels",
      title = "Ignored channels",
      description = "Channel IDs separated by commas or spaces",
      default = ""
   )]
   ignore_channels: String,
   #[setting(
      key = "ignoreGuilds",
      title = "Ignored servers",
      description = "Server IDs separated by commas or spaces",
      default = ""
   )]
   ignore_guilds: String,
   #[setting(
      key = "keepAcrossRestarts",
      title = "Keep history across restarts",
      description = "Save deleted messages on this device. Turning it off erases what was saved",
      default = true
   )]
   keep_across_restarts: bool,
   #[setting(
      key = "daysToKeep",
      title = "Days to keep saved history",
      description = "0 keeps it until newer history pushes it out",
      default = 30.0
   )]
   days_to_keep: f64,
   #[setting(
      key = "scale",
      title = "Card size",
      description = "Scales logger cards and their pictures, from 0.4 to 2",
      default = 1.0
   )]
   scale: f64,
   #[setting(
      key = "deletedColor",
      title = "Deleted color",
      description = "ARGB hex for deleted cards, their border, and the row tint. RRGGBB also works",
      default = "FFFF9D94"
   )]
   deleted_color: String,
   #[setting(
      key = "deletedTextColor",
      title = "Deleted text color",
      description = "ARGB hex for the text on deleted cards. RRGGBB also works",
      default = "FFFFD9D3"
   )]
   deleted_text_color: String,
   #[setting(
      key = "editColor",
      title = "Edited color",
      description = "ARGB hex for edit-history cards and their labels. RRGGBB also works",
      default = "FFFFE75C"
   )]
   edit_color: String,
   #[setting(
      key = "radius",
      title = "Corner radius",
      description = "Card corner radius in pixels, before the size scale",
      default = 8.0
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
}

fn scale() -> f64 {
   Options::load().scale.clamp(0.4, 2.0)
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Listen,
   Delete,
   DeleteBulk,
   Sweep,
   Card,
   Tint,
   Remove,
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

fn deleted_accent() -> u32 {
   argb(&Options::load().deleted_color, 0xFFFF_9D94)
}

fn deleted_text() -> u32 {
   argb(&Options::load().deleted_text_color, 0xFFFF_D9D3)
}

fn edit_accent() -> u32 {
   argb(&Options::load().edit_color, 0xFFFF_E75C)
}

/// `color` with its alpha channel replaced by `alpha` (0 to 255).
fn wash(color: u32, alpha: u32) -> u32 {
   (color & 0x00FF_FFFF) | (alpha << 24)
}
const STORE_KEY: &str = "deleted";
const EDIT_STORE_KEY: &str = "edits";
const SNAPSHOT_MAX: usize = 2000;
const DELETED_MAX: usize = 500;
const IMAGE_MAX_WIDTH: u32 = 112;

#[derive(Clone)]
struct Snapshot {
   content: String,
   author: String,
   author_id: u64,
   channel: u64,
   guild: Option<u64>,
   bot: bool,
   attachments: Vec<KeptAttachment>,
   /// The message as its last create or update arrived, to bring a
   /// locally removed own message back when its delete is kept.
   raw: String,
}

#[derive(Clone, PartialEq, Eq, sunbird_sdk::ToJson)]
struct KeptAttachment {
   url: String,
   width: u32,
   height: u32,
   filename: String,
}

#[derive(Clone, sunbird_sdk::ToJson)]
struct EditVersion {
   content: String,
   time: u64,
   attachments: Vec<KeptAttachment>,
}

#[derive(Clone, sunbird_sdk::ToJson)]
struct StoredEdits {
   id: String,
   versions: Vec<EditVersion>,
}

#[derive(Clone, sunbird_sdk::ToJson)]
struct DeletedRecord {
   id: String,
   channel: String,
   author: String,
   content: String,
   time: u64,
   attachments: Vec<KeptAttachment>,
   /// Earlier versions the message had before this final text.
   versions: Vec<EditVersion>,
   /// The message as it arrived, replayed on startup so its row returns.
   raw: String,
}

thread_local! {
   static SNAPSHOTS: RefCell<BTreeMap<u64, Snapshot>> = const { RefCell::new(BTreeMap::new()) };
   static PENDING: RefCell<BTreeMap<u64, Snapshot>> = const { RefCell::new(BTreeMap::new()) };
   static DELETED: RefCell<BTreeMap<u64, DeletedRecord>> = const { RefCell::new(BTreeMap::new()) };
   static EDIT_HISTORY: RefCell<BTreeMap<u64, Vec<EditVersion>>> =
      const { RefCell::new(BTreeMap::new()) };
   static CARDS: RefCell<BTreeMap<u64, Vec<CardItem>>> = const { RefCell::new(BTreeMap::new()) };
   static SUBSCRIPTIONS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
   static HOOKS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
   static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
   static CARD: RefCell<Option<MessageCard>> = const { RefCell::new(None) };
   /// Persisted deletions whose rows replay when their channel is open,
   /// so they land back in their timeline slots instead of all at once.
   static REPLAY: RefCell<Vec<(u64, String)>> = const { RefCell::new(Vec::new()) };
   static TINTER: RefCell<Option<Decorator>> = const { RefCell::new(None) };
}

fn ids(text: &str) -> HashSet<u64> {
   text.split(|char: char| char.is_whitespace() || char == ',')
      .filter_map(|part| part.parse().ok())
      .collect()
}

fn ignored(snapshot: &Snapshot) -> bool {
   let options = Options::load();
   if options.ignore_bots && snapshot.bot {
      return true;
   }
   if options.ignore_self && current_user() == Some(snapshot.author_id) {
      return true;
   }
   ids(&options.ignore_users).contains(&snapshot.author_id)
      || ids(&options.ignore_channels).contains(&snapshot.channel)
      || snapshot
         .guild
         .is_some_and(|guild| ids(&options.ignore_guilds).contains(&guild))
}

fn text_of(value: &Value, key: &str) -> Option<String> {
   value.get(key).and_then(|field| field.text())
}

fn snapshot_of(json: &Value, raw: String) -> Option<(u64, Snapshot)> {
   let id = json.get("id")?.unsigned()?;
   let channel = json.get("channel_id")?.unsigned()?;
   let author = json.get("author");
   let author_id = author.as_ref().and_then(|author| author.get("id")).and_then(|id| id.unsigned()).unwrap_or(0);
   let name = author
      .as_ref()
      .and_then(|author| text_of(author, "global_name").filter(|name| !name.is_empty()))
      .or_else(|| author.as_ref().and_then(|author| text_of(author, "username")))
      .unwrap_or_else(|| "Unknown".to_owned());
   let bot = author
      .as_ref()
      .and_then(|author| author.get("bot"))
      .and_then(|bot| bot.boolean())
      .unwrap_or(false);
   let attachments = json
      .get("attachments")
      .map_or_else(Vec::new, |list| list.items())
      .into_iter()
      .filter_map(|attachment| {
         let url = text_of(&attachment, "proxy_url")
            .filter(|url| !url.is_empty())
            .or_else(|| text_of(&attachment, "url"))?;
         let width = attachment
            .get("width")
            .and_then(|size| size.unsigned())
            .and_then(|size| u32::try_from(size).ok())
            .unwrap_or(0);
         let height = attachment
            .get("height")
            .and_then(|size| size.unsigned())
            .and_then(|size| u32::try_from(size).ok())
            .unwrap_or(0);
         Some(KeptAttachment {
            url,
            width,
            height,
            filename: text_of(&attachment, "filename").unwrap_or_default(),
         })
      })
      .collect();
   Some((
      id,
      Snapshot {
         content: text_of(json, "content").unwrap_or_default(),
         author: name,
         author_id,
         channel,
         guild: json.get("guild_id").and_then(|guild| guild.unsigned()),
         bot,
         attachments,
         raw,
      },
   ))
}

fn container(gap: Space, align: Align, style: CardStyle) -> sunbird::plugin::ui::CardContainer {
   sunbird::plugin::ui::CardContainer {
      stack: Stack {
         gap,
         align,
         wrap: false,
      },
      style,
   }
}

fn box_style(background: u32, border: u32, scale: f64) -> CardStyle {
   let options = Options::load();
   CardStyle {
      padding: (options.padding * scale).round() as u32,
      background: Some(background),
      border_color: Some(border),
      border_width: options.border_width.round() as u32,
      radius: (options.radius * scale).round() as u32,
      max_width: Some((160.0 * scale).round() as u32),
      gradient_from: None,
      gradient_to: None,
      gradient_angle: 0.0,
   }
}

fn clock(ms: u64) -> String {
   format!("{:02}:{:02}", (ms / 3_600_000) % 24, (ms / 60_000) % 60)
}

fn scaled(width: u32, height: u32, cap: u32) -> (u32, u32) {
   if width > cap {
      (
         cap,
         (u64::from(height) * u64::from(cap) / u64::from(width)) as u32,
      )
   } else {
      (width, height)
   }
}

fn image_items(
   items: &mut Vec<CardItem>,
   attachments: &[KeptAttachment],
   depth: u32,
   cap: u32,
) {
   for attachment in attachments {
      if attachment.width > 0 && attachment.height > 0 {
         let (width, height) = scaled(attachment.width, attachment.height, cap);
         items.push(CardItem {
            depth,
            node: CardLeaf::Image(UiImage {
               url: attachment.url.clone(),
               width,
               height,
            }),
         });
      } else {
         let label = if attachment.filename.is_empty() {
            "Attachment".to_owned()
         } else {
            format!("Attachment: {}", attachment.filename)
         };
         items.push(CardItem {
            depth,
            node: CardLeaf::Text(UiText {
               value: label,
               style: TextStyle::Muted,
               color: None,
            }),
         });
      }
   }
}

/// One earlier version as a single compact row: its label and first line.
fn version_row(items: &mut Vec<CardItem>, index: usize, version: &EditVersion) {
   items.push(CardItem {
      depth: 1,
      node: CardLeaf::Row(container(Space::Xs, Align::Center, plain_style())),
   });
   items.push(CardItem {
      depth: 2,
      node: CardLeaf::Text(UiText {
         value: format!("v{}", index + 1),
         style: TextStyle::Label,
         color: Some(edit_accent()),
      }),
   });
   let text = version.content.replace('\n', " ");
   let text = if text.chars().count() > 90 {
      let mut cut = text.chars().take(90).collect::<String>();
      cut.push('…');
      cut
   } else {
      text
   };
   items.push(CardItem {
      depth: 2,
      node: CardLeaf::Text(UiText {
         value: text,
         style: TextStyle::Muted,
         color: None,
      }),
   });
   let cap = (f64::from(IMAGE_MAX_WIDTH) * scale()).round() as u32;
   image_items(items, &version.attachments, 1, cap);
}

fn plain_style() -> CardStyle {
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

fn deleted_card(record: &DeletedRecord, scale: f64) -> Vec<CardItem> {
   let mut items = vec![CardItem {
      depth: 0,
      node: CardLeaf::Column(container(
         Space::Xs,
         Align::Start,
         box_style(wash(deleted_accent(), 0x33), deleted_accent(), scale),
      )),
   }];
   items.push(CardItem {
      depth: 1,
      node: CardLeaf::Row(container(Space::Xs, Align::Center, plain_style())),
   });
   items.push(CardItem {
      depth: 2,
      node: CardLeaf::Text(UiText {
         value: format!("Deleted · {}", clock(record.time)),
         style: TextStyle::Label,
         color: Some(deleted_text()),
      }),
   });
   items.push(CardItem {
      depth: 2,
      node: CardLeaf::Text(UiText {
         value: record.author.clone(),
         style: TextStyle::Muted,
         color: None,
      }),
   });
   for (index, version) in record.versions.iter().enumerate() {
      version_row(&mut items, index, version);
   }
   if !record.versions.is_empty() {
      items.push(CardItem {
         depth: 1,
         node: CardLeaf::Divider,
      });
      items.push(CardItem {
         depth: 1,
         node: CardLeaf::Text(UiText {
            value: format!("final · {}", clock(record.time)),
            style: TextStyle::Label,
            color: Some(deleted_text()),
         }),
      });
   }
   // The kept row above already shows the final text, so the card does
   // not repeat it line by line.
   image_items(
      &mut items,
      &record.attachments,
      1,
      (f64::from(IMAGE_MAX_WIDTH) * scale).round() as u32,
   );
   items
}

fn edited_card(versions: &[EditVersion], scale: f64) -> Vec<CardItem> {
   let mut items = vec![CardItem {
      depth: 0,
      node: CardLeaf::Column(container(
         Space::Xs,
         Align::Start,
         box_style(wash(edit_accent(), 0x26), edit_accent(), scale),
      )),
   }];
   items.push(CardItem {
      depth: 1,
      node: CardLeaf::Text(UiText {
         value: format!("Edited · {} versions", versions.len()),
         style: TextStyle::Label,
         color: Some(edit_accent()),
      }),
   });
   for (index, version) in versions.iter().enumerate() {
      version_row(&mut items, index, version);
   }
   items
}

/// The `versions` list inside a stored record, attachments included.
fn parse_versions(item: &Value) -> Vec<EditVersion> {
   item.get("versions")
      .map_or_else(Vec::new, |list| list.items())
      .into_iter()
      .filter_map(|entry| {
         Some(EditVersion {
            content: text_of(&entry, "content").unwrap_or_default(),
            time: entry.get("time")?.unsigned()?,
            attachments: entry
               .get("attachments")
               .map_or_else(Vec::new, |list| list.items())
               .into_iter()
               .filter_map(|attachment| {
                  Some(KeptAttachment {
                     url: text_of(&attachment, "url")?,
                     width: attachment
                        .get("width")
                        .and_then(|size| size.unsigned())
                        .and_then(|size| u32::try_from(size).ok())
                        .unwrap_or(0),
                     height: attachment
                        .get("height")
                        .and_then(|size| size.unsigned())
                        .and_then(|size| u32::try_from(size).ok())
                        .unwrap_or(0),
                     filename: text_of(&attachment, "filename").unwrap_or_default(),
                  })
               })
               .collect(),
         })
      })
      .collect()
}

fn save_deleted() {
   if !Options::load().keep_across_restarts {
      return;
   }
   let records: Vec<DeletedRecord> = DELETED.with_borrow(|deleted| deleted.values().cloned().collect());
   let _ = storage::set(STORE_KEY, &records.as_slice().to_json());
}

fn save_edits() {
   if !Options::load().keep_across_restarts {
      return;
   }
   let stored: Vec<StoredEdits> = EDIT_HISTORY.with_borrow(|history| {
      history
         .iter()
         .map(|(id, versions)| StoredEdits {
            id: id.to_string(),
            versions: versions.clone(),
         })
         .collect()
   });
   let _ = storage::set(EDIT_STORE_KEY, &stored.as_slice().to_json());
}

fn load_edits() {
   if !Options::load().keep_across_restarts {
      return;
   }
   let Some(raw) = storage::get(EDIT_STORE_KEY) else {
      return;
   };
   let Some(list) = Value::parse(&raw) else {
      return;
   };
   for item in list.items() {
      let Some(id_text) = text_of(&item, "id") else {
         continue;
      };
      let Ok(id) = id_text.parse::<u64>() else {
         continue;
      };
      let versions = parse_versions(&item);
      if versions.is_empty() {
         continue;
      }
      let card = edited_card(&versions, scale());
      EDIT_HISTORY.with_borrow_mut(|history| {
         history.insert(id, versions);
      });
      CARDS.with_borrow_mut(|cards| {
         cards.insert(id, card);
      });
   }
}

fn load_deleted() {
   if !Options::load().keep_across_restarts {
      return;
   }
   let Some(raw) = storage::get(STORE_KEY) else {
      return;
   };
   let Some(list) = Value::parse(&raw) else {
      return;
   };
   let days = Options::load().days_to_keep;
   let cutoff = if days > 0.0 {
      now().saturating_sub((days * 86_400_000.0) as u64)
   } else {
      0
   };
   for item in list.items() {
      let (Some(id_text), Some(time)) = (
         text_of(&item, "id"),
         item.get("time").and_then(|time| time.unsigned()),
      ) else {
         continue;
      };
      let Ok(id) = id_text.parse::<u64>() else {
         continue;
      };
      if time < cutoff {
         continue;
      }
      let attachments = item
         .get("attachments")
         .map_or_else(Vec::new, |list| list.items())
         .into_iter()
         .filter_map(|entry| {
            Some(KeptAttachment {
               url: text_of(&entry, "url")?,
               width: entry
                  .get("width")
                  .and_then(|size| size.unsigned())
                  .and_then(|size| u32::try_from(size).ok())
                  .unwrap_or(0),
               height: entry
                  .get("height")
                  .and_then(|size| size.unsigned())
                  .and_then(|size| u32::try_from(size).ok())
                  .unwrap_or(0),
               filename: text_of(&entry, "filename").unwrap_or_default(),
            })
         })
         .collect();
      let record = DeletedRecord {
         id: id_text,
         channel: text_of(&item, "channel").unwrap_or_default(),
         author: text_of(&item, "author").unwrap_or_default(),
         content: text_of(&item, "content").unwrap_or_default(),
         time,
         attachments,
         versions: parse_versions(&item),
         raw: text_of(&item, "raw").unwrap_or_default(),
      };
      let card = deleted_card(&record, scale());
      let raw = record.raw.clone();
      let channel = record.channel.parse().unwrap_or(0);
      DELETED.with_borrow_mut(|deleted| {
         deleted.insert(id, record);
      });
      CARDS.with_borrow_mut(|cards| {
         cards.insert(id, card);
      });
      // The row itself is gone after a restart (the server deleted it and
      // the store purged it), so replay it locally before its card draws.
      if !raw.is_empty() {
         REPLAY.with_borrow_mut(|replay| replay.push((channel, raw)));
      }
   }
   let count = REPLAY.with_borrow(|replay| replay.len());
   if count > 0 {
      write(
         Level::Info,
         &format!("message-logger-enhanced: replaying {count} kept deletions"),
      );
   }
}

fn cache_snapshot(id: u64, snapshot: Snapshot) {
   SNAPSHOTS.with_borrow_mut(|snapshots| {
      if snapshots.len() >= SNAPSHOT_MAX {
         snapshots.clear();
      }
      snapshots.insert(id, snapshot);
   });
}

/// Caches recent stored messages, so deletions of messages from before
/// this plugin loaded still have a snapshot to keep.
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
      let Some(json) = Value::parse(&text) else {
         continue;
      };
      if let Some((id, snapshot)) = snapshot_of(&json, text) {
         cache_snapshot(id, snapshot);
      }
   }
}

/// Replays kept deletions belonging to the open channel. Entries stay
/// queued and replay repeats (throttled), because the channel's first
/// server sync can prune locally replayed rows again.
fn replay_open() {
   thread_local! {
      static LAST: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
   }
   let Some(open) = sunbird::plugin::ui::current_place().channel else {
      return;
   };
   let now = sunbird::plugin::host::now();
   if LAST.with(|last| last.get()) == (open, now / 3000) {
      return;
   }
   LAST.with(|last| last.set((open, now / 3000)));
   let ready: Vec<String> = REPLAY.with_borrow(|replay| {
      replay
         .iter()
         .filter(|(channel, _)| *channel == open)
         .map(|(_, raw)| raw.clone())
         .collect()
   });
   for raw in ready {
      let _ = enqueue(Event::MessageCreate.name(), &raw);
   }
}

fn invalidate(id: u64) {
   CARD.with_borrow(|card| {
      if let Some(card) = card.as_ref() {
         card.invalidate(Some(id));
      }
   });
   TINTER.with_borrow(|tinter| {
      if let Some(tinter) = tinter.as_ref() {
         tinter.invalidate(Some(id));
      }
   });
}

struct MessageLoggerEnhanced;

/// Equicord's MessageLoggerEnhanced: deleted messages stay with a red
/// card and tint, edits keep their earlier text, and a kept deletion can
/// be removed locally from its message menu.
#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [gateway, rewrite],
   settings: Options,
   description: "Keeps deleted messages and edit history, drawn as cards",
   version: "0.1.0",
   author: "uhhwave, port of Equicord MessageLoggerEnhanced",
   badge: "Port",
)]
impl Plugin for MessageLoggerEnhanced {
   async fn init() -> Result<(), String> {
      load_deleted();
      load_edits();
      backfill().await;
      let all = Filter {
         channel: None,
         guild: None,
         author: None,
      };
      let subscriptions = vec![
         subscribe(Hook::Listen.into(), Event::MessageCreate.name(), all)
            .map_err(|err| format!("{err:?}"))?,
         subscribe(Hook::Listen.into(), Event::MessageUpdate.name(), all)
            .map_err(|err| format!("{err:?}"))?,
      ];
      SUBSCRIPTIONS.set(subscriptions);
      let hooks = vec![
         intercept(Hook::Delete.into(), Event::MessageDelete.name(), all)?,
         intercept(Hook::DeleteBulk.into(), Event::MessageDeleteBulk.name(), all)?,
      ];
      HOOKS.set(hooks);
      CARD.set(Some(add_message_card(Hook::Card.into(), "below")?));
      TINTER.set(Some(decorate(Hook::Tint.into(), Decoration::MessageContent.name(), 0)?));
      let action = MessageAction {
         row: Choice {
            label: "Remove locally".to_owned(),
            icon: None,
            danger: true,
         },
         priority: 0,
         conditional: true,
         children: Vec::new(),
      };
      ACTION.set(add_message_action(Hook::Remove.into(), &action).ok());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if key == OptionsKey::KeepAcrossRestarts && !options.keep_across_restarts {
         DELETED.with_borrow_mut(|deleted| deleted.clear());
         EDIT_HISTORY.with_borrow_mut(|history| history.clear());
         let _ = storage::set(STORE_KEY, "[]");
         let _ = storage::set(EDIT_STORE_KEY, "[]");
         CARD.with_borrow(|card| {
            if let Some(card) = card.as_ref() {
               card.invalidate(None);
            }
         });
         TINTER.with_borrow(|tinter| {
            if let Some(tinter) = tinter.as_ref() {
               tinter.invalidate(None);
            }
         });
      } else {
         // Scale and colors are baked into cached cards, so rebuild them.
         let scale = options.scale.clamp(0.4, 2.0);
         let deleted_ids: Vec<u64> = DELETED.with_borrow(|deleted| {
            let records: Vec<(u64, DeletedRecord)> =
               deleted.iter().map(|(id, record)| (*id, record.clone())).collect();
            for (id, record) in &records {
               let card = deleted_card(record, scale);
               CARDS.with_borrow_mut(|cards| {
                  cards.insert(*id, card);
               });
            }
            records.into_iter().map(|(id, _)| id).collect()
         });
         let edits: Vec<(u64, Vec<EditVersion>)> = EDIT_HISTORY.with_borrow(|history| {
            history
               .iter()
               .map(|(id, versions)| (*id, versions.clone()))
               .collect()
         });
         for (id, versions) in &edits {
            if deleted_ids.contains(id) {
               continue;
            }
            let card = edited_card(versions, scale);
            CARDS.with_borrow_mut(|cards| {
               cards.insert(*id, card);
            });
         }
         CARD.with_borrow(|card| {
            if let Some(card) = card.as_ref() {
               card.invalidate(None);
            }
         });
         TINTER.with_borrow(|tinter| {
            if let Some(tinter) = tinter.as_ref() {
               tinter.invalidate(None);
            }
         });
      }
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      replay_open();
      let json = payload.json();
      let raw = json.to_text();
      let Some((id, snapshot)) = snapshot_of(&json, raw) else {
         return;
      };
      if ignored(&snapshot) {
         return;
      }
      let previous = SNAPSHOTS.with_borrow(|snapshots| snapshots.get(&id).cloned());
      let edited = previous.as_ref().is_some_and(|old| {
         old.content != snapshot.content || old.attachments != snapshot.attachments
      });
      if edited && Options::load().keep_edits {
         let old = previous.clone().unwrap_or(snapshot.clone());
         let versions = EDIT_HISTORY.with_borrow_mut(|history| {
            let versions = history.entry(id).or_default();
            versions.push(EditVersion {
               content: old.content.clone(),
               time: now(),
               attachments: old.attachments.clone(),
            });
            if versions.len() > 25 {
               versions.remove(0);
            }
            versions.clone()
         });
         let card = edited_card(&versions, scale());
         CARDS.with_borrow_mut(|cards| {
            cards.insert(id, card);
         });
         save_edits();
         invalidate(id);
      }
      cache_snapshot(id, snapshot);
   }

   fn rewrite(tag: Hook, payload: &Payload) -> rewrite_handler::Verdict {
      if !matches!(tag, Hook::Delete | Hook::DeleteBulk) || !Options::load().keep_deleted {
         return rewrite_handler::Verdict::Keep;
      }
      let json = payload.json();
      let stash = |id: u64| {
         let snapshot = SNAPSHOTS.with_borrow(|snapshots| snapshots.get(&id).cloned());
         if let Some(snapshot) = snapshot
            && !ignored(&snapshot)
         {
            PENDING.with_borrow_mut(|pending| {
               pending.insert(id, snapshot);
            });
            defer(Hook::Sweep.into(), id);
            return true;
         }
         false
      };
      let mut kept = false;
      if let Some(id) = json.get("id").and_then(|id| id.unsigned()) {
         kept = stash(id);
      }
      for entry in json.get("ids").map_or_else(Vec::new, |list| list.items()) {
         if let Some(id) = entry.unsigned() {
            kept = stash(id) || kept;
         }
      }
      if kept {
         rewrite_handler::Verdict::Drop
      } else {
         rewrite_handler::Verdict::Keep
      }
   }

   async fn deferred(_tag: Hook, id: u64) {
      let Some(snapshot) = PENDING.with_borrow_mut(|pending| pending.remove(&id)) else {
         return;
      };
      // Deleting your own message removes its row before the echo arrives,
      // whatever the hooks say, so bring the row back locally first.
      if current_user() == Some(snapshot.author_id) && !snapshot.raw.is_empty() {
         let _ = enqueue(Event::MessageCreate.name(), &snapshot.raw);
      }
      let record = DeletedRecord {
         id: id.to_string(),
         channel: snapshot.channel.to_string(),
         author: snapshot.author.clone(),
         content: snapshot.content.clone(),
         time: now(),
         attachments: snapshot.attachments.clone(),
         versions: EDIT_HISTORY.with_borrow(|history| {
            history.get(&id).cloned().unwrap_or_default()
         }),
         raw: snapshot.raw.clone(),
      };
      let card = deleted_card(&record, scale());
      DELETED.with_borrow_mut(|deleted| {
         if deleted.len() >= DELETED_MAX {
            deleted.clear();
         }
         deleted.insert(id, record);
      });
      CARDS.with_borrow_mut(|cards| {
         cards.insert(id, card);
      });
      save_deleted();
      invalidate(id);
   }

   fn render_card(_tag: Hook, id: u64) -> Option<Vec<CardItem>> {
      CARDS.with_borrow(|cards| cards.get(&id).cloned())
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      replay_open();
      DELETED.with_borrow(|deleted| {
         deleted.contains_key(&id).then(|| Rendered {
            pieces: Vec::new(),
            // The host paints the message body text in this tint, so it
            // takes the light text color rather than the accent wash.
            tint: Some(deleted_text()),
         })
      })
   }

   fn action_visible(_tag: Hook, message: &Message) -> bool {
      message
         .id()
         .is_some_and(|id| DELETED.with_borrow(|deleted| deleted.contains_key(&id)))
   }

   async fn message_action(_tag: Hook, _child: Option<u32>, message: &Message) {
      let Some(id) = message.id() else {
         return;
      };
      let channel = DELETED.with_borrow(|deleted| {
         deleted
            .get(&id)
            .and_then(|record| record.channel.parse::<u64>().ok())
      });
      let Some(channel) = channel else {
         return;
      };
      let update = format!("{{\"id\":{id},\"channel_id\":{channel}}}");
      let _ = enqueue(Event::MessageDelete.name(), &update);
      DELETED.with_borrow_mut(|deleted| {
         deleted.remove(&id);
      });
      CARDS.with_borrow_mut(|cards| {
         cards.remove(&id);
      });
      save_deleted();
      invalidate(id);
   }
}
