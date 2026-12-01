//! Seed reprocessor, soul extractor, harvester, soulium spawner and the essence furnaces.

use mod_api::*;

use crate::recipes::{self, Part as Ingredient};
use crate::util::*;
use crate::{altar, client, gear, nbt, souls};

pub const REPROCESSOR: &str = "mysticalagriculture:seed_reprocessor";
pub const EXTRACTOR: &str = "mysticalagriculture:soul_extractor";
pub const HARVESTER: &str = "mysticalagriculture:harvester";
pub const SPAWNER: &str = "mysticalagriculture:soulium_spawner";
pub const M_REPROCESSOR: &str = "mysticalagriculture:reprocessor";
pub const M_FURNACE: &str = "mysticalagriculture:furnace";
const CAPACITY: i32 = 80_000;
/// Operation time, fuel a tick and capacity multipliers, and added range.
pub const UPGRADES: [(&str, f64, f64, f64, i32); 6] = [
    ("inferium", 0.833, 2.0, 2.0, 1),
    ("prudentium", 0.625, 4.0, 3.0, 2),
    ("tertium", 0.4, 6.0, 4.0, 3),
    ("imperium", 0.125, 16.0, 5.0, 4),
    ("supremium", 0.025, 48.0, 6.0, 5),
    ("awakened_supremium", 0.005, 96.0, 7.0, 6),
];
/// Cooking and burning time multipliers.
pub const FURNACES: [(f64, f64); 6] = [(0.84, 0.84), (0.625, 0.84), (0.4, 0.68), (0.145, 0.5), (0.025, 0.2), (0.005, 0.1)];

/// Operation time, fuel a tick, and the fuel's slot, of each machine.
fn figures(block: &str) -> (i32, i32, usize) {
    match block {
        REPROCESSOR => (200, 20, 2),
        EXTRACTOR => (100, 40, 2),
        HARVESTER => (100, 40, 1),
        _ => (200, 20, 2),
    }
}

struct Part;
struct Machine;
struct Furnace;

#[mod_api::sunrise_part]
impl BlockPart for Machine {}
#[mod_api::sunrise_part]
impl BlockPart for Furnace {}

pub fn menu_of(block: &str) -> String {
    if block == REPROCESSOR { M_REPROCESSOR.into() } else if block.ends_with("_furnace") { M_FURNACE.into() } else { block.into() }
}

pub fn register(r: &mut dyn Registrar) {
    for (block, slots) in [(REPROCESSOR, 4), (EXTRACTOR, 4), (HARVESTER, 17), (SPAWNER, 3)] {
        let key = r.block_key(block);
        r.block_part(key, Part);
        let side = |up: Vec<usize>, down: Vec<usize>, rest: Vec<usize>| [down, up, rest.clone(), rest.clone(), rest.clone(), rest];
        let faces = match block {
            // The harvester's slots answer any side.
            HARVESTER => std::array::from_fn(|_| (1..17).collect()),
            SPAWNER => side(vec![1], vec![2], vec![2]),
            _ => side(vec![1], vec![2, 3], vec![2, 3]),
        };
        r.block_container(&key, ModContainer {
            slots,
            faces,
            inputs: if block == HARVESTER { vec![1] } else if block == EXTRACTOR { vec![1, 2, 3] } else { vec![1, 2] },
            outputs: match block {
                HARVESTER => (1..17).collect(),
                SPAWNER => vec![2],
                _ => vec![2, 3],
            },
            insert_rules: Vec::new(),
            menu: Some(menu_of(block)),
        });
        r.block_energy(&key, ModEnergyBuffer { capacity: CAPACITY * 7, max_insert: CAPACITY * 7, max_extract: CAPACITY * 7, insert_faces: [true; 6], extract_faces: [true; 6] });
        let ty = r.block_entity_type(block).blocks(&[block]).ticker_when(|_, _, side| side == LogicalSide::Server).build();
        let _ = r.block_entity_part(&ty, Machine);
        if block == SPAWNER {
            client::draws(r, &ty);
        }
    }
    for t in gear::TIERS {
        let block = id(&format!("{t}_furnace"));
        let key = r.block_key(&block);
        r.block_part(key, Part);
        r.block_container(&key, ModContainer {
            slots: 3,
            faces: [vec![2, 1], vec![0], vec![1], vec![1], vec![1], vec![1]],
            inputs: vec![0, 1],
            outputs: vec![1, 2],
            insert_rules: Vec::new(),
            menu: Some(M_FURNACE.to_owned()),
        });
        let ty = r.block_entity_type(&block).blocks(&[&block]).ticker_when(|_, _, side| side == LogicalSide::Server).build();
        let _ = r.block_entity_part(&ty, Furnace);
    }
    for (t, ..) in UPGRADES {
        let key = r.item_key(&id(&format!("{t}_upgrade")));
        r.item_part(key, Upgrade);
    }
}

