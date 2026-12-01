//! A dank's settings, on the item (`CommonUtils`): its frequency, pickup mode, use type and selected slot.

use mod_api::{Compound, Hand, Host, HostTransaction as _, ItemPlace, ItemStack, PlayerRef, ServerHost, Tag, Text};

use crate::{
    nbt,
    store::{self, Stack},
};

pub const FREQ: &str = "dankstorage:frequency";
pub const MODES: [&str; 4] = ["none", "pickup_all", "filtered_pickup", "void_pickup"];
pub const MODE_COLORS: [u32; 4] = [0xffff_ffff, 0xff00_ff00, 0xffff_ff00, 0xffff_0000];
pub const USES: [&str; 2] = ["bag", "construction"];

/// The tier of a dank item, by its id.
pub fn tier(id: &str) -> Option<usize> {
    id.strip_prefix("dankstorage:dank_")?.parse().ok().filter(|t| (1..=7).contains(t))
}

pub fn tier_of(host: &dyn Host, stack: &ItemStack) -> Option<usize> {
    tier(stack.item().id(host)?)
}

pub fn custom(stack: &ItemStack) -> Compound {
    stack.components().and_then(|c| nbt::compound(c.as_nbt(), "minecraft:custom_data").cloned()).unwrap_or_default()
}

fn custom_patch(data: Compound) -> Compound {
    let mut patch = Compound::new();
    if data.is_empty() {
        nbt::put(&mut patch, "!minecraft:custom_data", Tag::Compound(Compound::new()));
    } else {
        nbt::put(&mut patch, "minecraft:custom_data", Tag::Compound(data));
    }
    patch
}

pub fn set_custom(stack: &mut ItemStack, data: Compound) {
    let _ = stack.apply_components(&custom_patch(data));
}

/// The stack at a place.
pub fn at(host: &mut dyn ServerHost, place: &ItemPlace) -> Option<ItemStack> {
    place.with_stack(host, |s| s.project()).flatten()
}

/// Changes a stack's custom data where it is.
pub fn edit_custom(host: &mut dyn ServerHost, place: &ItemPlace, data: Compound) -> bool {
    edit_components(host, place, &custom_patch(data))
}

fn edit_components(host: &mut dyn ServerHost, place: &ItemPlace, patch: &Compound) -> bool {
    let mut done = false;
    let ok = host.transaction(|host, tx| place.edit(host, tx, |e| done = e.apply_components(patch).is_ok()).map_err(|_| ()));
    ok.is_ok() && done
}

/// Uses one of a stack up.
pub fn consume(host: &mut dyn ServerHost, place: &ItemPlace) -> bool {
    let Some(kind) = place.resource(host) else { return false };
    host.transaction(|host, tx| match place.extract(host, tx, &kind, 1) {
        Ok(1) => Ok(()),
        _ => Err(()),
    })
    .is_ok()
}

/// The `settings` of a dank, read and written as a whole.
#[derive(Clone, Debug, Default)]
pub struct Settings(pub Compound);

