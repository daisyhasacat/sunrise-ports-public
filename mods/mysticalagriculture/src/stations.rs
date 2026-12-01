//! The tinkering table and the enchanter.

use mod_api::*;

use crate::recipes::{self, Enchanting};
use crate::util::*;
use crate::{client, gear, nbt};

pub const TABLE: &str = "mysticalagriculture:tinkering_table";
pub const ENCHANTER: &str = "mysticalagriculture:enchanter";
/// What an enchanter's ingredient slot and its store hold together.
const MOST: i32 = 512;

struct Part;
struct Table;
struct Enchanter;

#[mod_api::sunrise_part]
impl BlockPart for Table {}
#[mod_api::sunrise_part]
impl BlockPart for Enchanter {}

pub fn register(r: &mut dyn Registrar) {
    for (block, slots) in [(TABLE, 7), (ENCHANTER, 4)] {
        let key = r.block_key(block);
        r.block_part(key, Part);
        let open: Vec<usize> = if block == ENCHANTER { vec![0, 1, 2] } else { Vec::new() };
        r.block_container(&key, ModContainer {
            slots,
            faces: std::array::from_fn(|_| open.clone()),
            inputs: open.clone(),
            outputs: open.clone(),
            insert_rules: Vec::new(),
            menu: Some(block.to_owned()),
        });
        let ty = r.block_entity_type(block).blocks(&[block]).ticker_when(|_, _, side| side == LogicalSide::Server).build();
        if block == TABLE {
            let _ = r.block_entity_part(&ty, Table);
        } else {
            let _ = r.block_entity_part(&ty, Enchanter);
        }
        client::draws(r, &ty);
    }
}

#[mod_api::sunrise_part]
impl BlockPart for Part {
    fn use_without_item(&self, host: HostSide, event: &mut UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        open(host, event.click)
    }
    fn state_for_placement(&self, side: LevelSide, event: &mut StateForPlacementEvent<'_>) -> Option<Option<BlockState>> {
        let PlacementSource::Player { yaw, .. } = event.context.source else { return None };
        let states = crate::level_of(&side).block_states();
        Some(event.state.with(&states, "facing", NAMES[opposite(looking(yaw))]).ok())
    }
}

// ---- Tinkering

fn augment_at(host: &dyn Host, s: &Option<ItemStack>) -> Option<&'static str> {
    s.as_ref().and_then(|s| gear::augment_item(&item_id(host, s))).map(|a| a.name)
}

/// Whether the augments beside the tool are those in it. They are brought together on the block's tick, and
/// until then neither may be moved, or one could be lost or had twice.
pub fn in_step(host: &dyn Host, at: &dyn Fn(usize) -> Option<ItemStack>) -> bool {
    let tool = at(0);
    let gear = tool.as_ref().and_then(|t| gear::of(&item_id(host, t)));
    (0..2).all(|i| {
        let inside = tool.as_ref().zip(gear.as_ref()).and_then(|(t, g)| gear::in_slot(t, g, i)).map(|a| a.name);
        inside == augment_at(host, &at(i + 1))
    })
}

/// A tool put down brings its augments out, and takes what is put beside it; one taken leaves with them.
fn tinker(host: &dyn Host, e: &mut Fields) {
    let Some(mut tool) = e.items[0].clone() else {
        e.items[1] = None;
        e.items[2] = None;
        nbt::put(&mut e.nbt, "tool", nbt::text(""));
        return;
    };
    let name = item_id(host, &tool);
    let Some(g) = gear::of(&name) else { return };
    // No click can swap the tool for another of its kind within a tick (`in_step`).
    if nbt::string(&e.nbt, "tool").as_deref() != Some(name.as_str()) {
        nbt::put(&mut e.nbt, "tool", nbt::text(&name));
        for i in 0..2 {
            e.items[i + 1] = gear::in_slot(&tool, &g, i).and_then(|a| stack(host, &id(&format!("{}_augment", a.name)), 1));
        }
        return;
    }
    let mut changed = false;
    for i in 0..g.slots {
        let there = e.items[i + 1].as_ref().and_then(|s| gear::augment_item(&item_id(host, s)));
        if there.map(|a| a.name) != gear::in_slot(&tool, &g, i).map(|a| a.name) {
            gear::set_augment(&mut tool, &g, i, there);
            changed = true;
        }
    }
    if changed {
        e.items[0] = Some(tool);
    }
}

