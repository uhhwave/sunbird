//! The composer's Nitro gift button, which `phoenix.ui.hide("composer.gift")`
//! leaves out, and `phoenix.ui.addComposerButton`'s buttons, drawn ahead of
//! the chat bar's own through a detour on the bar's render. The same buttons
//! go in the account row too, for `phoenix.ui.addAccountButton`.

use std::sync::{
   Mutex,
   OnceLock,
   PoisonError,
   atomic::{
      AtomicBool,
      AtomicU32,
      AtomicU8,
      AtomicUsize,
      Ordering,
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::{
   CodePatch,
   apply_all,
   composer::{
      composer_counts,
      composer_gift,
      composer_icons,
      composer_upsell,
   },
};

use crate::gpui::RawAnyElement;

#[cfg(any(x86_desktop, arm64_desktop))]
pub mod input;

static GIFT: OnceLock<CodePatch> = OnceLock::new();
/// Plugins holding the gift button hidden.
static HIDERS: Mutex<usize> = Mutex::new(0);
/// The branch that swaps the Nitro upsell into the character count slot,
/// patched to take its empty path while a counter is held.
static UPSELL: OnceLock<CodePatch> = OnceLock::new();
static UPSELL_HIDDEN: AtomicBool = AtomicBool::new(false);

static COUNTER_ON: AtomicBool = AtomicBool::new(false);
static COUNTER_MAX: AtomicU32 = AtomicU32::new(2000);
static COUNTER_COLOR: AtomicBool = AtomicBool::new(true);
static COUNTER_THREAD: OnceLock<()> = OnceLock::new();

/// Shows the chat input's character counter with `config`, or takes it
/// down with `None`. The count itself is read from the saved draft when
/// the bar renders, and a background poll only forces a redraw when that
/// count moves, so the display catches up to Discord's draft save.
pub fn set_counter(config: Option<(u32, bool)>) {
   match config {
      Some((max, color)) => {
         COUNTER_MAX.store(max, Ordering::Relaxed);
         COUNTER_COLOR.store(color, Ordering::Relaxed);
         let was_on = COUNTER_ON.swap(true, Ordering::AcqRel);
         apply_upsell_hide(true);
         if !was_on {
            invalidate_composers();
         }
         if COUNTER_THREAD.set(()).is_ok() {
            std::thread::spawn(|| {
               let mut last = 0usize;
               loop {
                  if COUNTER_ON.load(Ordering::Acquire) {
                     let count = crate::current_draft_len_utf16().unwrap_or(0);
                     if count != last {
                        last = count;
                        invalidate_composers();
                     }
                  }
                  std::thread::sleep(std::time::Duration::from_millis(100));
               }
            });
         }
      },
      None => {
         if COUNTER_ON.swap(false, Ordering::AcqRel) {
            apply_upsell_hide(false);
            invalidate_composers();
         }
      },
   }
}

/// The held counter's `(limit, coloured)`, while one is held.
pub fn counter_snapshot() -> Option<(u32, bool)> {
   COUNTER_ON.load(Ordering::Acquire).then(|| {
      (
         COUNTER_MAX.load(Ordering::Relaxed),
         COUNTER_COLOR.load(Ordering::Relaxed),
      )
   })
}

/// The composer render generation, bumped by the buttons detour before the
/// original runs. A live count stamped with the current generation was
/// captured during this very render.
static RENDER_GEN: AtomicUsize = AtomicUsize::new(0);
/// The draft length Discord's count slot computed this render, and the
/// generation it belongs to. Zero with a matching generation means the
/// draft is empty.
static LIVE_COUNT: AtomicUsize = AtomicUsize::new(0);
static LIVE_GEN: AtomicUsize = AtomicUsize::new(0);

/// Records the draft behind `(ptr, len)` as this render's live count.
/// Counts UTF-16 units in one byte pass, the way Discord's own length
/// helper does: every non-continuation byte is one unit, and a four-byte
/// lead is a surrogate pair.
fn capture_live(ptr: *const u8, len: usize) {
   if len > 1_000_000 || (ptr.is_null() && len > 0) || (len > 0 && (ptr as usize) < 0x1_0000) {
      return;
   }
   // SAFETY: the count slot passes its live draft text, valid for the call.
   let bytes = if len == 0 {
      &[][..]
   } else {
      unsafe { std::slice::from_raw_parts(ptr, len) }
   };
   let mut units = 0usize;
   for &byte in bytes {
      if byte & 0xC0 != 0x80 {
         units += 1 + usize::from(byte >= 0xF0);
      }
   }
   LIVE_COUNT.store(units, Ordering::Relaxed);
   LIVE_GEN.store(RENDER_GEN.load(Ordering::Relaxed), Ordering::Relaxed);
}

type CountFn = unsafe extern "C" fn(
   *mut RawAnyElement,
   *const u8,
   usize,
   usize,
   usize,
   usize,
) -> *mut RawAnyElement;

macro_rules! count_detour {
   ($name:ident, $orig:ident) => {
      static $orig: OnceLock<CountFn> = OnceLock::new();

      unsafe extern "C" fn $name(
         out: *mut RawAnyElement,
         ptr: *const u8,
         len: usize,
         limit: usize,
         a4: usize,
         a5: usize,
      ) -> *mut RawAnyElement {
         let orig = *$orig
            .get()
            .expect("the count detour only runs once its ORIG is set");
         if COUNTER_ON.load(Ordering::Acquire) {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
               capture_live(ptr, len);
            }));
         }
         // SAFETY: forwards the wrapper's own arguments.
         unsafe { orig(out, ptr, len, limit, a4, a5) }
      }
   };
}

count_detour!(count_detour_0, ORIG_COUNT_0);
count_detour!(count_detour_1, ORIG_COUNT_1);
count_detour!(count_detour_2, ORIG_COUNT_2);
count_detour!(count_detour_3, ORIG_COUNT_3);
count_detour!(count_detour_4, ORIG_COUNT_4);
count_detour!(count_detour_5, ORIG_COUNT_5);

