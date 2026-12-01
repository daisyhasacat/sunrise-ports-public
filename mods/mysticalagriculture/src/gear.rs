//! Essence tools and armour, and the augments put into them.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use mod_api::*;

use crate::generated::{AUGMENTS, Augment};
use crate::util::*;
use crate::{crops, nbt};

pub const TIERS: [&str; 6] = ["inferium", "prudentium", "tertium", "imperium", "supremium", "awakened_supremium"];
const KINDS: [&str; 17] = [
    "sword", "pickaxe", "shovel", "axe", "hoe", "staff", "bow", "crossbow", "shears", "fishing_rod", "sickle", "scythe", "helmet", "chestplate", "leggings", "boots", "watering_can",
];
const ARMOR: [EquipmentSlot; 4] = [EquipmentSlot::Head, EquipmentSlot::Chest, EquipmentSlot::Legs, EquipmentSlot::Feet];
/// How much faster each tier's bows draw, and what they add to an arrow.
pub const BOWS: [(f32, f64); 6] = [(1.1, 1.0), (1.2, 1.5), (1.35, 2.0), (1.55, 2.5), (1.8, 3.0), (2.1, 4.0)];
const ATTACK: [f32; 6] = [4.0, 6.0, 9.0, 13.0, 20.0, 25.0];

#[derive(Clone, Copy, Debug)]
pub struct Gear {
    pub tier: usize,
    /// The tinkerable tier, 1 to 5.
    pub level: u8,
    pub slots: usize,
    pub kind: &'static str,
}

/// Tinkerable gear of an item id.
pub fn of(item: &str) -> Option<Gear> {
    let name = own(item);
    let tier = TIERS.iter().rposition(|t| name.strip_prefix(t).is_some_and(|r| r.starts_with('_')))?;
    let kind = name.strip_prefix(TIERS[tier])?.strip_prefix('_')?;
    let kind = *KINDS.iter().find(|k| **k == kind)?;
    if kind == "watering_can" {
        return None;
    }
    let slots = if tier == 5 && kind != "staff" { 2 } else { 1 };
    Some(Gear { tier, level: (tier as u8 + 1).min(5), slots, kind })
}

impl Gear {
    fn is(&self, what: &str) -> bool {
        what == self.kind
            || match what {
                "armor" => matches!(self.kind, "helmet" | "chestplate" | "leggings" | "boots"),
                "weapon" => matches!(self.kind, "sword" | "bow" | "crossbow" | "sickle" | "scythe"),
                "tool" => matches!(self.kind, "pickaxe" | "shovel" | "axe" | "hoe" | "shears" | "fishing_rod" | "sickle" | "scythe"),
                _ => false,
            }
    }
    /// `canApplyAugment`.
    pub fn accepts(&self, a: &Augment) -> bool {
        a.tier <= self.level && a.kinds.iter().any(|k| self.is(k))
    }
}

pub fn augment(id: &str) -> Option<&'static Augment> {
    AUGMENTS.iter().find(|a| a.name == own(id))
}
/// The augment an augment item holds.
pub fn augment_item(item: &str) -> Option<&'static Augment> {
    augment(&id(own(item).strip_suffix("_augment")?))
}
pub fn in_slot(s: &ItemStack, gear: &Gear, slot: usize) -> Option<&'static Augment> {
    if slot >= gear.slots {
        return None;
    }
    augment(&nbt::string(&custom(s), &format!("Augment-{slot}"))?)
}
pub fn augments(host: &dyn Host, s: &ItemStack) -> Vec<&'static Augment> {
    let Some(g) = of(&item_id(host, s)) else { return Vec::new() };
    (0..g.slots).filter_map(|i| in_slot(s, &g, i)).collect()
}

