//! The reactor: its parts' rules, the assembled machine, and the redstone ports.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use mod_api::*;

use crate::multi::{self, Kind, Plan, Shared, fail};
use crate::sim::{Cell, FUEL_PER_INGOT, Reactor};
use crate::util::*;
use crate::{nbt, ports, registry};

pub fn stage1(plan: &Plan) -> Result<(), Text> {
    if plan.of(Kind::Terminal).is_empty() {
        return fail("no_terminal", &[]);
    }
    if plan.of(Kind::ControlRod).is_empty() {
        return fail("no_rods", &[]);
    }
    if !plan.of(Kind::PowerTap).is_empty() && !plan.of(Kind::CoolantPort).is_empty() {
        return fail("coolant_and_power_ports", &[]);
    }
    Ok(())
}

pub fn stage2(plan: &Plan) -> Result<(), Text> {
    let rods: HashSet<Pos> = plan.of(Kind::FuelRod).iter().copied().collect();
    let mut checked: HashSet<Pos> = HashSet::new();
    for c in plan.of(Kind::ControlRod) {
        if c[1] != plan.max[1] {
            return fail("control_rod_not_on_top", c);
        }
        for y in plan.min[1] + 1..plan.max[1] {
            let p = [c[0], y, c[2]];
            if !rods.contains(&p) {
                return fail("fuel_rod_gap", &p);
            }
            checked.insert(p);
        }
    }
    if let Some(r) = plan.of(Kind::FuelRod).iter().find(|r| !checked.contains(*r)) {
        return fail("no_control_rod_for_fuel_rod", &[r[0], r[2]]);
    }
    let manifolds: HashSet<Pos> = plan.of(Kind::Manifold).iter().copied().collect();
    if manifolds.is_empty() {
        return Ok(());
    }
    let walls: HashSet<Pos> = plan.parts.iter().filter(|(k, _)| !k.interior() && **k != Kind::Glass).flat_map(|(_, l)| l.iter().copied()).collect();
    let mut queue: Vec<Pos> = plan.of(Kind::Manifold).iter().filter(|m| (0..6).any(|i| walls.contains(&relative(**m, i)))).copied().collect();
    let mut reached: HashSet<Pos> = queue.iter().copied().collect();
    while let Some(p) = queue.pop() {
        for i in 0..6 {
            let n = relative(p, i);
            if manifolds.contains(&n) && reached.insert(n) {
                queue.push(n);
            }
        }
    }
    match plan.of(Kind::Manifold).iter().find(|m| !reached.contains(*m)) {
        Some(m) => fail("disconnected_manifold", m),
        None => Ok(()),
    }
}

pub struct ReactorBody {
    pub sim: Reactor,
    pub active: bool,
    pub auto_eject: bool,
    shown: (i64, i64),
    shown_active: Option<bool>,
    /// The fluid the simulation's coolant was last set from.
    coolant: String,
}

fn rod_number(host: &dyn Host, level: LevelRef, p: Pos) -> f64 {
    data(host, level, p).map_or(0.0, |c| nbt::double(&c, "insertion"))
}

