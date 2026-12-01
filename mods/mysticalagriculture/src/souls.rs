//! Soul jars and daggers, experience capsules and droplets, and what mobs drop.

use mod_api::*;

use crate::generated::{SOULS, Soul};
use crate::util::*;
use crate::{gear, nbt};

pub const JAR: &str = "mysticalagriculture:soul_jar";
pub const CAPSULE: &str = "mysticalagriculture:experience_capsule";
pub const MAX_XP: i32 = 1200;
const INFERIUM_CHANCE: f64 = 0.2;

pub fn num_f(c: &Compound, key: &str) -> f64 {
    match nbt::get(c, key) {
        Some(Tag::Double(v)) => f64::from_bits(*v),
        Some(Tag::Float(v)) => f64::from(f32::from_bits(*v)),
        _ => nbt::num(c, key).unwrap_or(0) as f64,
    }
}
pub fn souls(s: &ItemStack) -> f64 {
    num_f(&custom(s), "Souls")
}
pub fn soul_kind(s: &ItemStack) -> Option<&'static Soul> {
    let kind = nbt::string(&custom(s), "Type")?;
    SOULS.iter().find(|k| own(&kind) == k.name)
}
pub fn kind_named(name: &str) -> Option<&'static Soul> {
    SOULS.iter().find(|k| own(name) == k.name)
}
pub fn soul_tag(kind: &Soul, souls: f64) -> Compound {
    let mut c = Compound::new();
    nbt::put(&mut c, "Type", nbt::text(&id(kind.name)));
    nbt::put(&mut c, "Souls", Tag::Double(souls.min(kind.need).to_bits()));
    c
}
pub fn jar(host: &dyn Host, kind: &str, souls: f64) -> Option<ItemStack> {
    let mut s = stack(host, JAR, 1)?;
    set_custom(&mut s, soul_tag(kind_named(kind)?, souls));
    Some(s)
}
pub fn full(s: &ItemStack) -> bool {
    soul_kind(s).is_some_and(|k| souls(s) >= k.need)
}
pub fn takes(s: &ItemStack, kind: &Soul) -> bool {
    soul_kind(s).is_none_or(|k| k.name == kind.name)
}
/// `addSoulsToJar`: the new data, and the souls left over.
pub fn add(s: &ItemStack, kind: &Soul, amount: f64) -> (Option<Compound>, f64) {
    match soul_kind(s) {
        Some(k) if k.name != kind.name => (None, amount),
        None => (Some(soul_tag(kind, amount)), (amount - kind.need).max(0.0)),
        Some(_) => {
            let have = souls(s);
            if have >= kind.need {
                return (None, amount);
            }
            let now = (have + amount).min(kind.need);
            (Some(soul_tag(kind, now)), (amount - (now - have)).max(0.0))
        }
    }
}

pub fn experience(s: &ItemStack) -> i32 {
    nbt::num(&custom(s), "Experience").unwrap_or(0) as i32
}
pub fn capsule(host: &dyn Host, xp: i32) -> Option<ItemStack> {
    let mut s = stack(host, CAPSULE, 1)?;
    let mut c = Compound::new();
    nbt::put(&mut c, "Experience", Tag::Int(xp.min(MAX_XP)));
    set_custom(&mut s, c);
    Some(s)
}

/// The picture a jar (of ten) or a capsule shows.
pub fn fill(s: &ItemStack, jar: bool) -> f32 {
    if jar {
        soul_kind(s).map_or(0.0, |k| ((souls(s) / k.need) * 9.0).floor() as f32)
    } else {
        (experience(s) * 10 / MAX_XP) as f32
    }
}

struct Capsule;
struct Droplet;

pub fn register(r: &mut dyn Registrar) {
    let key = r.item_key(CAPSULE);
    r.item_part(key, Capsule);
    let key = r.item_key("mysticalagriculture:experience_droplet");
    r.item_part(key, Droplet);
}

