//! Places, sides, fluids and the block entity's stored fields.

use std::ops::ControlFlow;

use mod_api::*;

use crate::nbt;

pub type Pos = [i32; 3];
pub const NS: &str = "mysticalagriculture";
pub const DIRS: [Direction; 6] = [Direction::Down, Direction::Up, Direction::North, Direction::South, Direction::West, Direction::East];
pub const NAMES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
pub const STEPS: [Pos; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];

pub fn index(d: Direction) -> usize {
    DIRS.iter().position(|x| *x == d).unwrap_or(0)
}
pub fn opposite(i: usize) -> usize {
    i ^ 1
}
pub fn relative(p: Pos, i: usize) -> Pos {
    [p[0] + STEPS[i][0], p[1] + STEPS[i][1], p[2] + STEPS[i][2]]
}
pub const FACES: [BlockFace; 6] = [BlockFace::Down, BlockFace::Up, BlockFace::North, BlockFace::South, BlockFace::West, BlockFace::East];
pub const ALL: BlockUpdateFlags = BlockUpdateFlags::from_bits_retain(3);

pub fn default_state(host: &dyn Host, id: &str) -> Option<BlockState> {
    host.block_key(id).and_then(|k| host.block_state_default(k))
}

pub fn centre(p: Pos) -> [f64; 3] {
    p.map(|n| f64::from(n) + 0.5)
}
pub fn at(p: BlockPos) -> Pos {
    [p.x, p.y, p.z]
}
pub fn face_index(normal: [i32; 3]) -> Option<usize> {
    STEPS.iter().position(|s| *s == normal)
}

/// `Player.getDirection` (south is yaw 0), as an index of `NAMES`.
pub fn looking(yaw: f32) -> usize {
    [3, 4, 2, 5][((yaw / 90.0).round() as i32).rem_euclid(4) as usize]
}

pub fn prop(host: &dyn Host, state: BlockState, name: &str) -> Option<String> {
    state.property(&host.block_states(), name).ok().flatten().map(str::to_owned)
}
pub fn facing(host: &dyn Host, state: BlockState) -> usize {
    prop(host, state, "facing").and_then(|f| NAMES.iter().position(|n| *n == f)).unwrap_or(2)
}
pub fn block_id(host: &dyn Host, level: LevelRef, p: Pos) -> Option<String> {
    level.block_state(host, p)?.block().id(host).map(str::to_owned)
}

pub fn stack(host: &dyn Host, id: &str, count: u32) -> Option<ItemStack> {
    ItemStack::new(host.item_key(&Identifier::parse(id).ok()?)?, count)
}
pub fn item_id(host: &dyn Host, s: &ItemStack) -> String {
    s.item().id(host).unwrap_or("").to_owned()
}
pub fn custom(s: &ItemStack) -> Compound {
    s.components().and_then(|c| nbt::compound(c.as_nbt(), "minecraft:custom_data").cloned()).unwrap_or_default()
}
pub fn set_custom(s: &mut ItemStack, data: Compound) {
    let mut patch = Compound::new();
    nbt::put(&mut patch, "minecraft:custom_data", Tag::Compound(data));
    let _ = s.apply_components(&patch);
}

/// A copy of a resident block entity's fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fields {
    pub nbt: Compound,
    pub items: Vec<Option<ItemStack>>,
    pub data: Vec<i32>,
}

impl Fields {
    pub fn int(&self, key: &str) -> i32 {
        nbt::num(&self.nbt, key).unwrap_or(0) as i32
    }
    pub fn set(&mut self, key: &str, v: i32) {
        nbt::put(&mut self.nbt, key, Tag::Int(v));
    }
    /// How many of `id` a slot holds.
    pub fn count(&self, host: &dyn Host, slot: usize, id: &str) -> i32 {
        match self.items.get(slot) {
            Some(Some(s)) if item_id(host, s) == id => s.count() as i32,
            _ => 0,
        }
    }
    pub fn show(&mut self, slot: usize, v: i32) {
        if self.data.len() <= slot {
            self.data.resize(slot + 1, 0);
        }
        self.data[slot] = v;
    }
}

/// A machine loaded with its last slots empty keeps too short a list, and its menu counts too few slots. Filling
/// the last one for a moment makes the list whole.
pub fn whole(event: &mut BlockEntityOnLoadEvent<'_>, slots: u32) {
    let BlockEntitySideScope::Server(scope) = &mut event.subject else { return };
    let Some(filler) = stack(scope.host(), "minecraft:stone", 1) else { return };
    scope.with_view(|mut v| {
        if v.item_slot(slots - 1).is_none() && v.set_item_slot(slots - 1, Some(filler)).is_ok() {
            let _ = v.set_item_slot(slots - 1, None);
        }
    });
}

