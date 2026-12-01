//! Resource crops, essence farmland, growth accelerators and the fertilizers.

use mod_api::*;

use crate::util::*;
use crate::{generated, recipes};

pub const FERTILIZED_CHANCE: f64 = 0.1;
/// Seconds between a growth accelerator's ticks.
const COOLDOWN: f64 = 10.0;
pub const FARMLANDS: [&str; 5] = ["inferium", "prudentium", "tertium", "imperium", "supremium"];
const RANGES: [i32; 5] = [12, 24, 36, 48, 60];

struct Crop;
struct Farmland;
struct Accelerator(i32);
struct Essence(u8);
struct Fertilizer(bool);

static WATER: std::sync::OnceLock<[FluidKey; 2]> = std::sync::OnceLock::new();
static ITEMS: std::sync::OnceLock<std::collections::HashMap<String, ItemKey>> = std::sync::OnceLock::new();

pub fn register(r: &mut dyn Registrar) {
    let _ = WATER.set([r.fluid_key("minecraft:water"), r.fluid_key("minecraft:flowing_water")]);
    let mut items = std::collections::HashMap::new();
    for n in generated::CROPS.iter().flat_map(|c| [id(&format!("{}_essence", c.name)), id(&format!("{}_seeds", c.name))]).chain(FARMLANDS.map(|f| id(&format!("{f}_farmland")))).chain(["minecraft:dirt".to_owned(), id("fertilized_essence")]) {
        items.insert(n.clone(), r.item_key(&n));
    }
    let _ = ITEMS.set(items);
    for c in generated::CROPS {
        let key = r.block_key(&id(&format!("{}_crop", c.name)));
        r.block_part(key, Crop);
    }
    for (i, t) in FARMLANDS.iter().enumerate() {
        let key = r.block_key(&id(&format!("{t}_farmland")));
        r.block_part(key, Farmland);
        let key = r.block_key(&id(&format!("{t}_growth_accelerator")));
        r.block_part(key, Accelerator(RANGES[i]));
        let key = r.item_key(&id(&format!("{t}_essence")));
        r.item_part(key, Essence(i as u8 + 1));
    }
    for (name, full) in [("fertilized_essence", false), ("mystical_fertilizer", true)] {
        let key = r.item_key(&id(name));
        r.item_part(key, Fertilizer(full));
    }
}

pub fn crop_of(block: &str) -> Option<&'static generated::Crop> {
    recipes::crop(own(block).strip_suffix("_crop")?)
}

/// The essence farmland tier, 1 to 5.
pub fn farmland_tier(block: &str) -> Option<u8> {
    let name = own(block).strip_suffix("_farmland")?;
    FARMLANDS.iter().position(|f| *f == name).map(|i| i as u8 + 1)
}

pub fn secondary_chance(tier: u8, below: &str) -> f64 {
    match farmland_tier(below) {
        None => 0.0,
        Some(t) => 0.1 + if t == tier { 0.1 } else { 0.0 },
    }
}

fn age(host: &dyn Host, state: BlockState) -> i32 {
    prop(host, state, "age").and_then(|a| a.parse().ok()).unwrap_or(0)
}

fn give(out: &mut Vec<ItemStack>, name: &str, n: u32) {
    if let Some(s) = ITEMS.get().and_then(|i| i.get(name)).and_then(|k| ItemStack::new(*k, n)) {
        out.push(s);
    }
}

/// `MysticalCropBlock.getDrops` and `InferiumCropBlock.getDrops`.
fn drops(c: &generated::Crop, grown: bool, below: &str) -> Vec<ItemStack> {
    let (mut crop, mut seed, mut fertilizer) = (0, 1, false);
    if grown {
        crop = 1;
        let more = secondary_chance(c.tier, below);
        if c.name == "inferium" {
            if let Some(t) = farmland_tier(below) {
                let t = u32::from(t);
                crop = t.div_ceil(2);
                if t % 2 == 0 && chance(0.5) {
                    crop += 1;
                }
            }
        } else {
            if more > 0.0 && chance(more) {
                crop = 2;
            }
            fertilizer = chance(FERTILIZED_CHANCE);
        }
        if more > 0.0 && chance(more) {
            seed = 2;
        }
    }
    let mut out = Vec::new();
    if crop > 0 {
        give(&mut out, &id(&format!("{}_essence", c.name)), crop);
    }
    give(&mut out, &id(&format!("{}_seeds", c.name)), seed);
    if fertilizer {
        give(&mut out, &id("fertilized_essence"), 1);
    }
    out
}