/// Hooks the character count wrappers from [`crate::prepare`], so the
/// counter reads the live draft length Discord computes during the render
/// instead of waiting for its saved draft. False starts stay unhooked.
pub fn install_counts(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let starts = match crate::located::get("composer::composer_counts", || {
      composer_counts(ix)
   }) {
      Ok(starts) => starts,
      Err(err) => {
         log::warn!("composer counts: {err}, the counter reads the saved draft");
         return;
      },
   };
   for (slot, start) in starts.iter().take(6).enumerate() {
      // SAFETY: runs from `prepare` before Discord's threads; each detour
      // takes the wrapper's six arguments and calls it through its ORIG.
      let hooked = unsafe {
         match slot {
            0 => crate::hook_sret::<CountFn>(
               image,
               *start,
               count_detour_0 as *const () as usize,
               "composer count",
            ),
            1 => crate::hook_sret::<CountFn>(
               image,
               *start,
               count_detour_1 as *const () as usize,
               "composer count",
            ),
            2 => crate::hook_sret::<CountFn>(
               image,
               *start,
               count_detour_2 as *const () as usize,
               "composer count",
            ),
            3 => crate::hook_sret::<CountFn>(
               image,
               *start,
               count_detour_3 as *const () as usize,
               "composer count",
            ),
            4 => crate::hook_sret::<CountFn>(
               image,
               *start,
               count_detour_4 as *const () as usize,
               "composer count",
            ),
            _ => crate::hook_sret::<CountFn>(
               image,
               *start,
               count_detour_5 as *const () as usize,
               "composer count",
            ),
         }
      };
      let Some(orig) = hooked else {
         continue;
      };
      match slot {
         0 => {
            let _ = ORIG_COUNT_0.set(orig);
         },
         1 => {
            let _ = ORIG_COUNT_1.set(orig);
         },
         2 => {
            let _ = ORIG_COUNT_2.set(orig);
         },
         3 => {
            let _ = ORIG_COUNT_3.set(orig);
         },
         4 => {
            let _ = ORIG_COUNT_4.set(orig);
         },
         _ => {
            let _ = ORIG_COUNT_5.set(orig);
         },
      }
      log::info!("composer count: hooked a count wrapper @ {start:#x}");
   }
}

/// Hides Discord's Nitro upsell while a character counter is held, so the
/// counter has the corner to itself. No-op on a build whose slot branch was
/// not found.
fn apply_upsell_hide(hide: bool) {
   let (Some(patch), Some(state)) = (UPSELL.get(), phoenix_runtime::state()) else {
      return;
   };
   if UPSELL_HIDDEN.swap(hide, Ordering::AcqRel) == hide {
      return;
   }
   // SAFETY: the patch is one whole instruction (an x86 opcode byte or an
   // arm64 word), so a thread at the branch reads the old or new form whole.
   if let Err(err) = unsafe { apply_all(&state.image, std::slice::from_ref(patch), hide) } {
      log::error!("composer upsell: {err}");
      UPSELL_HIDDEN.store(!hide, Ordering::Release);
   }
}

/// Finds the gift button's branch from [`crate::prepare`], while the locator
/// indexes are built.
pub fn install(ix: &crate::located::LazyIndex<'_>) {
   match crate::located::get("composer::composer_gift", || composer_gift(ix)) {
      Ok(patch) => {
         let _ = GIFT.set(patch);
      },
      Err(err) => log::warn!("composer gift: {err}, the gift button stays"),
   }
   match crate::located::get("composer::composer_upsell", || composer_upsell(ix)) {
      Ok(patch) => {
         let _ = UPSELL.set(patch);
      },
      Err(err) => log::warn!("composer upsell: {err}, the Nitro upsell stays"),
   }
}

/// Hides the gift button until the matching `hide_gift(false)`. False when
/// this build's button was not found.
pub fn hide_gift(hide: bool) -> bool {
   let (Some(patch), Some(state)) = (GIFT.get(), phoenix_runtime::state()) else {
      return false;
   };
   let mut hiders = HIDERS.lock().unwrap_or_else(PoisonError::into_inner);
   let next = if hide {
      *hiders + 1
   } else {
      hiders.saturating_sub(1)
   };
   if (*hiders > 0) != (next > 0) {
      // SAFETY: all patch bytes lie in one aligned word, which the locator
      // checked, so a thread at the branch reads the old or the new opcode
      // whole.
      let written = unsafe { apply_all(&state.image, std::slice::from_ref(patch), hide) };
      if let Err(err) = written {
         log::error!("composer gift: {err}");
         return false;
      }
   }
   *hiders = next;
   true
}

#[cfg(x86_desktop)]
static GIF_HIDDEN: AtomicBool = AtomicBool::new(false);
static STICKER_HIDDEN: AtomicBool = AtomicBool::new(false);
static APPS_HIDDEN: AtomicBool = AtomicBool::new(false);
#[cfg(x86_desktop)]
static GIF_HIDERS: Mutex<usize> = Mutex::new(0);
static STICKER_HIDERS: Mutex<usize> = Mutex::new(0);
static APPS_HIDERS: Mutex<usize> = Mutex::new(0);

/// The GIF icon literal the row passes to the shared button builder.
#[cfg(x86_desktop)]
static GIF_ICON: OnceLock<usize> = OnceLock::new();

