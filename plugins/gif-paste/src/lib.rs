//! A message that is only a GIF page link sends as a real GIF attachment
//! instead. Page links stay links, and servers with link filters block
//! them (Clyde's "message could not be delivered"); an attachment upload
//! is not a link and goes through.

use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler::Verdict;
use sunbird::plugin::{
   discord_write::{
      RawWrite,
      WriteMethod,
      send_bytes,
   },
   host::{
      defer,
      now,
   },
   http::{
      Method as HttpMethod,
      Request as HttpRequest,
      fetch,
   },
   messages::{
      SendHook,
      hook_send,
   },
   types::Place,
   ui::{
      insert_composer,
      toast,
   },
};
use sunbird_sdk::Tag;

#[derive(Clone, Copy, PartialEq, Eq, Tag)]
enum Hook {
   Send,
   Convert,
}

thread_local! {
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
   static PENDING: RefCell<Option<(String, u64)>> = const { RefCell::new(None) };
   /// The last link conversion failed on, so sending it again posts the
   /// link as typed instead of looping through conversion.
   static FAILED: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn is_gif(text: &str) -> bool {
   let lower = text.to_ascii_lowercase();
   if !lower.starts_with("http") {
      return false;
   }
   lower.contains("tenor.com")
      || lower.contains("giphy.com")
      || lower.contains("klipy.com")
      || lower.split(['?', '#']).next().is_some_and(|url| url.ends_with(".gif"))
}

fn is_direct(url: &str) -> bool {
   let path = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
   [".gif", ".webp", ".mp4", ".png", ".jpg", ".jpeg"].iter().any(|ext| path.ends_with(ext))
}

fn user_agent() -> (String, String) {
   (
      "User-Agent".to_owned(),
      "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36".to_owned(),
   )
}

async fn fetch_get(url: &str) -> Result<Vec<u8>, String> {
   let response = fetch(HttpRequest {
      method:  HttpMethod::Get,
      url:     url.to_owned(),
      headers: vec![user_agent()],
      body:    None,
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("fetch answered {}", response.status));
   }
   Ok(response.body)
}

/// The GIF file URL a provider page points at, from its og:image.
fn page_media(html: &str) -> Option<String> {
   let og = html.find("og:image")?;
   let rest = &html[og..];
   let start = rest.find("content=\"")? + "content=\"".len();
   let url = &rest[start..];
   let url = &url[..url.find('"')?];
   let url = url.replace("&amp;", "&");
   (!url.is_empty()).then_some(url)
}

/// The first direct media URL in a page, for pages without og:image.
fn any_media(html: &str) -> Option<String> {
   let mut at = 0;
   while let Some(found) = html[at..].find("https://") {
      let start = at + found;
      let tail = &html[start..];
      let end = tail.find(['"', '\'', '<', ' ', ')']).unwrap_or(tail.len());
      let url = &tail[..end];
      let lower = url.to_ascii_lowercase();
      if lower.contains("media") && (lower.contains(".gif") || lower.contains(".webp")) {
         return Some(url.replace("&amp;", "&"));
      }
      at = start + 8;
   }
   None
}

fn filename_of(url: &str) -> String {
   let path = url.split(['?', '#']).next().unwrap_or(url);
   let name = path.rsplit('/').next().unwrap_or("");
   let cleaned: String = name
      .chars()
      .map(|ch| if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') { ch } else { '-' })
      .collect();
   if cleaned.contains('.') && cleaned.len() > 1 {
      cleaned
   } else if path.to_ascii_lowercase().contains(".webp") {
      "gif.webp".to_owned()
   } else {
      "gif.gif".to_owned()
   }
}

fn content_type_of(filename: &str) -> &'static str {
   let lower = filename.to_ascii_lowercase();
   if lower.ends_with(".webp") {
      "image/webp"
   } else if lower.ends_with(".mp4") {
      "video/mp4"
   } else if lower.ends_with(".png") {
      "image/png"
   } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
      "image/jpeg"
   } else {
      "image/gif"
   }
}

