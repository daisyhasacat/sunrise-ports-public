//! The infusion and awakening altars, their pedestals and the essence vessels.

use mod_api::*;

use crate::recipes::{self, Infusion};
use crate::util::*;
use crate::{client, nbt};

pub const ALTAR: &str = "mysticalagriculture:infusion_altar";
pub const PEDESTAL: &str = "mysticalagriculture:infusion_pedestal";
pub const AWAKENING: &str = "mysticalagriculture:awakening_altar";
pub const AWAKENING_PEDESTAL: &str = "mysticalagriculture:awakening_pedestal";
pub const VESSEL: &str = "mysticalagriculture:essence_vessel";
pub const WAND: &str = "mysticalagriculture:wand";
pub const VESSEL_MOST: u32 = 40;
const TIME: i32 = 100;

pub const INFUSION_AT: [Pos; 8] = [[3, 0, 0], [0, 0, 3], [-3, 0, 0], [0, 0, -3], [2, 0, 2], [2, 0, -2], [-2, 0, 2], [-2, 0, -2]];
/// Pedestals and vessels by turns.
pub const AWAKENING_AT: [Pos; 8] = [[-3, 0, 0], [2, 0, 2], [3, 0, 0], [-2, 0, -2], [0, 0, -3], [2, 0, -2], [0, 0, 3], [-2, 0, 2]];

struct Part;
struct Altar;
struct Holder;
struct Wand;

#[mod_api::sunrise_part]
impl BlockPart for Altar {}
#[mod_api::sunrise_part]
impl BlockPart for Holder {}

pub fn register(r: &mut dyn Registrar) {
    for block in [ALTAR, AWAKENING, PEDESTAL, AWAKENING_PEDESTAL, VESSEL] {
        let altar = matches!(block, ALTAR | AWAKENING);
        let key = r.block_key(block);
        r.block_part(key, Part);
        let slots: Vec<usize> = if altar { vec![0, 1] } else { vec![0] };
        r.block_container(&key, ModContainer {
            slots: slots.len(),
            faces: std::array::from_fn(|_| slots.clone()),
            inputs: vec![0],
            outputs: if altar { vec![1] } else { vec![0] },
            insert_rules: Vec::new(),
            menu: None,
        });
        if altar {
            let ty = r.block_entity_type(block).blocks(&[block]).ticker_when(|_, _, side| side == LogicalSide::Server).build();
            let _ = r.block_entity_part(&ty, Altar);
            client::draws(r, &ty);
        } else {
            let ty = r.block_entity_type(block).blocks(&[block]).ticker_when(|_, _, side| side == LogicalSide::Server).build();
            let _ = r.block_entity_part(&ty, Holder);
            client::draws(r, &ty);
        }
    }
    let key = r.item_key(WAND);
    r.item_part(key, Wand);
}

fn slots(host: &mut dyn ServerHost, level: LevelRef, p: Pos, n: usize) -> Vec<Option<ItemStack>> {
    (0..n).map(|slot| ItemPlace::BlockEntity { level, pos: p, side: None, slot }.with_stack(host, |s| s.project()).flatten()).collect()
}
/// Writes a slot whatever the container's rules are.
fn set_slot(host: &mut dyn ServerHost, level: LevelRef, p: Pos, slot: u32, s: Option<ItemStack>) -> bool {
    let Some(be) = host.block_entity(level, p) else { return false };
    let done = host.transaction(|host, tx| be.set_item_slot(host, tx, slot, s).map_err(|_| ())).is_ok();
    let _ = be.set_changed(host);
    done
}

fn held_item(host: &dyn Host, s: Option<&ItemStack>) -> String {
    s.map(|s| item_id(host, s)).unwrap_or_default()
}

pub fn vessel_takes(host: &dyn Host, s: &ItemStack) -> bool {
    let item = item_id(host, s);
    recipes::server(host).awakening.iter().any(|r| r.essences.iter().any(|(e, _)| *e == item))
}