struct Upgrade;

pub fn upgrade_of(item: &str) -> Option<usize> {
    let t = own(item).strip_suffix("_upgrade")?;
    UPGRADES.iter().position(|u| u.0 == t)
}

#[mod_api::sunrise_part]
impl ItemPart for Upgrade {
    fn use_on(&self, host: HostSide, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        let machine = |b: &str| matches!(b, REPROCESSOR | EXTRACTOR | HARVESTER | SPAWNER);
        let host = match host {
            HostSide::Server(host) => host,
            HostSide::Client(host) => {
                let level = host.local_player()?.level(host)?;
                return machine(&block_id(&*host, level, event.pos)?).then_some(InteractionResult::Success);
            }
        };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        if !machine(&block_id(&*host, level, event.pos)?) {
            return None;
        }
        let place = ItemPlace::BlockEntity { level, pos: event.pos, side: None, slot: 0 };
        let have = place.with_stack(host, |s| s.project()).flatten();
        let new = upgrade_of(&item_id(&*host, event.stack))?;
        // By tier value: awakened supremium's is supremium's.
        if have.as_ref().and_then(|s| upgrade_of(&item_id(&*host, s))).is_some_and(|h| h.min(4) >= new.min(4)) {
            return Some(InteractionResult::Fail);
        }
        let be = host.block_entity(level, event.pos)?;
        let mut one = event.stack.clone();
        let _ = one.set_count(1);
        host.transaction(|host, tx| be.set_item_slot(host, tx, 0, Some(one)).map_err(|_| ())).ok()?;
        let _ = be.set_changed(host);
        take(host, event.player, event.hand, 1);
        if let Some(h) = have {
            let p = event.pos.map(f64::from);
            let _ = level.spawn_item(host, p[0], p[1] + 1.0, p[2], h, 10);
        }
        Some(InteractionResult::SuccessServer)
    }
}

#[mod_api::sunrise_part]
impl BlockPart for Part {
    fn use_without_item(&self, host: HostSide, event: &mut UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        open(host, event.click)
    }

    /// An upgrade held is put in without opening.
    fn use_item_on(&self, host: HostSide, event: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        let upgrade = |h: &dyn Host| event.click.stack.is_some_and(|s| upgrade_of(&item_id(h, s)).is_some());
        let machine = match &host {
            HostSide::Client(h) => upgrade(&**h),
            HostSide::Server(h) => upgrade(&**h),
        };
        // `use` comes before the item's own `useOn`, so the machine opens, unless crouching.
        let _ = machine;
        None
    }

    fn state_for_placement(&self, side: LevelSide, event: &mut StateForPlacementEvent<'_>) -> Option<Option<BlockState>> {
        let PlacementSource::Player { yaw, .. } = event.context.source else { return None };
        let states = crate::level_of(&side).block_states();
        Some(event.state.with(&states, "facing", NAMES[opposite(looking(yaw))]).ok())
    }

    fn light_emission(&self, host: &dyn Host, event: &mut LightEmissionEvent) -> Option<u8> {
        (prop(host, event.state, "lit").as_deref() == Some("true")).then_some(13)
    }
}

pub fn burn_time(host: &dyn Host, s: &ItemStack) -> i32 {
    host.item_burn_time(s.item()).unwrap_or(0)
}