/// `InfusedFarmlandBlock.getDrops`.
fn farmland_drops(tier: u8, silk: bool, block: &str) -> Vec<ItemStack> {
    let mut out = Vec::new();
    if silk {
        give(&mut out, block, 1);
        return out;
    }
    give(&mut out, "minecraft:dirt", 1);
    if chance(0.25) {
        give(&mut out, &id(&format!("{}_essence", FARMLANDS[usize::from(tier) - 1])), 1);
    }
    out
}

/// What a block of this mod with rolled drops gives; None for any other block.
pub fn rolled(block: &str, grown: bool, below: &str, tool: Option<&ItemStack>) -> Option<Vec<ItemStack>> {
    if let Some(c) = crop_of(block) {
        return Some(drops(c, grown, below));
    }
    let tier = farmland_tier(block)?;
    Some(farmland_drops(tier, tool.is_some_and(|t| enchantment(t, "minecraft:silk_touch") > 0), block))
}

#[mod_api::sunrise_part]
impl BlockPart for Crop {}

#[mod_api::sunrise_part]
impl BlockPart for Farmland {
    /// Dries without turning to dirt.
    fn random_tick(&self, level: &mut dyn LevelWriteHost, event: &mut RandomTickEvent) -> Flow {
        let p = at(event.pos);
        let states = level.block_states();
        let moisture: i32 = event.state.property(&states, "moisture").ok().flatten().and_then(|m| m.parse().ok()).unwrap_or(0);
        let mut wet = level.is_raining_at([p[0], p[1] + 1, p[2]]); 
        for x in -4..=4 {
            for z in -4..=4 {
                for y in 0..=1 {
                    wet = wet || level.fluid_state([p[0] + x, p[1] + y, p[2] + z]).is_some_and(|f| WATER.get().is_some_and(|w| w.contains(&f.fluid)));
                }
            }
        }
        let next = if wet { 7 } else { (moisture - 1).max(0) };
        if next != moisture {
            let next = next.to_string();
            let state = event.state.with(&states, "moisture", &next).ok();
            if let Some(state) = state {
                level.set_block(p, state, BlockUpdateFlags::CLIENTS);
            }
        }
        Flow::Cancel
    }

    fn is_fertile(&self, level: &dyn LevelHost, event: &mut IsFertileEvent) {
        event.fertile = event.state.property(&level.block_states(), "moisture").ok().flatten().is_some_and(|m| m != "0");
    }
}

#[mod_api::sunrise_part]
impl BlockPart for Accelerator {
    fn on_place(&self, level: &mut dyn LevelWriteHost, event: &mut OnPlaceEvent) {
        if event.old_state.block() != event.state.block() {
            level.schedule_block_tick(at(event.pos), event.state.block(), wait());
        }
    }

    fn tick_block(&self, level: &mut dyn LevelWriteHost, event: &mut TickBlockEvent) -> Flow {
        let p = at(event.pos);
        crate::later(event.dimension, p, crate::Later::Accelerate(self.0));
        level.schedule_block_tick(p, event.state.block(), wait());
        Flow::Cancel
    }
}

/// `getTickRate`: the cooldown, up to a tenth either way, in whole seconds.
fn wait() -> i32 {
    let roll = (0..10).filter(|_| chance(0.5)).count() as f64 / 10.0;
    ((COOLDOWN * (0.9 + roll * 0.2)) as i32) * 20
}

/// Ticks the first plant above.
pub fn accelerate(host: &mut dyn ServerHost, level: LevelRef, p: Pos, range: i32) {
    for y in 2..=range + 2 {
        let at = [p[0], p[1] + y, p[2]];
        if growable(&*host, level, at) {
            let _ = level.block_random_tick(host, at);
            return;
        }
    }
}

