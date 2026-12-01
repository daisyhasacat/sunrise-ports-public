//! What the client draws: things on altars and tables, ghosts, vessels, overlays, tooltips and tints.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use mod_api::*;

use crate::generated::{CROPS, SOULS, VESSEL_COLORS};
use crate::util::*;
use crate::{altar, can, crops, gear, machines, nbt, souls, stations};

static PARTICLES: OnceLock<HashMap<&'static str, ParticleKey>> = OnceLock::new();
static VESSEL_ITEMS: OnceLock<Vec<ItemKey>> = OnceLock::new();
const WHITE: u32 = 0xffff_ffff;

struct Draw;

pub fn register(r: &mut dyn Registrar) {
    let mut map = HashMap::new();
    for n in ["smoke", "happy_villager", "flame", "rain", "sweep_attack", "item"] {
        map.insert(n, r.particle_key(&format!("minecraft:{n}")));
    }
    let _ = PARTICLES.set(map);
    let _ = VESSEL_ITEMS.set(["air", "earth", "water", "fire"].iter().map(|e| r.item_key(&id(&format!("{e}_essence")))).collect());
}

pub fn draws(r: &mut dyn Registrar, ty: &BlockEntityTypeKey) {
    let _ = r.block_entity_part(ty, Draw);
}

pub fn particle(name: &str) -> Option<ParticleOptions> {
    PARTICLES.get()?.get(name).map(|k| ParticleOptions::simple(*k))
}

/// Hoppers fill vessels with what the awakening recipes ask for.
pub fn is_vessel_item(s: &ItemStack) -> bool {
    VESSEL_ITEMS.get().is_some_and(|v| v.contains(&s.item()))
}

pub fn puff(host: &mut dyn ServerHost, level: LevelRef, name: &str, p: Pos, y: f64, count: i32) {
    if let Some(o) = particle(name) {
        let c = centre(p);
        let _ = level.send_particles(host, &o, None, [c[0], f64::from(p[1]) + y, c[2]], [0.0; 3], 0.1, count);
    }
}

/// A pedestal's thing flying to the altar.
pub fn item_stream(host: &mut dyn ServerHost, level: LevelRef, from: Pos, to: Pos, s: &ItemStack) {
    let Some(mut o) = particle("item") else { return };
    o.item_stack = Some(s.clone());
    let [a, b, c] = [0; 3].map(|_| f64::from(random_float(host, level)) * 0.2);
    let at = [f64::from(from[0]) + a + 0.4, f64::from(from[1]) + b + 1.2, f64::from(from[2]) + c + 0.4];
    let v = [f64::from(to[0] - from[0]), 0.25, f64::from(to[2] - from[2])];
    let _ = level.send_particles(host, &o, None, at, v, 0.18, 0);
}

// ---- Block entities

fn shown(host: &dyn Host, data: &Compound) -> Option<ItemStack> {
    let c = nbt::compound(data, "shown")?;
    ItemStack::from_nbt(host, c)
}

#[mod_api::sunrise_part]
impl BlockPart for Draw {}

