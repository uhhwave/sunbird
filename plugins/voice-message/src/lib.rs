use std::{
   cell::{
      Cell,
      RefCell,
   },
   io::Cursor,
};

use exports::sunbird::plugin::ui_handler;
use lofty::{
   prelude::*,
   probe::Probe,
};
use sunbird::plugin::{
   discord_write::{
      self,
      RawWrite,
      WriteMethod,
   },
   host::{
      self,
      running_on,
   },
   log::{
      Level,
      write,
   },
   types::{
      Icon,
      Place,
      Platform,
   },
   ui::{
      self,
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      mount,
   },
};
use sunbird_sdk::Slot;

/// Discord's `IS_VOICE_MESSAGE` message flag.
const VOICE_MESSAGE: u64 = 1 << 13;
/// Most uploads are smaller; this only keeps a mistaken pick from filling memory.
const MAX_BYTES: usize = 100 * 1024 * 1024;
/// Voice messages are uploaded under an Ogg name, as Vencord's plugin does.
const FILE_NAME: &str = "voice-message.ogg";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "show_button",
      title = "Chat bar button",
      description = "Show the voice message button in the chat bar",
      default = true
   )]
   show_button:     bool,
   #[setting(
      key = "warn_non_opus",
      title = "Warn about non-Ogg files",
      description = "Tell you when a sent file is not OggOpus, which iOS may not play",
      default = true
   )]
   warn_non_opus: bool,
}

struct Toggle {
   _node:    Node,
   _mounted: Mounted,
}

thread_local! {
   static BUTTON: RefCell<Option<Toggle>> = const { RefCell::new(None) };
   static WARN: Cell<bool> = const { Cell::new(true) };
   static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn look() -> Component {
   Component::Button(Button {
      label:    "Send voice message".to_owned(),
      icon:     Some(Icon::Mana("Microphone".to_owned())),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   })
}

fn mount_button() -> Result<(), String> {
   if !matches!(
      running_on(),
      Platform::Windows | Platform::Linux | Platform::Macos
   ) {
      return Ok(());
   }
   let node = Node::create(0, &look())?;
   match mount(Slot::ComposerActions.name(), &node) {
      Ok(mounted) => {
         BUTTON.set(Some(Toggle {
            _node: node,
            _mounted: mounted,
         }));
      },
      Err(err) => write(
         Level::Info,
         &format!("voice-message: no composer button: {}", err.name()),
      ),
   }
   Ok(())
}

async fn send() -> Result<(), String> {
   if BUSY.replace(true) {
      return Ok(());
   }
   let result = send_file().await;
   BUSY.set(false);
   result
}

async fn send_file() -> Result<(), String> {
   let place = ui::current_place();
   let channel = place
      .channel
      .ok_or_else(|| "Open a channel first".to_owned())?;
   let Some(file) = ui::pick_file("audio".to_owned()).await else {
      return Ok(());
   };
   if file.bytes.is_empty() {
      return Err("That file is empty".to_owned());
   }
   if file.bytes.len() > MAX_BYTES {
      return Err("That file is over 100 MB".to_owned());
   }
   let seconds = duration(&file.bytes).ok_or_else(|| {
      "Could not read that audio file. Try Ogg, Opus, MP3, WAV, FLAC or M4A.".to_owned()
   })?;
   let boundary = format!("----SunbirdVoice{}", host::now());
   let body = multipart(&boundary, &file.bytes, seconds);
   let response = discord_write::send_bytes(RawWrite {
      method:       WriteMethod::Post,
      path:         format!("/channels/{channel}/messages"),
      content_type: format!("multipart/form-data; boundary={boundary}"),
      body,
   })
   .await
   .map_err(|err| format!("Discord refused the message: {err:?}"))?;
   if response.status >= 300 {
      return Err(format!(
         "Discord refused the message ({}): {}",
         response.status,
         truncate(&response.body)
      ));
   }
   if WARN.get() && !is_ogg_opus(&file.bytes) {
      ui::toast("Sent. This file is not OggOpus, so iOS may not play it.");
   }
   Ok(())
}

fn multipart(boundary: &str, bytes: &[u8], seconds: f64) -> Vec<u8> {
   let payload = message_body(bytes, seconds);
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
      b"\r\nContent-Disposition: form-data; name=\"files[0]\"; filename=\"voice-message.ogg\"\r\nContent-Type: audio/ogg\r\n\r\n",
   );
   body.extend_from_slice(bytes);
   body.extend_from_slice(b"\r\n--");
   body.extend_from_slice(boundary.as_bytes());
   body.extend_from_slice(b"--\r\n");
   body
}

fn message_body(bytes: &[u8], seconds: f64) -> String {
   format!(
      concat!(
         "{{\"content\":\"\",\"flags\":{},\"nonce\":\"{}\",",
         "\"attachments\":[{{\"id\":0,\"filename\":\"{}\",",
         "\"waveform\":\"{}\",\"duration_secs\":{:.3}}}]}}"
      ),
      VOICE_MESSAGE,
      snowflake(),
      FILE_NAME,
      waveform(bytes, seconds),
      seconds
   )
}

/// A snowflake-shaped nonce, so Discord deduplicates a double press.
fn snowflake() -> u64 {
   host::now().saturating_sub(1_420_070_400_000) << 22
}

fn truncate(text: &str) -> String {
   let mut out = text.chars().take(200).collect::<String>();
   if out.len() < text.len() {
      out.push_str("...");
   }
   out
}

