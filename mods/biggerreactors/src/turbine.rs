//! The turbine: its parts' rules and the assembled machine.

use std::collections::HashSet;

use mod_api::*;

use crate::multi::{self, Kind, Plan, Shared, fail};
use crate::reactor::{restore_tank, save_tank};
use crate::sim::{Coil, Turbine};
use crate::util::*;
use crate::{nbt, ports, registry};

pub fn stage1(plan: &Plan) -> Result<(), Text> {
    if plan.of(Kind::Bearing).len() != 2 {
        return fail("turbine.rotor_bearing_count", &[]);
    }
    Ok(())
}

/// The shaft's direction from the first bearing.
fn march(plan: &Plan, bearing: Pos) -> usize {
    opposite(plan.outward(bearing))
}

pub fn stage3(host: &dyn Host, level: LevelRef, plan: &Plan) -> Result<(), Text> {
    let (first, second) = (plan.of(Kind::Bearing)[0], plan.of(Kind::Bearing)[1]);
    let way = march(plan, first);
    let shafts: HashSet<Pos> = plan.of(Kind::Shaft).iter().copied().collect();
    let blades: HashSet<Pos> = plan.of(Kind::Blade).iter().copied().collect();
    let mut p = relative(first, way);
    let mut line = 0;
    while shafts.contains(&p) {
        line += 1;
        p = relative(p, way);
    }
    if line != shafts.len() {
        return fail("turbine.rotor_shaft_off_shaft", &[]);
    }
    if p != second {
        return fail("turbine.rotor_shaft_bearing_ends", &[]);
    }
    let mut attached = 0;
    for s in &shafts {
        for d in (0..6).filter(|d| axis(*d) != axis(way)) {
            let mut b = relative(*s, d);
            while blades.contains(&b) {
                attached += 1;
                b = relative(b, d);
            }
        }
    }
    if attached != blades.len() {
        return fail("turbine.rotor_blade_off_blade", &[]);
    }
    let a = axis(way);
    let layers = layers(host, level, plan, a);
    let (mut in_blades, mut in_coils, mut switches) = (false, false, 0);
    for l in layers {
        match l {
            1 => {
                if in_coils {
                    switches += 1;
                }
                if !in_blades && switches >= 2 {
                    return fail("turbine.multiple_groups", &[]);
                }
                (in_blades, in_coils) = (true, false);
            }
            2 => {
                if in_blades {
                    switches += 1;
                }
                if in_blades && switches >= 2 {
                    return fail("turbine.multiple_groups", &[]);
                }
                (in_blades, in_coils) = (false, true);
            }
            3 => return fail("turbine.mixed_blades_and_coil", &[]),
            _ => {}
        }
    }
    Ok(())
}

/// By place along the shaft: 1 blades, 2 coils, 3 both.
fn layers(host: &dyn Host, level: LevelRef, plan: &Plan, a: usize) -> Vec<u8> {
    let mut out = vec![0u8; plan.inside()[a].max(0) as usize];
    each_inside(plan, |p| {
        let Some(state) = level.block_state(host, p) else { return };
        let n = (p[a] - plan.min[a] - 1) as usize;
        match multi::part(state).map(|o| o.1) {
            Some(Kind::Shaft) => {}
            Some(Kind::Blade) => out[n] |= 1,
            _ if multi::is_air(host, state) => {}
            _ => out[n] |= 2,
        }
    });
    out
}

fn each_inside(plan: &Plan, mut f: impl FnMut(Pos)) {
    for x in plan.min[0] + 1..plan.max[0] {
        for y in plan.min[1] + 1..plan.max[1] {
            for z in plan.min[2] + 1..plan.max[2] {
                f([x, y, z]);
            }
        }
    }
}

pub struct TurbineBody {
    pub sim: Turbine,
    shown_active: Option<bool>,
    /// The bearing the rotor is drawn from, unless there is no glass to see it through.
    render: Option<Pos>,
    shown_rpm: f64,
}