/// Puts an augment in a slot, or takes it out, with what it does to the stack's attributes.
pub fn set_augment(s: &mut ItemStack, gear: &Gear, slot: usize, augment: Option<&Augment>) {
    let mut data = custom(s);
    let key = format!("Augment-{slot}");
    match augment {
        Some(a) => nbt::put(&mut data, &key, nbt::text(&id(a.name))),
        None => {
            data.remove(&key.as_str().into());
        }
    }
    set_custom(s, data);
    if gear.kind == "sword" {
        let strength = (0..gear.slots).filter_map(|i| in_slot(s, gear, i)).find(|a| a.class == "Strength").map(|a| 5.0 * f64::from(a.amp));
        let mut list = vec![modifier("attack_damage", "minecraft:base_attack_damage", 3.0 + f64::from(ATTACK[gear.tier])), modifier("attack_speed", "minecraft:base_attack_speed", -2.4)];
        if let Some(n) = strength {
            list.push(modifier("attack_damage", "mysticalagriculture:strength_augment", n));
        }
        let mut patch = Compound::new();
        nbt::put(&mut patch, "minecraft:attribute_modifiers", Tag::List(list.into_iter().map(Tag::Compound).collect::<Vec<_>>().into()));
        let _ = s.apply_components(&patch);
    }
}

fn modifier(attribute: &str, name: &str, amount: f64) -> Compound {
    let mut c = Compound::new();
    nbt::put(&mut c, "type", nbt::text(&format!("minecraft:{attribute}")));
    nbt::put(&mut c, "id", nbt::text(name));
    nbt::put(&mut c, "amount", Tag::Double(amount.to_bits()));
    nbt::put(&mut c, "operation", nbt::text("add_value"));
    nbt::put(&mut c, "slot", nbt::text("mainhand"));
    c
}

static HOES: OnceLock<HashMap<ItemKey, u32>> = OnceLock::new();

/// Uses of a hoe in the grid; None for one that does not wear.
pub fn hoe_uses(item: ItemKey) -> Option<u32> {
    match HOES.get().and_then(|h| h.get(&item)) {
        Some(0) => None,
        Some(n) => Some(*n),
        None => Some(u32::MAX),
    }
}

/// Uses of an essence fishing rod; None for one that does not wear.
pub fn rod_uses(item: &str) -> Option<i32> {
    [Some(2000), Some(2800), Some(4000), Some(6000), None, None][of(item)?.tier]
}

struct Tool(Gear);

pub fn register(r: &mut dyn Registrar) {
    let mut hoes = HashMap::new();
    for (name, uses) in [("wooden", 59), ("stone", 131), ("copper", 190), ("golden", 32), ("iron", 250), ("diamond", 1561), ("netherite", 2031)] {
        hoes.insert(r.item_key(&format!("minecraft:{name}_hoe")), uses);
    }
    for (i, uses) in [2000, 2800, 4000, 6000, 0, 0].into_iter().enumerate() {
        hoes.insert(r.item_key(&id(&format!("{}_hoe", TIERS[i]))), uses);
    }
    let _ = HOES.set(hoes);
    for t in TIERS {
        for k in KINDS {
            let name = id(&format!("{t}_{k}"));
            if let Some(g) = of(&name) {
                let key = r.item_key(&name);
                r.item_part(key, Tool(g));
            }
        }
    }
    for (name, kind) in [("diamond_sickle", "sickle"), ("diamond_scythe", "scythe")] {
        let key = r.item_key(&id(name));
        r.item_part(key, Tool(Gear { tier: 6, level: 0, slots: 0, kind }));
    }
}

impl Tool {
    fn reach(&self) -> i32 {
        if self.0.tier == 6 { 3 } else { 3 + self.0.tier as i32 }
    }
}

#[mod_api::sunrise_part]
impl ItemPart for Tool {
    fn can_perform_action(&self, _: &ItemAbilityContext<'_>, event: &mut CanPerformActionEvent<'_>) {
        match self.0.kind {
            "shears" if event.ability.starts_with("shears_") => event.can_perform = true,
            "fishing_rod" if event.ability == "fishing_rod_cast" => event.can_perform = true,
            "sword" | "scythe" if event.ability == "sword_sweep" => event.can_perform = true,
            _ => {}
        }
    }