fn duration(bytes: &[u8]) -> Option<f64> {
   let probe = Probe::new(Cursor::new(bytes)).guess_file_type().ok()?;
   let tagged = probe.read().ok()?;
   let seconds = tagged.properties().duration().as_secs_f64();
   (seconds.is_finite() && seconds > 0.0).then_some(seconds)
}

fn is_ogg_opus(bytes: &[u8]) -> bool {
   bytes.starts_with(b"OggS")
      && bytes
         .windows(8)
         .take(2048)
         .any(|window| window == b"OpusHead")
}

fn waveform(bytes: &[u8], seconds: f64) -> String {
   let bins = wav_bins(bytes, seconds).unwrap_or_else(|| vec![0; 64]);
   base64(&bins)
}

fn wav_bins(bytes: &[u8], seconds: f64) -> Option<Vec<u8>> {
   let (format, channels, bits, data_offset, data_len) = wav_info(bytes)?;
   if format != 1 || channels == 0 || !matches!(bits, 8 | 16) {
      return None;
   }
   let sample_bytes = usize::from(bits / 8);
   let frame_bytes = sample_bytes * usize::from(channels);
   if frame_bytes == 0 {
      return None;
   }
   let total = (data_len / frame_bytes) * usize::from(channels);
   if total == 0 {
      return None;
   }
   let count = ((seconds * 10.0) as usize).clamp(32, 256);
   let per = (total / count).max(1);
   let data = bytes.get(data_offset..data_offset + data_len)?;
   let mut bins: Vec<f64> = Vec::with_capacity(count);
   for bin in 0..count {
      let start = bin * per;
      let end = (start + per).min(total);
      if start >= end {
         bins.push(0.0);
         continue;
      }
      let mut squares = 0.0;
      for index in start..end {
         let offset = index * sample_bytes;
         let sample = match sample_bytes {
            1 => f64::from(*data.get(offset)?) - 128.0,
            2 => {
               let lo = *data.get(offset)?;
               let hi = *data.get(offset + 1)?;
               f64::from(i16::from_le_bytes([lo, hi]))
            },
            _ => return None,
         };
         squares += sample * sample;
      }
      bins.push((squares / (end - start) as f64).sqrt());
   }
   let max = bins.iter().copied().fold(0.0_f64, f64::max);
   if max <= 0.0 {
      return Some(vec![0; count]);
   }
   Some(
      bins.into_iter()
         .map(|value| (value / max * 255.0).clamp(0.0, 255.0) as u8)
         .collect(),
   )
}

fn wav_info(bytes: &[u8]) -> Option<(u16, u16, u16, usize, usize)> {
   if tag(bytes, 0)? != *b"RIFF" || tag(bytes, 8)? != *b"WAVE" {
      return None;
   }
   let mut offset = 12;
   let mut format = None;
   let mut channels = 0;
   let mut bits = 0;
   let mut data = None;
   while offset + 8 <= bytes.len() {
      let id = tag(bytes, offset)?;
      let size = u32_at(bytes, offset + 4)? as usize;
      let body = offset + 8;
      let end = body.checked_add(size)?;
      if end > bytes.len() {
         break;
      }
      if id == *b"fmt " && size >= 16 {
         format = u16_at(bytes, body);
         channels = u16_at(bytes, body + 2)?;
         bits = u16_at(bytes, body + 14)?;
      } else if id == *b"data" {
         data = Some((body, size));
         break;
      }
      offset = body + size + (size & 1);
   }
   let (data_offset, data_len) = data?;
   Some((format?, channels, bits, data_offset, data_len))
}

fn tag(bytes: &[u8], at: usize) -> Option<[u8; 4]> {
   bytes.get(at..at + 4)?.try_into().ok()
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
   Some(u16::from_le_bytes(
      bytes.get(at..at + 2)?.try_into().ok()?,
   ))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
   Some(u32::from_le_bytes(
      bytes.get(at..at + 4)?.try_into().ok()?,
   ))
}

fn base64(data: &[u8]) -> String {
   const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
   let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
   for chunk in data.chunks(3) {
      let first = chunk[0];
      let second = chunk.get(1).copied().unwrap_or(0);
      let third = chunk.get(2).copied().unwrap_or(0);
      out.push(TABLE[(first >> 2) as usize] as char);
      out.push(TABLE[(((first & 0x03) << 4) | (second >> 4)) as usize] as char);
      out.push(if chunk.len() > 1 {
         TABLE[(((second & 0x0f) << 2) | (third >> 6)) as usize] as char
      } else {
         '='
      });
      out.push(if chunk.len() > 2 {
         TABLE[(third & 0x3f) as usize] as char
      } else {
         '='
      });
   }
   out
}

struct VoiceMessage;

#[sunbird_sdk::plugin(
   settings: Options,
   platform: "desktop",
   grants: [discord_write],
   description: "Sends an audio file you pick as a Discord voice message",
   version: "0.1.0",
   author: "OpenCode, port of Vencord VoiceMessages",
   warning: "Recording is not available to wasm plugins. Files that are not OggOpus may not play on iOS.",
   badge: "Port",
)]
impl Plugin for VoiceMessage {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      WARN.set(options.warn_non_opus);
      if options.show_button {
         mount_button()?;
      }
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      WARN.set(options.warn_non_opus);

      let shown = BUTTON.with_borrow(|button| button.is_some());
      if options.show_button && !shown {
         let _ = mount_button();
      } else if !options.show_button && shown {
         BUTTON.with_borrow_mut(|button| drop(button.take()));
      }
   }

   async fn ui_event(_tag: u32, event: ui_handler::Event, _place: Place) {
      if let ui_handler::Event::Press = event
         && let Err(err) = send().await
      {
         ui::notify("Voice message", Some(&err), false);
      }
   }
}