impl TurbineBody {
    pub fn assemble(host: &mut dyn ServerHost, level: LevelRef, plan: &Plan, saved: &Compound) -> TurbineBody {
        let (first, second) = (plan.of(Kind::Bearing)[0], plan.of(Kind::Bearing)[1]);
        let way = march(plan, first);
        let a = axis(way);
        // Upstream draws from the end the blades are nearer to; the first bearing is the lower one here.
        let l = layers(&*host, level, plan, a);
        let kinds: Vec<u8> = l.iter().copied().filter(|k| *k != 0).collect();
        let mut switches = 0;
        let mut blades_lower = false;
        for w in kinds.windows(2) {
            if w[0] != w[1] {
                switches += 1;
                blades_lower = w[1] == 1;
            }
        }
        let lower_first = first[a] < second[a];
        let mut render_first = lower_first ^ blades_lower;
        if switches <= 1 {
            render_first = !lower_first;
        }
        let render = if render_first { first } else { second };
        let way = march(plan, render);
        let mut rotor = Vec::new();
        let mut p = relative(render, way);
        while level.block_state(&*host, p).and_then(multi::part).map(|o| o.1) == Some(Kind::Shaft) {
            let mut arms = [0; 4];
            for (i, d) in (0..6).filter(|d| axis(*d) != a).enumerate() {
                let mut b = relative(p, d);
                while level.block_state(&*host, b).and_then(multi::part).map(|o| o.1) == Some(Kind::Blade) {
                    arms[i] += 1;
                    b = relative(b, d);
                }
            }
            rotor.push(arms);
            p = relative(p, way);
        }
        let mut coils: Vec<(i32, Coil)> = Vec::new();
        each_inside(plan, |p| {
            let Some(state) = level.block_state(&*host, p) else { return };
            if multi::part(state).is_none()
                && !multi::is_air(&*host, state)
                && let Some(c) = registry::coil(&*host, state.block())
            {
                let distance = (0..3).filter(|i| *i != a).map(|i| (p[i] - first[i]).abs()).max().unwrap_or(0);
                coils.push((distance, c));
            }
        });
        let i = plan.inside().map(i64::from);
        // y along the shaft.
        let size = match a {
            0 => [i[1], i[0], i[2]],
            2 => [i[0], i[2], i[1]],
            _ => i,
        };
        let mut sim = Turbine::default();
        if nbt::get(saved, "maxFlowRate").is_some() {
            sim.flow = nbt::long(saved, "maxFlowRate");
            sim.vent = nbt::long(saved, "ventState") as i32;
            sim.energy = nbt::double(saved, "rotorEnergy");
            sim.coil_engaged = nbt::flag(saved, "coilEngaged");
            sim.active = nbt::flag(saved, "active");
            sim.stored = nbt::long(saved, "storedPower");
            let all = registry::transitions(&*host);
            restore_tank(&mut sim.tank, &all, saved, "fluidTank");
        }
        sim.build(size, &rotor, &coils);
        let render = (!plan.of(Kind::Glass).is_empty()).then_some(render);
        for b in [first, second] {
            let mut c = Compound::new();
            let mut config = Vec::new();
            if render == Some(b) {
                config.push(way as i32);
                config.extend(rotor.iter().flatten());
            }
            nbt::put(&mut c, "rotor", Tag::IntArray(config));
            nbt::put_double(&mut c, "speed", sim.rpm());
            merge(host, level, b, c);
            sync(host, level, b);
        }
        rotor_states(host, level, plan);
        TurbineBody { sim, shown_active: None, render, shown_rpm: -1.0 }
    }

    pub fn save(&self) -> Compound {
        let mut c = Compound::new();
        nbt::put(&mut c, "maxFlowRate", Tag::Long(self.sim.flow));
        nbt::put(&mut c, "ventState", Tag::Int(self.sim.vent));
        nbt::put_double(&mut c, "rotorEnergy", self.sim.energy);
        nbt::put(&mut c, "coilEngaged", Tag::Byte(i8::from(self.sim.coil_engaged)));
        nbt::put(&mut c, "active", Tag::Byte(i8::from(self.sim.active)));
        nbt::put(&mut c, "storedPower", Tag::Long(self.sim.stored));
        save_tank(&self.sim.tank, &mut c, "fluidTank");
        c
    }

    pub fn disassembled(&mut self, host: &mut dyn ServerHost, level: LevelRef, plan: &Plan) {
        self.sim.energy = 0.0;
        for b in plan.of(Kind::Bearing) {
            let mut c = Compound::new();
            nbt::put(&mut c, "rotor", Tag::IntArray(Vec::new()));
            merge(host, level, *b, c);
            sync(host, level, *b);
        }
        rotor_states(host, level, plan);
    }