    fn use_on(&self, host: HostSide, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else { return None };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        let mut done = false;
        for a in augments(&*host, event.stack) {
            let (from, sound): (&[(&str, &str)], &str) = match a.class {
                "TillingAOE" => (&TILL, "minecraft:item.hoe.till"),
                "PathingAOE" => (&PATH, "minecraft:item.shovel.flatten"),
                _ => continue,
            };
            done |= till(host, player, level, event, from, sound, i32::from(a.amp));
        }
        if done {
            return Some(InteractionResult::SuccessServer);
        }
        if self.0.kind != "scythe" {
            return None;
        }
        self.reap(host, player, level, event);
        Some(InteractionResult::SuccessServer)
    }

    fn on_left_click_entity(&self, host: &mut dyn ServerHost, event: &mut OnLeftClickEntityEvent<'_>) -> Flow {
        if !matches!(self.0.kind, "scythe" | "sword") {
            return Flow::Continue;
        }
        let Some(player) = host.player(event.player) else { return Flow::Continue };
        let Some(target) = host.entity(event.entity as u32) else { return Flow::Continue };
        if self.0.kind == "sword" {
            let augments = event.stack.project().map(|s| augments(&*host, &s)).unwrap_or_default();
            if let Some(a) = augments.into_iter().find(|a| a.class == "AttackAOE") {
                let amp = f64::from(a.amp);
                sweep(host, player, target, [1.5 * amp, 0.25 * amp, 1.5 * amp], 5.0 + 5.0 * f32::from(a.amp));
            }
            return Flow::Continue;
        }
        if player.attack_strength_scale(host, 0.5).unwrap_or(0.0) >= 0.95 {
            let range = 1.0 + f64::from(self.reach() - 1) * 0.25;
            let damage = (4.0 + if self.0.tier == 6 { 3.0 } else { ATTACK[self.0.tier] }) * 0.67;
            sweep(host, player, target, [range, 0.25, range], damage);
        }
        Flow::Continue
    }
}

impl Tool {
    /// `BaseScytheItem.useOn`: harvests the grown crops around and leaves them planted.
    fn reap(&self, host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, event: &UseOnEvent<'_>) {
        let (p, reach) = (event.pos, self.reach());
        let mut any = false;
        for z in -reach..=reach {
            for x in -reach..=reach {
                let q = [p[0] + x, p[1], p[2] + z];
                if harvest(host, level, q, None, |host, level, s| pop(host, level, q, s)) {
                    any = true;
                    if let Some(l) = host.living(player.entity()) {
                        let slot = if event.hand == Hand::Off { EquipmentSlot::OffHand } else { EquipmentSlot::MainHand };
                        l.hurt_and_break(host, slot, 1);
                    }
                    if hand_stack(host, event.player, event.hand).is_none() {
                        break;
                    }
                }
            }
        }
        if any {
            let _ = level.play_sound(host, "minecraft:block.crop.break", centre(p), SoundSource::Blocks, 1.0, 1.0, None);
        }
    }
}

/// The seeds a vanilla crop drops.
fn seeds(block: &str) -> Option<String> {
    Some(match block {
        "minecraft:wheat" => "minecraft:wheat_seeds".into(),
        "minecraft:carrots" => "minecraft:carrot".into(),
        "minecraft:potatoes" => "minecraft:potato".into(),
        "minecraft:beetroots" => "minecraft:beetroot_seeds".into(),
        "minecraft:nether_wart" => "minecraft:nether_wart".into(),
        b => match crops::crop_of(b) {
            Some(c) => id(&format!("{}_seeds", c.name)),
            // Pam's crops drop the crop itself.
            None => b.replace(":pam", ":").strip_suffix("crop").map(|b| format!("{b}item"))?,
        },
    })
}

