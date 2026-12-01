//! What a dank does with its slots (`DankInterface`, `DankInventoryForge`, `AbstractDankMenu`).

use mod_api::{Host, Identifier, ItemKey, ItemStack, PlayerRef, RecipeInput, ServerHost, TagKey};
use std::sync::OnceLock;

use crate::store::{Dank, Stack};

pub struct ItemTags {
    pub unstackable: TagKey<ItemKey>,
    pub no_storage: TagKey<ItemKey>,
    pub no_usage: TagKey<ItemKey>,
    pub wrenches: TagKey<ItemKey>,
}

pub static TAGS: OnceLock<ItemTags> = OnceLock::new();

pub fn tagged(host: &dyn Host, stack: &ItemStack, pick: impl Fn(&ItemTags) -> TagKey<ItemKey>) -> bool {
    TAGS.get().and_then(|t| host.tags().is_in_tag(stack.item(), pick(t))).unwrap_or(false)
}

/// What the game says about a kind of item, read before a dank is locked.
#[derive(Clone, Copy)]
pub struct Rules {
    /// `getMaxStackSizeSensitive`: one, in a dank, for what must not be stacked.
    pub single: bool,
    /// `isItemValid`: not blacklisted, and not a dank that could hold itself.
    pub storable: bool,
    /// The item's own stack size.
    pub max: u32,
}

impl Rules {
    pub fn of(host: &dyn Host, stack: &ItemStack) -> Self {
        Self {
            single: tagged(host, stack, |t| t.unstackable),
            storable: !tagged(host, stack, |t| t.no_storage),
            max: host.max_stack_size(stack.item()).unwrap_or(64).max(1),
        }
    }
}

impl Dank {
    pub fn limit_for(&self, rules: Rules) -> u32 {
        if rules.single { 1 } else { self.limit() }
    }

    /// `insertItem`: how many of `n` go in `slot`.
    pub fn insert(&mut self, slot: usize, stack: &ItemStack, n: u32, rules: Rules) -> u32 {
        let room = self.room(slot, stack, rules).min(n);
        if room > 0 {
            match &mut self.slots[slot] {
                Some(s) => s.count += room,
                empty => *empty = Some(Stack::new(stack, room)),
            }
        }
        room
    }

    pub fn room(&self, slot: usize, stack: &ItemStack, rules: Rules) -> u32 {
        if slot >= self.slots.len() || !rules.storable || self.ghosts[slot].as_ref().is_some_and(|g| !g.same_item(stack)) {
            return 0;
        }
        let limit = self.limit_for(rules);
        match &self.slots[slot] {
            Some(s) if s.is(stack) => limit.saturating_sub(s.count),
            Some(_) => 0,
            None => limit,
        }
    }

    /// Takes up to `n` from `slot`.
    pub fn take(&mut self, slot: usize, n: u32) -> Option<ItemStack> {
        let s = self.slots.get_mut(slot)?.as_mut()?;
        let out = s.take(n)?;
        s.count -= out.count();
        if s.count == 0 {
            self.slots[slot] = None;
        }
        Some(out)
    }

    /// `quickMoveStack` into the dank: matching slots first, then empty ones. What did not fit.
    pub fn quick_insert(&mut self, stack: &ItemStack, n: u32, rules: Rules) -> u32 {
        let mut left = n;
        for matching in [true, false] {
            for slot in 0..self.slots.len() {
                if left > 0 && self.slots[slot].is_some() == matching {
                    left -= self.insert(slot, stack, left, rules);
                }
            }
        }
        left
    }

    /// `toggleGhostItem`.
    pub fn toggle_ghost(&mut self, slot: usize) {
        if slot < self.ghosts.len() {
            self.ghosts[slot] = match &self.ghosts[slot] {
                Some(_) => None,
                None => self.slots[slot].as_ref().map(|s| s.kind.clone()),
            };
        }
    }

    /// `sort`: merged, biggest first, with the locks of the kinds that had one. `names` breaks ties.
    pub fn sort(&mut self, rules: &dyn Fn(&ItemStack) -> (Rules, String)) {
        let mut merged: Vec<(Stack, bool)> = Vec::new();
        for (s, ghost) in self.slots.iter().zip(&self.ghosts) {
            let Some(s) = s else { continue };
            // Counts past what one stack may hold start another, so nothing is lost.
            let mut left = s.count;
            for (m, locked) in merged.iter_mut().filter(|(m, _)| m.is(&s.kind)) {
                *locked |= ghost.is_some();
                let more = left.min(i32::MAX as u32 - m.count);
                m.count += more;
                left -= more;
            }
            if left > 0 {
                merged.push((Stack { kind: s.kind.clone(), count: left }, ghost.is_some()));
            }
        }
        let mut sorted: Vec<(Stack, bool, Rules, String)> = merged
            .into_iter()
            .map(|(s, locked)| {
                let (r, name) = rules(&s.kind);
                (s, locked, r, name)
            })
            .collect();
        sorted.sort_by(|a, b| b.0.count.cmp(&a.0.count).then_with(|| a.3.cmp(&b.3)));
        let mut slots = Vec::new();
        for (s, locked, r, _) in sorted {
            let limit = self.limit_for(r);
            let mut left = s.count;
            while left > 0 {
                let n = left.min(limit);
                slots.push((Stack { kind: s.kind.clone(), count: n }, locked));
                left -= n;
            }
        }
        // More slots than there are can only come of a dank holding more than it should: leave it be.
        if slots.len() > self.slots.len() {
            return;
        }
        self.slots.fill(None);
        self.ghosts.fill(None);
        for (i, (s, locked)) in slots.into_iter().enumerate() {
            if locked {
                self.ghosts[i] = Some(s.kind.clone());
            }
            self.slots[i] = Some(s);
        }
    }

