//! Essence bows and crossbows. A declared item has a bow's components and none of its behaviour, so drawing and
//! shooting are here (`BowItem`, `CrossbowItem`).

use mod_api::*;

use crate::util::*;
use crate::{gear, nbt, recipes};

struct Bow {
    crossbow: bool,
    damage: f64,
}

pub fn register(r: &mut dyn Registrar) {
    for (i, t) in gear::TIERS.iter().enumerate() {
        for crossbow in [false, true] {
            let key = r.item_key(&id(&format!("{t}_{}", if crossbow { "crossbow" } else { "bow" })));
            r.item_part(key, Bow { crossbow, damage: gear::BOWS[i].1 });
        }
    }
}

const CHARGED: &str = "minecraft:charged_projectiles";

fn loaded(s: &ItemStack) -> Vec<Compound> {
    s.components().map(|c| nbt::list(c.as_nbt(), CHARGED).into_iter().cloned().collect()).unwrap_or_default()
}

fn ammo(host: &dyn Host, s: &ItemStack, crossbow: bool) -> bool {
    recipes::in_tag(host, s, "minecraft:arrows") || crossbow && item_id(host, s) == "minecraft:firework_rocket"
}

/// Where the next arrow comes from: the other hand, then the inventory.
fn find(host: &mut dyn ServerHost, player: u128, crossbow: bool) -> Option<(ItemPlace, ItemStack)> {
    let mut places = vec![ItemPlace::PlayerHand { player, hand: Hand::Off }, ItemPlace::PlayerHand { player, hand: Hand::Main }];
    places.extend((0..36).map(|slot| ItemPlace::PlayerSlot { player, slot }));
    for (i, p) in places.into_iter().enumerate() {
        if let Some(s) = p.with_stack(host, |s| s.project()).flatten()
            // Rockets only load from a hand.
            && ammo(&*host, &s, crossbow && i < 2)
        {
            return Some((p, s));
        }
    }
    None
}

fn has_ammo(host: &dyn Host, player: PlayerRef, crossbow: bool) -> bool {
    player.is_creative(host) == Some(true)
        || player.with_inventory(host, |v| v.iter().filter_map(|(_, s)| s.project()).any(|s| ammo(host, &s, crossbow))) == Some(true)
}

fn uuid_tag(u: u128) -> Tag {
    Tag::IntArray((0..4).map(|i| (u >> (96 - 32 * i)) as u32 as i32).collect::<Vec<_>>().into())
}
fn doubles(v: [f64; 3]) -> Tag {
    Tag::List(v.map(|d| Tag::Double(d.to_bits())).to_vec().into())
}

/// `shootFromRotation` with an inaccuracy of one.
fn motion(host: &mut dyn ServerHost, level: LevelRef, [yaw, pitch]: [f32; 2], power: f64) -> [f64; 3] {
    let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
    let dir = [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()];
    let mut v = [0.0; 3];
    for i in 0..3 {
        let spread = f64::from(random_float(host, level)) - f64::from(random_float(host, level));
        v[i] = (dir[i] + spread * 0.017_227_5) * power;
    }
    v
}

#[allow(clippy::too_many_arguments)]
fn shoot(host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, arrow: &ItemStack, weapon: &ItemStack, turn: f32, power: f64, crit: bool, bonus: f64, free: bool) {
    let Some([x, y, z]) = player.entity().eye_position(host) else { return };
    let Some([yaw, pitch]) = player.entity().rotation(host) else { return };
    let v = motion(host, level, [yaw + turn, pitch], power);
    let mut one = arrow.clone();
    let _ = one.set_count(1);
    let name = item_id(&*host, &one);
    let mut c = Compound::new();
    nbt::put(&mut c, "Motion", doubles(v));
    nbt::put(&mut c, "Owner", uuid_tag(player.uuid()));
    let kind = match name.as_str() {
        "minecraft:firework_rocket" => {
            nbt::put(&mut c, "ShotAtAngle", Tag::Byte(1));
            nbt::put(&mut c, "LifeTime", Tag::Int(20));
            if let Some(n) = one.to_nbt(&*host) {
                nbt::put(&mut c, "FireworksItem", Tag::Compound(n));
            }
            "minecraft:firework_rocket"
        }
        _ => {
            nbt::put(&mut c, "damage", Tag::Double((2.0 + bonus).to_bits()));
            nbt::put(&mut c, "crit", Tag::Byte(i8::from(crit)));
            nbt::put(&mut c, "pickup", Tag::Byte(if free { 2 } else { 1 }));
            if let Some(n) = one.to_nbt(&*host) {
                nbt::put(&mut c, "item", Tag::Compound(n));
            }
            if let Some(n) = weapon.to_nbt(&*host) {
                nbt::put(&mut c, "weapon", Tag::Compound(n));
            }
            let pierce = enchantment(weapon, "minecraft:piercing");
            if pierce > 0 {
                nbt::put(&mut c, "PierceLevel", Tag::Byte(pierce as i8));
            }
            if enchantment(weapon, "minecraft:flame") > 0 {
                nbt::put(&mut c, "Fire", Tag::Short(2000));
            }
            if name == "minecraft:spectral_arrow" { "minecraft:spectral_arrow" } else { "minecraft:arrow" }
        }
    };
    let _ = level.summon(host, kind, [x, y - 0.1, z], c);
}