/// Takes a grown crop's drops, less a seed, and sets it back. False when it is no grown crop.
pub fn harvest(host: &mut dyn ServerHost, level: LevelRef, p: Pos, tool: Option<&ItemStack>, mut give: impl FnMut(&mut dyn ServerHost, LevelRef, ItemStack)) -> bool {
    let Some(state) = level.block_state(host, p) else { return false };
    let block = state.block().id(host).unwrap_or("").to_owned();
    let top = match block.as_str() {
        "minecraft:nether_wart" | "minecraft:beetroots" => "3",
        _ if crops::crop_of(&block).is_some() || crops::is_crop(&*host, state) => "7",
        _ => return false,
    };
    if prop(&*host, state, "age").as_deref() != Some(top) {
        return false;
    }
    let Some(seed) = seeds(&block) else { return false };
    let below = block_id(&*host, level, [p[0], p[1] - 1, p[2]]).unwrap_or_default();
    let drops = match crops::rolled(&block, true, &below, tool) {
        Some(d) => d,
        None => level.block_drops(host, p, tool, None).ok().flatten().unwrap_or_default(),
    };
    let mut owed = true;
    for s in drops {
        let s = if owed && item_id(&*host, &s) == seed {
            owed = false;
            match s.shrink(1) {
                Some(s) => s,
                None => continue,
            }
        } else {
            s
        };
        give(host, level, s);
    }
    if let Ok(to) = state.with(&host.block_states(), "age", "0") {
        let _ = level.set_block(host, p, to, ALL);
    }
    true
}

fn sweep(host: &mut dyn ServerHost, player: PlayerRef, target: EntityRef, grow: [f64; 3], damage: f32) {
    let (Some(level), Some([min, max])) = (player.level(host), target.bounding_box(host)) else { return };
    let [yaw, _] = player.entity().rotation(host).unwrap_or_default();
    let turn = f64::from(yaw).to_radians();
    let (min, max) = ([0, 1, 2].map(|i| min[i] - grow[i]), [0, 1, 2].map(|i| max[i] + grow[i]));
    for e in living(&*host, level, min, max) {
        if e == player.entity() || e == target || kind(&*host, e) == "minecraft:armor_stand" {
            continue;
        }
        if let Some(l) = host.living(e) {
            l.knockback(host, 0.4, [turn.sin(), -turn.cos()]);
        }
        let _ = e.hurt(host, "minecraft:player_attack", damage, Some(player.entity()), Some(player.entity()));
    }
    let at = player.entity().position(host).unwrap_or_default();
    let _ = level.play_sound(host, "minecraft:entity.player.attack.sweep", at, SoundSource::Players, 1.0, 1.0, None);
    if let Some(sweep) = crate::client::particle("sweep_attack") {
        let _ = level.send_particles(host, &sweep, None, [at[0] - turn.sin(), at[1] + 0.9, at[2] + turn.cos()], [-turn.sin(), 0.0, turn.cos()], 0.0, 0);
    }
}

const TILL: [(&str, &str); 4] = [
    ("minecraft:grass_block", "minecraft:farmland"),
    ("minecraft:dirt_path", "minecraft:farmland"),
    ("minecraft:dirt", "minecraft:farmland"),
    ("minecraft:coarse_dirt", "minecraft:dirt"),
];
const PATH: [(&str, &str); 1] = [("minecraft:grass_block", "minecraft:dirt_path")];

/// `TillingAOEAugment.onItemUse`: the block clicked, and those around it when crouching.
fn till(host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, event: &UseOnEvent<'_>, table: &[(&str, &str)], sound: &str, range: i32) -> bool {
    let crouching = player.entity().is_crouching(host) == Some(true);
    let one = |host: &mut dyn ServerHost, p: Pos| {
        if event.face == [0, -1, 0] || block_id(&*host, level, [p[0], p[1] + 1, p[2]]).as_deref() != Some("minecraft:air") {
            return false;
        }
        let Some(b) = block_id(&*host, level, p) else { return false };
        let Some(to) = table.iter().find(|(f, _)| *f == b).and_then(|(_, t)| default_state(&*host, t)) else { return false };
        let _ = level.set_block(host, p, to, ALL);
        if let Some(l) = host.living(player.entity()) {
            l.hurt_and_break(host, if event.hand == Hand::Off { EquipmentSlot::OffHand } else { EquipmentSlot::MainHand }, 1);
        }
        true
    };
    // The block clicked is the tool's own business when not crouching.
    if !crouching {
        return false;
    }
    let p = event.pos;
    let mut any = one(host, p);
    for z in -range..=range {
        for x in -range..=range {
            if hand_stack(host, event.player, event.hand).is_none() {
                return any;
            }
            any |= one(host, [p[0] + x, p[1], p[2] + z]);
        }
    }
    if any {
        let _ = level.play_sound(host, sound, centre(p), SoundSource::Blocks, 1.0, 1.0, None);
    }
    any
}

