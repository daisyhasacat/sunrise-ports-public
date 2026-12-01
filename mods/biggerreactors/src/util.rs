//! Places, sides and the block entity's stored fields.

use mod_api::*;

use crate::nbt;

pub type Pos = [i32; 3];
pub const NS: &str = "biggerreactors";
pub const DIRS: [Direction; 6] = [Direction::Down, Direction::Up, Direction::North, Direction::South, Direction::West, Direction::East];
pub const NAMES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
pub const STEPS: [Pos; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];
pub const ALL: BlockUpdateFlags = BlockUpdateFlags::from_bits_retain(3);
/// Clients are told, neighbours are not.
pub const QUIET: BlockUpdateFlags = BlockUpdateFlags::from_bits_retain(18);

pub fn opposite(i: usize) -> usize {
    i ^ 1
}
pub fn relative(p: Pos, i: usize) -> Pos {
    [p[0] + STEPS[i][0], p[1] + STEPS[i][1], p[2] + STEPS[i][2]]
}
pub fn axis(i: usize) -> usize {
    [1, 1, 2, 2, 0, 0][i]
}
pub fn at(p: BlockPos) -> Pos {
    [p.x, p.y, p.z]
}
pub fn id(name: &str) -> String {
    format!("{NS}:{name}")
}
/// The name after this mod's namespace.
pub fn own(id: &str) -> &str {
    id.strip_prefix("biggerreactors:").unwrap_or("")
}
pub fn dim(host: &dyn Host, level: LevelRef) -> String {
    level.dimension().id(host).unwrap_or("").to_owned()
}

pub fn prop(host: &dyn Host, state: BlockState, name: &str) -> Option<String> {
    state.property(&host.block_states(), name).ok().flatten().map(str::to_owned)
}
/// The state with those of `props` it has.
pub fn with(states: &BlockStates<'_>, mut state: BlockState, props: &[(&str, &str)]) -> BlockState {
    for (k, v) in props {
        if let Ok(s) = state.with(states, k, v) {
            state = s;
        }
    }
    state
}
/// Sets properties of the block at `p`, if that changes it.
pub fn set_props(host: &mut dyn ServerHost, level: LevelRef, p: Pos, props: &[(&str, &str)], flags: BlockUpdateFlags) {
    let Some(old) = level.block_state(&*host, p) else { return };
    let new = with(&host.block_states(), old, props);
    if new != old {
        let _ = level.set_block(host, p, new, flags);
    }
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
pub fn item_in(host: &dyn Host, item: ItemKey, tag: &str) -> bool {
    let tags = host.tags();
    Identifier::parse(tag).ok().and_then(|t| tags.key(&t)).is_some_and(|t| tags.is_in_tag(item, t.typed()) == Some(true))
}
pub fn block_in(host: &dyn Host, block: BlockKey, tag: &str) -> bool {
    let tags = host.tags();
    Identifier::parse(tag).ok().and_then(|t| tags.key(&t)).is_some_and(|t| tags.block_in_tag(block, t.typed()) == Some(true))
}
pub fn is_wrench(host: &dyn Host, s: &ItemStack) -> bool {
    item_in(host, s.item(), "biggerreactors:wrenches")
}
/// `Player.getDirection` (south is yaw 0), as an index of `NAMES`.
pub fn looking(yaw: f32) -> usize {
    [3, 4, 2, 5][((yaw / 90.0).round() as i32).rem_euclid(4) as usize]
}
pub fn level_of<'a>(side: &'a LevelSide<'_>) -> &'a dyn LevelHost {
    let (LevelSide::Server(level) | LevelSide::Client(level)) = side;
    *level
}

// ---- Block entities

pub fn data(host: &dyn Host, level: LevelRef, p: Pos) -> Option<Compound> {
    host.block_entity(level, p)?.data(host)
}
/// Writes fields into a block entity, without telling clients. Undone if the open transaction is.
pub fn merge(host: &mut dyn ServerHost, level: LevelRef, p: Pos, c: Compound) -> bool {
    let Some(e) = host.block_entity(level, p) else { return false };
    matches!(e.merge_data_quiet(host, c), Ok(true))
}
pub fn sync(host: &mut dyn ServerHost, level: LevelRef, p: Pos) {
    if let Some(e) = host.block_entity(level, p) {
        let _ = e.sync(host);
    }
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
    }
    Some(answer)
}

/// Opens the block's menu.
pub fn open(host: HostSide, click: &BlockClick<'_>) -> Option<InteractionResult> {
    let HostSide::Server(host) = host else { return Some(InteractionResult::Success) };
    let player = host.player(click.player)?;
    let level = player.level(host)?;
    let entity = host.block_entity(level, click.pos)?;
    matches!(player.open_menu(host, entity), Ok(true)).then_some(InteractionResult::SuccessServer)
}
