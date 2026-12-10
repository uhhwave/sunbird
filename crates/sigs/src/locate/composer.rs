//! The chat bar's button row, where `phoenix.ui.addComposerButton` draws.

use crate::{
   Found,
   index::{
      Index,
      Isa,
      Op,
      Step,
      Value,
      flow::{
         Regs,
         Val,
         walk,
      },
   },
   locate::{
      CodePatch,
      clears,
   },
   one,
};

/// The chat bar's button row render, the one function loading the gift
/// button wrapper's `gift-button.wrap` element id.
///
/// It takes five arguments and returns its `AnyElement` through the return
/// slot on every desktop.
pub fn composer_buttons(ix: &Index<'_>) -> Found<usize> {
   ix.literal(b"gift-button.wrap")
      .one("composer buttons")
      .map(|func| func.start)
}

/// The GIF, sticker, and apps buttons' render hooks. Each is `None` on a build
/// that changed shape, so the others still hide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ComposerIcons {
   /// The call in the chat bar's button row that builds the GIF button, and
   /// the `giflottie/icons/Gif.json` literal that tells it apart from the
   /// sticker button's call to the same builder.
   pub gif:     Option<(usize, usize)>,
   /// The wrapper around the sticker button's render.
   pub sticker: Option<usize>,
   /// The wrapper around the apps button's render.
   pub apps:    Option<usize>,
}

/// The chat bar's GIF, sticker, and apps buttons, which `phoenix.ui.hide`
/// leaves out by wrapping their rendered elements in a `display: none` holder.
///
/// The row builds the GIF button inline, so its call site is the first call
/// after the `giflottie/icons/Gif.json` load in the row's render. The sticker
/// and apps buttons each have a small wrapper the row calls, found as the only
/// caller of the render that loads their tooltip or id.
pub fn composer_icons(ix: &Index<'_>) -> Found<ComposerIcons> {
   let row = ix.literal(b"gift-button.wrap").one("composer buttons")?;
   let gif = ix
      .text(b"giflottie/icons/Gif.json")
      .into_iter()
      .find_map(|icon| {
         let load = ix
            .loads_of(icon..icon + 1)
            .into_iter()
            .filter(|&(site, _)| row.start <= site && site < row.end)
            .map(|(site, _)| site)
            .max()?;
         row.calls_at()
            .into_iter()
            .find(|&(site, _)| site > load)
            .map(|(site, _)| (site, icon))
      });
   let sticker = ix
      .literal(b"Open sticker picker")
      .one("sticker button")
      .ok()
      .and_then(|render| render.callers().one("sticker wrapper").ok())
      .map(|wrapper| wrapper.start);
   let apps = ix
      .literal(b"apps-button")
      .one("apps button")
      .ok()
      .and_then(|render| render.callers().one("apps wrapper").ok())
      .map(|wrapper| wrapper.start);
   if gif.is_none() && sticker.is_none() && apps.is_none() {
      return Err("no composer icon buttons found".to_owned());
   }
   Ok(ComposerIcons { gif, sticker, apps })
}

/// The character count slot's render wrappers: the small callers of the
/// builder that loads the "{count} characters remaining" text.
///
/// Each wrapper takes the draft as a `(ptr, len)` pair plus the limit, so a
/// hook at its entry sees the live text on every composer render, ahead of
/// Discord's saved-draft write. The builders themselves are large and take
/// a remaining count instead, so only small callers qualify. Returns
/// wrapper starts smallest first.
pub fn composer_counts(ix: &Index<'_>) -> Found<Vec<usize>> {
   /// Wrappers forward to the builder in a few dozen instructions; the
   /// builders are thousands of bytes.
   const WRAPPER_MAX: usize = 1024;
   let builders = ix.literal(b"{count} characters remaining");
   let mut wrappers = builders
      .callers()
      .iter()
      .filter(|func| func.size() < WRAPPER_MAX)
      .map(|func| (func.size(), func.start))
      .collect::<Vec<_>>();
   wrappers.sort_unstable();
   wrappers.dedup();
   if wrappers.is_empty() {
      return Err("no character count wrappers found".to_owned());
   }
   Ok(wrappers.into_iter().map(|(_, start)| start).collect())
}