#[mod_api::sunrise_part]
impl BlockEntityPart for Draw {
    fn block_entity_submit(&self, host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
        let data = event.entity.nbt().clone();
        let p = event.pos;
        let turn = match prop(host, event.state, "facing").as_deref() {
            Some("south") => 0.0f32,
            Some("west") => -90.0,
            Some("north") => -180.0,
            _ => -270.0,
        };
        let facing = facing(host, event.state);
        let draw = &mut *event.draw;
        let item = shown(host, &data);
        match event.block {
            altar::ALTAR | altar::AWAKENING | altar::PEDESTAL | altar::AWAKENING_PEDESTAL => {
                if let Some(s) = &item {
                    let pedestal = matches!(event.block, altar::PEDESTAL | altar::AWAKENING_PEDESTAL);
                    let tick = draw.animation_time() / 16.0;
                    draw.push();
                    draw.translate([0.5, if pedestal { 1.2 } else { 1.1 }, 0.5]);
                    let block = host.block_key(&item_id(host, s)).is_some();
                    let scale = if block { 0.95 } else { 0.75 };
                    draw.scale([scale; 3]);
                    draw.translate([0.0, (tick % std::f64::consts::TAU).sin() as f32 * 0.065, 0.0]);
                    draw.rotate_about([0.0, 1.0, 0.0], ((tick * 40.0) % 360.0) as f32, [0.0; 3]);
                    draw.item(s, ItemDisplayContext::Ground, None, 0);
                    draw.pop();
                }
                let (places, kinds) = match event.block {
                    altar::ALTAR => (&altar::INFUSION_AT, [altar::PEDESTAL; 2]),
                    altar::AWAKENING => (&altar::AWAKENING_AT, [altar::AWAKENING_PEDESTAL, altar::VESSEL]),
                    _ => return,
                };
                let Some(level) = host.local_player().and_then(|p| p.level(host)) else { return };
                for (i, o) in places.iter().enumerate() {
                    let q = [p[0] + o[0], p[1] + o[1], p[2] + o[2]];
                    if block_id(host, level, q).as_deref() == Some("minecraft:air") {
                        ghost(host, draw, kinds[i % 2], o.map(|v| v as f32));
                    }
                }
            }
            altar::VESSEL => {
                if let Some(s) = &item {
                    let fill = (s.count() as f32 / altar::VESSEL_MOST as f32).min(1.0);
                    let name = item_id(host, s);
                    let color = VESSEL_COLORS.iter().find(|(n, _)| *n == name).map_or(0xff_ffff, |(_, c)| *c);
                    contents(draw, fill, 0xff00_0000 | color);
                }
            }
            stations::TABLE => {
                if let Some(s) = &item {
                    draw.push();
                    draw.translate([0.5, 0.9, 0.5]);
                    draw.scale([0.7; 3]);
                    draw.rotate_about([0.0, 1.0, 0.0], turn, [0.0; 3]);
                    draw.rotate_about([1.0, 0.0, 0.0], 90.0, [0.0; 3]);
                    draw.item(s, ItemDisplayContext::Fixed, None, 0);
                    draw.pop();
                }
            }
            stations::ENCHANTER => {
                if let Some(s) = &item {
                    draw.push();
                    draw.translate([0.5, 0.89, 0.5]);
                    draw.scale([0.7; 3]);
                    let (axis, by) = match NAMES[facing] {
                        "west" => ([0.0, 0.0, 1.0], -158.0),
                        "east" => ([0.0, 0.0, 1.0], 158.0),
                        "north" => ([-1.0, 0.0, 0.0], -158.0),
                        _ => ([-1.0, 0.0, 0.0], 158.0),
                    };
                    draw.rotate_about(axis, by, [0.0; 3]);
                    draw.rotate_about([0.0, 1.0, 0.0], turn, [0.0; 3]);
                    draw.rotate_about([1.0, 0.0, 0.0], 90.0, [0.0; 3]);
                    draw.translate([0.0, -0.08, 0.0]);
                    draw.item(s, ItemDisplayContext::Fixed, None, 0);
                    draw.pop();
                }
            }
            machines::SPAWNER => {
                if let Some(egg) = spawner_egg(host, &data) {
                    let on = prop(host, event.state, "running").as_deref() == Some("true");
                    draw.push();
                    draw.translate([0.5, 0.35, 0.5]);
                    let speed = if on { 50.0 } else { 25.0 };
                    draw.rotate_about([0.0, 1.0, 0.0], ((draw.animation_time() * speed) % 360.0) as f32, [0.0; 3]);
                    draw.scale([0.6; 3]);
                    draw.item(&egg, ItemDisplayContext::Ground, None, 0);
                    draw.pop();
                }
            }
            _ => {}
        }
    }

    fn block_entity_render_bounding_box(&self, _: &dyn ClientHost, event: &mut BlockEntityRenderBoundingBoxEvent<'_>) {
        let _ = event;
    }
}

