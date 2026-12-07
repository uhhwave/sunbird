use std::cell::RefCell;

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
   rewrite::enqueue,
};
use sunbird_sdk::Event;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Message,
}

/// How many links in one message become embeds.
const MAX_LINKS: usize = 3;
/// How much of the linked message's text an embed carries.
const DESCRIPTION_MAX: usize = 1000;

/// A Discord message link found in `text`: its guild, channel, message
/// and the text as written.
struct Link {
   guild:   Option<u64>,
   channel: u64,
   message: u64,
   written: String,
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
      written,
   })
}

/// `text` as a JSON string literal, quotes included.
fn quoted(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for char in text.chars() {
      match char {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         char if char.is_control() => out.push_str(&format!("\\u{:04x}", char as u32)),
         char => out.push(char),
      }
   }
   out.push('"');
   out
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

/// A media object as the embed renderer draws it: a URL plus the size it
/// was measured at, which it needs before it will draw the picture at all.
fn media_json(media: &Value) -> Option<String> {
   let url = text_of(media, "proxy_url")
      .filter(|url| !url.is_empty())
      .or_else(|| text_of(media, "url"))?;
   let mut fields = vec![format!("\"url\":{}", quoted(&url))];
   for key in ["width", "height"] {
      if let Some(size) = media.get(key).and_then(|size| size.unsigned())
         && size > 0
      {
         fields.push(format!("\"{key}\":{size}"));
      }
   }
   Some(format!("{{{}}}", fields.join(",")))
}

fn first_image(message: &Value) -> Option<String> {
   for attachment in message.get("attachments").map_or_else(Vec::new, |list| list.items()) {
      if let Some(media) = media_json(&attachment) {
         return Some(media);
      }
   }
   for embed in message.get("embeds").map_or_else(Vec::new, |list| list.items()) {
      for key in ["image", "thumbnail"] {
         if let Some(media) = embed.get(key).and_then(|media| media_json(&media)) {
            return Some(media);
         }
      }
   }
   None
}

/// The linked channel's name from the channel cache, for the embed footer.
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

/// The embed for `target`, the message a pasted link points at.
fn embed_for(target: &Value, link: &Link, channel: Option<&str>) -> String {
   let author = target.get("author");
   let name = author
      .as_ref()
      .and_then(|author| text_of(author, "global_name").filter(|name| !name.is_empty()))
      .or_else(|| author.as_ref().and_then(|author| text_of(author, "username")))
      .unwrap_or_else(|| "Unknown".to_owned());
   let avatar = author.as_ref().and_then(avatar_url);
   let color = target
      .get("embeds")
      .and_then(|embeds| embeds.items().into_iter().next())
      .and_then(|embed| embed.get("color").and_then(|color| color.unsigned()))
      .filter(|color| *color != 0)
      .unwrap_or(0x5865F2);
   let mut fields = vec![
      "\"type\":\"rich\"".to_string(),
      format!("\"color\":{color}"),
      format!("\"url\":{}", quoted(&link.written)),
   ];
   let content = text_of(target, "content").unwrap_or_default();
   if !content.is_empty() {
      fields.push(format!(
         "\"description\":{}",
         quoted(&truncate(&content, DESCRIPTION_MAX))
      ));
   }
   if let Some(avatar) = &avatar {
      fields.push(format!(
         "\"author\":{{\"name\":{},\"icon_url\":{},\"url\":{}}}",
         quoted(&name),
         quoted(avatar),
         quoted(&link.written)
      ));
   }
   if let Some(channel) = channel {
      fields.push(format!(
         "\"footer\":{{\"text\":{}}}",
         quoted(&format!("#{channel}"))
      ));
   }
   if let Some(image) = first_image(target) {
      fields.push(format!("\"image\":{image}"));
   }
   if let Some(timestamp) = text_of(target, "timestamp") {
      fields.push(format!("\"timestamp\":{}", quoted(&timestamp)));
   }
   format!("{{{}}}", fields.join(","))
}

thread_local! {
   static SUBSCRIPTIONS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

struct MessageLinkEmbeds;

/// Equicord's MessageLinkEmbeds: a pasted Discord message link gains an
/// embed previewing the linked message, fetched through the Discord API.
#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [gateway, rewrite, discord_read],
   description: "Embeds linked Discord messages inline",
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
         subscribe(Hook::Message.into(), Event::MessageCreate.name(), all)
            .map_err(|err| format!("{err:?}"))?,
         subscribe(Hook::Message.into(), Event::MessageUpdate.name(), all)
            .map_err(|err| format!("{err:?}"))?,
      ];
      SUBSCRIPTIONS.set(subscriptions);
      Ok(())
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      let json = payload.json();
      let (Some(content), Some(id), Some(channel)) = (
         text_of(&json, "content"),
         json.get("id").and_then(|id| id.unsigned()),
         json.get("channel_id").and_then(|id| id.unsigned()),
      ) else {
         return;
      };
      if !content.contains("channels/") {
         return;
      }
      let existing: Vec<Value> = json.get("embeds").map_or_else(Vec::new, |list| list.items());
      let mut embeds: Vec<String> = existing.iter().map(|embed| embed.to_text()).collect();
      let mut added = false;
      for link in links(&content) {
         if link.message == id
            || existing.iter().any(|embed| {
               text_of(embed, "url").is_some_and(|url| url == link.written)
            })
         {
            continue;
         }
         // The single-message endpoint is bot-only (Discord error 20002), so
         // the target is read from the channel list around its id instead.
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
         embeds.push(embed_for(&target, &link, channel_name.as_deref()));
         added = true;
      }
      if !added {
         return;
      }
      let guild = json
         .get("guild_id")
         .and_then(|guild| guild.unsigned())
         .map_or_else(String::new, |guild| format!("\"guild_id\":{guild},"));
      let update = format!(
         "{{{guild}\"id\":{id},\"channel_id\":{channel},\"embeds\":[{}]}}",
         embeds.join(",")
      );
      if let Err(err) = enqueue(Event::MessageUpdate.name(), &update) {
         write(Level::Warn, &format!("message-link-embeds: {err:?}"));
      }
   }
}