/// Whether the block is of a `BonemealableBlock` kind.
pub fn growable(host: &dyn Host, level: LevelRef, p: Pos) -> bool {
    let Some(state) = level.block_state(host, p) else { return false };
    let tags = host.tags();
    let tagged = |t: &str| Identifier::parse(t).ok().and_then(|i| tags.key(&i)).is_some_and(|k| state.block().is_in_tag(tags, k.typed()).unwrap_or(false));
    if tagged("minecraft:crops") || tagged("minecraft:saplings") || tagged("minecraft:flowers") && tagged("minecraft:tall_flowers") {
        return true;
    }
    matches!(
        state.block().id(host).unwrap_or(""),
        "minecraft:grass_block" | "minecraft:short_grass" | "minecraft:fern" | "minecraft:moss_block" | "minecraft:pale_moss_block" | "minecraft:azalea" | "minecraft:flowering_azalea"
            | "minecraft:bamboo" | "minecraft:bamboo_sapling" | "minecraft:cocoa" | "minecraft:sweet_berry_bush" | "minecraft:cave_vines" | "minecraft:cave_vines_plant"
            | "minecraft:weeping_vines" | "minecraft:weeping_vines_plant" | "minecraft:twisting_vines" | "minecraft:twisting_vines_plant" | "minecraft:kelp" | "minecraft:kelp_plant"
            | "minecraft:seagrass" | "minecraft:sea_pickle" | "minecraft:glow_lichen" | "minecraft:big_dripleaf" | "minecraft:big_dripleaf_stem" | "minecraft:small_dripleaf"
            | "minecraft:rooted_dirt" | "minecraft:hanging_roots" | "minecraft:mangrove_propagule" | "minecraft:mangrove_leaves" | "minecraft:crimson_fungus" | "minecraft:warped_fungus"
            | "minecraft:crimson_nylium" | "minecraft:warped_nylium" | "minecraft:netherrack" | "minecraft:brown_mushroom" | "minecraft:red_mushroom" | "minecraft:sunflower"
            | "minecraft:lilac" | "minecraft:rose_bush" | "minecraft:peony" | "minecraft:pink_petals" | "minecraft:wildflowers" | "minecraft:pitcher_crop" | "minecraft:torchflower_crop"
            | "minecraft:melon_stem" | "minecraft:pumpkin_stem" | "minecraft:firefly_bush" | "minecraft:bush"
    )
}

/// Plants a watering can and the armour's set bonus also tick.
pub fn plant(host: &dyn Host, level: LevelRef, p: Pos) -> bool {
    growable(host, level, p)
        || matches!(
            block_id(host, level, p).as_deref(),
            Some("minecraft:sugar_cane" | "minecraft:cactus" | "minecraft:nether_wart" | "minecraft:mycelium" | "minecraft:chorus_flower" | "minecraft:lily_pad" | "minecraft:attached_melon_stem" | "minecraft:attached_pumpkin_stem")
        )
}

#[mod_api::sunrise_part]
impl ItemPart for Essence {
    /// `FarmlandConverter.convert`.
    fn use_on(&self, host: HostSide, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        let p = event.pos;
        let tier_of = |host: &dyn Host, level: LevelRef| {
            let state = level.block_state(host, p)?;
            let b = state.block().id(host)?.to_owned();
            let tier = farmland_tier(&b);
            ((b == "minecraft:farmland" || tier.is_some()) && tier != Some(self.0)).then_some((state, tier))
        };
        match host {
            HostSide::Client(host) => {
                let level = host.local_player()?.level(host)?;
                tier_of(&*host, level).map(|_| InteractionResult::Success)
            }
            HostSide::Server(host) => {
                let player = host.player(event.player)?;
                let level = player.level(host)?;
                let (state, tier) = tier_of(&*host, level)?;
                let moisture = prop(&*host, state, "moisture").unwrap_or_else(|| "0".into());
                let to = default_state(&*host, &id(&format!("{}_farmland", FARMLANDS[usize::from(self.0) - 1])))?;
                let to = to.with(&host.block_states(), "moisture", &moisture).ok()?;
                let _ = level.set_block(host, p, to, ALL);
                let _ = level.play_sound(host, "minecraft:block.sand.break", centre(p), SoundSource::Blocks, 1.0, 1.0, None);
                use_up(host, player, event.hand, 1);
                if let Some(t) = tier
                    && chance(0.25)
                    && let Some(s) = stack(&*host, &id(&format!("{}_essence", FARMLANDS[usize::from(t) - 1])), 1)
                {
                    pop(host, level, [p[0], p[1] + 1, p[2]], s);
                }
                Some(InteractionResult::SuccessServer)
            }
        }
    }
}

