//! Watering cans.

use mod_api::*;

use crate::util::*;
use crate::{crops, nbt};

struct Can {
    range: i32,
    chance: f64,
    essence: bool,
}

pub const CANS: [(&str, i32, f64); 7] = [
    ("", 3, 0.25),
    ("inferium_", 3, 0.25),
    ("prudentium_", 5, 0.30),
    ("tertium_", 7, 0.35),
    ("imperium_", 9, 0.40),
    ("supremium_", 11, 0.45),
    ("awakened_supremium_", 13, 0.50),
];

pub fn register(r: &mut dyn Registrar) {
    for (t, range, chance) in CANS {
        let key = r.item_key(&id(&format!("{t}watering_can")));
        r.item_part(key, Can { range, chance, essence: !t.is_empty() });
    }
}

pub fn flag(s: &ItemStack, key: &str) -> bool {
    nbt::num(&custom(s), key).unwrap_or(0) != 0
}

fn cooling(host: &dyn Host, player: PlayerRef, item: &str) -> bool {
    player.has_item_cooldown(host, item) == Some(true)
}

#[mod_api::sunrise_part]
impl ItemPart for Can {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            let pours = flag(event.stack, "Water") && !flag(event.stack, "Active");
            return (!pours).then_some(InteractionResult::Fail);
        };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        let place = ItemPlace::PlayerHand { player: event.player, hand: event.hand };
        let hit = player.entity().pick(host, 4.5, true);
        let hit = hit.filter(|h| !h.miss);
        let wet = flag(event.stack, "Water");
        if hit.is_none() && self.essence && wet && player.entity().is_crouching(host) == Some(true) {
            edit_custom(host, &place, |c| {
                let on = nbt::num(c, "Active").unwrap_or(0) != 0;
                nbt::put(c, "Active", Tag::Byte(i8::from(!on)));
            });
            let mut patch = Compound::new();
            let on = place.with_stack(host, |s| s.project()).flatten().is_some_and(|s| flag(&s, "Active"));
            nbt::put(&mut patch, "minecraft:enchantment_glint_override", Tag::Byte(i8::from(on)));
            edit_place(host, &place, &patch);
            return Some(InteractionResult::SuccessServer);
        }
        if !wet {
            let filled = hit.filter(|h| level.fluid_state(host, h.block).is_some_and(|f| f.fluid.id(host).is_some_and(|f| f.ends_with("water"))));
            let Some(hit) = filled else { return Some(InteractionResult::Fail) };
            edit_custom(host, &place, |c| nbt::put(c, "Water", Tag::Byte(1)));
            let _ = level.play_sound(host, "minecraft:item.bucket.fill", centre(hit.block), SoundSource::Players, 1.0, 1.0, None);
            return Some(InteractionResult::SuccessServer);
        }
        // The item's own use (its `consumable`) pours while held, on both sides.
        if flag(event.stack, "Active") || hit.is_none() {
            return Some(InteractionResult::Fail);
        }
        None
    }

    /// A machine's click pours once.
    fn use_on(&self, host: HostSide, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else { return None };
        let player = host.player(event.player)?;
        if player.is_fake(host) != Some(true) || !flag(event.stack, "Water") {
            return None;
        }
        let level = player.level(host)?;
        self.water(host, player, level, event.pos);
        Some(InteractionResult::SuccessServer)
    }

    fn use_duration(&self, _: &dyn Host, event: &mut UseDurationEvent<'_>) {
        // Never used up, as Java starts over every ten seconds.
        event.duration = 72_000;
    }

    fn on_use_tick(&self, host: HostSide, event: &mut OnUseTickEvent<'_>) {
        let HostSide::Server(host) = host else { return };
        let Some(entity) = event.entity.and_then(|e| host.entity(e as u32)) else { return };
        let Some(player) = entity.uuid(host).and_then(|u| host.player(u)) else { return };
        match entity.pick(host, 4.5, true).filter(|h| !h.miss) {
            Some(hit) if event.remaining >= 0 => {
                if let Some(level) = player.level(host) {
                    self.water(host, player, level, hit.block);
                }
            }
            _ => {
                if let Some(l) = host.living(entity) {
                    l.release_using_item(host);
                }
            }
        }
    }

    /// A can left running waters what its holder looks at.
    fn inventory_tick(&self, host: &mut dyn ServerHost, event: &mut InventoryTickEvent<'_>) {
        if !self.essence || !event.selected {
            return;
        }
        let ItemPlace::PlayerSlot { player, .. } = *event.place else { return };
        if !event.place.with_stack(host, |s| s.project()).flatten().is_some_and(|s| flag(&s, "Active") && flag(&s, "Water")) {
            return;
        }
        let Some(player) = host.player(player) else { return };
        let Some(level) = player.level(host) else { return };
        if let Some(hit) = player.entity().pick(host, 4.5, true).filter(|h| !h.miss) {
            self.water(host, player, level, hit.block);
        }
    }
}

impl Can {
    fn water(&self, host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, p: Pos) {
        let tier = CANS.iter().find(|c| c.1 == self.range && c.0.is_empty() != self.essence).map_or("", |c| c.0);
        let item = id(&format!("{tier}watering_can"));
        if cooling(&*host, player, &item) {
            return;
        }
        let ticks = if player.is_fake(host) == Some(true) { 10 } else { 5 };
        player.set_item_cooldown(host, &item, ticks);
        let reach = (self.range - 1) / 2;
        let grow = chance(self.chance);
        for y in -reach..=reach {
            for z in -reach..=reach {
                for x in -reach..=reach {
                    let q = [p[0] + x, p[1] + y, p[2] + z];
                    let Some(state) = level.block_state(host, q) else { continue };
                    if is_farmland(&*host, state) {
                        if prop(&*host, state, "moisture").as_deref() != Some("7") {
                            let _ = level.set_block_property(host, q, "moisture", "7", ALL);
                        }
                    } else if grow && crops::plant(&*host, level, q) {
                        let _ = level.block_random_tick(host, q);
                    }
                }
            }
        }
        if let Some(rain) = crate::client::particle("rain") {
            let half = f64::from(reach) + 0.5;
            let _ = level.send_particles(host, &rain, None, [f64::from(p[0]) + 0.5, f64::from(p[1]) + 1.3, f64::from(p[2]) + 0.5], [half / 2.0, 0.0, half / 2.0], 0.0, self.range * self.range);
        }
        let _ = level.play_sound(host, "mysticalagriculture:watering_can", centre(p), SoundSource::Players, 0.6, 1.0, None);
    }
}