/// The branch that swaps the Nitro upsell into the character count slot,
/// and the patch taking its empty path unconditionally.
///
/// The slot renderer is the one caller of both upsell builders: the pill
/// that loads `char-count-upsell-icon` and the inline one that loads the
/// "Send longer messages" text. It tests a show flag byte in place, and
/// the branch it guards lands on the block that copies the 0x88-byte empty
/// element into the return slot, which is the path taken for premium
/// accounts. On x86 the branch is a `je rel8`, patched by its opcode byte
/// alone; on arm64 it is a `cbz` or `cbnz`, patched to a `b` with the same
/// displacement.
pub fn composer_upsell(ix: &Index<'_>) -> Found<CodePatch> {
   /// Bytes in the empty element the slot copies when its flag is off.
   const EMPTY: u64 = 0x88;
   let small = ix.literal(b"char-count-upsell-icon");
   let big = ix.literal(b"Send longer messages with [Discord Nitro!]");
   let wrapper = small
      .callers()
      .and(&big.callers())
      .one("composer upsell slot")?;
   let steps = wrapper.steps();
   let (site, target) = steps
      .windows(2)
      .find_map(|pair| {
         let (test, branch) = (pair[0].op, pair[1].op);
         if !matches!(test, Op::CmpMem { size: 1, value: 0, .. }) {
            return None;
         }
         let Op::Branch(target) = branch else {
            return None;
         };
         let at = steps.iter().position(|step| step.at == target)?;
         matches!(steps[at].op, Op::Imm { value: EMPTY, .. })
            .then_some((pair[1].at, target))
      })
      .ok_or("composer upsell slot tests no show flag")?;
   if let Isa::X86_64 { .. } = ix.isa {
      let step = steps
         .iter()
         .find(|step| step.at == site)
         .ok_or("composer upsell branch not decoded")?;
      if step.len != 2 || ix.image.read(site, 2).is_none_or(|bytes| bytes[0] != 0x74) {
         return Err(format!("the upsell branch at {site:#x} is no je rel8"));
      }
      return CodePatch::at(ix, site, &[0xEB]);
   }
   if ix.isa == Isa::Aarch64 {
      let bytes = ix
         .image
         .read(site, 4)
         .ok_or_else(|| format!("the upsell branch at {site:#x} is unmapped"))?;
      let word = u32::from_le_bytes(bytes.try_into().expect("four bytes read"));
      if word & 0x7F00_0000 != 0x3400_0000 {
         return Err(format!("the upsell branch at {site:#x} is no cbz"));
      }
      let delta = target.cast_signed() - site.cast_signed();
      if delta % 4 != 0 || !(-(1 << 27)..(1 << 27)).contains(&delta) {
         return Err(format!("upsell branch at {site:#x} out of B range"));
      }
      #[expect(
         clippy::cast_possible_truncation,
         clippy::cast_sign_loss,
         reason = "checked 26-bit signed word offset"
      )]
      let jump = 0x1400_0000 | (((delta >> 2) as u32) & 0x03FF_FFFF);
      return CodePatch::at(ix, site, &jump.to_le_bytes());
   }
   Err(format!("the upsell branch at {site:#x} has no patch form here"))
}

