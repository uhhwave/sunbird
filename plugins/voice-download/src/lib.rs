use std::cell::RefCell;

use sunbird::plugin::{
   entities::Message,
   log::{
      Level,
      write,
   },
   types::Icon,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      choose,
      copy,
      open_url,
      toast,
   },
};

/// One audio file a message carries, usually a voice message.
struct Clip {
   label: String,
   url:   String,
}

fn is_audio(filename: &str, content_type: &str) -> bool {
   if content_type.starts_with("audio/") {
      return true;
   }
   let lower = filename.to_ascii_lowercase();
   let Some(dot) = lower.rfind('.') else {
      return false;
   };
   let rest = &lower[dot + 1..];
   let rest = rest.split(['?', '#']).next().unwrap_or(rest);
   matches!(rest, "ogg" | "mp3" | "m4a" | "wav" | "opus" | "flac" | "aac")
}

fn clips(message: &Message) -> Vec<Clip> {
   let mut found = Vec::new();
   for attachment in message.attachments() {
      let content_type = attachment.content_type().unwrap_or_default();
      let filename = attachment.filename().unwrap_or_default();
      if !is_audio(&filename, &content_type) {
         continue;
      }
      let Some(url) = attachment.url() else {
         continue;
      };
      let label = if filename.is_empty() {
         "Voice message".to_owned()
      } else {
         filename
      };
      found.push(Clip { label, url });
   }
   found
}

async fn pick(list: &[Clip]) -> Option<u32> {
   if list.len() < 2 {
      return Some(0);
   }
   let options = list
      .iter()
      .map(|clip| Choice {
         label:  clip.label.clone(),
         icon:   None,
         danger: false,
      })
      .collect::<Vec<_>>();
   choose(Some("Which audio?".to_owned()), None, options).await
}

fn open(url: &str) {
   if let Err(err) = open_url(url) {
      write(Level::Warn, &format!("voice-download: {err:?}"));
   }
}

thread_local! {
   static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
}

struct VoiceDownload;

#[sunbird_sdk::plugin(
   description: "Opens a voice message's audio in your browser or copies its link",
   version: "0.1.0",
   author: "OpenCode, port of Vencord VoiceDownload",
   badge: "Ported",
   grants: [],
)]
impl Plugin for VoiceDownload {
   async fn init() -> Result<(), String> {
      let action = MessageAction {
         row: Choice {
            label:  "Voice message".to_owned(),
            icon:   Some(Icon::Mana("Microphone".to_owned())),
            danger: false,
         },
         priority:   0,
         conditional: true,
         children:   vec![
            Choice {
               label:  "Open in browser".to_owned(),
               icon:   Some(Icon::Mana("BrowserLink".to_owned())),
               danger: false,
            },
            Choice {
               label:  "Copy link".to_owned(),
               icon:   Some(Icon::Mana("AngleBrackets".to_owned())),
               danger: false,
            },
         ],
      };
      match add_message_action(0, &action) {
         Ok(handle) => ACTION.set(Some(handle)),
         Err(err) => write(
            Level::Info,
            &format!("voice-download: no message action: {}", err.name()),
         ),
      }
      Ok(())
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      !clips(message).is_empty()
   }

   async fn message_action(_tag: u32, child: Option<u32>, message: &Message) {
      let list = clips(message);
      let Some(index) = pick(&list).await else {
         return;
      };
      let Some(clip) = list.get(index as usize) else {
         return;
      };
      match child {
         Some(1) => {
            copy(&clip.url);
            toast("Voice message link copied");
         },
         _ => open(&clip.url),
      }
   }
}
