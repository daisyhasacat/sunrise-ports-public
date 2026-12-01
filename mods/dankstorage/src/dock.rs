//! The dock: a block a dank is set down in, for machines to reach.

use mod_api::*;

use crate::{
    bag::{self, Settings},
    contents::{self, Rules},
    menu, nbt,
    store::{self, Stack},
};

pub const DOCK: &str = "dankstorage:dock";

/// The docked dank's settings and name.
#[derive(Clone, Debug, Default)]
pub struct Data {
    pub settings: Settings,
    pub name: Option<Compound>,
}

impl Data {
    fn read(c: &Compound) -> Self {
        Self { settings: Settings(nbt::compound(c, "settings").cloned().unwrap_or_default()), name: nbt::compound(c, "name").cloned() }
    }
    fn write(&self) -> Compound {
        let mut c = Compound::new();
        nbt::put(&mut c, "settings", Tag::Compound(self.settings.0.clone()));
        if let Some(n) = &self.name {
            nbt::put(&mut c, "name", Tag::Compound(n.clone()));
        }
        c
    }
}

pub fn tier_at(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> Option<usize> {
    let state = level.block_state(host, pos)?;
    if state.block().id(host)? != DOCK {
        return None;
    }
    host.block_states().property(state, "tier").ok().flatten()?.parse().ok()
}

fn entity(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> Option<BlockEntityRef> {
    host.block_entity(level, pos)
}

pub fn data(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> Option<Data> {
    tier_at(host, level, pos)?;
    Some(Data::read(&entity(host, level, pos)?.data(host).unwrap_or_default()))
}

pub fn set_data(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], data: &Data) {
    if let Some(e) = entity(host, level, pos) {
        let _ = e.replace_data(host, data.write());
    }
}

fn set_tier(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], tier: usize) -> bool {
    let Some(state) = level.block_state(host, pos) else { return false };
    let Ok(state) = host.block_states().with(state, "tier", &tier.to_string()) else { return false };
    level.set_block(host, pos, state, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS) == Ok(true)
}

/// `removeDankWithoutItemSpawn`: the docked dank as an item; the dock is empty after.
pub fn remove(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<ItemStack> {
    let tier = tier_at(host, level, pos).filter(|t| *t > 0)?;
    let data = data(host, level, pos)?;
    let stack = item(tier, &data)?;
    set_data(host, level, pos, &Data::default());
    set_tier(host, level, pos, 0);
    Some(stack)
}

fn item(tier: usize, data: &Data) -> Option<ItemStack> {
    let mut stack = ItemStack::new(*ITEM_KEYS.get()?.get(tier - 1)?, 1)?;
    data.settings.write(&mut stack);
    if let Some(name) = &data.name {
        let _ = stack.apply_components(name);
    }
    Some(stack)
}

/// `addDank`: puts one of `stack` in an empty dock.
pub fn add(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], stack: &ItemStack) -> bool {
    let Some(tier) = bag::tier_of(host, stack) else { return false };
    if tier_at(host, level, pos) != Some(0) || !set_tier(host, level, pos, tier) {
        return false;
    }
    let mut settings = Settings::of(stack);
    if settings.freq().is_none()
        && let Some(next) = store::with(host, |s| s.next_id())
    {
        settings.set_freq(next);
    }
    if let Some(f) = settings.freq() {
        store::with(host, |s| {
            s.ensure(f, tier);
        });
    }
    let name = stack.components().and_then(|c| c.as_nbt().get(&"minecraft:custom_name".into()).cloned()).map(|n| {
        let mut c = Compound::new();
        nbt::put(&mut c, "minecraft:custom_name", n);
        c
    });
    set_data(host, level, pos, &Data { settings, name });
    true
}

pub fn upgrade(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], tier: usize) {
    if set_tier(host, level, pos, tier)
        && let Some(freq) = data(host, level, pos).and_then(|d| d.settings.freq())
    {
        store::edit(host, freq, |d| {
            if d.tier < tier {
                d.set_tier(tier);
            }
        });
    }
}