/// A block that is yet to be placed.
fn ghost(host: &dyn ClientHost, draw: &mut dyn BlockEntityDrawContext, block: &str, at: [f32; 3]) {
    let Some(model) = Identifier::parse(&format!("mysticalagriculture:block/{}", own(block))).ok().and_then(|id| host.render_assets().model(&id).ok()) else { return };
    draw.push();
    draw.translate([at[0] + 0.1, at[1], at[2] + 0.1]);
    draw.scale([0.8; 3]);
    draw.unlit(true);
    let _ = draw.model(model, 0x7fff_ffff);
    draw.unlit(false);
    draw.pop();
}

/// A vessel's essence: 0.2 to 0.8 across, up from 0.75.
fn contents(draw: &mut dyn BlockEntityDrawContext, fill: f32, tint: u32) {
    let sprite = "mysticalagriculture:block/essence_vessel_contents";
    let (a, b, y0, y1) = (0.2, 0.8, 0.75, 0.75 + 0.4 * fill);
    let v = 16.0 - 11.0 * fill;
    draw.quad(sprite, [[a, y1, a], [a, y1, b], [b, y1, b], [b, y1, a]], [0.0, 0.0, 16.0, 16.0], tint);
    draw.quad(sprite, [[b, y1, a], [b, y0, a], [a, y0, a], [a, y1, a]], [0.0, v, 16.0, 16.0], tint);
    draw.quad(sprite, [[a, y1, b], [a, y0, b], [b, y0, b], [b, y1, b]], [0.0, v, 16.0, 16.0], tint);
    draw.quad(sprite, [[a, y1, a], [a, y0, a], [a, y0, b], [a, y1, b]], [0.0, v, 16.0, 16.0], tint);
    draw.quad(sprite, [[b, y1, b], [b, y0, b], [b, y0, a], [b, y1, a]], [0.0, v, 16.0, 16.0], tint);
}

// ---- Overlay

/// The block entity under the crosshair.
fn looked_at(host: &dyn ClientHost) -> Option<(String, Compound)> {
    let Some(CrosshairTarget::Block { pos, state, .. }) = host.crosshair_target() else { return None };
    let block = state.block().id(host)?.to_owned();
    if !block.starts_with("mysticalagriculture:") {
        return None;
    }
    let level = host.local_player()?.level(host)?;
    let be = host.block_entity(level, at(pos))?;
    Some((block, be.data(host)?))
}

pub fn overlay(host: &dyn ClientHost, draw: &mut dyn DrawContext) {
    let Some((block, data)) = looked_at(host) else { return };
    let [w, h] = draw.size();
    let (x, y) = ((w / 2.0).floor() - 11.0, (h / 2.0).floor() - 8.0);
    let name = |s: &ItemStack| host.hover_name(s).map(|t| host.text_string(&t)).unwrap_or_default();
    match block.as_str() {
        altar::ALTAR | altar::AWAKENING => {
            let result = nbt::string(&data, "result").unwrap_or_default();
            let Some(s) = stack(host, &result, nbt::num(&data, "count").unwrap_or(1).max(1) as u32) else { return };
            let _ = draw.item(s.item(), [x + 26.0, y], 16.0);
            if s.count() > 1 {
                draw.text(&s.count().to_string(), [x + 38.0, y + 9.0], WHITE, true);
            }
            draw.text(&name(&s), [x + 48.0, y + 5.0], 0xfff9_fffe, true);
            let lacking = nbt::string(&data, "lacking").unwrap_or_default();
            if !lacking.is_empty() {
                draw.text(&host.text_string(&Text::translate("tooltip.mysticalagriculture.missing_essences", Vec::new())), [x + 28.0, y + 24.0], WHITE, true);
                for (i, part) in lacking.split(',').enumerate() {
                    let Some((item, text)) = part.split_once('=') else { continue };
                    let px = x + 26.0 + 56.0 * i as f32;
                    if let Some(s) = stack(host, item, 1) {
                        let _ = draw.item(s.item(), [px, y + 34.0], 16.0);
                    }
                    draw.text(text, [px + 22.0, y + 39.0], 0xfff9_fffe, true);
                }
            }
        }
        altar::VESSEL => {
            let Some(s) = shown(host, &data) else { return };
            let _ = draw.item(s.item(), [x + 26.0, y], 16.0);
            if s.count() > 1 {
                draw.text(&s.count().to_string(), [x + 32.0, y + 9.0], WHITE, true);
            }
            draw.text(&name(&s), [x + 48.0, y + 5.0], 0xfff9_fffe, true);
        }
        _ => {}
    }
}