fn wear(host: &mut dyn ServerHost, player: PlayerRef, hand: Hand, n: i32) {
    if let Some(l) = host.living(player.entity()) {
        l.hurt_and_break(host, if hand == Hand::Off { EquipmentSlot::OffHand } else { EquipmentSlot::MainHand }, n);
    }
}

#[mod_api::sunrise_part]
impl ItemPart for Bow {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        match host {
            HostSide::Client(host) => {
                let player = host.local_player()?;
                let ready = self.crossbow && !loaded(event.stack).is_empty();
                if ready {
                    return Some(InteractionResult::Consume);
                }
                // Otherwise the item's own use (its `consumable`) starts the draw on both sides.
                (!has_ammo(&*host, player, self.crossbow)).then_some(InteractionResult::Fail)
            }
            HostSide::Server(host) => {
                let player = host.player(event.player)?;
                let level = player.level(host)?;
                let shots = if self.crossbow { loaded(event.stack) } else { Vec::new() };
                if !shots.is_empty() {
                    let creative = player.is_creative(host) == Some(true);
                    for (i, s) in shots.iter().enumerate() {
                        let Some(s) = ItemStack::from_nbt(&*host, s) else { continue };
                        let power = if item_id(&*host, &s) == "minecraft:firework_rocket" { 1.6 } else { 3.15 };
                        let turn = [0.0, -10.0, 10.0][i.min(2)];
                        shoot(host, player, level, &s, event.stack, turn, power, true, self.damage, creative || i > 0);
                    }
                    let mut patch = Compound::new();
                    nbt::put(&mut patch, &format!("!{CHARGED}"), Tag::Compound(Compound::new()));
                    edit_place(host, &ItemPlace::PlayerHand { player: event.player, hand: event.hand }, &patch);
                    wear(host, player, event.hand, shots.len() as i32);
                    let at = player.entity().position(host)?;
                    let _ = level.play_sound(host, "minecraft:item.crossbow.shoot", at, SoundSource::Players, 1.0, 1.0, None);
                    return Some(InteractionResult::SuccessServer);
                }
                if !has_ammo(&*host, player, self.crossbow) {
                    return Some(InteractionResult::Fail);
                }
                None
            }
        }
    }

    fn use_duration(&self, _: &dyn Host, event: &mut UseDurationEvent<'_>) {
        event.duration = 72_000;
    }

    fn use_animation(&self, _: &dyn Host, event: &mut UseAnimationEvent<'_>) {
        *event.animation = if self.crossbow { UseAnimation::Crossbow } else { UseAnimation::Bow };
    }

    fn release_using(&self, host: HostSide, event: &mut ReleaseUsingEvent<'_>) {
        let HostSide::Server(host) = host else { return };
        let Some(entity) = event.entity.and_then(|e| host.entity(e as u32)) else { return };
        let Some(player) = entity.uuid(host).and_then(|u| host.player(u)) else { return };
        let Some(level) = player.level(host) else { return };
        let hand = host.living(entity).and_then(|l| l.used_item_hand(host)).unwrap_or(Hand::Main);
        // The faster draw is in the use's own count (`gear::draw`).
        let ticks = 72_000 - event.time_left;
        let creative = player.is_creative(host) == Some(true);
        let Some((place, arrow)) = find(host, player.uuid(), self.crossbow).or_else(|| Some((ItemPlace::PlayerHand { player: player.uuid(), hand }, stack(&*host, "minecraft:arrow", 1)?)).filter(|_| creative)) else { return };
        let name = item_id(&*host, &arrow);
        let infinite = creative || !self.crossbow && name == "minecraft:arrow" && enchantment(event.stack, "minecraft:infinity") > 0;
        let at = entity.position(host).unwrap_or_default();
        if self.crossbow {
            let need = (25 - 5 * enchantment(event.stack, "minecraft:quick_charge")).max(0);
            if ticks < need || !loaded(event.stack).is_empty() {
                return;
            }
            let n = if enchantment(event.stack, "minecraft:multishot") > 0 { 3 } else { 1 };
            let mut one = arrow.clone();
            let _ = one.set_count(1);
            let Some(one) = one.to_nbt(&*host) else { return };
            let mut patch = Compound::new();
            nbt::put(&mut patch, CHARGED, Tag::List(vec![Tag::Compound(one); n].into()));
            if !edit_place(host, &ItemPlace::PlayerHand { player: player.uuid(), hand }, &patch) {
                return;
            }
            if !creative {
                spend(host, &place);
            }
            let _ = level.play_sound(host, "minecraft:item.crossbow.loading_end", at, SoundSource::Players, 1.0, 1.0, None);
            return;
        }
        let f = f64::from(ticks) / 20.0;
        let f = ((f * f + f * 2.0) / 3.0).min(1.0);
        if f < 0.1 {
            return;
        }
        shoot(host, player, level, &arrow, event.stack, 0.0, f * 3.0, f >= 1.0, self.damage, infinite);
        wear(host, player, hand, 1);
        let pitch = 1.0 / (random_float(host, level) * 0.4 + 1.2) + f as f32 * 0.5;
        let _ = level.play_sound(host, "minecraft:entity.arrow.shoot", at, SoundSource::Players, 1.0, pitch, None);
        if !infinite {
            spend(host, &place);
        }
    }
}