// ---- Mining

static BREAKING: Mutex<bool> = Mutex::new(false);

/// A sickle's and a mining augment's other blocks, when a player breaks one.
pub fn break_block(host: &mut dyn ServerHost, p: Pos, state: BlockState) {
    if *BREAKING.lock().unwrap() {
        return;
    }
    let Some(player) = host.players().acting_player() else { return };
    let Some(level) = player.level(host) else { return };
    let Some(tool) = hand_stack(host, player.uuid(), Hand::Main) else { return };
    let item = item_id(&*host, &tool);
    let gear = of(&item);
    let cells: Vec<Pos> = if own(&item).ends_with("_sickle") {
        let reach = gear.map_or(3, |g| 3 + g.tier as i32);
        if !cuts(&*host, state) {
            return;
        }
        around(p, [reach; 3])
    } else {
        let Some(a) = augments(&*host, &tool).into_iter().find(|a| a.class == "MiningAOE") else { return };
        if player.entity().is_shift_key_down(host) == Some(true) {
            return;
        }
        let reach = i32::from(a.amp);
        let hit = player.entity().pick(host, 4.5, false);
        let side = hit.map_or(1, |h| FACES.iter().position(|f| *f == h.face).unwrap_or(1));
        if host.block_states().destroy_speed(state).unwrap_or(0.0) < 0.2 || player.has_correct_tool_for_drops(host, level, p, state) != Some(true) {
            return;
        }
        around(p, match side {
            0 | 1 => [reach, 0, reach],
            4 | 5 => [0, reach, reach],
            _ => [reach, reach, 0],
        })
    };
    let hardness = host.block_states().destroy_speed(state).unwrap_or(0.0);
    let sickle = own(&item).ends_with("_sickle");
    *BREAKING.lock().unwrap() = true;
    for q in cells {
        let Some(there) = level.block_state(host, q) else { continue };
        let name = there.block().id(host).unwrap_or("");
        if name == "minecraft:air" || host.block_entity(level, q).is_some() && !sickle {
            continue;
        }
        let hard = host.block_states().destroy_speed(there).unwrap_or(-1.0);
        if hard < 0.0 || hard > hardness + 5.0 {
            continue;
        }
        let fits = if sickle { cuts(&*host, there) } else { mines(host, player, level, q, there, gear) };
        if !fits {
            continue;
        }
        player.destroy_block(host, q, false);
        if sickle && hard <= 0.0 && player.is_creative(host) != Some(true) && chance(0.33)
            && let Some(l) = host.living(player.entity())
        {
            l.hurt_and_break(host, EquipmentSlot::MainHand, 1);
        }
        if hand_stack(host, player.uuid(), Hand::Main).is_none() {
            break;
        }
    }
    *BREAKING.lock().unwrap() = false;
}

/// `canHarvestBlock`: the tool is right for it.
fn mines(host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, p: Pos, state: BlockState, gear: Option<Gear>) -> bool {
    let Some(g) = gear else { return false };
    let tags = host.tags();
    let tagged = Identifier::parse(&format!("minecraft:mineable/{}", g.kind)).ok().and_then(|i| tags.key(&i)).is_some_and(|k| state.block().is_in_tag(tags, k.typed()).unwrap_or(false));
    tagged && player.has_correct_tool_for_drops(host, level, p, state) == Some(true)
}

fn cuts(host: &dyn Host, state: BlockState) -> bool {
    let tags = host.tags();
    Identifier::parse("mysticalagriculture:mineable/sickle").ok().and_then(|i| tags.key(&i)).is_some_and(|k| state.block().is_in_tag(tags, k.typed()).unwrap_or(false))
}

