//! The cyanite reprocessor.

use mod_api::*;

use crate::nbt;
use crate::util::*;

pub const BLOCK: &str = "biggerreactors:cyanite_reprocessor";
const CAPACITY: i32 = 5000;
const TRANSFER: i32 = 500;
const WORK: i32 = 200;

struct Block;
struct Machine;

#[mod_api::sunrise_part]
impl BlockPart for Machine {}

pub fn register(r: &mut dyn Registrar) {
    let key = r.block_key(BLOCK);
    r.block_part(key, Block);
    r.block_container(&key, ModContainer {
        slots: 2,
        faces: std::array::from_fn(|_| vec![0, 1]),
        inputs: vec![0],
        outputs: vec![1],
        insert_rules: Vec::new(),
        menu: Some(BLOCK.to_owned()),
    });
    r.block_energy(&key, ModEnergyBuffer { capacity: CAPACITY, max_insert: TRANSFER, max_extract: TRANSFER, insert_faces: [true; 6], extract_faces: [true; 6] });
    let mut t = ModFluidTanks::default();
    t.tanks = vec![CAPACITY];
    t.faces = std::array::from_fn(|_| vec![0]);
    t.inputs = vec![0];
    t.outputs = vec![0];
    r.block_fluids(&key, t);
    let ty = r.block_entity_type(BLOCK).blocks(&[BLOCK]).ticker_when(|_, _, side| side == LogicalSide::Server).build();
    let _ = r.block_entity_part(&ty, Machine);
}

pub fn fluid(c: &Compound) -> (String, i32) {
    let list = nbt::list(c, "fluids");
    let Some(f) = list.first() else { return (String::new(), 0) };
    (nbt::string(f, "Fluid").unwrap_or_default(), nbt::num(f, "Amount").unwrap_or(0) as i32)
}
fn set_fluid(c: &mut Compound, fluid: &str, amount: i32) {
    let mut f = match nbt::get(c, "fluids") {
        Some(Tag::List(l)) => l.iter().find_map(|t| if let Tag::Compound(c) = t { Some(c.clone()) } else { None }).unwrap_or_default(),
        _ => Compound::new(),
    };
    nbt::put(&mut f, "Fluid", nbt::text(if amount > 0 { fluid } else { "minecraft:empty" }));
    nbt::put(&mut f, "Amount", Tag::Int(amount));
    nbt::put(c, "fluids", Tag::List(vec![Tag::Compound(f)].into()));
}

#[mod_api::sunrise_part]
impl BlockPart for Block {
    fn state_for_placement(&self, side: LevelSide, event: &mut StateForPlacementEvent<'_>) -> Option<Option<BlockState>> {
        let PlacementSource::Player { yaw, .. } = event.context.source else { return None };
        let states = level_of(&side).block_states();
        Some(event.state.with(&states, "facing", NAMES[opposite(looking(yaw))]).ok())
    }
    fn use_without_item(&self, host: HostSide, event: &mut UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        open(host, event.click)
    }
    fn use_item_on(&self, host: HostSide, event: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        let click = event.click;
        click.stack?;
        if click.hand != Hand::Main {
            return None;
        }
        let HostSide::Server(host) = host else { return Some(InteractionResult::Success) };
        let player = host.player(click.player)?;
        let level = player.level(host)?;
        if click.stack.is_some_and(|s| item_id(&*host, s) == "minecraft:water_bucket") {
            let entity = host.block_entity(level, click.pos)?;
            let c = entity.data(&*host)?;
            let (f, have) = fluid(&c);
            if have <= CAPACITY - 1000 && (have == 0 || f == "minecraft:water") {
                let mut new = c.clone();
                set_fluid(&mut new, "minecraft:water", have + 1000);
                let mut only = Compound::new();
                nbt::put(&mut only, "fluids", nbt::get(&new, "fluids")?.clone());
                let _ = entity.merge_data(host, only);
                // Upstream takes the water even from creative hands.
                let bucket = stack(&*host, "minecraft:bucket", 1);
                let _ = host.living(player.entity())?.set_hand_item(host, Hand::Main, bucket);
            }
            return Some(InteractionResult::SuccessServer);
        }
        let entity = host.block_entity(level, click.pos)?;
        matches!(player.open_menu(host, entity), Ok(true)).then_some(InteractionResult::SuccessServer)
    }
}

#[mod_api::sunrise_part]
impl BlockEntityPart for Machine {
    fn block_entity_tick(&self, event: &mut BlockEntityTickEvent<'_>) {
        edit(&mut event.subject, tick);
    }
    fn block_entity_on_load(&self, event: &mut BlockEntityOnLoadEvent<'_>) {
        whole(event, 2);
    }
    fn can_place_item(&self, event: &mut CanPlaceItemEvent<'_>) -> Option<bool> {
        Some(event.slot == 0 && crate::CYANITE.get().is_some_and(|k| *k == event.stack.item()))
    }
}

fn tick(host: &mut dyn ServerHost, level: LevelRef, p: Pos, e: &mut Fields) {
    if e.items.len() < 2 {
        return;
    }
    let energy = e.int("energy");
    let (f, water) = fluid(&e.nbt);
    let water = if f == "minecraft:water" { water } else { 0 };
    let held = e.items[0].as_ref().map(|s| item_id(&*host, s)).unwrap_or_default();
    let mut work = e.int("workTime");
    if held != nbt::string(&e.nbt, "lastItem").unwrap_or_default() {
        nbt::put(&mut e.nbt, "lastItem", nbt::text(&held));
        work = 0;
    }
    let mut active = false;
    let count = e.items[0].as_ref().map_or(0, ItemStack::count);
    if count >= 2 && held == "biggerreactors:cyanite_ingot" {
        let out = e.items[1].as_ref().map_or(0, ItemStack::count);
        if out < 64 && energy >= 1 && water >= 1 {
            active = true;
            work += 1;
            e.set("energy", energy - 1);
            set_fluid(&mut e.nbt, "minecraft:water", water - 1);
        } else if work > 0 {
            work = (work - 2).max(0);
        }
        if work >= WORK {
            work = 0;
            let mut s = e.items[0].take();
            if count == 2 {
                s = None;
            } else if let Some(s) = &mut s {
                let _ = s.set_count(count - 2);
            }
            e.items[0] = s;
            e.items[1] = stack(&*host, "biggerreactors:blutonium_ingot", out + 1);
        }
    }
    if work != e.int("workTime") {
        e.set("workTime", work);
    }
    e.data = vec![work, WORK, e.int("energy"), fluid(&e.nbt).1];
    set_props(host, level, p, &[("enabled", if active { "true" } else { "false" })], ALL);
}

pub fn lookup(menu: &str, slot: usize, host: &dyn Host, s: &ItemStack) -> bool {
    menu == BLOCK && slot == 0 && item_id(host, s) == "biggerreactors:cyanite_ingot"
}
