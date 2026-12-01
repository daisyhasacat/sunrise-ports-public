//! Mystical Agriculture 7.0.24 for Sunrise. Blocks, items, recipes and world generation are data
//! (tools/import.py); the code here is what they do.

mod altar;
mod bows;
mod can;
mod client;
mod crops;
mod gear;
mod generated;
mod machines;
mod menus;
mod mobs;
mod nbt;
mod recipes;
mod souls;
mod stations;
mod util;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use mod_api::*;

use util::Pos;

#[derive(Default)]
struct Mod;

/// Work a block callback cannot do itself, done after its level's tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Later {
    Accelerate(i32),
}
static LATER: Mutex<Vec<(String, Pos, Later)>> = Mutex::new(Vec::new());
pub fn later(dimension: LevelDimension, pos: Pos, what: Later) {
    let job = (dimension.key().id().to_string(), pos, what);
    if let Ok(mut l) = LATER.lock()
        && !l.contains(&job)
    {
        l.push(job);
    }
}

/// Items the hopper rules know: fuels and the machines' inputs.
#[derive(Default)]
pub struct Known {
    pub fuel: HashSet<ItemKey>,
    pub reprocessor: HashSet<ItemKey>,
    pub extractor: HashSet<ItemKey>,
    pub spawner: HashSet<ItemKey>,
}
static KNOWN: Mutex<Option<Arc<Known>>> = Mutex::new(None);
pub fn known() -> Arc<Known> {
    KNOWN.lock().unwrap().clone().unwrap_or_default()
}

fn learn(host: &dyn Host) {
    let mut k = Known::default();
    let book = recipes::server(host);
    let keys = |p: &recipes::Part| p.shown(host).into_iter().map(|s| s.item()).collect::<Vec<_>>();
    for r in &book.reprocessor {
        k.reprocessor.extend(keys(&r.input));
    }
    for r in &book.extraction {
        k.extractor.extend(keys(&r.input));
    }
    for r in &book.spawning {
        k.spawner.extend(keys(&r.input));
    }
    for item in host.item_keys() {
        if host.item_burn_time(item).is_some_and(|t| t > 0) {
            k.fuel.insert(item);
        }
    }
    *KNOWN.lock().unwrap() = Some(Arc::new(k));
}

static MODS: std::sync::OnceLock<HashSet<String>> = std::sync::OnceLock::new();
/// `withRequiredMods`: any one of them is installed.
pub fn enabled(mods: &[&str]) -> bool {
    mods.is_empty() || MODS.get().is_some_and(|l| mods.iter().any(|m| l.contains(*m)))
}

pub fn level_of<'a>(side: &'a LevelSide<'_>) -> &'a dyn LevelHost {
    let (LevelSide::Server(level) | LevelSide::Client(level)) = side;
    *level
}

/// `BaseReusableItem`: crystals come back from the grid, a little worn.
struct Crystal(bool);

#[mod_api::sunrise_part]
impl ItemPart for Crystal {
    fn crafting_remainder(&self, _: &dyn Host, event: &mut CraftingRemainderEvent<'_>) {
        let Some(mut s) = event.stack.project() else { return };
        let _ = s.set_count(1);
        if self.0 {
            *event.remainder = Some(s);
            return;
        }
        let unbreaking = util::enchantment(&s, "minecraft:unbreaking");
        if (0..unbreaking).any(|_| !util::chance(1.0 / f64::from(unbreaking + 1))) {
            *event.remainder = Some(s);
            return;
        }
        let damage = s.damage() + 1;
        s.set_damage(damage);
        *event.remainder = (damage <= 999).then_some(s);
    }
}

#[mod_api::sunrise_mod]
impl Hooks for Mod {
    fn register(&self, r: &mut dyn Registrar, cx: &RegistrationContext) {
        let _ = MODS.set(cx.mods().ids().map(str::to_owned).collect());
        recipes::register(r);
        let loaded = |m: &str| cx.mods().get(m).is_some();
        recipes::note_names(r, &loaded, generated::CRAFTING);
        recipes::note_names(r, &loaded, &["#minecraft:hoes"]);
        client::register(r);
        crops::register(r);
        souls::register(r);
        can::register(r);
        gear::register(r);
        bows::register(r);
        altar::register(r);
        machines::register(r);
        stations::register(r);
        menus::register(r);
        for (name, master) in [("infusion_crystal", false), ("master_infusion_crystal", true)] {
            let key = r.item_key(&util::id(name));
            r.item_part(key, Crystal(master));
        }
    }

    fn standalone_models(&self, _: &RegistrationContext, event: &mut StandaloneModelsEvent<'_>) {
        for m in ["infusion_pedestal", "awakening_pedestal", "essence_vessel"] {
            event.register_model(format!("mysticalagriculture:block/{m}"));
        }
    }

    fn register_block_tint_sources(&self, _: &RegistrationContext, event: &mut RegisterBlockTintSourcesEvent<'_>) {
        client::block_tints(event);
    }
    fn register_item_tint_sources(&self, _: &RegistrationContext, event: &mut RegisterItemTintSourcesEvent<'_>) {
        client::item_tints(event);
    }
    fn register_range_select_item_model_property(&self, _: &RegistrationContext, event: &mut RegisterRangeSelectItemModelPropertyEvent<'_>) {
        client::model_properties(event);
    }
    fn register_gui_layers(&self, _: &RegistrationContext, event: &mut RegisterGuiLayersEvent<'_>) {
        event.layers.register("mysticalagriculture:altar_overlay".into(), GuiLayerPlacement::Above("minecraft:crosshair".into()), Box::new(client::overlay));
    }
    fn build_creative_mode_tab_contents(&self, host: HostSide, event: &mut BuildCreativeModeTabContentsEvent<'_>) {
        match host {
            HostSide::Server(h) => client::tab(&*h, event),
            HostSide::Client(h) => client::tab(&*h, event),
        }
    }
    fn item_tooltip(&self, host: &dyn ClientHost, event: &mut ItemTooltipEvent<'_>) {
        client::tooltip(host, event);
    }