/// Runs `f` on a copy of the fields and writes back what it changed.
pub fn edit<R>(subject: &mut BlockEntityScope<'_>, f: impl FnOnce(&mut dyn ServerHost, LevelRef, Pos, &mut Fields) -> R) -> Option<R> {
    let (pos, handle, level, before) = subject.with_view(|v| {
        let items = (0..v.item_slots()).map(|i| v.item_slot(i as u32).and_then(|s| s.to_owned())).collect();
        (v.position(), v.handle(), v.level(), Fields { nbt: v.nbt().clone(), items, data: v.data_slots().to_vec() })
    })?;
    let mut after = before.clone();
    let answer = f(subject.host(), level, pos, &mut after);
    if after == before {
        return Some(answer);
    }
    // Progress is the menus' business (their data slots), not every client's.
    let nbt_changed = after.nbt.iter().any(|(k, t)| !matches!(k.to_string_lossy().as_ref(), "Progress" | "FuelLeft" | "FuelItemValue" | "energy" | "LastScanIndex" | "cooking" | "lit_left" | "lit_total" | "xp") && before.nbt.get(k) != Some(t));
    let saved = subject.with_view(|mut v| {
        let mut saved = false;
        for (k, t) in after.nbt.iter() {
            if before.nbt.get(k) != Some(t) {
                saved |= v.set_nbt(k.clone(), Some(t.clone()));
            }
        }
        for (i, item) in after.items.iter().enumerate() {
            if before.items.get(i) != Some(item) {
                saved |= v.set_item_slot(i as u32, item.clone()).unwrap_or(false);
            }
        }
        if after.data != before.data {
            v.set_data_slots(&after.data);
        }
        saved
    });
    if saved == Some(true) {
        let _ = handle.set_changed(subject.host());
        if nbt_changed {
            let _ = handle.sync(subject.host());
        }
    }
    Some(answer)
}

// ---- Entities

pub fn entities(host: &dyn Host, level: LevelRef, min: [f64; 3], max: [f64; 3]) -> Vec<EntityRef> {
    let mut found = Vec::new();
    let _ = level.visit_entities_in(host, min, max, &mut |e| {
        found.push(e);
        ControlFlow::Continue(())
    });
    found
}
pub fn living(host: &dyn Host, level: LevelRef, min: [f64; 3], max: [f64; 3]) -> Vec<EntityRef> {
    entities(host, level, min, max).into_iter().filter(|e| host.living(*e).is_some() && e.is_alive(host) != Some(false)).collect()
}
pub fn kind(host: &dyn Host, e: EntityRef) -> String {
    e.kind(host).and_then(|k| k.id(host)).map(|n| n.to_string()).unwrap_or_default()
}

/// Whether a block of `id` stands in the box (whole blocks, high end out).
pub fn block_in(host: &dyn Host, level: LevelRef, from: Pos, to: Pos, id: &str) -> bool {
    let Some(key) = host.block_key(id) else { return false };
    for x in from[0]..to[0] {
        for z in from[2]..to[2] {
            for y in from[1]..to[1] {
                if level.block_state(host, [x, y, z]).is_some_and(|s| s.block() == key) {
                    return true;
                }
            }
        }
    }
    false
}

pub fn random(host: &mut dyn ServerHost, level: LevelRef, bound: i32) -> i32 {
    level.with_random(host, |r| r.next_int_bound(bound)).unwrap_or(0)
}
pub fn random_float(host: &mut dyn ServerHost, level: LevelRef) -> f32 {
    level.with_random(host, |r| r.next_float()).unwrap_or(0.5)
}

/// `Level.getMaxLocalRawBrightness`.
pub fn brightness(host: &dyn Host, level: LevelRef, p: Pos) -> i32 {
    let block = level.brightness(host, LightLayer::Block, p).unwrap_or(0);
    let sky = level.brightness(host, LightLayer::Sky, p).unwrap_or(0) - level.get_sky_darken(host).unwrap_or(0);
    block.max(sky)
}

pub fn no_items() -> [Vec<usize>; 6] {
    std::array::from_fn(|_| Vec::new())
}

pub fn most(host: &dyn Host, s: &ItemStack) -> u32 {
    host.max_stack_size(s.item()).unwrap_or(64)
}

