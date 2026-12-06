//! Gives each server folder its own picture with `/foldericons`.
//!
//! Port of Equicord's CustomFolderIcons (GPL-3.0). Phoenix's `set-folder-icon`
//! takes a URL and returns a handle, so the plugin keeps one handle per folder.

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::{
   commands_handler::Outcome,
   ui_handler::Event,
};
use sunbird::plugin::{
   commands::{
      Command,
      register_with_options,
   },
   discord::get,
   json::{
      Kind,
      Value,
   },
   types::Place,
   ui::{
      Align,
      Button,
      ButtonStyle,
      Component,
      Input,
      InputStyle,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      open_page,
      set_folder_icon,
      toast,
   },
};

const ROOT: u32 = 0;
const INPUT_BASE: u32 = 1_000;
const CLEAR_BASE: u32 = 1_000_000;

struct Folder {
   id:   u64,
   name: Option<String>,
   icon: Option<String>,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   static PAGE: RefCell<Option<Mounted>> = const { RefCell::new(None) };
   static ICONS: RefCell<HashMap<u64, Mounted>> = RefCell::new(HashMap::new());
   // Node tags are u32, but folder ids are snowflakes, so each row gets an
   // index and this maps it back to the folder.
   static TARGETS: RefCell<HashMap<u32, u64>> = RefCell::new(HashMap::new());
}