fn using(host: HostSide, state: BlockState, click: &BlockClick<'_>) -> Option<InteractionResult> {
    let HostSide::Server(host) = host else {
        let HostSide::Client(host) = host else { return None };
        // The wand works on a filled altar.
        return (held_item(&*host, click.stack) != WAND || !state.block().id(&*host).is_some_and(|b| matches!(b, ALTAR | AWAKENING))).then_some(InteractionResult::Success);
    };
    let block = state.block().id(&*host)?.to_owned();
    let player = host.player(click.player)?;
    let level = player.level(host)?;
    let p = click.pos;
    let altar = matches!(block.as_str(), ALTAR | AWAKENING);
    let have = slots(host, level, p, if altar { 2 } else { 1 });
    if altar && let Some(out) = have[1].clone() {
        set_slot(host, level, p, 1, None);
        at_feet(host, player, out);
        return Some(InteractionResult::SuccessServer);
    }
    let held = hand_stack(host, click.player, click.hand);
    if block == VESSEL {
        if let Some(s) = &held
            && vessel_takes(&*host, s)
            && have[0].as_ref().is_none_or(|h| h.is_stackable_with(s))
        {
            let n = have[0].as_ref().map_or(0, ItemStack::count);
            let put = s.count().min(VESSEL_MOST.saturating_sub(n));
            if put > 0 {
                let mut now = s.clone();
                let _ = now.set_count(n + put);
                if set_slot(host, level, p, 0, Some(now)) {
                    take(host, click.player, click.hand, put);
                    let _ = level.play_sound(host, "minecraft:entity.item.pickup", centre(p), SoundSource::Blocks, 1.0, 1.0, None);
                }
                return Some(InteractionResult::SuccessServer);
            }
        }
    } else if have[0].is_none()
        && let Some(s) = &held
    {
        let mut one = s.clone();
        let _ = one.set_count(1);
        if set_slot(host, level, p, 0, Some(one)) {
            take(host, click.player, click.hand, 1);
            let _ = level.play_sound(host, "minecraft:entity.item.pickup", centre(p), SoundSource::Blocks, 1.0, 1.0, None);
        }
        return Some(InteractionResult::SuccessServer);
    }
    if let Some(s) = have[0].clone() {
        if altar && held_item(&*host, held.as_ref()) == WAND {
            return None;
        }
        if set_slot(host, level, p, 0, None) {
            at_feet(host, player, s);
        }
    }
    Some(InteractionResult::SuccessServer)
}

#[mod_api::sunrise_part]
impl BlockPart for Part {
    fn use_item_on(&self, host: HostSide, event: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        using(host, event.state, event.click)
    }
    fn use_without_item(&self, host: HostSide, event: &mut UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        using(host, event.state, event.click)
    }
}

#[mod_api::sunrise_part]
impl ItemPart for Wand {
    fn use_on(&self, host: HostSide, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        let host = match host {
            HostSide::Server(host) => host,
            // Claimed here too, or the client goes on to the other hand, which would take the item off.
            HostSide::Client(host) => {
                let level = host.local_player()?.level(host)?;
                return block_id(&*host, level, event.pos).is_some_and(|b| matches!(b.as_str(), ALTAR | AWAKENING)).then_some(InteractionResult::Success);
            }
        };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        let b = block_id(&*host, level, event.pos)?;
        if !matches!(b.as_str(), ALTAR | AWAKENING) {
            return None;
        }
        let be = host.block_entity(level, event.pos)?;
        let mut data = Compound::new();
        nbt::put(&mut data, "Active", Tag::Int(1));
        let _ = be.merge_data(host, data);
        Some(InteractionResult::SuccessServer)
    }
}

/// What stands around an altar, with the stacks.
struct Around {
    pedestals: Vec<(Pos, Option<ItemStack>)>,
    vessels: Vec<(Pos, Option<ItemStack>)>,
}