/// Opens the machine's menu.
pub fn open(host: HostSide, click: &BlockClick<'_>) -> Option<InteractionResult> {
    let HostSide::Server(host) = host else { return Some(InteractionResult::Success) };
    let player = host.player(click.player)?;
    let level = player.level(host)?;
    let entity = host.block_entity(level, click.pos)?;
    matches!(player.open_menu(host, entity), Ok(true)).then_some(InteractionResult::SuccessServer)
}

// ---- This mod's

pub fn id(name: &str) -> String {
    format!("{NS}:{name}")
}
/// The name after this mod's namespace.
pub fn own(id: &str) -> &str {
    id.strip_prefix("mysticalagriculture:").unwrap_or("")
}
pub fn chance(p: f64) -> bool {
    use std::sync::atomic::{AtomicU64, Ordering};
    static S: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
    let mut x = S.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 53) as f64 <= p
}
/// A number in `low..=high`.
pub fn between(host: &mut dyn ServerHost, level: LevelRef, low: i32, high: i32) -> i32 {
    low + random(host, level, high - low + 1)
}
pub fn hand_stack(host: &mut dyn ServerHost, player: u128, hand: Hand) -> Option<ItemStack> {
    ItemPlace::PlayerHand { player, hand }.with_stack(host, |s| s.project()).flatten()
}
pub fn set_hand(host: &mut dyn ServerHost, player: PlayerRef, hand: Hand, stack: Option<ItemStack>) -> bool {
    let Some(living) = host.living(player.entity()) else { return false };
    living.set_hand_item(host, hand, stack).unwrap_or(false)
}
/// Takes `count` of what is held, unless in creative.
pub fn use_up(host: &mut dyn ServerHost, player: PlayerRef, hand: Hand, count: u32) {
    if player.is_creative(host) == Some(true) {
        return;
    }
    take(host, player.uuid(), hand, count);
}
pub fn take(host: &mut dyn ServerHost, player: u128, hand: Hand, count: u32) {
    let place = ItemPlace::PlayerHand { player, hand };
    if let Some(kind) = place.resource(host) {
        let _ = host.transaction(|host, tx| place.extract(host, tx, &kind, count).map_err(|_| ()));
    }
}
pub fn edit_place(host: &mut dyn ServerHost, place: &ItemPlace, patch: &Compound) -> bool {
    let mut done = false;
    host.transaction(|host, tx| place.edit(host, tx, |e| done = e.apply_components(patch).is_ok()).map_err(|_| ())).is_ok() && done
}
/// Rewrites a held stack's custom data.
pub fn edit_custom(host: &mut dyn ServerHost, place: &ItemPlace, f: impl FnOnce(&mut Compound)) -> bool {
    let Some(stack) = place.with_stack(host, |s| s.project()).flatten() else { return false };
    let mut data = custom(&stack);
    f(&mut data);
    let mut patch = Compound::new();
    nbt::put(&mut patch, "minecraft:custom_data", Tag::Compound(data));
    edit_place(host, place, &patch)
}
pub fn equipment(host: &dyn Host, entity: EntityRef, slot: EquipmentSlot) -> Option<ItemStack> {
    host.living(entity)?.with_equipment(host, slot, |s| s.project()).flatten()
}
/// An enchantment's level on a stack (`minecraft:enchantments`).
pub fn enchantment(s: &ItemStack, id: &str) -> i32 {
    s.components().and_then(|c| nbt::compound(c.as_nbt(), "minecraft:enchantments").and_then(|e| nbt::num(e, id))).unwrap_or(0) as i32
}
pub fn at_feet(host: &mut dyn ServerHost, player: PlayerRef, stack: ItemStack) {
    let (Some(level), Some([x, y, z])) = (player.level(host), player.entity().position(host)) else { return };
    let _ = level.spawn_item(host, x, y, z, stack, 0);
}
/// `Block.popResource`.
pub fn pop(host: &mut dyn ServerHost, level: LevelRef, p: Pos, stack: ItemStack) {
    let c = centre(p);
    let off = [0; 3].map(|_| f64::from(random_float(host, level)) * 0.5 - 0.25);
    let _ = level.spawn_item(host, c[0] + off[0], c[1] - 0.25 + off[1], c[2] + off[2], stack, 10);
}
pub fn is_farmland(host: &dyn Host, state: BlockState) -> bool {
    let b = state.block().id(host).unwrap_or("");
    b == "minecraft:farmland" || own(b).ends_with("_farmland")
}
