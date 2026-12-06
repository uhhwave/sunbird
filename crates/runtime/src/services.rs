//! Values plugins share with each other, independent of engine.
//!
//! Both `QuickJS` and WASM store JSON text here, so a service crosses the engine
//! boundary without either guest holding a value the other cannot own. A
//! service belongs to the plugin that provided it and disappears when that
//! plugin unloads.

use std::{
   collections::HashMap,
   sync::{
      LazyLock,
      Mutex,
      PoisonError,
   },
};

#[derive(Clone, Debug)]
struct Service {
   owner: String,
   json:  String,
}

static SERVICES: LazyLock<Mutex<HashMap<String, Service>>> =
   LazyLock::new(|| Mutex::new(HashMap::new()));

fn lock() -> std::sync::MutexGuard<'static, HashMap<String, Service>> {
   SERVICES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Publishes a service. A different plugin cannot replace one already published.
pub fn provide(owner: &str, name: &str, json: String) -> Result<(), String> {
   let mut services = lock();
   if let Some(service) = services.get(name)
      && service.owner != owner
   {
      return Err(format!("service {name} is already provided by {}", service.owner));
   }
   services.insert(
      name.to_owned(),
      Service {
         owner: owner.to_owned(),
         json,
      },
   );
   drop(services);
   Ok(())
}

/// Reads a service's JSON text. The owner is returned so a caller can declare
/// a dependency without knowing which engine provided it.
#[must_use]
pub fn require(name: &str) -> Option<(String, String)> {
   lock()
      .get(name)
      .map(|service| (service.owner.clone(), service.json.clone()))
}

/// Names of all published services, with their owners.
#[must_use]
pub fn list() -> Vec<(String, String)> {
   let mut listed = lock()
      .iter()
      .map(|(name, service)| (name.clone(), service.owner.clone()))
      .collect::<Vec<_>>();
   listed.sort();
   listed
}

/// Drops every service published by `owner`.
pub fn forget(owner: &str) {
   lock().retain(|_, service| service.owner != owner);
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn services_are_owned_and_cleaned_up() {
      forget("a");
      forget("b");
      provide("a", "greet", "\"hello\"".to_owned()).unwrap();
      assert_eq!(require("greet"), Some(("a".to_owned(), "\"hello\"".to_owned())));
      assert!(provide("b", "greet", "\"no\"".to_owned()).is_err());
      provide("a", "greet", "\"bye\"".to_owned()).unwrap();
      assert_eq!(require("greet"), Some(("a".to_owned(), "\"bye\"".to_owned())));
      forget("a");
      assert_eq!(require("greet"), None);
   }
}