impl ReactorBody {
    pub fn assemble(host: &mut dyn ServerHost, level: LevelRef, plan: &Plan, saved: &Compound) -> ReactorBody {
        let [x, y, z] = plan.inside();
        let air = registry::air(&*host);
        let mut cells = Vec::with_capacity((x * y * z) as usize);
        for i in 0..x {
            for j in 0..y {
                for k in 0..z {
                    let p = [plan.min[0] + 1 + i, plan.min[1] + 1 + j, plan.min[2] + 1 + k];
                    let state = level.block_state(&*host, p);
                    cells.push(match state.and_then(multi::part).map(|o| o.1) {
                        Some(Kind::FuelRod) => Cell::Rod,
                        Some(Kind::Manifold) => Cell::Manifold,
                        _ => Cell::Block(state.and_then(|s| registry::moderator(&*host, s.block())).unwrap_or(air)),
                    });
                }
            }
        }
        let rods: Vec<(i32, i32)> = plan.of(Kind::ControlRod).iter().map(|r| (r[0] - plan.min[0] - 1, r[2] - plan.min[2] - 1)).collect();
        let passive = plan.of(Kind::CoolantPort).is_empty();
        let mut sim = Reactor::new([x, y, z], cells, &rods, air, passive, (plan.core[0] as u64) << 20 ^ plan.core[2] as u64);
        sim.fuel = nbt::long(saved, "fuel");
        sim.waste = nbt::long(saved, "waste");
        sim.partial = nbt::double(saved, "partialUsed");
        if nbt::get(saved, "fuelHeat").is_some() {
            sim.raw_fertility = nbt::double(saved, "fuelFertility");
            sim.fuel_heat.temperature = nbt::double(saved, "fuelHeat");
            sim.stack_heat.temperature = nbt::double(saved, "reactorHeat");
        }
        if let Some(b) = &mut sim.battery {
            b.0 = nbt::long(saved, "storedPower");
        }
        if let Some(t) = &mut sim.tank {
            let all = registry::transitions(&*host);
            restore_tank(t, &all, saved, "coolant");
        }
        let mut body = ReactorBody {
            sim,
            active: nbt::flag(saved, "active"),
            auto_eject: nbt::num(saved, "autoEjectWaste") != Some(0),
            shown: (-1, -1),
            shown_active: None,
            coolant: String::new(),
        };
        body.update_rods(&*host, level, plan);
        // The fuel the rods kept while the reactor was in pieces.
        for p in plan.of(Kind::FuelRod) {
            let Some(c) = data(&*host, level, *p) else { continue };
            let (fuel, waste) = (nbt::long(&c, "fuel"), nbt::long(&c, "waste"));
            if fuel != 0 || waste != 0 {
                body.sim.insert_fuel(fuel);
                body.sim.insert_waste(waste);
                let mut none = Compound::new();
                nbt::put(&mut none, "fuel", Tag::Long(0));
                nbt::put(&mut none, "waste", Tag::Long(0));
                merge(host, level, *p, none);
            }
        }
        body.draw_fuel(host, level, plan);
        // Which of its two screens a terminal opens.
        for p in plan.of(Kind::Terminal) {
            let mut c = Compound::new();
            nbt::put(&mut c, "boils", Tag::Byte(i8::from(!passive)));
            merge(host, level, *p, c);
            sync(host, level, *p);
        }
        for p in plan.of(Kind::RedstonePort) {
            let facing = plan.outward(*p);
            let powered = level.signal(&*host, relative(*p, facing), DIRS[facing]).unwrap_or(0) > 0;
            redstone(&dim(&*host, level), *p, |r| r.powered = powered);
        }
        body
    }

    pub fn save(&self) -> Compound {
        let mut c = Compound::new();
        nbt::put(&mut c, "active", Tag::Byte(i8::from(self.active)));
        nbt::put(&mut c, "autoEjectWaste", Tag::Byte(i8::from(self.auto_eject)));
        nbt::put(&mut c, "fuel", Tag::Long(self.sim.fuel));
        nbt::put(&mut c, "waste", Tag::Long(self.sim.waste));
        nbt::put_double(&mut c, "partialUsed", self.sim.partial);
        nbt::put_double(&mut c, "fuelFertility", self.sim.raw_fertility);
        nbt::put_double(&mut c, "fuelHeat", self.sim.fuel_heat.temperature);
        nbt::put_double(&mut c, "reactorHeat", self.sim.stack_heat.temperature);
        if let Some(b) = self.sim.battery {
            nbt::put(&mut c, "storedPower", Tag::Long(b.0));
        }
        if let Some(t) = &self.sim.tank {
            save_tank(t, &mut c, "coolant");
        }
        c
    }

    /// The fuel goes back to the rods that are left; one that was broken takes its share with it.
    pub fn disassembled(&mut self, host: &mut dyn ServerHost, level: LevelRef, plan: &Plan) {
        self.active = false;
        let all = plan.of(Kind::FuelRod);
        let count = all.len() as i64;
        let (mut fuel_left, mut waste_left) = (self.sim.fuel, self.sim.waste);
        let (fuel, waste) = (self.sim.fuel / count, self.sim.waste / count);
        let mut shares = vec![(fuel, waste); all.len()];
        fuel_left -= fuel * count;
        waste_left -= waste * count;
        for s in &mut shares {
            let mut room = 4000 - s.0 - s.1;
            let f = room.min(fuel_left).max(0);
            s.0 += f;
            fuel_left -= f;
            room -= f;
            let w = room.min(waste_left).max(0);
            s.1 += w;
            waste_left -= w;
        }
        (self.sim.fuel, self.sim.waste) = (0, 0);
        for (p, s) in all.iter().zip(shares) {
            if s != (0, 0) {
                let mut c = Compound::new();
                nbt::put(&mut c, "fuel", Tag::Long(s.0));
                nbt::put(&mut c, "waste", Tag::Long(s.1));
                merge(host, level, *p, c);
            }
        }
        for p in plan.of(Kind::Terminal) {
            set_props(host, level, *p, &[("reactoractivity", "inactive")], ALL);
        }
        let d = dim(&*host, level);
        for p in plan.of(Kind::RedstonePort) {
            redstone(&d, *p, |r| r.emitting = false);
        }
    }

