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

/// How many links in one message become quotes.
const MAX_LINKS: usize = 3;
/// How much of the linked message's text a quote carries.
const BODY_MAX: usize = 500;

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

/// The first picture `message` carries, as a bare URL the client draws.
fn first_image(message: &Value) -> Option<String> {
   for attachment in message.get("attachments").map_or_else(Vec::new, |list| list.items()) {
      if let Some(url) = text_of(&attachment, "proxy_url")
         .filter(|url| !url.is_empty())
         .or_else(|| text_of(&attachment, "url"))
      {
         return Some(url);
      }
   }
   for embed in message.get("embeds").map_or_else(Vec::new, |list| list.items()) {
      for key in ["image", "thumbnail"] {
         if let Some(url) = embed
            .get(key)
            .and_then(|media| text_of(&media, "url"))
            .filter(|url| !url.is_empty())
         {
            return Some(url);
         }
      }
   }
   None
}

/// The linked channel's name from the channel cache, for the quote header.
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

/// The quote replacing `link`: who said it and where, their text as a
/// blockquote, then their picture as a bare link the client draws.
fn quote_for(target: &Value, channel: Option<&str>) -> Option<String> {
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
   let header = match channel {
      Some(channel) => format!("> **{name}** in #{channel}"),
      None => format!("> **{name}**"),
   };
   let mut lines = vec![header];
   for line in truncate(body.trim(), BODY_MAX).lines() {
      lines.push(format!("> {line}"));
   }
   if let Some(image) = image {
      lines.push(image);
   }
   Some(lines.join("\n"))
}

thread_local! {
   static SUBSCRIPTIONS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

struct MessageLinkEmbeds;

/// Pasted Discord message links become quote blocks previewing the linked
/// message, drawn with the message body's own styling. The fetch goes
/// through the channel list around the message id because the
/// single-message endpoint is bot-only.
#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [gateway, rewrite, discord_read],
   description: "Quotes linked Discord messages inline",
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
      let mut quoted_content = content.clone();
      let mut changed = false;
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
         let Some(quote) = quote_for(&target, channel_name.as_deref()) else {
            continue;
         };
         if let Some(at) = quoted_content.find(&link.written) {
            quoted_content.replace_range(at..at + link.written.len(), &quote);
            changed = true;
         }
      }
      if !changed {
         return;
      }
      let guild = json
         .get("guild_id")
         .and_then(|guild| guild.unsigned())
         .map_or_else(String::new, |guild| format!("\"guild_id\":{guild},"));
      let update = format!(
         "{{{guild}\"id\":{id},\"channel_id\":{channel},\"content\":{}}}",
         quoted(&quoted_content)
      );
      if let Err(err) = enqueue(Event::MessageUpdate.name(), &update) {
         write(Level::Warn, &format!("message-link-embeds: {err:?}"));
      }
   }
}