/// Hooks the GIF, sticker, and apps buttons from [`crate::prepare`]. While a
/// plugin holds the matching `phoenix.ui.hide` id, the detours forward a
/// cleared show flag instead, so Discord builds no button at all. Building or
/// mutating elements in these detours crashes GPUI layout on this build, so
/// nothing is created or rewritten here.
pub fn install_icons(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("composer::composer_icons", || composer_icons(ix)) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("composer icons: {err}, GIF, sticker and apps buttons stay");
         return;
      },
   };
   if let Some((site, icon)) = found.gif {
      #[cfg(x86_desktop)]
      {
         // SAFETY: runs from `prepare` before Discord's threads; `gif_detour`
         // takes the builder's eight arguments and calls it through `ORIG_GIF`.
         if let Some(orig) = unsafe {
            crate::hook_call::<GifFn>(
               image,
               site,
               gif_detour as *const () as usize,
               "composer GIF button",
            )
         } {
            let _ = GIF_ICON.set(icon);
            let _ = ORIG_GIF.set(orig);
            log::info!("composer GIF: hooked the button's build @ {site:#x}");
         }
      }
      #[cfg(not(x86_desktop))]
      {
         let _ = (image, site, icon);
         log::warn!("composer GIF: call-site hooks are x86 only, the GIF button stays");
      }
   }
   if let Some(target) = found.sticker {
      // SAFETY: runs from `prepare` before Discord's threads; `sticker_detour`
      // takes the wrapper's four arguments and calls it through `ORIG_STICKER`.
      if let Some(orig) = unsafe {
         crate::hook_sret::<WrapperFn>(
            image,
            target,
            sticker_detour as *const () as usize,
            "composer sticker button",
         )
      } {
         let _ = ORIG_STICKER.set(orig);
         log::info!("composer sticker: hooked the button @ {target:#x}");
      }
   }
   if let Some(target) = found.apps {
      // SAFETY: as above, with `apps_detour` and `ORIG_APPS`.
      if let Some(orig) = unsafe {
         crate::hook_sret::<WrapperFn>(
            image,
            target,
            apps_detour as *const () as usize,
            "composer apps button",
         )
      } {
         let _ = ORIG_APPS.set(orig);
         log::info!("composer apps: hooked the button @ {target:#x}");
      }
   }
}

/// Hides the GIF button until the matching `hide_gif(false)`. False when this
/// build's button was not found.
#[cfg(x86_desktop)]
pub fn hide_gif(hide: bool) -> bool {
   set_hidden(&GIF_HIDDEN, &GIF_HIDERS, ORIG_GIF.get().is_some(), hide)
}

/// Hides the GIF button until the matching `hide_gif(false)`. False when this
/// build's button was not found.
#[cfg(not(x86_desktop))]
pub fn hide_gif(_hide: bool) -> bool {
   false
}

/// Hides the sticker button until the matching `hide_sticker(false)`.
pub fn hide_sticker(hide: bool) -> bool {
   set_hidden(
      &STICKER_HIDDEN,
      &STICKER_HIDERS,
      ORIG_STICKER.get().is_some(),
      hide,
   )
}

/// Hides the apps button until the matching `hide_apps(false)`.
pub fn hide_apps(hide: bool) -> bool {
   set_hidden(&APPS_HIDDEN, &APPS_HIDERS, ORIG_APPS.get().is_some(), hide)
}

fn set_hidden(hidden: &AtomicBool, hiders: &Mutex<usize>, installed: bool, hide: bool) -> bool {
   if !installed {
      return false;
   }
   let mut hiders = hiders.lock().unwrap_or_else(PoisonError::into_inner);
   let before = *hiders > 0;
   *hiders = if hide {
      *hiders + 1
   } else {
      hiders.saturating_sub(1)
   };
   let after = *hiders > 0;
   drop(hiders);
   if before != after {
      hidden.store(after, Ordering::Release);
      invalidate_composers();
   }
   true
}

fn invalidate_composers() {
   #[cfg(any(x86_desktop, target_os = "macos"))]
   crate::redraw::invalidate_composers_or_fallback();
   #[cfg(not(any(x86_desktop, target_os = "macos")))]
   crate::accessories::invalidate_discord_windows();
}

type WrapperFn =
   unsafe extern "C" fn(*mut RawAnyElement, usize, usize, usize) -> *mut RawAnyElement;
static ORIG_STICKER: OnceLock<WrapperFn> = OnceLock::new();
static ORIG_APPS: OnceLock<WrapperFn> = OnceLock::new();

unsafe extern "C" fn sticker_detour(
   out: *mut RawAnyElement,
   a1: usize,
   a2: usize,
   a3: usize,
) -> *mut RawAnyElement {
   let orig = *ORIG_STICKER
      .get()
      .expect("the detour only runs once ORIG_STICKER is set");
   // The cleared flag makes the wrapper build no button.
   let a2 = if STICKER_HIDDEN.load(Ordering::Acquire) { 0 } else { a2 };
   // SAFETY: forwards the wrapper's own arguments.
   unsafe { orig(out, a1, a2, a3) }
}

unsafe extern "C" fn apps_detour(
   out: *mut RawAnyElement,
   a1: usize,
   a2: usize,
   a3: usize,
) -> *mut RawAnyElement {
   let orig = *ORIG_APPS
      .get()
      .expect("the detour only runs once ORIG_APPS is set");
   // The cleared flag makes the wrapper build no button.
   let a2 = if APPS_HIDDEN.load(Ordering::Acquire) { 0 } else { a2 };
   // SAFETY: forwards the wrapper's own arguments.
   unsafe { orig(out, a1, a2, a3) }
}

#[cfg(x86_desktop)]
type GifFn = unsafe extern "C" fn(
   *mut RawAnyElement,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
) -> *mut RawAnyElement;
#[cfg(x86_desktop)]
static ORIG_GIF: OnceLock<GifFn> = OnceLock::new();

#[cfg(x86_desktop)]
unsafe extern "C" fn gif_detour(
   out: *mut RawAnyElement,
   a1: usize,
   a2: usize,
   a3: usize,
   a4: usize,
   a5: usize,
   a6: usize,
   a7: usize,
) -> *mut RawAnyElement {
   let orig = *ORIG_GIF
      .get()
      .expect("the detour only runs once ORIG_GIF is set");
   // The cleared flag makes the shared builder build no button.
   let a6 = if GIF_HIDDEN.load(Ordering::Acquire) && GIF_ICON.get() == Some(&a2) {
      0
   } else {
      a6
   };
   // SAFETY: forwards the builder's own arguments.
   unsafe { orig(out, a1, a2, a3, a4, a5, a6, a7) }
   }

/// DM sidebar rows `phoenix.ui.hide` takes by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
   Nitro,
   Shop,
   Quests,
}