// ---- Soulium spawner

/// The egg of the mob shown now; they take turns of two seconds.
fn spawner_kind(data: &Compound, now: i64) -> Option<String> {
    let kinds = nbt::string(data, "shows")?;
    let kinds: Vec<&str> = kinds.split(',').filter(|k| !k.is_empty()).collect();
    if kinds.is_empty() {
        return None;
    }
    Some(kinds[(now / 2000) as usize % kinds.len()].to_owned())
}
fn millis() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}
fn spawner_egg(host: &dyn Host, data: &Compound) -> Option<ItemStack> {
    stack(host, &format!("{}_spawn_egg", spawner_kind(data, millis())?), 1)
}
pub fn spawner_icon(host: &dyn ClientHost, draw: &mut dyn DrawContext, at: [f32; 2]) {
    if let Some((block, data)) = looked_at(host)
        && block == machines::SPAWNER
        && let Some(egg) = spawner_egg(host, &data)
    {
        let _ = draw.item(egg.item(), at, 16.0);
    }
}
pub fn spawner_lines(host: &dyn ClientHost) -> Vec<Text> {
    let Some((_, data)) = looked_at(host) else { return Vec::new() };
    let Some(kind) = spawner_kind(&data, millis()) else { return Vec::new() };
    vec![Text::translate(format!("entity.{}", kind.replace(':', ".")), Vec::new())]
}

// ---- Tints

struct Constant(u32);
impl BlockTintSource for Constant {
    fn color(&self, _: &BlockState, _: &dyn BlockMetadata) -> u32 {
        0xff00_0000 | self.0
    }
}

pub fn block_tints(event: &mut RegisterBlockTintSourcesEvent<'_>) {
    for (i, t) in crops::FARMLANDS.iter().enumerate() {
        let c = [0x74_8e00, 0x00_8c23, 0xb7_4900, 0x00_7fdb, 0xc4_0000][i];
        event.sources.register(vec![TintLayer::Source(Arc::new(Constant(c)))], vec![id(&format!("{t}_farmland"))]);
    }
    for c in CROPS {
        if let Some(color) = c.color {
            event.sources.register(vec![TintLayer::Source(Arc::new(Constant(color)))], vec![id(&format!("{}_crop", c.name))]);
        }
    }
}

pub fn item_tints(event: &mut RegisterItemTintSourcesEvent<'_>) {
    if let Ok(i) = Identifier::parse("mysticalagriculture:soul") {
        event.register(i, |_| Ok(|_: &dyn ClientHost, input: &ItemTintInput<'_>| souls::soul_kind(input.stack).map_or(WHITE, |k| 0xff00_0000 | k.color)));
    }
    if let Ok(i) = Identifier::parse("mysticalagriculture:crystal") {
        event.register(i, |_| {
            Ok(|_: &dyn ClientHost, input: &ItemTintInput<'_>| {
                // `saturate(0x00D9D9, uses left)`.
                let left = 1.0 - input.stack.damage() as f32 / 999.0;
                let low = (217.0 * (1.0 - left.clamp(0.0, 1.0)) + 0.5) as u32;
                0xff00_d9d9 | low << 16
            })
        });
    }
}

pub fn model_properties(event: &mut RegisterRangeSelectItemModelPropertyEvent<'_>) {
    if let Ok(i) = Identifier::parse("mysticalagriculture:fill") {
        event.register(i, |_| {
            Ok(|host: &dyn ClientHost, input: &ItemModelPropertyInput<'_>| {
                souls::fill(input.stack, item_id(host, input.stack) == souls::JAR)
            })
        });
    }
}

// ---- Tooltips

const GRAY: u32 = 0xffaa_aaaa;
const DARK: u32 = 0xff55_5555;
/// The tiers' text colours: yellow, green, gold, aqua, red.
const TIER: [u32; 5] = [0xffff_ff55, 0xff55_ff55, 0xffff_aa00, 0xff55_ffff, 0xffff_5555];