impl Settings {
    pub fn of(stack: &ItemStack) -> Self {
        Self(nbt::compound(&custom(stack), "settings").cloned().unwrap_or_default())
    }
    pub fn write(&self, stack: &mut ItemStack) {
        let _ = stack.apply_components(&self.patch(stack));
    }
    fn patch(&self, stack: &ItemStack) -> Compound {
        let mut data = custom(stack);
        nbt::put(&mut data, "settings", Tag::Compound(self.0.clone()));
        let mut patch = custom_patch(data);
        // `isFoil`: a dank that picks things up glints.
        if self.mode() > 0 {
            nbt::put(&mut patch, "minecraft:enchantment_glint_override", Tag::Byte(1));
        } else {
            nbt::put(&mut patch, "!minecraft:enchantment_glint_override", Tag::Compound(Compound::new()));
        }
        patch
    }
    pub fn freq(&self) -> Option<i32> {
        nbt::num(&self.0, FREQ).map(|f| f as i32).filter(|f| *f >= 0)
    }
    pub fn set_freq(&mut self, freq: i32) {
        nbt::put(&mut self.0, FREQ, Tag::Int(freq));
    }
    pub fn mode(&self) -> usize {
        (nbt::num(&self.0, "mode").unwrap_or(0).max(0) as usize) % MODES.len()
    }
    pub fn set_mode(&mut self, mode: usize) {
        nbt::put(&mut self.0, "mode", Tag::Int(mode as i32));
    }
    pub fn construction(&self) -> bool {
        nbt::num(&self.0, "construction") == Some(1)
    }
    pub fn set_construction(&mut self, on: bool) {
        nbt::put(&mut self.0, "construction", Tag::Int(i32::from(on)));
    }
    pub fn selected(&self) -> Option<usize> {
        nbt::num(&self.0, "selectedSlot").filter(|s| *s >= 0).map(|s| s as usize)
    }
    pub fn set_selected(&mut self, slot: usize) {
        nbt::put(&mut self.0, "selectedSlot", Tag::Int(slot as i32));
    }
}

/// The inventory slot of a hand, as `ItemPlace::PlayerSlot` counts them.
pub fn place(player: u128, hand: Hand) -> ItemPlace {
    ItemPlace::PlayerHand { player, hand }
}

/// The dank in a player's hands, the main one first (`getHandWithDank`).
pub fn held(host: &mut dyn ServerHost, player: u128) -> Option<(Hand, ItemStack, usize)> {
    Hand::BOTH.into_iter().find_map(|hand| {
        let stack = at(host, &place(player, hand))?;
        let tier = tier_of(host, &stack)?;
        Some((hand, stack, tier))
    })
}

/// Changes the settings of the dank in `hand`.
pub fn change(host: &mut dyn ServerHost, player: u128, hand: Hand, f: impl FnOnce(&mut Settings)) -> bool {
    change_at(host, &place(player, hand), f)
}

pub fn change_at(host: &mut dyn ServerHost, place: &ItemPlace, f: impl FnOnce(&mut Settings)) -> bool {
    let Some(stack) = at(host, place).filter(|s| tier_of(host, s).is_some()) else { return false };
    let mut settings = Settings::of(&stack);
    f(&mut settings);
    let patch = settings.patch(&stack);
    edit_components(host, place, &patch)
}

/// `assignNextId`, and the dank it names: the bag's frequency, its inventory there for it.
pub fn assign(host: &mut dyn ServerHost, place: &ItemPlace) -> Option<i32> {
    let stack = at(host, place)?;
    let tier = tier_of(host, &stack)?;
    let freq = match Settings::of(&stack).freq() {
        Some(f) => f,
        None => {
            let next = store::with(host, |s| s.next_id())?;
            change_at(host, place, |s| s.set_freq(next)).then_some(next)?
        }
    };
    store::with(host, |s| {
        s.ensure(freq, tier);
    })?;
    Some(freq)
}

/// The kind and count in the selected slot, unless it may not be used.
pub fn selected(host: &mut dyn ServerHost, bag: &ItemStack) -> Option<(i32, usize, Stack)> {
    let s = Settings::of(bag);
    let (freq, slot) = (s.freq()?, s.selected()?);
    let stack = store::read(host, freq, |d| d.slots.get(slot).cloned().flatten()).flatten()?;
    (!crate::contents::tagged(host, &stack.kind, |t| t.no_usage)).then_some((freq, slot, stack))
}

pub fn tell(host: &mut dyn ServerHost, player: PlayerRef, line: Text) {
    let _ = player.action_bar(host, line);
}