    pub fn update_rods(&mut self, host: &dyn Host, level: LevelRef, plan: &Plan) {
        for p in plan.of(Kind::ControlRod) {
            self.sim.set_insertion(p[0] - plan.min[0] - 1, p[2] - plan.min[2] - 1, rod_number(host, level, *p));
        }
    }
    pub fn set_all_rods(&mut self, host: &mut dyn ServerHost, level: LevelRef, plan: &Plan, value: f64) {
        for p in plan.of(Kind::ControlRod) {
            set_rod(host, level, *p, value);
        }
        self.update_rods(&*host, level, plan);
    }

    pub fn collect(&mut self, host: &mut dyn ServerHost, level: LevelRef, plan: &Plan) {
        for p in plan.of(Kind::AccessPort) {
            if let Some(got) = multi::take_mail(host, level, *p, &["mailFuel", "mailWaste", "mailFuelOut"]) {
                self.sim.fuel = (self.sim.fuel + got[0] - got[2]).max(0);
                self.sim.waste = (self.sim.waste - got[1]).max(0);
            }
        }
        for p in plan.of(Kind::PowerTap) {
            if let Some(got) = multi::take_mail(host, level, *p, &["mailEnergy"])
                && let Some(b) = &mut self.sim.battery
            {
                b.0 = (b.0 - got[0]).max(0);
            }
        }
        if let Some(t) = &mut self.sim.tank {
            let all = registry::transitions(&*host);
            for p in plan.of(Kind::CoolantPort) {
                multi::take_fluid_mail(host, level, *p, t, &all);
            }
        }
    }

    pub fn share(&self, dim: &str, plan: &Plan) {
        let base = Shared { fuel: self.sim.fuel, waste: self.sim.waste, capacity: self.sim.capacity, ..Shared::default() };
        multi::set_shared(dim, Shared { ports: plan.of(Kind::AccessPort).to_vec(), ..base.clone() });
        if let Some(b) = self.sim.battery {
            multi::set_shared(dim, Shared { ports: plan.of(Kind::PowerTap).to_vec(), energy: (b.0, b.1), ..base.clone() });
        }
        if let Some(t) = &self.sim.tank {
            multi::set_shared(dim, Shared { ports: plan.of(Kind::CoolantPort).to_vec(), tank: Some(t.clone()), ..base });
        }
    }

    pub fn eject_waste(&mut self, host: &mut dyn ServerHost, level: LevelRef, plan: &Plan) {
        for outlets in [true, false] {
            if !outlets && self.sim.waste <= FUEL_PER_INGOT {
                return;
            }
            for p in plan.of(Kind::AccessPort) {
                let Some(state) = level.block_state(&*host, *p) else { continue };
                if outlets && multi::inlet(&*host, state) {
                    continue;
                }
                self.push(host, level, plan, *p, false);
            }
        }
    }
    /// Pushes waste or fuel out of one access port into what stands before it.
    pub fn push(&mut self, host: &mut dyn ServerHost, level: LevelRef, plan: &Plan, p: Pos, fuel: bool) {
        let have = if fuel { self.sim.fuel } else { self.sim.waste } / FUEL_PER_INGOT;
        if have <= 0 {
            return;
        }
        let item = if fuel { "biggerreactors:uranium_ingot" } else { "biggerreactors:cyanite_ingot" };
        let moved = ports::push_items(host, level, p, plan.outward(p), item, have.min(i64::from(u32::MAX)) as u32);
        let mb = i64::from(moved) * FUEL_PER_INGOT;
        if fuel {
            self.sim.fuel -= mb;
        } else {
            self.sim.waste -= mb;
        }
    }