/// Points a level holds.
fn needed(level: i32) -> i32 {
    match level {
        30.. => 112 + (level - 30) * 9,
        15..30 => 37 + (level - 15) * 5,
        _ => 7 + level * 2,
    }
}

#[mod_api::sunrise_part]
impl ItemPart for Capsule {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else { return None };
        let player = host.player(event.player)?;
        let have = experience(event.stack);
        let xp = player.experience(host)?;
        let place = ItemPlace::PlayerHand { player: event.player, hand: event.hand };
        let next = needed(xp.level);
        let change = if player.entity().is_crouching(host) == Some(true) {
            if have <= 0 {
                return None;
            }
            have.min(next - (next as f32 * xp.progress).round() as i32)
        } else {
            let whole = total(&xp);
            if have >= MAX_XP || whole <= 0 {
                return None;
            }
            let progress = (xp.progress * 10.0).round() / 10.0;
            let give = if progress > 0.0 { (next as f32 * xp.progress).round() as i32 } else { needed((xp.level - 1).max(0)) };
            -(MAX_XP - have).min(give).min(whole)
        };
        if change == 0 {
            return None;
        }
        edit_custom(host, &place, |c| nbt::put(c, "Experience", Tag::Int(have - change)));
        give(host, player, change);
        Some(InteractionResult::SuccessServer)
    }
}

fn total(xp: &PlayerExperience) -> i32 {
    (0..xp.level).map(needed).sum::<i32>() + (needed(xp.level) as f32 * xp.progress).round() as i32
}

/// `giveExperiencePoints`, which takes points back too.
fn give(host: &mut dyn ServerHost, player: PlayerRef, points: i32) {
    let Some(xp) = player.experience(host) else { return };
    let mut whole = (total(&xp) + points).max(0);
    let mut level = 0;
    while whole >= needed(level) {
        whole -= needed(level);
        level += 1;
    }
    player.set_experience_levels(host, level);
    player.set_experience_points(host, whole);
    player.set_total_experience(host, (xp.total + points).max(0));
}

#[mod_api::sunrise_part]
impl ItemPart for Droplet {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else { return Some(InteractionResult::Success) };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        let [x, y, z] = player.entity().position(host)?;
        let n = if player.entity().is_crouching(host) == Some(true) { event.stack.count() } else { 1 };
        let xp: i32 = (0..n).map(|_| between(host, level, 8, 12)).sum();
        let _ = level.award_experience(host, x, y, z, xp as u32);
        use_up(host, player, event.hand, n);
        Some(InteractionResult::SuccessServer)
    }
}

/// An orb goes into the carried capsules first. True when it is all taken.
pub fn pickup(host: &mut dyn ServerHost, player: u128, orb: ExperienceOrbRef) -> bool {
    let Ok(mut value) = orb.value(host) else { return false };
    let mut places = vec![ItemPlace::PlayerHand { player, hand: Hand::Off }];
    places.extend((0..36).map(|slot| ItemPlace::PlayerSlot { player, slot }));
    let mut took = false;
    for place in places {
        let Some(s) = place.with_stack(host, |s| s.project()).flatten() else { continue };
        if item_id(&*host, &s) != CAPSULE {
            continue;
        }
        let have = experience(&s);
        let put = value.min(MAX_XP - have);
        if put <= 0 || !edit_custom(host, &place, |c| nbt::put(c, "Experience", Tag::Int(have + put))) {
            continue;
        }
        value -= put;
        took = true;
        if value == 0 {
            orb.entity().discard(host);
            if let Some(p) = host.player(player) {
                p.play_sound(host, "minecraft:entity.experience_orb.pickup", SoundSource::Players, 0.1, 1.0);
            }
            return true;
        }
    }
    if took {
        let _ = orb.set_value(host, value);
    }
    false
}