#[mod_api::sunrise_part]
impl BlockEntityPart for Table {
    fn block_entity_tick(&self, event: &mut BlockEntityTickEvent<'_>) {
        edit(&mut event.subject, |host, _, _, e| {
            if e.items.len() < 7 {
                return;
            }
            tinker(&*host, e);
            let tool = e.items[0].as_ref();
            let gear = tool.and_then(|t| gear::of(&item_id(&*host, t)));
            let seen = tool.and_then(|s| s.to_nbt(&*host)).unwrap_or_default();
            nbt::put(&mut e.nbt, "shown", Tag::Compound(seen));
            e.show(0, gear.map_or(0, |g| g.slots as i32 + if g.kind == "staff" { 8 } else { 0 }));
        });
    }
    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        Some(event.entity.nbt().clone())
    }
    fn block_entity_on_load(&self, event: &mut BlockEntityOnLoadEvent<'_>) {
        whole(event, 7);
    }
    /// Only the tool is ever really there.
    fn pre_remove_side_effects(&self, _: &mut dyn LevelRandomHost, event: &mut PreRemoveSideEffectsEvent<'_>) {
        event.effects.set_keep_contents(true);
        for slot in [0, 3, 4, 5, 6] {
            let s = event.entity.item_slot(slot).and_then(|s| s.to_owned());
            if s.is_some() {
                let _ = event.effects.drop_slot(s);
            }
        }
    }
}

// ---- Enchanting

fn have(e: &Fields, slot: usize) -> i32 {
    e.items[slot].as_ref().map_or(0, |s| s.count() as i32) + e.int(STORE[slot])
}
const STORE: [&str; 2] = ["store0", "store1"];

/// `getOutputEnchantmentLevel`.
fn level_of(r: &Enchanting, counts: [i32; 2], most: i32) -> i32 {
    (0..r.counts.len()).map(|i| (counts[i] / r.counts[i].max(1) as i32).min(most)).min().unwrap_or(0)
}

fn result(host: &dyn Host, r: &Enchanting, s: &ItemStack, level: i32) -> Option<ItemStack> {
    let mut out = s.clone();
    let _ = out.set_count(1);
    let book = item_id(host, s) == "minecraft:book";
    if !book && !host.enchantment_supports(&r.enchantment, s.item()) {
        return None;
    }
    let mut enchantments = s.components().and_then(|c| nbt::compound(c.as_nbt(), "minecraft:enchantments").cloned()).unwrap_or_default();
    if !book {
        for (k, v) in enchantments.iter() {
            let k = k.to_string_lossy();
            if k == r.enchantment {
                if matches!(v, Tag::Int(n) if *n >= level) {
                    return None;
                }
            } else if !host.enchantments_compatible(&k, &r.enchantment) {
                return None;
            }
        }
        nbt::put(&mut enchantments, &r.enchantment, Tag::Int(level));
        let mut patch = Compound::new();
        nbt::put(&mut patch, "minecraft:enchantments", Tag::Compound(enchantments));
        out.apply_components(&patch).ok()?;
        return Some(out);
    }
    let mut out = stack(host, "minecraft:enchanted_book", 1)?;
    let mut one = Compound::new();
    nbt::put(&mut one, &r.enchantment, Tag::Int(level));
    let mut patch = Compound::new();
    nbt::put(&mut patch, "minecraft:stored_enchantments", Tag::Compound(one));
    out.apply_components(&patch).ok()?;
    Some(out)
}

/// The recipe, level and result of what the enchanter holds.
fn work(host: &dyn Host, e: &Fields) -> Option<(Enchanting, i32, ItemStack)> {
    let (a, b, s) = (e.items[0].as_ref()?, e.items[1].as_ref()?, e.items[2].as_ref()?);
    let counts = [have(e, 0), have(e, 1)];
    let book = recipes::server(host);
    let r = book.enchanting.iter().find(|r| {
        r.ingredients.len() == 2 && r.ingredients[0].test(host, a) && r.ingredients[1].test(host, b) && counts[0] >= r.counts[0] as i32 && counts[1] >= r.counts[1] as i32
    })?;
    let most = host.enchantments().into_iter().find(|x| x.id == r.enchantment)?.max_level as i32;
    let level = level_of(r, counts, most);
    let out = result(host, r, s, level)?;
    Some((r.clone(), level, out))
}