    fn server_started(&self, host: &mut dyn ServerHost, _: &mut ServerStartedEvent) {
        recipes::forget();
        learn(&*host);
    }
    fn datapack_sync(&self, host: &mut dyn ServerHost, _: &mut DatapackSyncEvent<'_>) {
        recipes::forget();
        learn(&*host);
    }

    fn level_tick_post(&self, host: HostSide, event: &mut LevelTickPostEvent) {
        let HostSide::Server(host) = host else { return };
        let level = event.level;
        let here = level.dimension().id(host).unwrap_or("").to_owned();
        let jobs: Vec<_> = {
            let mut all = LATER.lock().unwrap();
            let (mine, rest) = std::mem::take(&mut *all).into_iter().partition(|j| j.0 == here);
            *all = rest;
            mine
        };
        for (_, pos, what) in jobs {
            match what {
                Later::Accelerate(range) => crops::accelerate(host, level, pos, range),
            }
        }
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        client::note_player(host);
    }

    fn player_tick_post(&self, host: HostSide, event: &mut PlayerTickPostEvent) {
        if let HostSide::Server(host) = host {
            bows::tick(host, event.player);
            gear::player_tick(host, event.player);
        }
    }
    fn player_logged_out(&self, _: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        gear::forget(event.player);
    }

    fn living_fall(&self, _: &dyn LoopContext, event: &mut LivingFallEvent<'_>) -> Flow {
        if event.kind == "minecraft:player" && gear::fall(event.entity) {
            event.multiplier = 0.0;
        }
        Flow::Continue
    }
    fn living_death(&self, host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
        souls::death(host, event);
        Flow::Continue
    }
    fn living_drops(&self, host: &mut dyn ServerHost, event: &mut LivingDropsEvent<'_>) -> Flow {
        souls::living_drops(host, event);
        Flow::Continue
    }
    fn pickup_xp(&self, host: &mut dyn ServerHost, event: &mut PickupXpEvent<'_>) -> Flow {
        if souls::pickup(host, event.player, event.orb) { Flow::Cancel } else { Flow::Continue }
    }

    fn bonemeal(&self, host: HostSide, event: &mut BonemealEvent<'_>) -> Flow {
        let ours = match &host {
            HostSide::Server(h) => crops::bonemeal(&**h, event),
            HostSide::Client(h) => crops::bonemeal(&**h, event),
        };
        if ours && event.valid_bonemeal_target {
            // Used up, and nothing grows.
            event.successful = true;
            if let HostSide::Server(host) = host {
                let creative = event.player.and_then(|p| host.player(p)).is_some_and(|p| p.is_creative(host) == Some(true));
                if !creative {
                    *event.stack = event.stack.take().and_then(|s| s.shrink(1));
                }
            }
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn block_drops(&self, level: &dyn LevelHost, event: &mut BlockDropsEvent<'_>) -> Flow {
        let p = util::at(event.pos);
        let Some(block) = level.state_block(event.state) else { return Flow::Continue };
        if !block.starts_with("mysticalagriculture:") {
            return Flow::Continue;
        }
        let grown = event.state.property(&level.block_states(), "age").ok().flatten() == Some("7");
        let below = level.block_state([p[0], p[1] - 1, p[2]]).and_then(|s| level.state_block(s)).unwrap_or("");
        let tool = event.tool.as_ref().and_then(|t| t.project());
        if let Some(drops) = crops::rolled(block, grown, below, tool.as_ref()) {
            event.drops.clear();
            for s in drops {
                let _ = event.drops.push(ItemDrop::new(s, util::centre(p), [0.0, 0.2, 0.0], 10));
            }
        }
        Flow::Continue
    }

    fn break_block(&self, host: &mut dyn ServerHost, event: &mut BreakBlockEvent<'_>) -> Flow {
        gear::break_block(host, event.pos, event.state);
        if let Some(p) = host.players().acting_player() {
            bows::lend_shears(host, p.uuid());
        }
        Flow::Continue
    }

    fn player_destroy_item(&self, host: HostSide, event: &mut PlayerDestroyItemEvent<'_>) {
        let HostSide::Server(host) = host else { return };
        if let Some(p) = host.player(event.player) {
            gear::destroyed(host, p, event.original);
        }
    }

    fn living_entity_use_item_tick(&self, host: HostSide, event: &mut LivingEntityUseItemTickEvent<'_>) -> Flow {
        event.duration = match &host {
            HostSide::Server(h) => gear::draw(&**h, event.stack, event.duration),
            HostSide::Client(h) => gear::draw(&**h, event.stack, event.duration),
        };
        Flow::Continue
    }

    /// Leggings with the speed augment push the player, on its own client.
    fn living_travel(&self, context: &dyn LoopContext, event: &mut LivingTravelEvent<'_>) -> Flow {
        if context.side() == LoopSide::Client && event.kind == "minecraft:player" {
            client::hurry(event);
        }
        Flow::Continue
    }
}