/// The branch that leaves the composer's Nitro gift button out, and the
/// patch jumping there unconditionally.
///
/// After the `gift-button.wrap` id, the button's block stores `Some` (`1`) in
/// an `Option` and jumps past the `None` store, a zero stored to the stack
/// (build 2383 reloads a register between the store and the jump). The first
/// branch to just before that store skips the button. On x86 it is a `jne
/// rel32`, patched to `nop; jmp` with the same displacement, its two opcode
/// bytes in one word so the rewrite is one atomic store.
pub fn composer_gift(ix: &Index<'_>) -> Found<CodePatch> {
   /// How many steps after the id the `Some` store comes.
   const BLOCK: usize = 128;
   /// How far before the `None` store the skipped button may end.
   const SKIP: usize = 0x20;
   /// How many steps after the `Some` store its jump may come.
   const GAP: usize = 3;
   // Windows build gb71ec80 pools the id without a NUL, so `literal` misses it.
   let ids = ix
      .text(b"gift-button.wrap")
      .into_iter()
      .flat_map(|text| ix.loads_of(text..text + 1))
      .map(|(site, _)| site)
      .collect::<Vec<_>>();
   let id = one("gift button id", &ids)?;
   let func = ix
      .function(id)
      .ok_or("gift button has no function bounds")?;
   let steps = func.steps();
   let mut regs = Vec::<Regs>::with_capacity(steps.len());
   walk(ix.isa, &steps, |_, _, before| regs.push(*before));
   let at = steps
      .iter()
      .position(|step| step.at == id)
      .ok_or("gift button id not decoded")?;
   let stores_one = |index: usize| {
      match steps[index].op {
         Op::Store {
            value: Value::Imm(1),
            size: 8,
            ..
         } => true,
         Op::Store {
            value: Value::Reg(reg),
            size: 8,
            ..
         } => regs[index][usize::from(reg)] == Val::Imm(1),
         _ => false,
      }
   };
   let after = (at..steps.len().min(at + BLOCK).saturating_sub(1))
      .find_map(|index| {
         let next = steps[index + 1..]
            .iter()
            .take(GAP)
            .find(|step| matches!(step.op, Op::Jump(_) | Op::Call(_) | Op::Branch(_)))?;
         match next.op {
            Op::Jump(after) if stores_one(index) => Some(after),
            _ => None,
         }
      })
      .ok_or("gift button stores no Some")?;
   let none = none_store(ix, &steps, &regs, after)?;
   let (site, target) = steps
      .iter()
      .take_while(|step| step.at < none)
      .find_map(|step| {
         match step.op {
            Op::Branch(target) if (none.saturating_sub(SKIP)..=none).contains(&target) => {
               Some((step.at, target))
            },
            _ => None,
         }
      })
      .ok_or_else(|| format!("no branch skips the gift button before {none:#x}"))?;
   if let Isa::X86_64 { .. } = ix.isa {
      if ix.image.read(site, 2) != Some(&[0x0F, 0x85][..]) || site % 8 == 7 {
         return Err(format!(
            "the gift button branch at {site:#x} is no patchable jne"
         ));
      }
      return CodePatch::at(ix, site, &[0x90, 0xE9]);
   }
   let delta = target.cast_signed() - site.cast_signed();
   if delta % 4 != 0 || !(-(1 << 27)..(1 << 27)).contains(&delta) {
      return Err(format!("gift button branch at {site:#x} out of B range"));
   }
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "checked 26-bit signed word offset"
   )]
   let jump = 0x1400_0000 | (((delta >> 2) as u32) & 0x03FF_FFFF);
   CodePatch::at(ix, site, &jump.to_le_bytes())
}

/// The `None` store, a zero stored to the stack, that ends just before the
/// `Some` branch's jump target `after`.
fn none_store(ix: &Index<'_>, steps: &[Step], regs: &[Regs], after: usize) -> Found<usize> {
   /// How many loads may sit between the store and the jump's target, where
   /// Windows 2.0.100825 reloads a register.
   const RELOADS: usize = 2;
   let end = steps
      .iter()
      .position(|step| step.at + usize::from(step.len) == after)
      .ok_or_else(|| format!("gift button jumps to {after:#x}, between steps"))?;
   (end.saturating_sub(RELOADS)..=end)
      .rev()
      .take_while(|&index| {
         index == end
            || steps[index + 1..=end]
               .iter()
               .all(|step| matches!(step.op, Op::Load { .. }))
      })
      .find(|&index| {
         let (base, size) = match steps[index].op {
            Op::Store {
               value, base, size, ..
            } if value == Value::Imm(0) || Some(value) == ix.isa.zero().map(Value::Reg) => {
               (base, size)
            },
            _ => {
               let Some((base, _, size)) = clears(ix, &steps[index]) else {
                  return false;
               };
               (base, size)
            },
         };
         size == 8 && matches!(regs[index][usize::from(base)], Val::Stack(_))
      })
      .map(|index| steps[index].at)
      .ok_or_else(|| format!("gift button jumps to {after:#x}, after no None store"))
}