    /// `calcRedstone`.
    pub fn redstone(&self) -> i32 {
        if self.slots.is_empty() {
            return 0;
        }
        let limit = self.limit() as f32;
        let full: f32 = self.slots.iter().flatten().map(|s| s.count as f32 / limit).sum();
        (full / self.slots.len() as f32 * 14.0).floor() as i32 + i32::from(self.slots.iter().any(Option::is_some))
    }
}

/// A snapshot of what `sort` asks about the kinds in `dank`.
pub fn rules_of(host: &dyn Host, dank: &Dank) -> Vec<(ItemStack, Rules, String)> {
    let mut seen: Vec<(ItemStack, Rules, String)> = Vec::new();
    for s in dank.slots.iter().flatten() {
        if !seen.iter().any(|(k, ..)| k.same_item(&s.kind)) {
            let name = s.kind.item().id(host).unwrap_or_default().to_owned();
            seen.push((s.kind.clone(), Rules::of(host, &s.kind), name));
        }
    }
    seen
}

pub fn sort(host: &mut dyn ServerHost, freq: i32) {
    let Some(known) = crate::store::read(host, freq, Clone::clone).map(|d| rules_of(host, &d)) else { return };
    let find = move |k: &ItemStack| {
        known
            .iter()
            .find(|(s, ..)| s.same_item(k))
            .map(|(_, r, n)| (*r, n.clone()))
            .unwrap_or((Rules { single: false, storable: true, max: 64 }, String::new()))
    };
    crate::store::edit(host, freq, |d| d.sort(&find));
}

fn craft(host: &dyn Host, kind: &ItemStack, side: u32) -> Option<ItemStack> {
    let input = RecipeInput::Crafting { width: side, height: side, slots: vec![Some(kind.clone()); (side * side) as usize] };
    let crafting = Identifier::parse("minecraft:crafting").ok()?;
    host.level("minecraft:overworld")?.recipe_for(host, &crafting, &input).ok().flatten().map(|m| m.output)
}

/// `findReversibles`: what nine or four of `kind` make, when that breaks back into as many.
fn compressed(host: &dyn Host, kind: &ItemStack) -> Option<(ItemStack, u32)> {
    for (side, n) in [(3, 9), (2, 4)] {
        if let Some(out) = craft(host, kind, side).filter(|o| o.count() == 1)
            && let Some(back) = craft(host, &out, 1)
            && back.count() == n
            && back.same_item(kind)
            && back.same_components(kind)
        {
            return Some((out, n));
        }
    }
    None
}

/// `compress`: what can be made into blocks is, and the rest put back, or given to the player.
pub fn compress(host: &mut dyn ServerHost, freq: i32, player: PlayerRef) {
    sort(host, freq);
    let Some(dank) = crate::store::read(host, freq, Clone::clone) else { return };
    let mut changes = Vec::new();
    for (slot, s) in dank.slots.iter().enumerate() {
        let Some(s) = s else { continue };
        if let Some((out, n)) = compressed(host, &s.kind)
            && s.count >= n
        {
            changes.push((slot, Stack::new(&out, s.count / n), Stack { kind: s.kind.clone(), count: s.count % n }));
        }
    }
    if changes.is_empty() {
        return;
    }
    let mut rest = Vec::new();
    crate::store::edit(host, freq, |d| {
        for (slot, made, left) in changes {
            d.slots[slot] = Some(made);
            // The slot now holds something else: its lock goes with what it held.
            d.ghosts[slot] = None;
            if left.count > 0 {
                rest.push(left);
            }
        }
    });
    sort(host, freq);
    for left in rest {
        let rules = Rules::of(host, &left.kind);
        let n = crate::store::edit(host, freq, |d| d.quick_insert(&left.kind, left.count, rules)).unwrap_or(left.count);
        give(host, player, &left.kind, n, rules.max);
    }
    sort(host, freq);
}

/// Puts `n` of `kind` in the player's inventory, or at their feet.
pub fn give(host: &mut dyn ServerHost, player: PlayerRef, kind: &ItemStack, n: u32, max: u32) {
    let mut left = n;
    while left > 0 {
        let mut stack = kind.clone();
        let some = left.min(max);
        if stack.set_count(some).is_err() {
            return;
        }
        left -= some;
        match player.give_stack(host, stack.clone()) {
            Ok(None) => {}
            Ok(Some(over)) => {
                let _ = player.drop_stack(host, over, false);
            }
            Err(_) => {
                let _ = player.drop_stack(host, stack, false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{LIMITS, SLOTS};

    #[test]
    fn tiers_have_upstreams_sizes() {
        assert_eq!(SLOTS, [0, 9, 18, 27, 36, 45, 54, 81]);
        assert_eq!(LIMITS[1], 256);
        assert_eq!(LIMITS[7], 2_147_483_647);
    }
}
