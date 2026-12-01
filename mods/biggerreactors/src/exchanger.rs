//! The heat exchanger: its channels' rules and the assembled machine.

use std::collections::HashSet;

use mod_api::*;

use crate::multi::{self, Kind, Plan, Shared, fail, sides};
use crate::reactor::{restore_tank, save_tank};
use crate::sim::{Contacts, Exchanger};
use crate::util::*;
use crate::{nbt, ports, registry};

pub fn stage1(plan: &Plan) -> Result<(), Text> {
    if plan.of(Kind::Condenser).is_empty() || plan.of(Kind::Evaporator).is_empty() {
        return fail("heat_exchanger.missing_channel_type", &[]);
    }
    if plan.of(Kind::FluidPort).len() != 4 {
        return fail("heat_exchanger.invalid_port_count", &[]);
    }
    Ok(())
}

/// The channel a port stands at: whether it condenses, and where it is.
fn channel(plan: &Plan, port: Pos) -> Option<(bool, usize)> {
    (0..6).find_map(|d| {
        let n = relative(port, d);
        if plan.of(Kind::Condenser).contains(&n) {
            Some((true, d))
        } else if plan.of(Kind::Evaporator).contains(&n) {
            Some((false, d))
        } else {
            None
        }
    })
}

pub fn stage2(host: &dyn Host, level: LevelRef, plan: &Plan) -> Result<(), Text> {
    let mut counts = [0, 0];
    for p in plan.of(Kind::FluidPort) {
        match channel(plan, *p) {
            Some((c, _)) => counts[usize::from(c)] += 1,
            None => return fail("heat_exchanger.fluid_port_unconnected", p),
        }
    }
    if counts != [2, 2] {
        return fail("heat_exchanger.duplicate_port_types", &[]);
    }
    let channels: HashSet<Pos> = plan.of(Kind::Condenser).iter().chain(plan.of(Kind::Evaporator)).copied().collect();
    for p in plan.of(Kind::Condenser).iter().chain(plan.of(Kind::Evaporator)) {
        if sides(host, level, *p).iter().filter(|s| **s).count() != 2 {
            return Err(Text::literal(format!("all fluid channels must have exactly two connections ({}, {}, {})", p[0], p[1], p[2])));
        }
    }
    let mut seen: HashSet<Pos> = HashSet::new();
    for port in plan.of(Kind::FluidPort) {
        let Some((_, mut way)) = channel(plan, *port) else { continue };
        let mut p = relative(*port, way);
        while channels.contains(&p) && seen.insert(p) {
            let s = sides(host, level, p);
            let Some(next) = [1, 0, 2, 3, 5, 4].into_iter().find(|d| *d != opposite(way) && s[*d]) else { break };
            way = next;
            p = relative(p, way);
        }
    }
    match plan.of(Kind::Condenser).iter().chain(plan.of(Kind::Evaporator)).find(|c| !seen.contains(*c)) {
        Some(c) => fail("heat_exchanger.dangling_channel", c),
        None => Ok(()),
    }
}

pub struct ExchangerBody {
    pub sim: Exchanger,
    /// Ports at the condenser's channels, and at the evaporator's.
    pub ports: [Vec<Pos>; 2],
}