    pub fn collect(&mut self, host: &mut dyn ServerHost, level: LevelRef, plan: &Plan) {
        for p in plan.of(Kind::PowerTap) {
            if let Some(got) = multi::take_mail(host, level, *p, &["mailEnergy"]) {
                self.sim.stored = (self.sim.stored - got[0]).max(0);
            }
        }
        let all = registry::transitions(&*host);
        for p in plan.of(Kind::FluidPort) {
            multi::take_fluid_mail(host, level, *p, &mut self.sim.tank, &all);
        }
    }

    pub fn share(&self, dim: &str, plan: &Plan) {
        multi::set_shared(dim, Shared { ports: plan.of(Kind::PowerTap).to_vec(), energy: (self.sim.stored, self.sim.battery), ..Shared::default() });
        multi::set_shared(dim, Shared { ports: plan.of(Kind::FluidPort).to_vec(), tank: Some(self.sim.tank.clone()), ..Shared::default() });
    }

    pub fn tick(&mut self, host: &mut dyn ServerHost, level: LevelRef, _: &str, plan: &Plan, ticks: u64) {
        if self.shown_active != Some(self.sim.active) {
            self.shown_active = Some(self.sim.active);
            let v = if self.sim.active { "active" } else { "inactive" };
            for p in plan.of(Kind::Terminal) {
                set_props(host, level, *p, &[("turbinestate", v)], ALL);
            }
        }
        self.sim.tick();
        self.sim.stored = ports::distribute(host, level, plan, self.sim.stored);
        for p in plan.of(Kind::FluidPort) {
            ports::push_fluid(host, level, *p, plan.outward(*p), &mut self.sim.tank);
        }
        let rpm = self.sim.rpm();
        if ticks % 10 == 0
            && rpm != self.shown_rpm
            && let Some(b) = self.render
        {
            self.shown_rpm = rpm;
            let mut c = Compound::new();
            nbt::put_double(&mut c, "speed", rpm);
            merge(host, level, b, c);
            sync(host, level, b);
        }
        for p in plan.of(Kind::Terminal) {
            if !ports::viewed(&*host, level, *p) {
                continue;
            }
            let mut v = Compound::new();
            nbt::put(&mut v, "active", Tag::Byte(i8::from(self.sim.active)));
            nbt::put(&mut v, "coils", Tag::Byte(i8::from(self.sim.coil_engaged)));
            nbt::put(&mut v, "vent", Tag::Int(self.sim.vent));
            nbt::put(&mut v, "flow", Tag::Long(self.sim.flow));
            nbt::put_double(&mut v, "efficiency", self.sim.blade_efficiency);
            nbt::put(&mut v, "output", Tag::Long(self.sim.generated as i64));
            nbt::put_double(&mut v, "rpm", rpm);
            nbt::put(&mut v, "energy", Tag::Long(self.sim.stored));
            nbt::put(&mut v, "energyCapacity", Tag::Long(self.sim.battery));
            ports::show_tank(&mut v, &self.sim.tank, "tank");
            ports::show(host, level, *p, v);
        }
    }
}

/// Which way each shaft and blade is turned.
fn rotor_states(host: &mut dyn ServerHost, level: LevelRef, plan: &Plan) {
    let kind = |host: &dyn Host, p: Pos| level.block_state(host, p).and_then(multi::part).map(|o| o.1);
    for s in plan.of(Kind::Shaft).to_vec() {
        if kind(&*host, s) != Some(Kind::Shaft) {
            continue;
        }
        let state = level.block_state(&*host, s);
        let mut way = state.and_then(|s| prop(&*host, s, "turbineshaftrotation")).unwrap_or_else(|| "y".into());
        for d in 0..6 {
            if kind(&*host, relative(s, d)) == Some(Kind::Shaft) {
                way = ["x", "y", "z"][axis(d)].into();
            }
        }
        set_props(host, level, s, &[("turbineshaftrotation", &way)], QUIET);
        for (i, d) in (0..6).filter(|d| ["x", "y", "z"][axis(*d)] != way).enumerate() {
            let mut b = relative(s, d);
            while kind(&*host, b) == Some(Kind::Blade) {
                set_props(host, level, b, &[("turbineshaftrotation", &way), ("blade_position", &i.to_string())], QUIET);
                b = relative(b, d);
            }
        }
    }
}