fn shrink(host: &dyn Host, s: ItemStack, n: u32) -> Option<ItemStack> {
    let rest = altar::remainder(host, &s);
    s.shrink(n).or(rest)
}

fn combine(host: &dyn Host, have: &Option<ItemStack>, more: &ItemStack) -> Option<ItemStack> {
    match have {
        None => Some(more.clone()),
        Some(h) if h.is_stackable_with(more) && h.count() + more.count() <= most(host, h) => {
            let mut h = h.clone();
            h.grow(more.count()).ok()?;
            Some(h)
        }
        _ => None,
    }
}

#[mod_api::sunrise_part]
impl BlockEntityPart for Machine {
    fn block_entity_tick(&self, event: &mut BlockEntityTickEvent<'_>) {
        let Some((block, state)) = event.subject.with_view(|v| (v.id().to_owned(), v.state())) else { return };
        edit(&mut event.subject, |host, level, p, e| machine(host, level, p, state, &block, e));
    }
    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        Some(event.entity.nbt().clone())
    }
    fn block_entity_on_load(&self, event: &mut BlockEntityOnLoadEvent<'_>) {
        let n = match &mut event.subject {
            BlockEntitySideScope::Server(s) => s.with_view(|v| v.item_slots() as u32).unwrap_or(4),
            _ => return,
        };
        whole(event, n);
    }
    fn can_place_item(&self, event: &mut CanPlaceItemEvent<'_>) -> Option<bool> {
        Some(crate::menus::takes(&menu_of(event.entity.id()), event.slot, event.stack))
    }
    fn can_take_item_through_face(&self, host: &dyn Host, event: &mut CanTakeItemThroughFaceEvent<'_>) -> Option<bool> {
        let block = event.entity.id();
        let (_, _, fuel) = figures(block);
        Some(if event.slot == fuel {
            burn_time(host, event.stack) <= 0
        } else {
            match block {
                REPROCESSOR => event.slot == 3,
                EXTRACTOR => event.slot == 3 && souls::full(event.stack),
                HARVESTER => event.slot > 1,
                _ => false,
            }
        })
    }
}

fn machine(host: &mut dyn ServerHost, level: LevelRef, p: Pos, state: BlockState, block: &str, e: &mut Fields) {
    let slots = if block == HARVESTER { 17 } else if block == SPAWNER { 3 } else { 4 };
    if e.items.len() < slots {
        return;
    }
    let (time, usage, fuel) = figures(block);
    let tier = e.items[0].as_ref().and_then(|s| upgrade_of(&item_id(&*host, s))).map(|i| UPGRADES[i]);
    let time = tier.map_or(time, |t| (f64::from(time) * t.1) as i32);
    let usage = tier.map_or(usage, |t| (f64::from(usage) * t.2) as i32);
    let capacity = tier.map_or(CAPACITY, |t| (f64::from(CAPACITY) * t.3) as i32);
    let mut energy = e.int("energy");
    if energy < capacity {
        if e.int("FuelLeft") <= 0
            && let Some(s) = e.items[fuel].clone()
        {
            let value = burn_time(&*host, &s) * 20;
            if value > 0 {
                e.set("FuelItemValue", value);
                e.set("FuelLeft", value);
                e.items[fuel] = shrink(&*host, s, 1);
            }
        }
        let left = e.int("FuelLeft");
        if left > 0 {
            let n = left.min(usage * 2).min(capacity - energy);
            energy += n;
            e.set("FuelLeft", left - n);
            if left - n <= 0 {
                e.set("FuelItemValue", 0);
            }
        }
    }
    e.set("energy", energy);
    let off = matches!(block, HARVESTER | SPAWNER) && level.has_neighbor_signal(host, p);
    let running = match block {
        REPROCESSOR => reprocess(host, e, time, usage),
        EXTRACTOR => extract(host, e, time, usage),
        HARVESTER => harvest(host, level, p, state, e, time, usage, tier.map_or(1, |t| 1 + t.4), off),
        _ => spawn(host, level, p, e, time, usage, off),
    };
    let was = prop(&*host, state, "running").as_deref() == Some("true");
    if was != running {
        let _ = level.set_block_property(host, p, "running", if running { "true" } else { "false" }, ALL);
    }
    let energy = e.int("energy");
    let (left, value) = (e.int("FuelLeft"), e.int("FuelItemValue"));
    let burn = if value > 0 { (i64::from(left) * 13 / i64::from(value)) as i32 } else { 0 };
    for (i, v) in [e.int("Progress"), time, left & 0x7fff, left >> 15, if value > 0 { burn + 1 } else { 0 }, energy & 0x7fff, energy >> 15, capacity / 1000].into_iter().enumerate() {
        e.show(i, v);
    }
}