fn colored(t: Text, c: u32) -> Text {
    {
        let mut t = t;
        t.style.color = Some(format!("#{:06X}", c & 0xff_ffff));
        t
    }
}

pub fn tooltip(host: &dyn ClientHost, event: &mut ItemTooltipEvent<'_>) {
    let item = event.stack.item().id(host).unwrap_or("").to_owned();
    let name = own(&item);
    if name.is_empty() {
        return;
    }
    let Some(s) = event.stack.project() else { return };
    let s = &s;
    let advanced = event.advanced;
    let shift = host.modifiers().shift();
    let mut lines: Vec<(Text, u32)> = Vec::new();
    let t = |key: &str, args: Vec<Text>| Text::translate(format!("tooltip.mysticalagriculture.{key}"), args);
    let tier = |n: u8| colored(Text::translate(format!("cropTier.mysticalagriculture.{n}"), Vec::new()), TIER[usize::from(n) - 1]);
    if let Some(c) = name.strip_suffix("_seeds").and_then(crate::recipes::crop) {
        let of = if c.elemental { colored(Text::translate("cropTier.mysticalagriculture.elemental", Vec::new()), TIER[0]) } else { tier(c.tier) };
        lines.push((t("tier", vec![of]), GRAY));
        if advanced {
            lines.push((t("crop_id", vec![Text::literal(id(c.name))]), DARK));
        }
    } else if let Some(n) = crops::farmland_tier(&item) {
        lines.push((t("tier", vec![tier(n)]), GRAY));
    } else if let Some(i) = crops::FARMLANDS.iter().position(|f| name == format!("{f}_growth_accelerator")) {
        lines.push((t("growth_accelerator", Vec::new()), GRAY));
        lines.push((t("growth_accelerator_range", vec![colored(Text::literal((12 * (i + 1)).to_string()), TIER[i])]), GRAY));
    } else if let Some(a) = gear::augment_item(&item) {
        lines.push((t("tier", vec![colored(Text::literal(a.tier.to_string()), TIER[usize::from(a.tier) - 1])]), GRAY));
        let mut kinds = Text::literal("");
        for (i, k) in a.kinds.iter().enumerate() {
            if i > 0 {
                kinds.children.push(Text::literal(", "));
            }
            kinds.children.push(Text::translate(format!("augmentType.mysticalagriculture.{k}"), Vec::new()));
        }
        lines.push((kinds, GRAY));
        if advanced {
            lines.push((t("augment_id", vec![Text::literal(id(a.name))]), DARK));
        }
    } else if let Some(g) = gear::of(&item) {
        if g.kind == "staff" {
            lines.push((Text::literal("Not yet implemented"), TIER[4]));
        }
        let color = TIER[usize::from(g.level) - 1];
        lines.push((t("tier", vec![colored(Text::literal(g.level.to_string()), color)]), GRAY));
        if matches!(g.kind, "sickle" | "scythe") {
            let n = (3 + g.tier) * 2 + 1;
            lines.push((t("tool_area", vec![colored(Text::literal(format!("{n}x{n}")), color)]), GRAY));
        }
        if g.tier == 5 && matches!(g.kind, "helmet" | "chestplate" | "leggings" | "boots") {
            lines.push((t("set_bonus", vec![t("awakened_supremium_set_bonus", Vec::new())]), GRAY));
        }
        lines.push((t("augments", Vec::new()), GRAY));
        for i in 0..g.slots {
            let what = gear::in_slot(s, &g, i).map_or_else(|| t("empty", Vec::new()), |a| Text::translate(format!("augment.mysticalagriculture.{}", a.name), Vec::new()));
            let mut line = Text::literal(" - ");
            line.children.push(what);
            lines.push((line, GRAY));
        }
    } else if let Some((tier, range, _)) = can::CANS.iter().find(|c| name == format!("{}watering_can", c.0)) {
        lines.push((Text::literal(if can::flag(s, "Water") { "Filled" } else { "Empty" }), GRAY));
        if !tier.is_empty() {
            let i = gear::TIERS.iter().position(|g| tier.trim_end_matches('_') == *g).unwrap_or(0).min(4);
            lines.push((t("tool_area", vec![colored(Text::literal(format!("{range}x{range}")), TIER[i])]), GRAY));
        }
    } else if let Some(i) = machines::upgrade_of(&item) {
        if shift {
            let u = machines::UPGRADES[i];
            let c = TIER[i.min(4)];
            let n = |v: f64| colored(Text::literal(format!("{}", (v * 100.0).round() / 100.0)), c);
            lines.push((t("upgrade_speed", vec![n(1.0 / u.1)]), GRAY));
            lines.push((t("upgrade_fuel_rate", vec![n(u.2)]), GRAY));
            lines.push((t("upgrade_fuel_capacity", vec![n(u.3)]), GRAY));
            lines.push((t("upgrade_area", vec![n(f64::from(u.4))]), GRAY));
        } else {
            lines.push((Text::literal("Hold SHIFT for more info"), GRAY));
        }
    } else if let Some(i) = gear::TIERS.iter().position(|g| name == format!("{g}_furnace")) {
        let (cook, burn) = machines::FURNACES[i];
        if shift {
            let pct = |v: f64| colored(Text::literal(format!("{}%", v as i64)), 0xff_ffff);
            let time = 200.0 * cook;
            lines.push((t("cooking_speed", vec![pct(((200.0 - time) / time * 100.0).ceil() + 100.0)]), GRAY));
            lines.push((t("fuel_efficiency", vec![pct(((1600.0 * burn / time - 8.0) / 8.0 * 100.0).ceil() + 100.0)]), GRAY));
        } else {
            lines.push((Text::literal("Hold SHIFT for more info"), GRAY));
        }
    } else {
        match name {
            "soul_jar" => {
                if let Some(k) = souls::soul_kind(s) {
                    let label = if k.label.is_empty() { Text::translate(format!("entity.{}", k.kinds[0].replace(':', ".")), Vec::new()) } else { Text::translate(format!("mobSoulType.mysticalagriculture.{}", k.label), Vec::new()) };
                    lines.push((t("soul_jar", vec![label, Text::literal(format!("{:.2}", souls::souls(s))), Text::literal(format!("{:.2}", k.need))]), GRAY));
                    if advanced {
                        lines.push((t("mst_id", vec![Text::literal(id(k.name))]), DARK));
                    }
                }
            }
            "experience_capsule" => lines.push((t("experience_capsule", vec![Text::literal(crate::menus::number(souls::experience(s))), Text::literal(crate::menus::number(souls::MAX_XP))]), GRAY)),
            "infusion_crystal" => {
                let left = 1000 - s.damage();
                lines.push((Text::literal(if left == 1 { "One use left".to_owned() } else { format!("Uses left: {left}") }), GRAY));
            }
            "master_infusion_crystal" => lines.push((Text::literal("Unlimited uses"), GRAY)),
            "fertilized_essence" => lines.push((t("fertilized_essence_chance", vec![Text::literal("10%")]), GRAY)),
            "mystical_fertilizer" => lines.push((t("mystical_fertilizer", Vec::new()), GRAY)),
            "infusion_altar" | "awakening_altar" => lines.push((t("activate_with_redstone", Vec::new()), GRAY)),
            "diamond_sickle" | "diamond_scythe" => lines.push((t("tool_area", vec![Text::literal("7x7")]), GRAY)),
            "passive_soulium_dagger" => {
                lines.push((t("passive_attuned", Vec::new()), TIER[1]));
                lines.push((t("passive_soulium_dagger", Vec::new()), GRAY));
            }
            "hostile_soulium_dagger" => {
                lines.push((t("hostile_attuned", Vec::new()), TIER[4]));
                lines.push((t("hostile_soulium_dagger", Vec::new()), GRAY));
            }
            "creative_soulium_dagger" => {
                lines.push((t("creative_attuned", Vec::new()), 0xffff_55ff));
                lines.push((t("creative_soulium_dagger", Vec::new()), GRAY));
            }
            "seed_reprocessor" | "soul_extractor" | "harvester" | "soulium_spawner" => {
                if shift {
                    let (time, fuel) = match name {
                        "seed_reprocessor" | "soulium_spawner" => (200, 20),
                        _ => (100, 40),
                    };
                    let n = |v: i32| colored(Text::literal(crate::menus::number(v)), 0xff_ffff);
                    lines.push((t("machine_speed", vec![n(time)]), GRAY));
                    lines.push((t("machine_fuel_rate", vec![n(fuel)]), GRAY));
                    lines.push((t("machine_fuel_capacity", vec![n(80_000)]), GRAY));
                    match name {
                        "harvester" => lines.push((t("machine_area", vec![colored(Text::literal("3x3"), 0xff_ffff)]), GRAY)),
                        "soulium_spawner" => lines.push((t("machine_spawn_radius", vec![n(3)]), GRAY)),
                        _ => {}
                    }
                } else {
                    lines.push((Text::literal("Hold SHIFT for more info"), GRAY));
                }
            }
            _ => {}
        }
    }
    let _ = SOULS;
    let at = 1.min(event.lines.len());
    for (i, line) in lines.into_iter().enumerate() {
        let _ = event.lines.insert(at + i, line.0, line.1);
    }
}