async fn folders() -> Result<Vec<Folder>, String> {
   let response = get("/users/@me/settings".to_owned())
      .await
      .map_err(|err| format!("{err:?}"))?;
   if response.status != 200 {
      return Err(format!("Discord answered {}", response.status));
   }
   let settings = Value::parse(&response.body).ok_or("your settings are not JSON")?;
   let list = settings
      .get("guild_folders")
      .ok_or("your settings have no guild_folders")?;
   Ok(list
      .items()
      .into_iter()
      .filter_map(|folder| {
         Some(Folder {
            id:   folder.get("id")?.unsigned()?,
            name: folder
               .get("name")
               .and_then(|name| name.text())
               .filter(|name| !name.is_empty()),
            icon: folder
               .get("icon")
               .and_then(|icon| icon.text())
               .filter(|icon| icon.starts_with("http")),
         })
      })
      .collect())
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn text(value: &str, style: TextStyle, tag: u32) -> Result<Node, String> {
   Node::create(
      tag,
      &Component::Text(Text {
         value: value.to_owned(),
         style,
         color: None,
      }),
   )
   .map_err(|err| err.name().to_owned())
}

async fn show() -> Result<(), String> {
   let found = folders().await?;
   let root = Node::create(ROOT, &Component::Column(stack(Space::Lg, Align::Stretch)))
      .map_err(|err| err.name().to_owned())?;
   root.insert(&text("Server folder icons", TextStyle::Heading, 100)?, None);
   root.insert(
      &text(
         "Paste an image URL for a folder and press Enter. Clear restores Discord's grid of server icons.",
         TextStyle::Muted,
         101,
      )?,
      None,
   );
   if found.is_empty() {
      root.insert(
         &text("You have no server folders yet.", TextStyle::Muted, 102)?,
         None,
      );
   }
   TARGETS.with_borrow_mut(|targets| targets.clear());
   for (index, folder) in found.into_iter().enumerate() {
      let index = index as u32;
      let label = folder
         .name
         .unwrap_or_else(|| format!("Folder {}", folder.id));
      let row = Node::create(
         200 + index,
         &Component::Column(stack(Space::Xs, Align::Stretch)),
      )
      .map_err(|err| err.name().to_owned())?;
      row.insert(&text(&label, TextStyle::Label, 300 + index)?, None);
      let input_tag = INPUT_BASE + index;
      let input = Node::create(
         input_tag,
         &Component::Input(Input {
            initial:     folder.icon.unwrap_or_default(),
            placeholder: "https://example.com/icon.png".to_owned(),
            style:       InputStyle::Plain,
            multiline:   false,
         }),
      )
      .map_err(|err| err.name().to_owned())?;
      row.insert(&input, None);
      let clear_tag = CLEAR_BASE + index;
      let clear = Node::create(
         clear_tag,
         &Component::Button(Button {
            label:    "Clear".to_owned(),
            icon:     None,
            style:    ButtonStyle::Ghost,
            active:   false,
            disabled: false,
         }),
      )
      .map_err(|err| err.name().to_owned())?;
      row.insert(&clear, None);
      TARGETS.with_borrow_mut(|targets| {
         targets.insert(input_tag, folder.id);
         targets.insert(clear_tag, folder.id);
      });
      root.insert(&row, None);
   }
   let mounted = open_page("Server folder icons", &root).map_err(|err| err.name().to_owned())?;
   PAGE.set(Some(mounted));
   Ok(())
}

fn put(folder: u64, url: &str) {
   if let Some(old) = ICONS.with_borrow_mut(|icons| icons.remove(&folder)) {
      drop(old);
   }
   match set_folder_icon(folder, url) {
      Ok(mounted) => {
         ICONS.with_borrow_mut(|icons| icons.insert(folder, mounted));
         toast("Folder icon set");
      },
      Err(err) => toast(&format!("Could not set the folder icon: {}", err.name())),
   }
}

fn clear(folder: u64) {
   if ICONS.with_borrow_mut(|icons| icons.remove(&folder)).is_some() {
      toast("Folder icon cleared");
   }
}

struct CustomFolderIcons;

#[sunbird_sdk::plugin(
   grants: [discord_read, http],
   description: "Sets a picture on a server folder with /foldericons",
   version: "0.1.0",
   author: "OpenCode, port of Equicord CustomFolderIcons",
   badge: "Ported",
)]
impl Plugin for CustomFolderIcons {
   async fn init() -> Result<(), String> {
      let command = register_with_options(
         ROOT,
         "foldericons",
         "Set a picture on a server folder",
         &sunbird_sdk::command_options![
            "folder" => "Folder id, from /foldericons on its own", integer;
            "url" => "Picture URL", text;
         ],
         None,
      )
      .map_err(|err| format!("foldericons command: {}", err.name()))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command(_tag: u32, args: String, _place: Place) -> Outcome {
      let parsed = Value::parse(args.trim());
      let (id, url) = match &parsed {
         Some(value) if value.kind() == Kind::Object => (
            value
               .get("folder")
               .and_then(|folder| folder.integer())
               .map(|folder| folder.to_string())
               .unwrap_or_default(),
            value
               .get("url")
               .and_then(|url| url.text())
               .unwrap_or_default(),
         ),
         _ => {
            let mut parts = args.trim().splitn(2, char::is_whitespace);
            (
               parts.next().unwrap_or("").trim().to_owned(),
               parts.next().unwrap_or("").trim().to_owned(),
            )
         },
      };
      if id.is_empty() && url.is_empty() {
         return match show().await {
            Ok(()) => Outcome::None,
            Err(err) => Outcome::Reply(format!("Could not list folders: {err}")),
         };
      }
      let Ok(id) = id.parse::<u64>() else {
         return Outcome::Reply(
            "Use /foldericons on its own to list folder ids, then pick folder:<id> url:<url>"
               .to_owned(),
         );
      };
      if url.is_empty() {
         return Outcome::Reply("Add url:<http or https picture URL>".to_owned());
      }
      if !url.starts_with("https://") && !url.starts_with("http://") {
         return Outcome::Reply("The icon must be an http or https URL".to_owned());
      }
      put(id, &url);
      Outcome::None
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match event {
         Event::Dismissed if tag == ROOT => {
            PAGE.set(None);
            ICONS.with_borrow_mut(|icons| icons.clear());
            TARGETS.with_borrow_mut(|targets| targets.clear());
         },
         Event::Submit(url) => {
            let Some(folder) = TARGETS.with_borrow(|targets| targets.get(&tag).copied()) else {
               return;
            };
            let url = url.trim();
            if url.is_empty() {
               clear(folder);
            } else if url.starts_with("https://") || url.starts_with("http://") {
               put(folder, url);
            } else {
               toast("The icon must be an http or https URL");
            }
         },
         Event::Press => {
            let Some(folder) = TARGETS.with_borrow(|targets| targets.get(&tag).copied()) else {
               return;
            };
            clear(folder);
         },
         _ => {},
      }
   }
}