fn around(p: Pos, reach: Pos) -> Vec<Pos> {
    let mut out = Vec::new();
    for z in -reach[2]..=reach[2] {
        for y in -reach[1]..=reach[1] {
            for x in -reach[0]..=reach[0] {
                if (x, y, z) != (0, 0, 0) {
                    out.push([p[0] + x, p[1] + y, p[2] + z]);
                }
            }
        }
    }
    out
}

/// Broken gear gives its augments back.
pub fn destroyed(host: &mut dyn ServerHost, player: PlayerRef, original: &ItemStack) {
    let Some(level) = player.level(host) else { return };
    let Some(at) = player.entity().position(host) else { return };
    for a in augments(&*host, original) {
        if let Some(s) = stack(&*host, &id(&format!("{}_augment", a.name)), 1) {
            pop(host, level, at.map(|v| v.floor() as i32), s);
        }
    }
}

// ---- Bows

/// Extra draw for this tick of use: the remaining duration to use.
pub fn draw(host: &dyn Host, s: &ItemStack, duration: i32) -> i32 {
    let Some(g) = of(&item_id(host, s)).filter(|g| matches!(g.kind, "bow" | "crossbow")) else { return duration };
    let m = f64::from(BOWS[g.tier].0);
    let elapsed = f64::from(72_000 - duration);
    if elapsed < 1.0 {
        return duration;
    }
    let ticks = (elapsed / m).ceil();
    let extra = ((ticks + 1.0) * m).floor() - elapsed - 1.0;
    duration - extra.max(0.0) as i32
}

// ---- Worn augments

#[derive(Default)]
struct Worn {
    flight: bool,
    health: i32,
    step: bool,
    seen: bool,
}
static WORN: Mutex<Option<HashMap<u128, Worn>>> = Mutex::new(None);

pub fn forget(player: u128) {
    if let Some(w) = WORN.lock().unwrap().as_mut() {
        w.remove(&player);
    }
}

const CURES: [(&str, &str); 9] = [
    ("BlindnessResistance", "blindness"),
    ("HungerResistance", "hunger"),
    ("MiningFatigueResistance", "mining_fatigue"),
    ("NauseaResistance", "nausea"),
    ("PoisonResistance", "poison"),
    ("SlownessResistance", "slowness"),
    ("WeaknessResistance", "weakness"),
    ("WitherResistance", "wither"),
    ("", ""),
];