pub fn dispense(host: &mut dyn ServerHost, event: &mut DispenseItemEvent<'_>) -> Option<Dispensed> {
    let level = host.level(event.dimension)?;
    let d = event.facing.normal();
    let pos = [event.pos[0] + d[0], event.pos[1] + d[1], event.pos[2] + d[2]];
    let Some(tier) = tier_at(host, level, pos) else {
        // Upstream keeps the dank when there is no dock in front.
        return Some((Some(event.stack.clone()), 1001));
    };
    let old = if tier > 0 { Some(remove(host, level, pos)?) } else { None };
    add(host, level, pos, event.stack);
    Some((old, 1000))
}

pub struct DockBlock;

fn give_back(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], player: PlayerRef) {
    if let Some(stack) = remove(host, level, pos) {
        contents::give(host, player, &stack, 1, 1);
    }
}

fn used(host: HostSide, click: &BlockClick<'_>) -> Option<InteractionResult> {
    let HostSide::Server(host) = host else { return Some(InteractionResult::Success) };
    let player = host.player(click.player)?;
    let level = player.level(host)?;
    let tier = tier_at(host, level, click.pos)?;
    let sneaking = player.entity().is_shift_key_down(host) == Some(true);
    if let Some(held) = click.stack {
        if sneaking && contents::tagged(host, held, |t| t.wrenches) {
            let _ = level.destroy_block(host, click.pos, true, None, Some(player.entity()), false);
            return Some(InteractionResult::SuccessServer);
        }
        if bag::tier_of(host, held).is_some() {
            let held = held.clone();
            let place = bag::place(click.player, click.hand);
            let old = if tier > 0 { remove(host, level, click.pos) } else { None };
            if add(host, level, click.pos, &held) {
                bag::consume(host, &place);
            }
            if let Some(old) = old {
                contents::give(host, player, &old, 1, 1);
            }
            return Some(InteractionResult::SuccessServer);
        }
        // Let the red print and the upgrades act.
        let id = held.item().id(host).unwrap_or_default();
        if id == "dankstorage:red_print" || (id.starts_with("dankstorage:") && id.contains("_to_")) {
            return Some(InteractionResult::Pass);
        }
    }
    if sneaking && tier > 0 {
        give_back(host, level, click.pos, player);
        return Some(InteractionResult::SuccessServer);
    }
    if tier > 0 {
        menu::open_dock(host, player, level, click.pos);
    }
    Some(InteractionResult::SuccessServer)
}

#[mod_api::sunrise_part]
impl BlockPart for DockBlock {
    fn use_item_on(&self, host: HostSide, event: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        used(host, event.click)
    }

    fn use_without_item(&self, host: HostSide, event: &mut UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        used(host, event.click)
    }

    fn has_analog_output(&self, _: &dyn LevelHost, event: &mut HasAnalogOutputEvent) {
        event.output = true;
    }

    fn analog_output(&self, level: &mut dyn LevelRandomHost, event: &mut AnalogOutputEvent) {
        let at = [event.pos.x, event.pos.y, event.pos.z];
        let data = level.block_entity(at).and_then(|e| level.block_entity_data(e)).map(|c| Data::read(&c));
        event.output = data.and_then(|d| d.settings.freq()).map_or(0, store::redstone);
    }
}

pub struct DockEntity;

#[mod_api::sunrise_part]
impl BlockPart for DockEntity {}

#[mod_api::sunrise_part]
impl BlockEntityPart for DockEntity {}

static ITEM_KEYS: std::sync::OnceLock<Vec<ItemKey>> = std::sync::OnceLock::new();

/// The loot table drops the docked dank with its settings; here it also gets its name and glint back.
pub fn drops(level: &dyn LevelHost, event: &mut BlockDropsEvent<'_>) {
    if level.state_block(event.state) != Some(DOCK) {
        return;
    }
    let tier = level.block_states().property(event.state, "tier").ok().flatten().and_then(|t| t.parse::<usize>().ok()).unwrap_or(0);
    let (Some(key), Some(full)) = (tier.checked_sub(1).and_then(|t| ITEM_KEYS.get()?.get(t)), event.block_entity_data.and_then(|c| item(tier, &Data::read(c)))) else { return };
    for i in 0..event.drops.len() {
        if let Some(mut drop) = event.drops.get_mut(i)
            && drop.stack().is_some_and(|s| s.item() == *key)
        {
            let _ = drop.set_stack(full.clone());
            return;
        }
    }
}