// ---- The speed augment

struct Local {
    id: u32,
    yaw: f32,
    speed: f64,
}
static LOCAL: std::sync::Mutex<Option<Local>> = std::sync::Mutex::new(None);

/// What the speed augment needs of the local player, once a tick.
pub fn note_player(host: &dyn ClientHost) {
    let local = (|| {
        let player = host.local_player()?;
        let e = player.entity();
        let legs = equipment(host, e, EquipmentSlot::Legs)?;
        let amp = gear::augments(host, &legs).into_iter().find(|a| a.class == "Speed")?.amp;
        let flying = player.abilities(host).is_some_and(|a| a.flying);
        let swimming = e.is_swimming(host) == Some(true);
        let water = e.is_in_water(host) == Some(true);
        if !(flying || swimming || water || e.on_ground(host) == Some(true)) {
            return None;
        }
        let speed = 0.1
            * if flying { 0.6 } else { 1.0 }
            * if e.is_crouching(host) == Some(true) { 0.1 } else { 1.0 }
            * if e.is_sprinting(host) == Some(true) { 1.2 } else { 0.6 }
            * if water { 0.5 } else { 1.0 }
            * if swimming { 0.8 } else { 1.0 }
            * f64::from(amp);
        Some(Local { id: e.id(), yaw: e.rotation(host)?[0], speed })
    })();
    *LOCAL.lock().unwrap() = local;
}