impl Row {
   const ALL: [Self; 3] = [Self::Nitro, Self::Shop, Self::Quests];

   pub fn named(name: &str) -> Option<Self> {
      match name {
         "dm.nitro" => Some(Self::Nitro),
         "dm.shop" => Some(Self::Shop),
         "dm.quests" => Some(Self::Quests),
         _ => None,
      }
   }

   /// The `Div::id`s that draw the row.
   const fn ids(self) -> &'static [&'static [u8]] {
      match self {
         Self::Nitro => &[b"dm-nitro-row"],
         Self::Shop => &[b"dm-shop-row", b"dm-shop-row-item"],
         Self::Quests => &[b"dm-quests"],
      }
   }

   const fn bit(self) -> u8 {
      1 << self as u8
   }
}

/// The [`Row`]s plugins hold hidden, one bit each.
static HIDDEN_ROWS: AtomicU8 = AtomicU8::new(0);

/// Hides exactly `rows`, redrawing when that changes what shows.
pub fn hide_rows(rows: impl Iterator<Item = Row>) {
   let bits = rows.fold(0, |bits, row| bits | row.bit());
   if HIDDEN_ROWS.swap(bits, Ordering::AcqRel) != bits {
      crate::accessories::invalidate_discord_windows();
   }
}

fn row_hidden(id: &[u8]) -> bool {
   let bits = HIDDEN_ROWS.load(Ordering::Acquire);
   bits != 0
      && Row::ALL
         .into_iter()
         .any(|row| bits & row.bit() != 0 && row.ids().contains(&id))
}

#[cfg(any(x86_desktop, target_os = "macos"))]
pub fn active_view() -> Option<crate::redraw::EntityId> {
   ACTIVE_VIEW.get()
}

#[cfg(any(x86_desktop, target_os = "macos"))]
thread_local! {
   static ACTIVE_VIEW: std::cell::Cell<Option<crate::redraw::EntityId>> =
      const { std::cell::Cell::new(None) };
}

pub mod buttons {
   use std::{
      cell::Cell,
      ffi::c_void,
      panic::{
         self,
         AssertUnwindSafe,
      },
      ptr,
      sync::{
         Mutex,
         OnceLock,
         PoisonError,
         atomic::Ordering,
         mpsc,
      },
   };

   use phoenix_hook::image::Image;
   use phoenix_runtime::wasm::{
      OWNED,
      imports,
   };
   use phoenix_sigs::locate::{
      clickable,
      composer,
   };

   use crate::{
      accessories,
      gpui,
      gpui::{
         BtnSize,
         BtnVariant,
         RawAnyElement,
         RawDiv,
         RcFnVtbl,
         W_FULL,
         build_raw_button,
         flex,
         gpui_px,
         gpui_rems,
         h_row,
         push_any,
         push_div,
         push_raw_button,
         raw_div,
         str_to_any,
         style_div,
         svg_any,
         write_any,
      },
      js,
      modal,
   };

   /// A plugin button as the render draws it: its icon, else its label, in
   /// its `tint` while it has one.
   pub struct Button {
      pub id:    u64,
      pub label: String,
      /// The plugin's ARGB tint.
      pub tint:       Option<u32>,
      /// An ARGB box behind the icon, like the account row's muted mic.
      pub background: Option<u32>,
      /// The SVG the plugin passed as its icon, registered for drawing.
      pub icon:       Option<&'static str>,
   }

   /// Where a plugin button goes.
   #[derive(Clone, Copy, PartialEq, Eq)]
   pub enum Place {
      /// The chat bar, ahead of the emoji button.
      Composer,
      /// The account row at the foot of the channel list, ahead of Mute.
      Account,
   }

   static BUTTONS: Mutex<Vec<Button>> = Mutex::new(Vec::new());
   static ACCOUNT: Mutex<Vec<Button>> = Mutex::new(Vec::new());