/// Keeps a working stack in each ingredient slot and the rest in the store.
fn settle(e: &mut Fields, slot: usize) {
    let total = have(e, slot);
    let Some(s) = &mut e.items[slot] else {
        return;
    };
    let keep = if total > 48 { (total - (MOST - 64)).max(32) } else { total };
    let n = keep.clamp(1, 64);
    if s.count() as i32 != n {
        let _ = s.set_count(n as u32);
    }
    e.set(STORE[slot], total - n);
}

fn refresh(host: &dyn Host, e: &mut Fields) {
    // A slot emptied by hand is filled from the store again.
    for slot in 0..2 {
        if e.items[slot].is_none() && e.int(STORE[slot]) > 0 {
            let n = e.int(STORE[slot]).min(32);
            let name = nbt::string(&e.nbt, KIND[slot]).unwrap_or_default();
            if let Some(s) = stack(host, &name, n as u32) {
                e.items[slot] = Some(s);
                e.set(STORE[slot], e.int(STORE[slot]) - n);
            }
        }
        if let Some(s) = &e.items[slot] {
            let name = item_id(host, s);
            nbt::put(&mut e.nbt, KIND[slot], nbt::text(&name));
        }
        settle(e, slot);
    }
    let out = work(host, e).map(|w| w.2);
    if e.items[3] != out {
        e.items[3] = out;
    }
    let seen = e.items[2].as_ref().and_then(|s| s.to_nbt(host)).unwrap_or_default();
    nbt::put(&mut e.nbt, "shown", Tag::Compound(seen));
    e.show(0, e.int(STORE[0]) | e.int(STORE[1]) << 10);
}
const KIND: [&str; 2] = ["kind0", "kind1"];

/// Taking the result pays for it.
pub fn taken(host: &mut dyn ServerHost, e: &mut Fields, what: &ItemStack) {
    // The output slot is already empty, so this works from what is left.
    let Some((r, level, out)) = work(&*host, e) else { return };
    if !out.same_item(what) {
        return;
    }
    for slot in 0..2 {
        let pay = r.counts[slot] as i32 * level;
        let total = have(e, slot) - pay;
        if total <= 0 {
            e.items[slot] = None;
            e.set(STORE[slot], 0);
            continue;
        }
        if let Some(s) = &mut e.items[slot] {
            let n = total.min(64);
            let _ = s.set_count(n as u32);
            e.set(STORE[slot], total - n);
        }
    }
    e.items[2] = e.items[2].take().and_then(|s| s.shrink(1));
    e.items[3] = None;
    refresh(&*host, e);
}

#[mod_api::sunrise_part]
impl BlockEntityPart for Enchanter {
    fn block_entity_tick(&self, event: &mut BlockEntityTickEvent<'_>) {
        edit(&mut event.subject, |host, _, _, e| {
            if e.items.len() == 4 {
                refresh(&*host, e);
            }
        });
    }
    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        Some(event.entity.nbt().clone())
    }
    fn block_entity_on_load(&self, event: &mut BlockEntityOnLoadEvent<'_>) {
        whole(event, 4);
    }
    /// The result is not there until it is taken; the store drops too.
    fn pre_remove_side_effects(&self, _: &mut dyn LevelRandomHost, event: &mut PreRemoveSideEffectsEvent<'_>) {
        event.effects.set_keep_contents(true);
        for slot in 0..3u32 {
            let Some(s) = event.entity.item_slot(slot).and_then(|s| s.to_owned()) else { continue };
            let mut more = if slot < 2 { nbt::num(event.entity.nbt(), STORE[slot as usize]).unwrap_or(0) as u32 } else { 0 };
            while more > 0 {
                let n = more.min(64);
                let mut t = s.clone();
                let _ = t.set_count(n);
                let _ = event.effects.drop_slot(Some(t));
                more -= n;
            }
            let _ = event.effects.drop_slot(Some(s));
        }
    }
}