/// `togglePickupMode` and `toggleUseType`.
pub fn cycle(host: &mut dyn ServerHost, player: PlayerRef, pickup: bool) {
    let Some((hand, stack, _)) = held(host, player.uuid()) else { return };
    let mut s = Settings::of(&stack);
    let line = if pickup {
        s.set_mode((s.mode() + 1) % MODES.len());
        format!("dankstorage.mode.{}", MODES[s.mode()])
    } else {
        s.set_construction(!s.construction());
        format!("dankstorage.usetype.{}", USES[usize::from(s.construction())])
    };
    if s.freq().is_none() {
        // Upstream warned of danks with a mode and no inventory; give it one.
        let _ = assign(host, &place(player.uuid(), hand));
        if let Some(fresh) = at(host, &place(player.uuid(), hand))
            && let Some(f) = Settings::of(&fresh).freq()
        {
            s.set_freq(f);
        }
    }
    if change(host, player.uuid(), hand, |now| *now = s) {
        tell(host, player, Text::translate(line, Vec::new()));
    }
}

/// `changeSelectedSlot`: the next slot that can be used.
pub fn scroll(host: &mut dyn ServerHost, player: PlayerRef, right: bool) {
    let Some((hand, stack, _)) = held(host, player.uuid()) else { return };
    let s = Settings::of(&stack);
    let Some(freq) = s.freq() else { return };
    let Some(slots) = store::read(host, freq, |d| d.slots.clone()) else { return };
    let usable: Vec<bool> = slots.iter().map(|x| x.as_ref().is_some_and(|x| !crate::contents::tagged(host, &x.kind, |t| t.no_usage))).collect();
    let n = usable.len();
    if !usable.iter().any(|u| *u) {
        return;
    }
    let mut at = s.selected().unwrap_or(if right { n - 1 } else { 0 }).min(n - 1);
    loop {
        at = if right { (at + 1) % n } else { (at + n - 1) % n };
        if usable[at] {
            break;
        }
    }
    if change(host, player.uuid(), hand, |s| s.set_selected(at))
        && let Some(x) = &slots[at]
    {
        let name = host.hover_name(&x.kind).unwrap_or_else(|_| Text::literal(""));
        tell(host, player, name);
    }
}

/// `setPickSlot`: selects what the player points at.
pub fn pick(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some((hand, stack, _)) = held(host, player.uuid()) else { return };
    let Some(freq) = Settings::of(&stack).freq() else { return };
    let Some(level) = player.level(host) else { return };
    let Some(hit) = player.entity().pick(host, 5.0, false).filter(|h| !h.miss) else { return };
    let Some(want) = player.clone_item_stack(host, level, hit.block, false) else { return };
    let slot = store::read(host, freq, |d| d.slots.iter().position(|s| s.as_ref().is_some_and(|s| s.is(&want)))).flatten();
    if let Some(slot) = slot {
        change(host, player.uuid(), hand, |s| s.set_selected(slot));
    }
}

/// `onItemPickup`: what is left of `pickup` after the danks the player carries took theirs.
pub fn pick_up(host: &mut dyn ServerHost, player: PlayerRef, pickup: &ItemStack) -> u32 {
    let rules = crate::contents::Rules::of(host, pickup);
    let mut left = pickup.count();
    for slot in 0..41 {
        if left == 0 {
            break;
        }
        let place = ItemPlace::PlayerSlot { player: player.uuid(), slot };
        let Some(bag) = at(host, &place) else { continue };
        if tier_of(host, &bag).is_none() {
            continue;
        }
        let s = Settings::of(&bag);
        let (mode, Some(freq)) = (s.mode(), s.freq()) else { continue };
        if mode == 0 || !rules.storable {
            continue;
        }
        left = store::edit(host, freq, |d| {
            let known = d.slots.iter().flatten().any(|s| s.is(pickup));
            match mode {
                1 => d.quick_insert(pickup, left, rules),
                _ if !known => left,
                2 => d.quick_insert(pickup, left, rules),
                _ => {
                    // The first slot of its kind takes what fits, and the rest is gone.
                    if let Some(at) = d.slots.iter().position(|s| s.as_ref().is_some_and(|s| s.is(pickup))) {
                        d.insert(at, pickup, left, rules);
                    }
                    0
                }
            }
        })
        .unwrap_or(left);
    }
    left
}