/// `SpeedAugment.onPlayerTick`.
pub fn hurry(event: &mut LivingTravelEvent<'_>) {
    let Ok(local) = LOCAL.lock() else { return };
    let Some(l) = local.as_ref().filter(|l| l.id == event.entity) else { return };
    let [x, _, z] = *event.input;
    let forward = if z > 0.0 { l.speed } else if z < 0.0 { -l.speed * 0.3 } else { 0.0 };
    let side = if x != 0.0 { l.speed * 0.5 * x.signum() } else { 0.0 };
    let (sin, cos) = f64::from(l.yaw).to_radians().sin_cos();
    event.velocity[0] += side * cos - forward * sin;
    event.velocity[2] += forward * cos + side * sin;
}

// ---- The creative tab

/// Crops of mods that are here, and a full jar of each soul.
pub fn tab(host: &dyn Host, event: &mut BuildCreativeModeTabContentsEvent<'_>) {
    if event.tab != "mysticalagriculture:creative_tab" {
        return;
    }
    let mut more = Vec::new();
    for k in SOULS.iter().filter(|k| crate::enabled(k.mods)) {
        more.extend(souls::jar(host, &id(k.name), k.need));
    }
    for what in ["essence", "seeds"] {
        for c in CROPS.iter().filter(|c| !c.mods.is_empty() && crate::enabled(c.mods)) {
            more.extend(stack(host, &id(&format!("{}_{what}", c.name)), 1));
        }
    }
    for s in more {
        let _ = event.output.insert(CreativeTabPlacement::Last, s, CreativeTabVisibility::Both);
    }
}