fn spend(host: &mut dyn ServerHost, place: &ItemPlace) {
    if let Some(kind) = place.resource(host) {
        let _ = host.transaction(|host, tx| place.extract(host, tx, &kind, 1).map_err(|_| ()));
    }
}

// ---- Fishing rods and shears

const ROD: &str = "minecraft:fishing_rod";
const SHEARS: &str = "minecraft:shears";
const MARK: &str = "EssenceTool";

/// The vanilla item standing in for an essence rod or shears, with its look, name, wear and data.
fn stand_in(host: &dyn Host, s: &ItemStack, base: &str) -> Option<ItemStack> {
    let name = item_id(host, s);
    let mut out = stack(host, base, 1)?;
    recipes::copy_data(s, &mut out);
    let mut data = custom(s);
    nbt::put(&mut data, MARK, nbt::text(&name));
    set_custom(&mut out, data);
    let mut patch = Compound::new();
    match gear::rod_uses(&name) {
        Some(n) => nbt::put(&mut patch, "minecraft:max_damage", Tag::Int(n)),
        None => nbt::put(&mut patch, "minecraft:unbreakable", Tag::Compound(Compound::new())),
    }
    nbt::put(&mut patch, "minecraft:item_model", nbt::text(&name));
    let mut label = Compound::new();
    nbt::put(&mut label, "translate", nbt::text(&format!("item.mysticalagriculture.{}", own(&name))));
    nbt::put(&mut patch, "minecraft:item_name", Tag::Compound(label));
    out.apply_components(&patch).ok()?;
    Some(out)
}

/// The essence tool a stand-in is for.
fn real(host: &dyn Host, s: &ItemStack) -> Option<ItemStack> {
    if !matches!(item_id(host, s).as_str(), ROD | SHEARS) {
        return None;
    }
    let mut data = custom(s);
    let name = nbt::string(&data, MARK)?;
    let mut out = stack(host, &name, 1)?;
    data.remove(&MARK.into());
    for c in ["minecraft:enchantments", "minecraft:custom_name", "minecraft:lore", "minecraft:repair_cost"] {
        out.copy_component_from(s, c);
    }
    if !data.is_empty() {
        set_custom(&mut out, data);
    }
    if s.damage() > 0 && gear::rod_uses(&name).is_some() {
        out.set_damage(s.damage());
    }
    Some(out)
}

/// Shears to mine with, for the one break: the loot rule for what shears take names the vanilla ones.
pub fn lend_shears(host: &mut dyn ServerHost, player: u128) {
    let Some(s) = hand_stack(host, player, Hand::Main) else { return };
    if gear::of(&item_id(&*host, &s)).is_some_and(|g| g.kind == "shears")
        && let Some(v) = stand_in(&*host, &s, SHEARS)
        && let Some(p) = host.player(player)
    {
        set_hand(host, p, Hand::Main, Some(v));
    }
}

/// Casting and reeling belong to the vanilla rod, on both sides, so an essence rod is one for as long as it is held
/// with no menu open, and is itself again anywhere else.
pub fn tick(host: &mut dyn ServerHost, player: PlayerRef) {
    // Workbenches answer no menu at all.
    let busy = player.container_menu(host).is_none_or(|m| m.kind(host).flatten().is_some());
    for hand in [Hand::Main, Hand::Off] {
        let Some(s) = hand_stack(host, player.uuid(), hand) else { continue };
        let rod = item_id(&*host, &s) == ROD;
        if let Some(r) = real(&*host, &s) {
            if busy || !rod {
                set_hand(host, player, hand, Some(r));
            }
        } else if !busy
            && gear::of(&item_id(&*host, &s)).is_some_and(|g| g.kind == "fishing_rod")
            && let Some(v) = stand_in(&*host, &s, ROD)
        {
            set_hand(host, player, hand, Some(v));
        }
    }
    let selected = player.selected_slot(host).unwrap_or(0) as u32;
    let stray: Vec<(u32, ItemStack)> = player
        .with_inventory(host, |v| v.iter().filter(|(i, _)| *i < 36 && *i != selected).filter_map(|(i, s)| Some((i, s.project()?))).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(i, s)| Some((i, real(&*host, &s)?)))
        .collect();
    for (i, r) in stray {
        let _ = player.set_inventory_slot(host, i, Some(r));
    }
}