pub fn siphon(host: &dyn Host, item: &str, kind: &str) -> Option<f64> {
    let passive = || crate::mobs::category(host, kind).is_some_and(|c| c != MobCategory::Monster);
    Some(match own(item) {
        "soulium_dagger" => 1.0,
        "passive_soulium_dagger" => if passive() { 1.5 } else { 1.0 },
        "hostile_soulium_dagger" => if passive() { 1.0 } else { 1.5 },
        "creative_soulium_dagger" => f64::MAX,
        _ => return None,
    })
}

/// A soul dagger's kill fills the jars its holder carries: those of the kind first.
pub fn death(host: &mut dyn ServerHost, event: &LivingDeathEvent<'_>) {
    let Some(player) = host.entity(event.source.causing as u32).and_then(|e| e.uuid(host)).and_then(|u| host.player(u)) else { return };
    let Some(held) = hand_stack(host, player.uuid(), Hand::Main) else { return };
    let Some(mut left) = siphon(&*host, &item_id(&*host, &held), event.kind) else { return };
    let Some(kind) = SOULS.iter().find(|s| s.kinds.contains(&event.kind) && crate::enabled(s.mods)) else { return };
    let level = enchantment(&held, "mysticalagriculture:soul_siphoner");
    if level > 0 {
        left *= 1.0 + 0.1 * f64::from(level);
    }
    let mut jars = Vec::new();
    for slot in 0..36 {
        let place = ItemPlace::PlayerSlot { player: player.uuid(), slot };
        if let Some(s) = place.with_stack(host, |s| s.project()).flatten()
            && item_id(&*host, &s) == JAR
            && takes(&s, kind)
        {
            jars.push((place, s));
        }
    }
    jars.sort_by_key(|(_, s)| soul_kind(s).is_none());
    for (place, s) in jars {
        let (data, rest) = add(&s, kind, left);
        if let Some(data) = data {
            edit_custom(host, &place, |c| *c = data);
        }
        left = rest;
        if left <= 0.0 {
            break;
        }
    }
}

/// Walking mobs other than these are Java's `PathfinderMob`s.
fn pathfinder(kind: &str) -> bool {
    !matches!(kind, "minecraft:slime" | "minecraft:magma_cube" | "minecraft:ghast" | "minecraft:phantom" | "minecraft:bat" | "minecraft:ender_dragon" | "minecraft:player" | "minecraft:armor_stand" | "minecraft:mannequin")
}

/// `MobDropHandler`.
pub fn living_drops(host: &mut dyn ServerHost, event: &mut LivingDropsEvent<'_>) {
    let Some(entity) = host.entity(event.entity) else { return };
    let (Some(level), Some(at)) = (entity.level(host), entity.position(host)) else { return };
    if level.game_rule(host, "minecraft:mob_drops").ok().flatten().is_some_and(|v| matches!(v, GameRuleValue::Bool(false))) {
        return;
    }
    let mut more = Vec::new();
    if pathfinder(event.kind) && chance(INFERIUM_CHANCE) {
        more.push(("inferium_essence".to_owned(), 1));
    }
    let (wither, dragon) = (event.kind == "minecraft:wither", event.kind == "minecraft:ender_dragon");
    if (wither || dragon)
        && let Some(player) = host.entity(event.source.causing as u32).and_then(|e| e.uuid(host)).and_then(|u| host.player(u))
        && let Some(held) = hand_stack(host, player.uuid(), Hand::Main)
        && let Some(gear) = gear::of(&item_id(&*host, &held))
    {
        let n = if wither { between(host, level, 1, 3) } else { between(host, level, 2, 4) };
        more.push((format!("{}_essence", crate::crops::FARMLANDS[usize::from(gear.level) - 1]), n as u32));
        let e = enchantment(&held, "mysticalagriculture:mystical_enlightenment") as u32;
        if e > 0 {
            more.push(("cognizant_dust".to_owned(), if wither { 4 + (e - 1) } else { 4 + e * 2 }));
        }
    }
    for (name, n) in more {
        if let Some(s) = stack(&*host, &id(&name), n) {
            event.drops.push(ItemDrop::new(s, at, [0.0, 0.2, 0.0], 10));
        }
    }
}