fn around(host: &mut dyn ServerHost, level: LevelRef, p: Pos, awakening: bool) -> Around {
    let mut out = Around { pedestals: Vec::new(), vessels: Vec::new() };
    for o in if awakening { AWAKENING_AT } else { INFUSION_AT } {
        let q = [p[0] + o[0], p[1] + o[1], p[2] + o[2]];
        let Some(b) = block_id(&*host, level, q) else { continue };
        let pedestal = b == if awakening { AWAKENING_PEDESTAL } else { PEDESTAL };
        let vessel = awakening && b == VESSEL;
        if !pedestal && !vessel {
            continue;
        }
        let s = slots(host, level, q, 1).pop().flatten();
        let list = if pedestal { &mut out.pedestals } else { &mut out.vessels };
        if !awakening || list.len() < 4 {
            list.push((q, s));
        }
    }
    out
}

/// The recipe the altar's things make, its essences' counts aside.
fn find(host: &dyn Host, input: &ItemStack, near: &Around, awakening: bool) -> Option<Infusion> {
    let book = recipes::server(host);
    let list = if awakening { &book.awakening } else { &book.infusion };
    let stacks: Vec<&ItemStack> = near.pedestals.iter().filter_map(|(_, s)| s.as_ref()).collect();
    list.iter()
        .find(|r| {
            if !r.input.test(host, input) || !recipes::pair_off(host, &stacks, &r.ingredients.iter().collect::<Vec<_>>()) {
                return false;
            }
            if !awakening {
                return true;
            }
            let mut left: Vec<&str> = r.essences.iter().map(|(e, _)| e.as_str()).collect();
            for (_, s) in &near.vessels {
                let Some(s) = s else { continue };
                let Some(i) = left.iter().position(|e| *e == item_id(host, s)) else { return false };
                left.remove(i);
            }
            left.is_empty()
        })
        .cloned()
}

/// Essences with how many are still wanted.
fn missing(host: &dyn Host, r: &Infusion, near: &Around) -> Vec<(String, u32, u32)> {
    let mut out = Vec::new();
    for (e, n) in &r.essences {
        let have = near.vessels.iter().filter_map(|(_, s)| s.as_ref()).find(|s| item_id(host, s) == *e).map_or(0, ItemStack::count);
        if have < *n {
            out.push((e.clone(), *n, n - have));
        }
    }
    out
}

/// An awakening whose vessels do not hold everything yet, for the overlay.
fn nearly(host: &dyn Host, input: &ItemStack, near: &Around) -> Option<Infusion> {
    let stacks: Vec<&ItemStack> = near.pedestals.iter().filter_map(|(_, s)| s.as_ref()).collect();
    recipes::server(host).awakening.iter().find(|r| r.input.test(host, input) && recipes::pair_off(host, &stacks, &r.ingredients.iter().collect::<Vec<_>>())).cloned()
}

fn tick(host: &mut dyn ServerHost, level: LevelRef, p: Pos, awakening: bool, e: &mut Fields) {
    let Some(input) = e.items[0].clone() else {
        e.set("Progress", 0);
        e.set("Active", 0);
        show(&*host, e, None, &[]);
        return;
    };
    if e.int("Active") == 0 && level.has_neighbor_signal(host, p) {
        e.set("Active", 1);
    }
    let active = e.int("Active") != 0;
    let time = level.game_time(host).unwrap_or(0);
    if !active && time % 5 != 0 {
        e.set("Progress", 0);
        return;
    }
    let near = around(host, level, p, awakening);
    let recipe = if e.items[1].is_none() { find(&*host, &input, &near, awakening) } else { None };
    let shown = recipe.clone().or_else(|| if awakening { nearly(&*host, &input, &near) } else { None });
    let lacking = shown.as_ref().map(|r| missing(&*host, r, &near)).unwrap_or_default();
    show(&*host, e, shown.as_ref(), &lacking);
    if !active {
        e.set("Progress", 0);
        return;
    }
    let Some(r) = recipe.filter(|_| lacking.is_empty()) else {
        e.set("Progress", 0);
        e.set("Active", 0);
        return;
    };
    let progress = e.int("Progress") + 1;
    if progress < TIME {
        e.set("Progress", progress);
        for (q, s) in near.pedestals.iter().chain(&near.vessels) {
            if let Some(s) = s {
                client::item_stream(host, level, *q, p, s);
            }
        }
        return;
    }
    let Some(mut out) = stack(&*host, &r.result.0, r.result.1) else { return };
    if r.transfer {
        recipes::copy_data(&input, &mut out);
    }
    for (q, s) in &near.pedestals {
        let rest = s.as_ref().and_then(|s| remainder(&*host, s));
        set_slot(host, level, *q, 0, rest);
        client::puff(host, level, "smoke", *q, 1.2, 20);
    }
    for (q, s) in &near.vessels {
        if let Some(s) = s {
            let n = r.essences.iter().find(|(e, _)| *e == item_id(&*host, s)).map_or(0, |(_, n)| *n);
            set_slot(host, level, *q, 0, s.clone().shrink(n));
        }
        client::puff(host, level, "smoke", *q, 1.2, 20);
    }
    e.items[0] = remainder(&*host, &input);
    e.items[1] = Some(out);
    e.set("Progress", 0);
    e.set("Active", 0);
    client::puff(host, level, "happy_villager", p, 1.0, 10);
}

