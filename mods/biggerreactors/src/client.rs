//! The turbine's turning rotor, and tooltips.

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::*;

use crate::nbt;
use crate::registry;
use crate::util::*;

pub struct Rotor;

/// Each drawn rotor's angle, and when it was last drawn.
static ANGLES: Mutex<Option<HashMap<Pos, (f64, std::time::Instant)>>> = Mutex::new(None);

fn config(nbt: &Compound) -> Option<(usize, Vec<[i32; 4]>)> {
    let Some(Tag::IntArray(a)) = nbt::get(nbt, "rotor") else { return None };
    let way = *a.first()? as usize;
    Some((way.min(5), a[1..].chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect()))
}

#[mod_api::sunrise_part]
impl BlockPart for Rotor {}

#[mod_api::sunrise_part]
impl BlockEntityPart for Rotor {
    fn block_entity_render_bounding_box(&self, _: &dyn ClientHost, event: &mut BlockEntityRenderBoundingBoxEvent<'_>) {
        let Some((way, rotor)) = config(event.entity.nbt()) else { return };
        let reach = rotor.iter().flatten().copied().max().unwrap_or(0) + 1;
        let step = STEPS[way];
        let end = relative([0; 3], way).map(|n| n * rotor.len() as i32);
        for i in 0..3 {
            let side = if step[i] == 0 { reach } else { 0 };
            event.bounds[i] = (0.min(end[i]) - side) as f32;
            event.bounds[i + 3] = (1 + 0.max(end[i]) + side) as f32;
        }
    }

    fn block_entity_submit(&self, host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
        let data = event.entity.nbt();
        let Some((way, rotor)) = config(data) else { return };
        let speed = nbt::double(data, "speed") / 10.0;
        let (Some(shaft), Some(blade)) = (
            host.block_key("biggerreactors:turbine_rotor_shaft").and_then(|k| host.block_state_default(k)),
            host.block_key("biggerreactors:turbine_rotor_blade").and_then(|k| host.block_state_default(k)),
        ) else {
            return;
        };
        let angle = {
            let mut all = ANGLES.lock().unwrap();
            let now = std::time::Instant::now();
            let a = all.get_or_insert_default().entry(event.pos).or_insert((0.0, now));
            if speed > 0.001 {
                let ms = now.duration_since(a.1).as_secs_f64().min(1.0) * 1000.0;
                a.0 = (a.0 + speed * ms / 60_000.0 * 360.0) % 360.0;
            }
            a.1 = now;
            a.0
        };
        let axis = STEPS[way];
        // Upstream: -x | -y | z, as bits.
        let turn = -axis[0] | -axis[1] | axis[2];
        let mut initial = 0.0;
        if turn > 0 {
            initial += 180.0;
        }
        if axis[0] != 0 {
            initial += 180.0;
        }
        let mid = [0.5; 3];
        let up = [0.0, 1.0, 0.0];
        // The bearing's own light is none: each part of the rotor takes its place's.
        let level = host.local_player().and_then(|p| p.level(host));
        let origin = event.pos;
        let light = |n: usize| {
            let p: Pos = std::array::from_fn(|i| origin[i] + axis[i] * (n as i32 + 1));
            let at = |layer| level.and_then(|l| l.brightness(host, layer, p)).unwrap_or(15).clamp(0, 15) as u32;
            at(LightLayer::Sky) * 16 | (at(LightLayer::Block) * 16) << 8
        };
        let draw = &mut *event.draw;
        for (n, arms) in rotor.iter().enumerate() {
            let k = n as f32 + 1.0;
            draw.push();
            draw.set_light(light(n));
            draw.translate([axis[0] as f32 * k, axis[1] as f32 * k, axis[2] as f32 * k]);
            if axis[0] != 0 {
                draw.rotate_about([0.0, 0.0, 1.0], -90.0 * axis[0] as f32, mid);
                draw.rotate_about(up, initial - 90.0, mid);
            } else {
                if axis[2] != 0 {
                    draw.rotate_about([1.0, 0.0, 0.0], 90.0 * axis[2] as f32, mid);
                } else if axis[1] != 1 {
                    draw.rotate_about([1.0, 0.0, 0.0], 180.0, mid);
                }
                draw.rotate_about(up, initial, mid);
            }
            draw.rotate_about(up, angle as f32, mid);
            draw.block(shaft);
            for (i, count) in arms.iter().enumerate() {
                for j in 0..*count {
                    draw.push();
                    draw.rotate_about(up, 180.0 * (i & 1) as f32, mid);
                    draw.rotate_about(up, (turn * 135 * (i as i32 & 2)) as f32, mid);
                    draw.translate([0.0, 0.0, -(j as f32 + 1.0)]);
                    draw.rotate_about([0.0, 0.0, 1.0], 180.0, mid);
                    draw.block(blade);
                    draw.pop();
                }
            }
            draw.pop();
        }
    }
}

/// Which blocks moderate or make coils.
pub fn tooltip(host: &dyn ClientHost, event: &mut ItemTooltipEvent<'_>) {
    let item = event.stack.item().id(host).unwrap_or("").to_owned();
    let Some(block) = host.block_key(&item) else { return };
    if registry::moderator(host, block).is_some() {
        let _ = event.lines.push(Text::translate("tooltip.biggerreactors.is_a_moderator", Vec::new()), 0xffff_ffff);
    }
    if registry::coil(host, block).is_some() {
        let _ = event.lines.push(Text::translate("tooltip.biggerreactors.is_a_coil", Vec::new()), 0xffff_ffff);
    }
}