pub fn player_tick(host: &mut dyn ServerHost, player: PlayerRef) {
    let entity = player.entity();
    let Some(living) = host.living(entity) else { return };
    if living.health(host).unwrap_or(0.0) <= 0.0 {
        return;
    }
    let mut sets = [None; 4];
    let mut list: Vec<&'static Augment> = Vec::new();
    for (i, slot) in ARMOR.into_iter().enumerate() {
        if let Some(s) = equipment(host, entity, slot) {
            sets[i] = of(&item_id(&*host, &s)).map(|g| g.tier);
            list.extend(augments(&*host, &s));
        }
    }
    let shift = entity.is_shift_key_down(host) == Some(true);
    let effect = |host: &mut dyn ServerHost, name: &str, ticks: i32, amp: u8| {
        if let Some(key) = host.effect_key(&format!("minecraft:{name}")) {
            let e = ActiveEffect::new(key, ticks, i32::from(amp), true, false, false);
            living.add_effect(host, &e);
        }
    };
    for a in &list {
        match a.class {
            "Absorption" => {
                if host.effect_key("minecraft:absorption").is_some_and(|k| living.effect(host, k).is_none()) {
                    effect(host, "absorption", 9600, a.amp);
                }
            }
            "FireResistance" => {
                effect(host, "fire_resistance", 5, 0);
                if entity.is_on_fire(host) == Some(true) {
                    entity.clear_fire(host);
                }
            }
            "Haste" => effect(host, "haste", 5, a.amp),
            "JumpBoost" => effect(host, "jump_boost", 5, a.amp),
            "Luck" => effect(host, "luck", 5, a.amp),
            "NightVision" => effect(host, "night_vision", 240, 0),
            "WaterBreathing" => effect(host, "water_breathing", 5, 0),
            "SlowFalling" if !shift => effect(host, "slow_falling", 2, 0),
            class => {
                if let Some((_, bad)) = CURES.iter().find(|(c, _)| *c == class && !c.is_empty())
                    && let Some(key) = host.effect_key(&format!("minecraft:{bad}"))
                    && living.effect(host, key).is_some()
                {
                    living.remove_effect(host, key);
                }
            }
        }
    }
    let classes: HashSet<&str> = list.iter().map(|a| a.class).collect();
    {
        let mut soft = SOFT.lock().unwrap();
        soft.retain(|e| *e != entity.id());
        if classes.contains("NoFallDamage") {
            soft.push(entity.id());
        }
    }
    let flight = classes.contains("Flight");
    let step = classes.contains("StepAssist") && !shift;
    let health = list.iter().filter(|a| a.class == "HealthBoost").map(|a| 4 * i32::from(a.amp)).max().unwrap_or(0);
    let mut all = WORN.lock().unwrap();
    let w = all.get_or_insert_default().entry(player.uuid()).or_default();
    let (before, first) = ((w.flight, w.health, w.step), !w.seen);
    (w.flight, w.health, w.step, w.seen) = (flight, health, step, true);
    drop(all);
    if let Some(mut abilities) = player.abilities(host) {
        let free = abilities.instabuild || player.is_spectator(host) == Some(true);
        if flight && !abilities.may_fly {
            abilities.may_fly = true;
            player.set_abilities(host, abilities);
        } else if before.0 && !flight && !free {
            abilities.may_fly = false;
            abilities.flying = false;
            player.set_abilities(host, abilities);
        }
    }
    let put = |host: &mut dyn ServerHost, attribute: &str, name: &str, amount: i32| {
        let Ok(id) = Identifier::parse(&id(name)) else { return };
        if amount > 0 {
            living.replace_attribute_modifier(host, attribute, AttributeModifier::new(id, f64::from(amount), AttributeOperation::AddValue), ModifierLifetime::Permanent);
        } else {
            living.remove_attribute_modifier(host, attribute, &id);
        }
    };
    if first || before.1 != health {
        put(host, "minecraft:max_health", "health_boost_augment", health);
        if let (Some(now), Some(max)) = (living.health(host), living.max_health(host))
            && now > max
        {
            living.set_health(host, max);
        }
    }
    if first || before.2 != step {
        put(host, "minecraft:step_height", "step_assist_augment", i32::from(step));
    }
    // The awakened supremium set.
    if sets == [Some(5); 4]
        && let Some(level) = player.level(host)
        && level.game_time(host).is_some_and(|t| t % 20 == 0)
        && let Some(at) = entity.position(host)
    {
        let p = at.map(|v| (v - 1e-5).floor() as i32);
        for q in around([p[0], p[1], p[2]], [5; 3]) {
            let Some(state) = level.block_state(host, q) else { continue };
            let b = state.block().id(host).unwrap_or("").to_owned();
            if (crops::crop_of(&b).is_some() || crops::is_crop(&*host, state) || matches!(b.as_str(), "minecraft:sugar_cane" | "minecraft:melon_stem" | "minecraft:pumpkin_stem")) && chance(0.5) {
                let _ = level.block_random_tick(host, q);
                if let Some(happy) = crate::client::particle("happy_villager") {
                    let c = centre(q);
                    let _ = level.send_particles(host, &happy, None, [c[0], f64::from(q[1]) + 0.1, c[2]], [0.25, 0.0, 0.25], 0.1, 1);
                }
            }
        }
    }
}

/// Players whose boots have the fall augment, by entity id.
static SOFT: Mutex<Vec<u32>> = Mutex::new(Vec::new());
pub fn fall(entity: u32) -> bool {
    SOFT.lock().unwrap().contains(&entity)
}
