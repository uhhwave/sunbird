use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   storage,
   types::Place,
   ui::{
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      mount,
   },
};
use sunbird_sdk::Slot;

const KEY: &str = "provider";
const PROVIDERS: [&str; 3] = ["Tenor", "Giphy", "Klipy"];

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Button,
}

thread_local! {
   static BUTTON: RefCell<Option<Node>> = const { RefCell::new(None) };
   static MOUNTED: RefCell<Option<Mounted>> = const { RefCell::new(None) };
}

fn chosen() -> usize {
   let name = storage::get(KEY).unwrap_or_default();
   PROVIDERS.iter().position(|provider| *provider == name).unwrap_or(0)
}

fn button(provider: usize) -> Component {
   Component::Button(Button {
      label:    format!("GIF: {}", PROVIDERS[provider]),
      icon:     None,
      style:    ButtonStyle::Secondary,
      active:   false,
      disabled: false,
   })
}

struct BetterGifPicker;

#[sunbird_sdk::plugin(
   tags: Hook,
   grants: [],
   description: "Adds a provider switcher beside the GIF picker's search bar",
   version: "0.1.0",
   author: "OpenCode, port of Vencord BetterGifPicker",
   badge: "Ported",
)]
impl Plugin for BetterGifPicker {
   async fn init() -> Result<(), String> {
      let node = Node::create(Hook::Button.into(), &button(chosen()))
         .map_err(|err| err.name().to_owned())?;
      let mounted = mount(Slot::GifPicker.name(), &node)
         .map_err(|err| err.name().to_owned())?;
      BUTTON.set(Some(node));
      MOUNTED.set(Some(mounted));
      Ok(())
   }

   async fn ui_event(tag: Hook, event: Event, _place: Place) {
      if !matches!(tag, Hook::Button) || !matches!(event, Event::Press) {
         return;
      }
      let next = (chosen() + 1) % PROVIDERS.len();
      let _ = storage::set(KEY, PROVIDERS[next]);
      BUTTON.with_borrow(|node| {
         if let Some(node) = node {
            let _ = node.update(&button(next));
         }
      });
   }
}