fn spend(e: &mut Fields, n: i32) {
    let left = (e.int("energy") - n).max(0);
    e.set("energy", left);
}

fn reprocess(host: &mut dyn ServerHost, e: &mut Fields, time: i32, usage: i32) -> bool {
    if e.int("energy") < usage {
        return false;
    }
    let Some(input) = e.items[1].clone() else {
        e.set("Progress", 0);
        return false;
    };
    let book = recipes::server(&*host);
    let Some(r) = book.reprocessor.iter().find(|r| r.input.test(&*host, &input)) else { return false };
    let Some(out) = stack(&*host, &r.result.0, r.result.1) else { return false };
    let Some(now) = combine(&*host, &e.items[3], &out) else { return false };
    let progress = e.int("Progress") + 1;
    spend(e, usage);
    if progress >= time {
        e.items[1] = input.shrink(1);
        e.items[3] = Some(now);
        e.set("Progress", 0);
    } else {
        e.set("Progress", progress);
    }
    true
}

fn extract(host: &mut dyn ServerHost, e: &mut Fields, time: i32, usage: i32) -> bool {
    let book = recipes::server(&*host);
    let found = match (&e.items[1], &e.items[3]) {
        (Some(input), Some(jar)) if item_id(&*host, jar) == souls::JAR && !souls::full(jar) => {
            book.extraction.iter().find(|r| r.input.test(&*host, input) && souls::kind_named(&r.soul).is_some_and(|k| souls::takes(jar, k)))
        }
        _ => None,
    };
    let Some(r) = found else {
        e.set("Progress", 0);
        return false;
    };
    if e.int("energy") < usage {
        return false;
    }
    let progress = e.int("Progress") + 1;
    spend(e, usage);
    if progress < time {
        e.set("Progress", progress);
        return true;
    }
    e.set("Progress", 0);
    e.items[1] = e.items[1].take().and_then(|s| s.shrink(1));
    if let (Some(jar), Some(kind)) = (&mut e.items[3], souls::kind_named(&r.soul))
        && let (Some(data), _) = souls::add(jar, kind, r.souls)
    {
        set_custom(jar, data);
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn harvest(host: &mut dyn ServerHost, level: LevelRef, p: Pos, state: BlockState, e: &mut Fields, time: i32, usage: i32, range: i32, off: bool) -> bool {
    if e.int("Progress") > time && !off {
        let size = range * 2 + 1;
        let mut index = e.int("LastScanIndex") + 1;
        if index >= size * size {
            index = 0;
        }
        e.set("LastScanIndex", index);
        let (x, z) = ((index % size) - range, (index / size) - range);
        let f = facing(&*host, state);
        let s = STEPS[f];
        let c = [p[0] + s[0] * (range + 1), p[1], p[2] + s[2] * (range + 1)];
        let q = match NAMES[f] {
            "north" => [c[0] + x, c[1], c[2] - z],
            "south" => [c[0] - x, c[1], c[2] + z],
            "east" => [c[0] + z, c[1], c[2] + x],
            _ => [c[0] - z, c[1], c[2] - x],
        };
        let crop = level.block_state(host, q).is_some_and(|b| crate::crops::is_crop(&*host, b));
        if crop {
            let mut got = Vec::new();
            if gear::harvest(host, level, q, None, |_, _, s| got.push(s)) {
                for s in got {
                    store(host, level, q, e, s);
                }
                spend(e, usage);
            } else {
                spend(e, 10);
            }
        }
        e.set("Progress", 0);
    }
    if off || e.int("energy") < usage {
        return false;
    }
    e.set("Progress", e.int("Progress") + 1);
    true
}

fn store(host: &mut dyn ServerHost, level: LevelRef, q: Pos, e: &mut Fields, mut s: ItemStack) {
    for i in 2..17 {
        match &mut e.items[i] {
            slot @ None => {
                *slot = Some(s);
                return;
            }
            Some(h) if h.is_stackable_with(&s) => {
                let room = most(&*host, h).saturating_sub(h.count()).min(s.count());
                if room > 0 {
                    let _ = h.grow(room);
                    match s.shrink(room) {
                        Some(rest) => s = rest,
                        None => return,
                    }
                }
            }
            _ => {}
        }
    }
    pop(host, level, q, s);
}

fn spawn(host: &mut dyn ServerHost, level: LevelRef, p: Pos, e: &mut Fields, time: i32, usage: i32, off: bool) -> bool {
    let book = recipes::server(&*host);
    let recipe = e.items[1].as_ref().and_then(|s| book.spawning.iter().find(|r| r.input.test(&*host, s)));
    let shown = recipe.map(|r| r.entities.iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join(",")).unwrap_or_default();
    nbt::put(&mut e.nbt, "shows", nbt::text(&shown));
    if e.int("energy") < usage || off {
        return false;
    }
    let Some(input) = e.items[1].clone() else {
        e.set("Progress", 0);
        return false;
    };
    let Some(r) = recipe.filter(|r| input.count() >= r.count) else { return false };
    spend(e, usage);
    let progress = e.int("Progress") + 1;
    if progress < time {
        e.set("Progress", progress);
        return true;
    }
    e.set("Progress", 0);
    let total: u32 = r.entities.iter().map(|x| x.1).sum();
    let mut roll = random(host, level, total.max(1) as i32) as u32;
    let Some((kind, _)) = r.entities.iter().find(|x| {
        if roll < x.1 {
            return true;
        }
        roll -= x.1;
        false
    }) else {
        return true;
    };
    let c = centre(p);
    let near = living(&*host, level, c.map(|v| v - 3.0), c.map(|v| v + 3.0)).into_iter().filter(|x| crate::util::kind(&*host, *x) == *kind).count();
    if near >= 32 {
        return true;
    }
    for _ in 0..20 {
        let index = between(host, level, 0, 49);
        let at = [p[0] + (index % 7) - 3, p[1], p[2] + (index / 7) - 3].map(f64::from);
        if !living(&*host, level, [at[0] - 0.4, at[1], at[2] - 0.4], [at[0] + 0.4, at[1] + 1.0, at[2] + 0.4]).is_empty() {
            continue;
        }
        if level.spawn_mob(host, kind, at, SpawnReason::MobSummoned).is_some() {
            e.items[1] = input.shrink(r.count);
            client::puff(host, level, "flame", p, 0.5, 20);
        }
        break;
    }
    true
}

// ---- Furnaces

#[mod_api::sunrise_part]
impl BlockEntityPart for Furnace {
    fn block_entity_tick(&self, event: &mut BlockEntityTickEvent<'_>) {
        let Some((block, state)) = event.subject.with_view(|v| (v.id().to_owned(), v.state())) else { return };
        let Some(tier) = gear::TIERS.iter().position(|t| own(&block) == format!("{t}_furnace")) else { return };
        edit(&mut event.subject, |host, level, p, e| {
            if e.items.len() >= 3 {
                furnace(host, level, p, state, FURNACES[tier], e);
            }
        });
    }
    fn block_entity_on_load(&self, event: &mut BlockEntityOnLoadEvent<'_>) {
        whole(event, 3);
    }
    fn can_place_item(&self, event: &mut CanPlaceItemEvent<'_>) -> Option<bool> {
        Some(crate::menus::takes(M_FURNACE, event.slot, event.stack))
    }
    fn can_take_item_through_face(&self, host: &dyn Host, event: &mut CanTakeItemThroughFaceEvent<'_>) -> Option<bool> {
        Some(event.slot == 2 || event.slot == 1 && matches!(item_id(host, event.stack).as_str(), "minecraft:bucket" | "minecraft:water_bucket"))
    }
}

fn furnace(host: &mut dyn ServerHost, level: LevelRef, p: Pos, state: BlockState, (cook, burn): (f64, f64), e: &mut Fields) {
    let was = e.int("lit_left") > 0;
    if was {
        e.set("lit_left", e.int("lit_left") - 1);
    }
    let input = e.items[0].clone();
    let smelting = Identifier::parse("minecraft:smelting").ok();
    let key = input.as_ref().map(|s| item_id(&*host, s)).unwrap_or_default();
    let found = match (&input, smelting) {
        (Some(s), Some(id)) if e.int("lit_left") > 0 || e.items[1].is_some() => level.recipe_for(host, &id, &RecipeInput::Single(s.clone())).ok().flatten(),
        _ => None,
    };
    if nbt::string(&e.nbt, "input").as_deref() != Some(key.as_str()) {
        nbt::put(&mut e.nbt, "input", nbt::text(&key));
        e.set("cooking", 0);
        e.set("total", 0);
    }
    if let Some(m) = &found
        && e.int("total") == 0
    {
        e.set("total", ((f64::from(m.processing_time) * cook) as i32).max(1));
    }
    let now = found.as_ref().and_then(|m| combine(&*host, &e.items[2], &m.output));
    if e.int("lit_left") <= 0
        && now.is_some()
        && let Some(s) = e.items[1].clone()
    {
        let time = (f64::from(burn_time(&*host, &s)) * burn) as i32;
        if time > 0 {
            e.set("lit_left", time);
            e.set("lit_total", time);
            e.items[1] = shrink(&*host, s, 1);
        }
    }
    let lit = e.int("lit_left") > 0;
    if lit && let (Some(m), Some(now)) = (&found, now) {
        let cooking = e.int("cooking") + 1;
        if cooking >= e.int("total") {
            e.set("cooking", 0);
            if let Some(s) = input {
                if item_id(&*host, &s) == "minecraft:wet_sponge" && e.items[1].as_ref().is_some_and(|f| item_id(&*host, f) == "minecraft:bucket") {
                    e.items[1] = stack(&*host, "minecraft:water_bucket", 1);
                }
                e.items[0] = s.shrink(1);
            }
            e.items[2] = Some(now);
            e.set("xp", e.int("xp") + (m.experience * 1000.0) as i32);
        } else {
            e.set("cooking", cooking);
        }
    } else if lit {
        e.set("cooking", 0);
    } else if e.int("cooking") > 0 {
        e.set("cooking", (e.int("cooking") - 2).max(0));
    }
    if was != lit || (prop(&*host, state, "lit").as_deref() == Some("true")) != lit {
        let _ = level.set_block_property(host, p, "lit", if lit { "true" } else { "false" }, ALL);
    }
    for (i, v) in [e.int("cooking"), e.int("total"), e.int("lit_left").min(32767), e.int("lit_total").min(32767)].into_iter().enumerate() {
        e.show(i, v);
    }
}

/// Taking what a furnace made gives its experience.
pub fn furnace_taken(host: &mut dyn ServerHost, level: LevelRef, p: Pos, player: u128, e: &mut Fields) {
    let xp = e.int("xp");
    if xp <= 0 {
        return;
    }
    e.set("xp", 0);
    let mut n = (xp / 1000) as u32;
    if xp % 1000 > 0 && chance(f64::from(xp % 1000) / 1000.0) {
        n += 1;
    }
    let at = host.player(player).and_then(|p| p.entity().position(host)).unwrap_or_else(|| centre(p));
    if n > 0 {
        let _ = level.award_experience(host, at[0], at[1], at[2], n);
    }
}

pub fn accepts(host: &dyn Host, menu: &str, s: &ItemStack) -> bool {
    let book = recipes::server(host);
    let any = |i: &Ingredient| i.test(host, s);
    match menu {
        M_REPROCESSOR => book.reprocessor.iter().any(|r| any(&r.input)),
        EXTRACTOR => book.extraction.iter().any(|r| any(&r.input)),
        SPAWNER => book.spawning.iter().any(|r| any(&r.input)),
        _ => false,
    }
}