pub fn remainder(host: &dyn Host, s: &ItemStack) -> Option<ItemStack> {
    match item_id(host, s).as_str() {
        "minecraft:lava_bucket" | "minecraft:water_bucket" | "minecraft:milk_bucket" => stack(host, "minecraft:bucket", 1),
        "minecraft:honey_bottle" | "minecraft:dragon_breath" => stack(host, "minecraft:glass_bottle", 1),
        _ => None,
    }
}

/// What the client draws and lists over the crosshair.
fn show(host: &dyn Host, e: &mut Fields, r: Option<&Infusion>, lacking: &[(String, u32, u32)]) {
    let item = e.items[1].as_ref().or(e.items[0].as_ref()).and_then(|s| s.to_nbt(host));
    nbt::put(&mut e.nbt, "shown", Tag::Compound(item.unwrap_or_default()));
    nbt::put(&mut e.nbt, "result", nbt::text(r.map_or("", |r| r.result.0.as_str())));
    e.set("count", r.map_or(0, |r| r.result.1 as i32));
    let list: Vec<String> = lacking.iter().map(|(e, n, m)| format!("{e}={}/{n}", n - m)).collect();
    nbt::put(&mut e.nbt, "lacking", nbt::text(&list.join(",")));
}

#[mod_api::sunrise_part]
impl BlockEntityPart for Altar {
    fn block_entity_tick(&self, event: &mut BlockEntityTickEvent<'_>) {
        let Some(awakening) = event.subject.with_view(|v| v.id() == AWAKENING) else { return };
        edit(&mut event.subject, |host, level, p, e| {
            if e.items.len() == 2 {
                tick(host, level, p, awakening, e);
                let seen = e.items[1].as_ref().or(e.items[0].as_ref()).and_then(|s| s.to_nbt(&*host)).unwrap_or_default();
                nbt::put(&mut e.nbt, "shown", Tag::Compound(seen));
            }
        });
    }
    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        Some(event.entity.nbt().clone())
    }
    fn block_entity_on_load(&self, event: &mut BlockEntityOnLoadEvent<'_>) {
        whole(event, 2);
    }
    fn can_place_item(&self, event: &mut CanPlaceItemEvent<'_>) -> Option<bool> {
        Some(event.slot == 0 && event.entity.items.iter().all(Option::is_none))
    }
}

#[mod_api::sunrise_part]
impl BlockEntityPart for Holder {
    fn block_entity_tick(&self, event: &mut BlockEntityTickEvent<'_>) {
        edit(&mut event.subject, |host, _, _, e| {
            let seen = e.items.first().and_then(Option::as_ref).and_then(|s| s.to_nbt(&*host)).unwrap_or_default();
            nbt::put(&mut e.nbt, "shown", Tag::Compound(seen));
        });
    }
    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        Some(event.entity.nbt().clone())
    }
    fn can_place_item(&self, event: &mut CanPlaceItemEvent<'_>) -> Option<bool> {
        let held = event.entity.items.first().and_then(Option::as_ref);
        Some(match event.entity.id() {
            VESSEL => held.is_none_or(|h| h.count() < VESSEL_MOST) && client::is_vessel_item(event.stack),
            _ => held.is_none(),
        })
    }
}