// ---- Machines

/// A dank's slots, for hoppers and pipes.
pub struct Slots {
    pub freq: i32,
}

impl Slots {
    fn slot<R>(&self, host: &mut dyn ServerHost, f: impl FnOnce(&store::Dank) -> R) -> Option<R> {
        store::read(host, self.freq, f)
    }
}

impl ResourceHandler<ItemResource> for Slots {
    fn size(&self, host: &mut dyn ServerHost) -> usize {
        self.slot(host, |d| d.slots.len()).unwrap_or(0)
    }
    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
        self.slot(host, |d| d.slots.get(index).cloned().flatten()).flatten().map(|s| ItemResource::of(&s.kind))
    }
    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u32 {
        self.slot(host, |d| d.slots.get(index).and_then(Option::as_ref).map_or(0, |s| s.count)).unwrap_or(0)
    }
    fn capacity(&self, host: &mut dyn ServerHost, _: usize, resource: Option<&ItemResource>) -> u32 {
        let rules = resource.map(|r| Rules::of(host, r.as_stack()));
        self.slot(host, |d| rules.map_or(d.limit(), |r| d.limit_for(r))).unwrap_or(0)
    }
    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &ItemResource) -> bool {
        let rules = Rules::of(host, resource.as_stack());
        rules.storable && self.slot(host, |d| d.ghosts.get(index).is_some_and(|g| g.as_ref().is_none_or(|g| g.same_item(resource.as_stack())))).unwrap_or(false)
    }
    fn insert_at(&self, host: &mut dyn ServerHost, _: &TransactionContext, index: usize, resource: &ItemResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        let stack = resource.as_stack();
        let rules = Rules::of(host, stack);
        let Some((room, now)) = self.slot(host, |d| (d.room(index, stack, rules), d.slots.get(index).cloned().flatten())) else { return Ok(0) };
        let n = room.min(amount);
        if n == 0 {
            return Ok(0);
        }
        let new = Stack::new(stack, now.map_or(0, |s| s.count) + n);
        Ok(if store::set_in_transaction(host, self.freq, index, Some(new)) { n } else { 0 })
    }
    fn extract_at(&self, host: &mut dyn ServerHost, _: &TransactionContext, index: usize, resource: &ItemResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        let Some(now) = self.slot(host, |d| d.slots.get(index).cloned().flatten()).flatten() else { return Ok(0) };
        if !now.is(resource.as_stack()) {
            return Ok(0);
        }
        let n = now.count.min(amount);
        if n == 0 {
            return Ok(0);
        }
        let new = (now.count > n).then(|| Stack { kind: now.kind.clone(), count: now.count - n });
        Ok(if store::set_in_transaction(host, self.freq, index, new) { n } else { 0 })
    }
}

pub fn register(r: &mut dyn Registrar) {
    let dock = r.block_key(DOCK);
    r.block_part(dock, DockBlock);
    let kind = r.block_entity_type(DOCK).blocks(&[DOCK]).build();
    if let Err(e) = r.block_entity_part(&kind, DockEntity) {
        eprintln!("dankstorage: the dock's block entity was refused: {e:?}");
    }
    r.block_entity_capability(&ITEMS, &kind, |level, _, _, entity, offer| {
        if let Some(freq) = level.block_entity_data(entity).and_then(|c| Data::read(&c).settings.freq()) {
            offer.offer(|| Box::new(Slots { freq }));
        }
    });
    let mut keys = Vec::new();
    for tier in 1..=7 {
        let id = format!("dankstorage:dank_{tier}");
        keys.push(r.item_key(&id));
        r.item_capability(&ITEM_ITEMS, &id, |host, place| {
            let freq = Settings::of(&bag::at(host, place)?).freq()?;
            Some(Box::new(Slots { freq }) as Box<dyn ResourceHandler<ItemResource>>)
        });
    }
    let _ = ITEM_KEYS.set(keys);
}