   fn list(place: Place) -> &'static Mutex<Vec<Button>> {
      match place {
         Place::Composer => &BUTTONS,
         Place::Account => &ACCOUNT,
      }
   }

   type RenderFn = unsafe extern "C" fn(usize, usize, usize, usize, usize) -> RawAnyElement;

   static ORIG: OnceLock<RenderFn> = OnceLock::new();

   pub fn ready() -> bool {
      ORIG.get().is_some()
   }

   /// Adds or replaces the button with `button.id` in `place` and redraws.
   pub fn set(place: Place, button: Button) {
      let mut buttons = list(place).lock().unwrap_or_else(PoisonError::into_inner);
      match buttons.iter_mut().find(|known| known.id == button.id) {
         Some(known) => *known = button,
         None => buttons.push(button),
      }
      drop(buttons);
      match place {
         Place::Composer => invalidate_composers(),
         Place::Account => accessories::invalidate_discord_windows(),
      }
   }

   /// Whether the chat bar's button row is hooked in this build.
   pub fn hooked() -> bool {
      ORIG.get().is_some()
   }

   /// Whether account row buttons are drawn in this build: the account row
   /// renders with the user panel, and its microphone pair is found through
   /// `Div::id`.
   pub fn account_hooked() -> bool {
      ORIG_ID.get().is_some() && crate::user_panel::hooked()
   }

   /// Stops drawing the buttons `ids`, wherever they are.
   pub fn remove(ids: &[u64]) {
      let [composer_changed, account_changed] = [Place::Composer, Place::Account].map(|place| {
         let mut buttons = list(place).lock().unwrap_or_else(PoisonError::into_inner);
         let before = buttons.len();
         buttons.retain(|button| !ids.contains(&button.id));
         buttons.len() != before
      });
      if account_changed {
         accessories::invalidate_discord_windows();
      } else if composer_changed {
         invalidate_composers();
      }
   }

   pub(super) fn invalidate_composers() {
      #[cfg(any(x86_desktop, target_os = "macos"))]
      crate::redraw::invalidate_composers_or_fallback();
      #[cfg(not(any(x86_desktop, target_os = "macos")))]
      accessories::invalidate_discord_windows();
   }

   /// Hooks the chat bar's button row from [`crate::prepare`].
   pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
      let func = match crate::located::get("composer::composer_buttons", || {
         composer::composer_buttons(ix)
      }) {
         Ok(func) => func,
         Err(err) => {
            log::warn!("composer buttons: {err}, plugin buttons stay off");
            return;
         },
      };
      // SAFETY: runs from `prepare` before Discord's threads, and `detour` has
      // the render's signature on every desktop, five arguments and an
      // `AnyElement` returned through the return slot.
      let Some(orig) = (unsafe {
         crate::hook::<RenderFn>(
            image,
            func,
            detour as *const () as usize,
            "composer buttons: hook failed",
         )
      }) else {
         return;
      };
      let _ = ORIG.set(orig);
      log::info!("composer buttons: hooked the button row @ {func:#x}");
      install_ids(image);
      #[cfg(any(x86_desktop, arm64_desktop))]
      if ids_hooked() {
         super::input::install(ix);
      }
      install_tooltips(ix);
   }

   type DivIdFn = unsafe extern "C" fn(*mut RawDiv, *mut RawDiv, *const u8, usize) -> *mut RawDiv;

   static ORIG_ID: OnceLock<DivIdFn> = OnceLock::new();

   thread_local! {
      /// Whether this thread is inside the chat bar's render.
      static IN_BAR: Cell<bool> = const { Cell::new(false) };
   }

   /// The emoji button's wrapper, which the plugin buttons join.
   const ANCHOR: &[u8] = b"emoji-tooltip";
   /// The account row's microphone button and its menu chevron, which the
   /// account buttons go ahead of.
   const ACCOUNT_ANCHOR: &[u8] = b"account-input-pair";
   /// The account row's buttons are 2rem boxes around 1.25rem icons.
   const ACCOUNT_PAD_REMS: f32 = 0.375;
   const ACCOUNT_GAP_REMS: f32 = 0.5;
   /// The chat bar's icons sit 2.5rem apart, so they follow Discord's zoom:
   /// 1.25rem boxes with 1.25rem between ours, and less before the emoji
   /// button, whose element is wider than its icon.
   const ICON_REMS: f32 = 1.25;
   const GAP_REMS: f32 = 1.25;
   const EMOJI_GAP_REMS: f32 = 0.875;
   /// The bar puts less before the emoji button's wrapper than between its
   /// other buttons, measured 0.375rem short.
   const LEAD_REMS: f32 = 0.375;
   /// `CursorStyle::PointingHand`.
   const CURSOR_POINTING_HAND: u8 = 5;

   /// Hooks `Div::id`, where the chat bar names the emoji button's wrapper.
   /// arm64 returns the div through `x8`, which `hook_sret` adapts.
   fn install_ids(image: &Image<'static>) {
      let addr = crate::modal::DIV_ID.load(Ordering::Acquire);
      if addr == 0 {
         return;
      }
      // SAFETY: runs from `prepare` before Discord's threads, and `id_detour`
      // has `Div::id`'s signature with the return slot first.
      if let Some(orig) = unsafe {
         crate::hook_sret::<DivIdFn>(
            image,
            addr,
            id_detour as *const () as usize,
            "composer buttons: Div::id hook failed",
         )
      } {
         let _ = ORIG_ID.set(orig);
      }
   }

   unsafe extern "C" fn id_detour(
      out: *mut RawDiv,
      div: *mut RawDiv,
      id: *const u8,
      len: usize,
   ) -> *mut RawDiv {
      const DISPLAY_NONE: u8 = 3;
      let orig = *ORIG_ID
         .get()
         .expect("the detour only runs once ORIG_ID is set");
      // SAFETY: forwards `Div::id`'s own arguments.
      let out = unsafe { orig(out, div, id, len) };
      if out.is_null() || id.is_null() {
         return out;
      }
      // SAFETY: the id, `len` bytes.
      let id = unsafe { std::slice::from_raw_parts(id, len) };
      if super::row_hidden(id) {
         // SAFETY: `out` holds the div `Div::id` just returned.
         style_div(unsafe { &mut *out }, |s| s.set(s.at.display, DISPLAY_NONE));
      }
      let in_bar = IN_BAR.get();
      let in_panel = crate::user_panel::inside();
      #[cfg(any(x86_desktop, arm64_desktop))]
      if in_bar && id == b"composer-field" {
         super::input::FIELD_DRAWN.set(true);
      }
      #[cfg(any(x86_desktop, target_os = "macos"))]
      if in_bar && id == b"autocomplete-listbox" {
         super::input::LIST_DRAWN.set(true);
      }
      if in_bar && id == ANCHOR {
         let _ = panic::catch_unwind(AssertUnwindSafe(|| join(out)));
      } else if in_panel && id == crate::user_panel::ANCHOR {
         crate::user_panel::join(out);
      } else if in_panel && id == ACCOUNT_ANCHOR {
         let _ = panic::catch_unwind(AssertUnwindSafe(|| join_account(out)));
      }
      out
   }

   /// Whether `Div::id` is hooked, which `phoenix.ui.addUserPanel` draws
   /// through too.
   pub fn ids_hooked() -> bool {
      ORIG_ID.get().is_some()
   }

   /// Lays the emoji button's wrapper out as a row and puts the plugin buttons
   /// in it, ahead of the emoji button Discord adds next.
   fn join(wrapper: *mut RawDiv) {
      const ALIGN_CENTER: u8 = 4;
      let buttons = BUTTONS.lock().unwrap_or_else(PoisonError::into_inner);
      if buttons.is_empty() {
         return;
      }
      // SAFETY: `wrapper` holds the div `Div::id` just returned, and gets back
      // the div it becomes.
      let div = unsafe { ptr::read(wrapper) };
      let Some(mut div) = flex(div) else {
         return;
      };
      style_div(&mut div, |s| {
         s.lengths(&s.at.gap, gpui_rems(EMOJI_GAP_REMS));
         s.set(s.at.align_items, ALIGN_CENTER);
      });
      let Some(mut ours) = h_row(0.0, false) else {
         return;
      };
      style_div(&mut ours, |s| {
         s.lengths(&s.at.gap, gpui_rems(GAP_REMS));
         s.length(s.at.padding[3], gpui_rems(LEAD_REMS));
      });
      for button in buttons.iter() {
         if let Some(cell) = icon_button(button, 0.0) {
            ours = push_cell(ours, cell, button, "sunbird-composer");
         }
      }
      drop(buttons);
      div = push_div(div, ours);
      // SAFETY: as above.
      unsafe { ptr::write(wrapper, div) };
   }

   /// Puts the account buttons first in the microphone pair, so they sit
   /// ahead of Mute, in boxes the size of the row's own buttons.
   fn join_account(pair: *mut RawDiv) {
      let buttons = ACCOUNT.lock().unwrap_or_else(PoisonError::into_inner);
      if buttons.is_empty() {
         return;
      }
      let Some(mut ours) = h_row(0.0, false) else {
         return;
      };
      // Apart from each other and from Mute, so a boxed button reads as its own.
      style_div(&mut ours, |s| {
         s.lengths(&s.at.gap, gpui_rems(ACCOUNT_GAP_REMS));
         s.length(s.at.padding[1], gpui_rems(ACCOUNT_GAP_REMS));
      });
      for button in buttons.iter() {
         if let Some(cell) = icon_button(button, ACCOUNT_PAD_REMS) {
            ours = push_cell(ours, cell, button, "sunbird-account");
         }
      }
      drop(buttons);
      // SAFETY: `pair` holds the div `Div::id` just returned, and gets back the
      // div it becomes.
      let div = unsafe { ptr::read(pair) };
      // SAFETY: as above.
      unsafe { ptr::write(pair, push_div(div, ours)) };
   }

   /// `row` with `cell` added, inside a tooltip of `button`'s label when
   /// tooltips were found. `prefix` names the tooltip's element.
   fn push_cell(mut row: RawDiv, cell: RawDiv, button: &Button, prefix: &str) -> RawDiv {
      match CLICKABLE.get() {
         Some(found) => {
            push_any(&mut row, &mut tooltipped(cell, button, found, prefix));
            row
         },
         None => push_div(row, cell),
      }
   }

   /// Mana's `Clickable`, which the buttons sit in for their tooltips.
   static CLICKABLE: OnceLock<clickable::Clickable> = OnceLock::new();
   /// Bytes a `Clickable` is built in.
   const CLICKABLE_CAP: usize = 0x400;
   /// `TooltipPlacement::Above`.
   const TOOLTIP_ABOVE: u8 = 0;

   fn install_tooltips(ix: &crate::located::LazyIndex<'_>) {
      let found = crate::located::get("clickable::clickable", || clickable::clickable(ix))
         .and_then(callable)
         .and_then(|found| {
            let div = gpui::layout().map(|layout| layout.div.size);
            if found.size > CLICKABLE_CAP
               || found.inner + found.inner_size > found.size
               || div != Some(found.inner_size)
            {
               return Err(format!(
                  "Clickable is {:#x} bytes with a {:#x}-byte Div, not {div:x?}",
                  found.size, found.inner_size
               ));
            }
            Ok(found)
         });
      match found {
         Ok(found) => {
            let _ = CLICKABLE.set(found);
         },
         Err(err) => log::warn!("composer buttons: {err}, buttons have no tooltips"),
      }
   }

   /// `found` with `new` and `into_any` callable with the return slot first,
   /// as arm64 takes it in `x8`.
   fn callable(found: clickable::Clickable) -> Result<clickable::Clickable, String> {
      if crate::X86_CODE {
         return Ok(found);
      }
      let thunk = |func: usize| {
         phoenix_hook::image::sret_caller(func)
            .ok_or_else(|| format!("no memory for a Clickable thunk to {func:#x}"))
      };
      Ok(clickable::Clickable {
         new: thunk(found.new)?,
         into_any: thunk(found.into_any)?,
         ..found
      })
   }

   /// `cell` inside a Mana `Clickable` labeled `button.label`, which shows the
   /// label as its tooltip above the button.
   fn tooltipped(
      cell: RawDiv,
      button: &Button,
      found: &clickable::Clickable,
      prefix: &str,
   ) -> RawAnyElement {
      type NewFn =
         unsafe extern "C" fn(*mut u8, *const u8, usize, *mut gpui::SharedString) -> *mut u8;
      type IntoAnyFn = unsafe extern "C" fn(*mut RawAnyElement, *mut u8) -> *mut RawAnyElement;
      let mut inner = std::mem::MaybeUninit::<RawAnyElement>::uninit();
      write_any(cell, inner.as_mut_ptr());
      let id = gpui::intern_str(&format!("{prefix}-{}", button.id));
      let mut label = gpui::SharedString::from_str(&button.label);
      let mut built = gpui::Scratch::<CLICKABLE_CAP>::zeroed();
      let mut out = std::mem::MaybeUninit::<RawAnyElement>::uninit();
      // SAFETY: `found` was located and checked at install: `new` builds a
      // `found.size`-byte `Clickable`, which `built` holds, taking the label;
      // its `Div`, as large as ours, sits in it at `found.inner`, the
      // placement byte at `found.tooltip`; and `into_any` consumes it.
      unsafe {
         let mut inner = inner.assume_init();
         let new = std::mem::transmute::<usize, NewFn>(found.new);
         let into_any = std::mem::transmute::<usize, IntoAnyFn>(found.into_any);
         new(built.as_mut_ptr(), id.as_ptr(), id.len(), &raw mut label);
         // The inner `Div` need not sit aligned, so it moves out and back.
         let at = built.as_mut_ptr().add(found.inner);
         let mut div = RawDiv::zeroed();
         ptr::copy_nonoverlapping(at, div.as_mut_ptr(), found.inner_size);
         push_any(&mut div, &mut inner);
         ptr::copy_nonoverlapping(div.as_mut_ptr(), at, found.inner_size);
         built.put(found.tooltip, TOOLTIP_ABOVE);
         into_any(out.as_mut_ptr(), built.as_mut_ptr());
         out.assume_init()
      }
   }
   /// `button` drawn like the chat bar's own, with its label as a tooltip
   /// where Mana's `Clickable` was found.
   pub fn element(button: &Button) -> Option<RawAnyElement> {
      let cell = icon_button(button, 0.0)?;
      match CLICKABLE.get() {
         Some(found) => Some(tooltipped(cell, button, found, "sunbird-gif")),
         None => gpui::div_any(cell),
      }
   }

   /// A button drawn like the chat bar's own: its icon in Discord's
   /// interactive icon color, or the plugin's tint while it has one, with
   /// `pad_rems` around it.
   fn icon_button(button: &Button, pad_rems: f32) -> Option<RawDiv> {
      let color = button.tint.map_or_else(
         || crate::mana_theme::color_to_hsla(crate::mana_theme::sunbird_palette().icon, None),
         gpui::argb_to_hsla,
      );
      let mut cell = h_row(0.0, false)?;
      style_div(&mut cell, |s| {
         s.set(s.at.mouse_cursor, CURSOR_POINTING_HAND);
         if pad_rems > 0.0 {
            s.lengths(&s.at.padding, gpui_rems(pad_rems));
         }
         if let Some(background) = button.background {
            s.solid_background(gpui::argb_to_hsla(background));
            s.lengths(&s.at.corner_radii, gpui_rems(0.5));
         }
      });
      if let Some(mut icon) = button
         .icon
         .and_then(|path| svg_any(path, gpui_rems(ICON_REMS), color))
      {
         push_any(&mut cell, &mut icon);
      } else {
         let mut label = raw_div()?;
         style_div(&mut label, |s| {
            s.length(s.at.font_size, gpui_px(13.0));
            s.length(s.at.line_height, gpui_px(18.0));
            s.hsla(s.at.text_color, color);
         });
         let mut text = str_to_any(&button.label)?;
         push_any(&mut label, &mut text);
         cell = push_div(cell, label);
      }
      // The id is never 0, so the data pointer is never null.
      modal::listen_mouse_down(&mut cell, button.id as *mut u8, &MOUSE_VTBL);
      Some(cell)
   }

   /// A press on a plugin button. It is zero-sized, so the button's id rides in
   /// its data pointer, which GPUI never reads or frees.
   static MOUSE_VTBL: RcFnVtbl = RcFnVtbl {
      drop_in_place: noop_drop as *const c_void,
      size:          0,
      align:         1,
      call_once:     mouse_press as *const c_void,
      call_mut:      mouse_press as *const c_void,
      call:          mouse_press as *const c_void,
      extra:         ptr::null(),
   };

   const unsafe extern "C" fn noop_drop(_data: *mut u8) {}

   /// Rust ABI like the `Fn::call` slot it fills, see `modal::scrim_press`.
   unsafe fn mouse_press(
      data: *const u8,
      _event: *mut u8,
      phase: u8,
      hitbox: *const c_void,
      window: *const c_void,
      _app: *mut u8,
   ) {
      let _ = panic::catch_unwind(|| {
         if phase == modal::PHASE_BUBBLE && modal::hovered(hitbox, window) {
            let _ = worker().send(data as u64);
         }
      });
   }

   unsafe extern "C" fn detour(
      a0: usize,
      a1: usize,
      a2: usize,
      a3: usize,
      a4: usize,
   ) -> RawAnyElement {
      let orig = *ORIG.get().expect("the detour only runs once ORIG is set");
      // The emoji button's wrapper is named while the bar renders.
      let in_bar = IN_BAR.replace(true);
      #[cfg(any(x86_desktop, arm64_desktop))]
      let previous_field = super::input::FIELD_DRAWN.replace(false);
      #[cfg(any(x86_desktop, target_os = "macos"))]
      let previous_list = super::input::LIST_DRAWN.replace(false);
      #[cfg(any(x86_desktop, target_os = "macos"))]
      // SAFETY: these are the original arguments in the slots checked by view_notify.
      let previous_view = unsafe { scope_view(a3, a4) };
      super::RENDER_GEN.fetch_add(1, Ordering::Relaxed);
      // SAFETY: forwards every argument to the render.
      let mut out = unsafe { orig(a0, a1, a2, a3, a4) };
      #[cfg(any(x86_desktop, target_os = "macos"))]
      super::ACTIVE_VIEW.set(previous_view);
      IN_BAR.set(in_bar);
      #[cfg(any(x86_desktop, arm64_desktop))]
      if super::input::FIELD_DRAWN.replace(previous_field) {
         // SAFETY: the render has released its child borrows. Its pane,
         // Window and Context stay live until this detour returns.
         unsafe { super::input::apply(a0, a1, a3, a4) };
      }
      #[cfg(any(x86_desktop, target_os = "macos"))]
      super::input::LIST_DRAWN.set(previous_list);
      let _ = panic::catch_unwind(AssertUnwindSafe(|| {
         decorate(&raw mut out);
         append_counter(&raw mut out);
      }));
      out
   }

   #[cfg(any(x86_desktop, target_os = "macos"))]
   unsafe fn scope_view(window: usize, cx: usize) -> Option<crate::redraw::EntityId> {
      use crate::redraw;
      if !redraw::available() || cx == 0 {
         return super::ACTIVE_VIEW.replace(None);
      }
      // SAFETY: the locator verifies the hidden result slot, the Window,
      // and that this UI-thread render reads the App at the start of Context.
      let view = unsafe {
         let app = ptr::with_exposed_provenance::<*mut c_void>(cx).read();
         redraw::observe_app(app);
         redraw::read_current_view(ptr::with_exposed_provenance_mut::<c_void>(window))
      };
      super::ACTIVE_VIEW.replace(view)
   }

   /// Puts the plugin buttons in a row ahead of the element `sret` holds, on
   /// desktops without the `Div::id` hook.
   fn decorate(sret: *mut RawAnyElement) {
      // Where the buttons join the emoji button, the bar is left as is.
      if ORIG_ID.get().is_some() {
         return;
      }
      let buttons = BUTTONS.lock().unwrap_or_else(PoisonError::into_inner);
      if buttons.is_empty() {
         return;
      }
      let Some(mut row) = h_row(4.0, false) else {
         return;
      };
      for button in buttons.iter() {
         let variant = if button.tint.is_some() {
            BtnVariant::Primary
         } else {
            BtnVariant::Secondary
         };
         let id = format!("sunbird-composer-{}", button.id);
         if let Some(built) = build_raw_button(
            &id,
            &button.label,
            variant,
            BtnSize::Small,
            &raw const PRESS_VTBL,
            button.id,
         ) {
            row = push_raw_button(row, built);
         }
      }
      drop(buttons);
      let Some(mut bar) = raw_div() else {
         return;
      };
      // The bar fills its parent, so it shrinks to the width the buttons leave.
      style_div(&mut row, |style| style.length(style.at.size[0], W_FULL));
      style_div(&mut bar, |style| {
         style.length(style.at.size[0], W_FULL);
         style.length(style.at.min_size[0], gpui_px(0.0));
         style.float(style.at.flex_shrink, 1.0);
      });
      // SAFETY: moves the rendered element out of `sret`, which gets it back or
      // the row holding it.
      let mut orig = unsafe { ptr::read(sret) };
      if !push_any(&mut bar, &mut orig) {
         // SAFETY: puts back the element read above, which nothing took.
         unsafe { ptr::write(sret, orig) };
         return;
      }
      write_any(push_div(row, bar), sret);
   }

   /// Appends the character counter at the chat bar's bottom right,
   /// while a plugin holds it and the draft is not empty.
   fn append_counter(sret: *mut RawAnyElement) {
      let Some((max, colorize)) = super::counter_snapshot() else {
         return;
      };
      // Prefer the live length Discord's count slot computed during this
      // render (same generation); fall back to the saved draft when the
      // slot did not run.
      let count = if super::LIVE_GEN.load(Ordering::Relaxed)
         == super::RENDER_GEN.load(Ordering::Relaxed)
      {
         super::LIVE_COUNT.load(Ordering::Relaxed)
      } else {
         crate::current_draft_len_utf16().unwrap_or(0)
      };
      if count == 0 {
         return;
      }
      let pal = crate::mana_theme::sunbird_palette();
      let max64 = u64::from(max);
      let count64 = count as u64;
      let color = if !colorize {
         crate::mana_theme::color_to_hsla(pal.text, None)
      } else if count64 * 4 < max64 * 3 {
         crate::mana_theme::color_to_hsla(pal.text_muted, None)
      } else if count64 * 10 < max64 * 9 {
         crate::mana_theme::color_to_hsla(phoenix_themes::Color::rgb(0xF5, 0xC5, 0x42), None)
      } else if count64 < max64 {
         crate::mana_theme::color_to_hsla(phoenix_themes::Color::rgb(0xE6, 0x7E, 0x22), None)
      } else {
         crate::mana_theme::color_to_hsla(phoenix_themes::Color::rgb(0xED, 0x42, 0x45), None)
      };
      let label = format!("{count}/{max}");
      let Some(mut holder) = raw_div() else {
         return;
      };
      style_div(&mut holder, |style| {
         style.set(style.at.position, 1);
         style.length(style.at.inset[1], gpui_px(10.0));
         style.length(style.at.inset[2], gpui_px(6.0));
         style.length(style.at.font_size, gpui_px(12.0));
         style.length(style.at.line_height, gpui_px(16.0));
         style.hsla(style.at.text_color, color);
      });
      let Some(mut text) = str_to_any(&label) else {
         return;
      };
      if !push_any(&mut holder, &mut text) {
         return;
      }
      let Some(element) = gpui::div_any(holder) else {
         return;
      };
      let Some(root) = (unsafe { crate::views::root_div(sret) }) else {
         let Some(mut column) = gpui::v_stack(0.0) else {
            return;
         };
         // SAFETY: the render just wrote the element into `sret`.
         let mut view = unsafe { ptr::read(sret) };
         if !push_any(&mut column, &mut view) {
            // SAFETY: the view was not moved; it goes back where it came from.
            unsafe { ptr::write(sret, view) };
            return;
         }
         let mut element = element;
         let _ = push_any(&mut column, &mut element);
         write_any(column, sret);
         return;
      };
      // SAFETY: `root` is the live chat bar Div behind the element the
      // render just wrote, and `element` was just built for it.
      unsafe { crate::views::fill(root, Vec::new(), vec![element], false) };
   }

   static PRESS_VTBL: RcFnVtbl = RcFnVtbl {
      drop_in_place: ptr::null(),
      size:          size_of::<u64>(),
      align:         align_of::<u64>(),
      call_once:     press as *const c_void,
      call_mut:      press as *const c_void,
      call:          press as *const c_void,
      extra:         ptr::null(),
   };

   unsafe extern "C" fn press(
      id: *const u64,
      _event: *const c_void,
      _window: *mut c_void,
      _app: *mut c_void,
   ) {
      if id.is_null() {
         return;
      }
      // SAFETY: GPUI passes a pointer to the `u64` payload of the `Rc` that
      // `build_raw_button` allocated.
      let id = unsafe { *id };
      let _ = worker().send(id);
   }

   fn worker() -> &'static mpsc::Sender<u64> {
      static WORKER: OnceLock<mpsc::Sender<u64>> = OnceLock::new();
      WORKER.get_or_init(|| {
         let (tx, rx) = mpsc::channel::<u64>();
         let _ = std::thread::Builder::new()
            .name("sunbird-composer".to_owned())
            .spawn(move || {
               while let Ok(id) = rx.recv() {
                  if id & OWNED != 0 {
                     imports::pressed(id);
                  } else if let Some(engine) = phoenix_runtime::engine() {
                     js::ui::press_composer_button(&engine, id);
                  }
               }
            });
         tx
      })
   }
}