/// `applyFertilizer`: grows what stands at `p`.
pub fn fertilize(host: &mut dyn ServerHost, level: LevelRef, p: Pos, full: bool) -> bool {
    let Some(state) = level.block_state(host, p) else { return false };
    let block = state.block().id(host).unwrap_or("").to_owned();
    let max = match block.as_str() {
        "minecraft:beetroots" => Some(3),
        "minecraft:wheat" | "minecraft:carrots" | "minecraft:potatoes" => Some(7),
        _ => prop(&*host, state, "age").filter(|_| crop_of(&block).is_some() || is_crop(&*host, state)).map(|_| 7),
    };
    if crop_of(&block).is_some() || max.is_some() && full {
        let max = max.unwrap_or(7);
        let now = age(&*host, state);
        if now >= max {
            return false;
        }
        let next = if full { max } else { (now + between(host, level, 2, 5)).min(max) };
        // Crops of fewer stages refuse the last numbers.
        let set = (now + 1..=next).rev().find_map(|n| state.with(&host.block_states(), "age", &n.to_string()).ok());
        let Some(to) = set else { return false };
        let _ = level.set_block(host, p, to, BlockUpdateFlags::CLIENTS);
        return true;
    }
    if full && own_tag(&*host, state, "minecraft:saplings") {
        // Bone meal until it has grown, as `growTree` does at once.
        for _ in 0..120 {
            if !level.bone_meal(host, p) || block_id(&*host, level, p).as_deref() != Some(block.as_str()) {
                break;
            }
        }
        return true;
    }
    level.bone_meal(host, p)
}

fn own_tag(host: &dyn Host, state: BlockState, tag: &str) -> bool {
    let tags = host.tags();
    Identifier::parse(tag).ok().and_then(|i| tags.key(&i)).is_some_and(|k| state.block().is_in_tag(tags, k.typed()).unwrap_or(false))
}
/// A `CropBlock`: in the crops tag and no stem.
pub fn is_crop(host: &dyn Host, state: BlockState) -> bool {
    let b = state.block().id(host).unwrap_or("");
    own_tag(host, state, "minecraft:crops") && !b.ends_with("_stem") && b != "minecraft:pitcher_crop" && b != "minecraft:torchflower_crop"
}

#[mod_api::sunrise_part]
impl ItemPart for Fertilizer {
    fn use_on(&self, host: HostSide, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else { return None };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        let face = face_index(event.face).map_or(BlockFace::Up, |i| FACES[i]);
        if player.may_use_item_at(host, event.pos, face, event.stack) == Some(false) {
            return Some(InteractionResult::Fail);
        }
        if !fertilize(host, level, event.pos, self.0) {
            return None;
        }
        use_up(host, player, event.hand, 1);
        let _ = level.level_event(host, 1505, event.pos, 15);
        Some(InteractionResult::SuccessServer)
    }

    fn dispense_item(&self, host: &mut dyn ServerHost, event: &mut DispenseItemEvent<'_>) -> Option<Dispensed> {
        let level = host.level(event.dimension)?;
        let p = relative(event.pos, index(event.facing));
        if !fertilize(host, level, p, self.0) {
            return Some((Some(event.stack.clone()), 1001));
        }
        let _ = level.level_event(host, 1505, p, 15);
        Some((event.stack.clone().shrink(1), 1000))
    }
}

/// `isBonemealSuccess` answers false: bone meal is used up and does nothing.
pub fn bonemeal(host: &dyn Host, event: &mut BonemealEvent<'_>) -> bool {
    event.state.block().id(host).is_some_and(|b| crop_of(b).is_some())
}