/// A snowflake-shaped nonce, so Discord deduplicates a double press.
fn snowflake() -> u64 {
   now().saturating_sub(1_420_070_400_000) << 22 | u64::from((now() & 0x3ff) as u32)
}

async fn convert(link: &str, channel: u64) -> Result<(), String> {
   let media = if is_direct(link) {
      link.to_owned()
   } else {
      let page = fetch_get(link).await?;
      let html = String::from_utf8_lossy(&page).into_owned();
      page_media(&html)
         .or_else(|| any_media(&html))
         .ok_or_else(|| "no GIF file found on that page".to_owned())?
   };
   let bytes = fetch_get(&media).await?;
   if bytes.is_empty() || bytes.len() > 25_000_000 {
      return Err("that GIF is empty or over 25 MB".to_owned());
   }
   let filename = filename_of(&media);
   let ctype = content_type_of(&filename);
   let boundary = format!("----SunbirdGif{}", now());
   let payload = format!(
      "{{\"content\":\"\",\"nonce\":\"{}\",\"attachments\":[{{\"id\":0,\"filename\":\"{filename}\"}}]}}",
      snowflake()
   );
   let mut body = Vec::with_capacity(bytes.len() + payload.len() + 512);
   body.extend_from_slice(b"--");
   body.extend_from_slice(boundary.as_bytes());
   body.extend_from_slice(
      b"\r\nContent-Disposition: form-data; name=\"payload_json\"\r\nContent-Type: application/json\r\n\r\n",
   );
   body.extend_from_slice(payload.as_bytes());
   body.extend_from_slice(b"\r\n--");
   body.extend_from_slice(boundary.as_bytes());
   body.extend_from_slice(
      format!(
         "\r\nContent-Disposition: form-data; name=\"files[0]\"; filename=\"{filename}\"\r\nContent-Type: {ctype}\r\n\r\n"
      )
      .as_bytes(),
   );
   body.extend_from_slice(&bytes);
   body.extend_from_slice(b"\r\n--");
   body.extend_from_slice(boundary.as_bytes());
   body.extend_from_slice(b"--\r\n");
   let response = send_bytes(RawWrite {
      method:       WriteMethod::Post,
      path:         format!("/channels/{channel}/messages"),
      content_type: format!("multipart/form-data; boundary={boundary}"),
      body,
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   if response.status >= 300 {
      return Err(format!("Discord refused the GIF ({})", response.status));
   }
   Ok(())
}

struct GifPaste;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [messages, discord_write, http],
   description: "Sending only a GIF page link posts the GIF as an attachment instead, past servers that block links",
   version: "0.2.0",
   author: "OpenCode, port of Vencord GifPaste",
   badge: "Port",
)]
impl Plugin for GifPaste {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(hook_send(Hook::Send.into())));
      Ok(())
   }

   fn send(_tag: Hook, text: String, place: Place) -> Verdict {
      let text = text.trim();
      if !is_gif(text) || FAILED.with_borrow(|failed| failed.as_deref() == Some(text)) {
         return Verdict::Keep;
      }
      let Some(channel) = place.channel else {
         return Verdict::Keep;
      };
      PENDING.set(Some((text.to_owned(), channel)));
      defer(Hook::Convert.into(), 0);
      Verdict::Drop
   }

   async fn deferred(tag: Hook, _id: u64) {
      if tag != Hook::Convert {
         return;
      }
      let Some((link, channel)) = PENDING.with_borrow_mut(|pending| pending.take()) else {
         return;
      };
      if let Err(err) = convert(&link, channel).await {
         sunbird::plugin::log::write(
            sunbird::plugin::log::Level::Warn,
            &format!("gif-paste: could not convert the link: {err}"),
         );
         FAILED.set(Some(link.clone()));
         let _ = insert_composer(&format!("{link} "));
         toast("Could not send that GIF as an attachment, so the link is back in the box. Sending again posts it as a link.");
      }
   }
}