impl ExchangerBody {
    pub fn assemble(host: &mut dyn ServerHost, level: LevelRef, plan: &Plan, saved: &Compound) -> ExchangerBody {
        let condensers: HashSet<Pos> = plan.of(Kind::Condenser).iter().copied().collect();
        let evaporators: HashSet<Pos> = plan.of(Kind::Evaporator).iter().copied().collect();
        let mut c = Contacts { condenser: condensers.len() as i64, evaporator: evaporators.len() as i64, ..Contacts::default() };
        for p in &condensers {
            for d in 0..6 {
                let n = relative(*p, d);
                if evaporators.contains(&n) {
                    c.between += 1;
                } else if !condensers.contains(&n) {
                    c.condenser_air += 1;
                }
            }
        }
        for p in &evaporators {
            c.evaporator_air += (0..6).map(|d| relative(*p, d)).filter(|n| !evaporators.contains(n) && !condensers.contains(n)).count() as i64;
        }
        let size = std::array::from_fn(|i| i64::from(plan.max[i] - plan.min[i] + 1));
        let mut sim = Exchanger::default();
        // `ultraWarm` is the Nether's.
        sim.build(size, c, dim(&*host, level) == "minecraft:the_nether");
        let all = registry::transitions(&*host);
        restore_tank(&mut sim.condenser, &all, saved, "condenserTank");
        restore_tank(&mut sim.evaporator, &all, saved, "evaporatorTank");
        if nbt::get(saved, "airHeatBody").is_some() {
            sim.air.temperature = nbt::double(saved, "airHeatBody");
            sim.condenser_heat.temperature = nbt::double(saved, "condenserHeatBody");
            sim.evaporator_heat.temperature = nbt::double(saved, "evaporatorHeatBody");
        }
        let mut at = [Vec::new(), Vec::new()];
        for p in plan.of(Kind::FluidPort) {
            if let Some((condenser, _)) = channel(plan, *p) {
                at[usize::from(!condenser)].push(*p);
                set_props(host, level, *p, &[("condenser", if condenser { "true" } else { "false" })], ALL);
            }
        }
        for pair in &at {
            // Of two alike, the second is turned round.
            let inlet = |host: &dyn Host, p: Pos| level.block_state(host, p).is_some_and(|s| multi::inlet(host, s));
            if pair.len() == 2 && inlet(&*host, pair[0]) == inlet(&*host, pair[1]) {
                let to = if inlet(&*host, pair[0]) { "false" } else { "true" };
                set_props(host, level, pair[1], &[("port_direction", to)], ALL);
            }
        }
        ExchangerBody { sim, ports: at }
    }

    pub fn save(&self) -> Compound {
        let mut c = Compound::new();
        save_tank(&self.sim.condenser, &mut c, "condenserTank");
        save_tank(&self.sim.evaporator, &mut c, "evaporatorTank");
        nbt::put_double(&mut c, "airHeatBody", self.sim.air.temperature);
        nbt::put_double(&mut c, "condenserHeatBody", self.sim.condenser_heat.temperature);
        nbt::put_double(&mut c, "evaporatorHeatBody", self.sim.evaporator_heat.temperature);
        c
    }

    pub fn collect(&mut self, host: &mut dyn ServerHost, level: LevelRef, _: &Plan) {
        let all = registry::transitions(&*host);
        for (i, t) in [&mut self.sim.condenser, &mut self.sim.evaporator].into_iter().enumerate() {
            for p in &self.ports[i] {
                multi::take_fluid_mail(host, level, *p, t, &all);
            }
        }
    }

    pub fn share(&self, dim: &str, _: &Plan) {
        for (i, t) in [&self.sim.condenser, &self.sim.evaporator].into_iter().enumerate() {
            multi::set_shared(dim, Shared { ports: self.ports[i].clone(), tank: Some(t.clone()), ..Shared::default() });
        }
    }

    pub fn tick(&mut self, host: &mut dyn ServerHost, level: LevelRef, _: &str, plan: &Plan) {
        self.sim.tick();
        for (i, t) in [&mut self.sim.condenser, &mut self.sim.evaporator].into_iter().enumerate() {
            for p in &self.ports[i] {
                ports::push_fluid(host, level, *p, plan.outward(*p), t);
            }
        }
        for p in plan.of(Kind::Terminal) {
            if !ports::viewed(&*host, level, *p) {
                continue;
            }
            let mut v = Compound::new();
            ports::show_tank(&mut v, &self.sim.condenser, "condenser");
            ports::show_tank(&mut v, &self.sim.evaporator, "evaporator");
            nbt::put_double(&mut v, "condenserHeat", self.sim.condenser_heat.temperature);
            nbt::put_double(&mut v, "evaporatorHeat", self.sim.evaporator_heat.temperature);
            nbt::put(&mut v, "condenserFlow", Tag::Long(self.sim.condenser.transitioned));
            nbt::put(&mut v, "evaporatorFlow", Tag::Long(self.sim.evaporator.transitioned));
            ports::show(host, level, *p, v);
        }
    }
}