    pub fn tick(&mut self, host: &mut dyn ServerHost, level: LevelRef, dim: &str, plan: &Plan) {
        for p in plan.of(Kind::RedstonePort) {
            self.redstone_port(host, level, dim, plan, *p);
        }
        if self.shown_active != Some(self.active) {
            self.shown_active = Some(self.active);
            let v = if self.active { "active" } else { "inactive" };
            for p in plan.of(Kind::Terminal) {
                set_props(host, level, *p, &[("reactoractivity", v)], ALL);
            }
        }
        if let Some(t) = &self.sim.tank
            && t.fluid_in != self.coolant
        {
            self.coolant = t.fluid_in.clone();
            let m = registry::fluid_moderator(&*host, &self.coolant);
            self.sim.set_coolant(Some(m));
        }
        self.sim.tick(self.active);
        if self.auto_eject {
            self.eject_waste(host, level, plan);
        }
        if let Some(b) = self.sim.battery {
            let left = ports::distribute(host, level, plan, b.0);
            if let Some(b) = &mut self.sim.battery {
                b.0 = left;
            }
        }
        if let Some(t) = &mut self.sim.tank {
            for p in plan.of(Kind::CoolantPort) {
                ports::push_fluid(host, level, *p, plan.outward(*p), t);
            }
        }
        let levels = i64::from(plan.inside()[1]) * 16;
        let pixels = |n: i64| if self.sim.capacity > 0 { n * levels / self.sim.capacity } else { 0 };
        if (pixels(self.sim.stored()), pixels(self.sim.waste)) != self.shown {
            self.draw_fuel(host, level, plan);
        }
        self.show(host, level, plan);
    }

    /// Fuel and waste in the rods' states.
    fn draw_fuel(&mut self, host: &mut dyn ServerHost, level: LevelRef, plan: &Plan) {
        let rows = i64::from(plan.inside()[1]);
        if self.sim.capacity == 0 {
            return;
        }
        let pixels = |n: i64| n * rows * 16 / self.sim.capacity;
        let now = (pixels(self.sim.stored()), pixels(self.sim.waste));
        let row = |total: i64, i: i64| (total - i * 16).clamp(0, 16);
        for p in plan.of(Kind::FuelRod) {
            let i = i64::from(p[1] - plan.min[1] - 1);
            let want = (row(now.0, i), row(now.1, i));
            if self.shown != (-1, -1) && want == (row(self.shown.0, i), row(self.shown.1, i)) {
                continue;
            }
            set_props(host, level, *p, &[("fuel_level", &want.0.to_string()), ("waste_level", &want.1.to_string())], QUIET);
        }
        self.shown = now;
    }

    /// What open screens show.
    fn show(&self, host: &mut dyn ServerHost, level: LevelRef, plan: &Plan) {
        for p in plan.of(Kind::Terminal) {
            if !ports::viewed(&*host, level, *p) {
                continue;
            }
            let mut v = Compound::new();
            nbt::put(&mut v, "active", Tag::Byte(i8::from(self.active)));
            nbt::put(&mut v, "eject", Tag::Byte(i8::from(self.auto_eject)));
            nbt::put(&mut v, "fuel", Tag::Long(self.sim.fuel));
            nbt::put(&mut v, "waste", Tag::Long(self.sim.waste));
            nbt::put(&mut v, "capacity", Tag::Long(self.sim.capacity));
            nbt::put_double(&mut v, "caseHeat", self.sim.stack_heat.temperature);
            nbt::put_double(&mut v, "fuelHeat", self.sim.fuel_heat.temperature);
            nbt::put_double(&mut v, "reactivity", self.sim.fertility());
            nbt::put_double(&mut v, "usage", self.sim.burned);
            if let Some(b) = self.sim.battery {
                nbt::put(&mut v, "energy", Tag::Long(b.0));
                nbt::put(&mut v, "energyCapacity", Tag::Long(b.1));
                nbt::put(&mut v, "output", Tag::Long(b.2));
            }
            if let Some(t) = &self.sim.tank {
                ports::show_tank(&mut v, t, "tank");
                nbt::put(&mut v, "output", Tag::Long(t.transitioned));
            }
            ports::show(host, level, *p, v);
        }
        for p in plan.of(Kind::ControlRod) {
            if ports::viewed(&*host, level, *p) {
                ports::show(host, level, *p, Compound::new());
            }
        }
    }

    // ---- Redstone ports

