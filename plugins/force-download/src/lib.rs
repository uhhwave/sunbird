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

/// One file a message carries.
struct File {
   label: String,
   url: String,
}

fn files(message: &Message) -> Vec<File> {
   let mut found = Vec::new();
   for attachment in message.attachments() {
      let Some(url) = attachment.url() else {
         continue;
      };
      let filename = attachment.filename().unwrap_or_default();
      found.push(File {
         label: if filename.is_empty() {
            "Attachment".to_owned()
         } else {
            filename
         },
         url,
      });
   }
   found
}

/// `url` with Discord's download flag, so opening it saves the file
/// instead of showing it.
fn download_url(url: &str) -> String {
   let (base, fragment) = match url.split_once('#') {
      Some((base, fragment)) => (base, Some(fragment)),
      None => (url, None),
   };
   let separator = if base.contains('?') { '&' } else { '?' };
   let mut out = format!("{base}{separator}download=1");
   if let Some(fragment) = fragment {
      out.push('#');
      out.push_str(fragment);
   }
   out
}

async fn pick(list: &[File]) -> Option<u32> {
   if list.len() < 2 {
      return Some(0);
   }
   let options = list
      .iter()
      .map(|file| Choice {
         label: file.label.clone(),
         icon: None,
         danger: false,
      })
      .collect::<Vec<_>>();
   choose(Some("Which file?".to_owned()), None, options).await
}

fn open(url: &str) {
   if let Err(err) = open_url(url) {
      write(Level::Warn, &format!("force-download: {err:?}"));
   }
}

thread_local! {
   static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
}

struct ForceDownload;

/// Vencord's ForceDownload as a message action: attachment links open as
/// downloads instead of previews.
#[sunbird_sdk::plugin(
   description: "Force-downloads message attachments instead of opening them",
   version: "0.1.0",
   author: "uhhwave, port of Vencord ForceDownload",
   badge: "Port",
   grants: [],
)]
impl Plugin for ForceDownload {
   async fn init() -> Result<(), String> {
      let action = MessageAction {
         row: Choice {
            label: "Download".to_owned(),
            icon: Some(Icon::Mana("ArrowAngleDownLeft".to_owned())),
            danger: false,
         },
         priority: 0,
         conditional: true,
         children: vec![
            Choice {
               label: "Force download".to_owned(),
               icon: Some(Icon::Mana("BrowserLink".to_owned())),
               danger: false,
            },
            Choice {
               label: "Copy download link".to_owned(),
               icon: Some(Icon::Mana("AngleBrackets".to_owned())),
               danger: false,
            },
         ],
      };
      match add_message_action(0, &action) {
         Ok(handle) => ACTION.set(Some(handle)),
         Err(err) => write(
            Level::Info,
            &format!("force-download: no message action: {}", err.name()),
         ),
      }
      Ok(())
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      !files(message).is_empty()
   }

   async fn message_action(_tag: u32, child: Option<u32>, message: &Message) {
      let list = files(message);
      let Some(index) = pick(&list).await else {
         return;
      };
      let Some(file) = list.get(index as usize) else {
         return;
      };
      let url = download_url(&file.url);
      match child {
         Some(1) => {
            copy(&url);
            toast("Download link copied");
         },
         _ => open(&url),
      }
   }
}