    fn redstone_port(&mut self, host: &mut dyn ServerHost, level: LevelRef, d: &str, plan: &Plan, p: Pos) {
        let facing = plan.outward(p);
        let before = relative(p, facing);
        if redstone(d, p, |r| std::mem::take(&mut r.look)) {
            let on = level.signal(&*host, before, DIRS[facing]).unwrap_or(0) > 0;
            redstone(d, p, |r| r.powered = on);
        }
        let r = redstone(d, p, |r| r.clone());
        let c = data(&*host, level, p).unwrap_or_default();
        let (ps, ab) = (nbt::flag(&c, "triggerPulseOrSignal"), nbt::flag(&c, "triggerAboveOrBelow"));
        let number = |k: &str| nbt::string(&c, k).and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
        let (main, second) = (number("mainBuffer"), number("secondBuffer"));
        let rising = !r.was && r.powered;
        let mut emit = false;
        let mut lit = false;
        match nbt::num(&c, "settingId").unwrap_or(0) {
            0 => {
                lit = r.powered;
                if ps {
                    if r.was != r.powered {
                        self.active = r.powered;
                    }
                } else if rising {
                    self.active = !self.active;
                }
            }
            1 => {
                lit = r.powered;
                let first = plan.of(Kind::ControlRod).first().map_or(0.0, |p| rod_number(&*host, level, *p));
                if ps {
                    if r.was != r.powered {
                        self.set_all_rods(host, level, plan, if r.powered { main } else { second });
                    }
                } else if rising {
                    let to = match nbt::num(&c, "mode").unwrap_or(2) {
                        0 => first + main,
                        1 => first - main,
                        _ => main,
                    };
                    self.set_all_rods(host, level, plan, to);
                }
            }
            2 => {
                lit = r.powered;
                if rising {
                    self.eject_waste(host, level, plan);
                }
            }
            3 => emit = (self.sim.fuel_heat.temperature < main) == ab,
            4 => emit = (self.sim.stack_heat.temperature < main) == ab,
            5 => emit = (self.sim.fuel as f64 / self.sim.stored() as f64 * 100.0 < main) == ab,
            6 => emit = ((self.sim.fuel as f64) < main) == ab,
            7 => emit = ((self.sim.waste as f64) < main) == ab,
            _ => {
                if let Some(b) = self.sim.battery {
                    emit = (b.0 as f64 / b.1 as f64 * 100.0 < main) == ab;
                }
            }
        }
        lit |= emit;
        let changed = emit != r.emitting;
        redstone(d, p, |r| {
            r.emitting = emit;
            r.was = r.powered;
        });
        set_props(host, level, p, &[("is_lit", if lit { "true" } else { "false" })], ALL);
        if changed && let Some(state) = level.block_state(&*host, p) {
            let _ = level.update_neighbors(host, p, state, NeighbourUpdate::Neighbours);
            if let Some(s) = level.block_state(&*host, before) {
                let _ = level.update_neighbors(host, before, s, NeighbourUpdate::Neighbours);
            }
        }
        if ports::viewed(&*host, level, p) {
            ports::show(host, level, p, Compound::new());
        }
    }
}

#[derive(Clone, Debug)]
struct Redstone {
    powered: bool,
    was: bool,
    emitting: bool,
    look: bool,
}
static REDSTONE: Mutex<Option<HashMap<(String, Pos), Redstone>>> = Mutex::new(None);

fn redstone<R>(d: &str, p: Pos, f: impl FnOnce(&mut Redstone) -> R) -> R {
    let mut all = REDSTONE.lock().unwrap();
    f(all.get_or_insert_default().entry((d.to_owned(), p)).or_insert(Redstone { powered: false, was: false, emitting: false, look: true }))
}
pub fn forget() {
    *REDSTONE.lock().unwrap() = None;
}
pub fn emitting(d: &str, p: Pos) -> bool {
    redstone(d, p, |r| r.emitting)
}
pub fn look_at_power(d: &str, p: Pos) {
    redstone(d, p, |r| r.look = true);
}

pub fn set_rod(host: &mut dyn ServerHost, level: LevelRef, p: Pos, value: f64) {
    if value.is_nan() {
        return;
    }
    let mut c = Compound::new();
    nbt::put_double(&mut c, "insertion", value.clamp(0.0, 100.0));
    merge(host, level, p, c);
}
pub fn rod(host: &dyn Host, level: LevelRef, p: Pos) -> f64 {
    rod_number(host, level, p)
}

pub fn save_tank(t: &crate::sim::Tank, c: &mut Compound, name: &str) {
    if t.transition.is_none() {
        return;
    }
    let mut n = Compound::new();
    nbt::put(&mut n, "inFluid", nbt::text(&t.fluid_in));
    nbt::put(&mut n, "inAmount", Tag::Long(t.amount_in));
    nbt::put(&mut n, "outFluid", nbt::text(&t.fluid_out));
    nbt::put(&mut n, "outAmount", Tag::Long(t.amount_out));
    nbt::put(c, name, Tag::Compound(n));
}
pub fn restore_tank(t: &mut crate::sim::Tank, all: &[crate::sim::Transition], c: &Compound, name: &str) {
    let Some(n) = nbt::compound(c, name) else { return };
    let (a, b) = (nbt::string(n, "inFluid").unwrap_or_default(), nbt::string(n, "outFluid").unwrap_or_default());
    t.restore(all, &a, nbt::long(n, "inAmount"), &b, nbt::long(n, "outAmount"));
}
