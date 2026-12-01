//! Access ports, coolant and fluid ports and power taps: pushing out, and what pipes reach through them.

use std::sync::Arc;

use mod_api::*;

use crate::multi::{self, Kind, Plan, Shared, inlet, with_machine};
use crate::nbt;
use crate::registry;
use crate::sim::{FUEL_PER_INGOT, Tank};
use crate::util::*;

// ---- Out

fn attempt(host: &mut dyn ServerHost, keep: bool, f: impl FnOnce(&mut dyn ServerHost, &TransactionContext) -> u32) -> u32 {
    let mut n = 0;
    let _ = host.transaction(|host, tx| {
        n = f(host, tx);
        if keep { Ok(()) } else { Err(()) }
    });
    n
}

/// Gives the taps' neighbours what they take of `stored`: how much is left.
pub fn distribute(host: &mut dyn ServerHost, level: LevelRef, plan: &Plan, stored: i64) -> i64 {
    let cap = |n: i64| n.clamp(0, i64::from(u32::MAX)) as u32;
    let mut ends = Vec::new();
    for p in plan.of(Kind::PowerTap) {
        let d = plan.outward(*p);
        let end = level.capability(host, &ENERGY, relative(*p, d), Some(DIRS[opposite(d)]));
        set_props(host, level, *p, &[("connectionstate", if end.is_some() { "connected" } else { "disconnected" })], ALL);
        ends.extend(end);
    }
    let wants: Vec<i64> = ends.iter().map(|e| i64::from(attempt(host, false, |h, tx| e.insert(h, tx, cap(stored)).unwrap_or(0)))).collect();
    let total: i64 = wants.iter().sum();
    let share = (stored as f64 / total as f64).min(1.0);
    let mut left = stored;
    for (e, w) in ends.iter().zip(&wants) {
        let give = ((*w as f64 * share) as i64).min(left);
        if give > 0 {
            left -= i64::from(attempt(host, true, |h, tx| e.insert(h, tx, cap(give)).unwrap_or(0)));
        }
    }
    left
}

/// An outlet pushes what the tank gives into the block before it.
pub fn push_fluid(host: &mut dyn ServerHost, level: LevelRef, p: Pos, way: usize, tank: &mut Tank) {
    if tank.amount_out <= 0 || level.block_state(&*host, p).is_none_or(|s| inlet(&*host, s)) {
        return;
    }
    let Some(end) = level.capability(host, &FLUIDS, relative(p, way), Some(DIRS[opposite(way)])) else { return };
    let Some(key) = host.fluid_key(&tank.fluid_out) else { return };
    let n = tank.amount_out.min(i64::from(i32::MAX)) as u32;
    let resource = FluidResource::of(&FluidStack::new(key, 1));
    tank.amount_out -= i64::from(attempt(host, true, |h, tx| end.insert(h, tx, &resource, n).unwrap_or(0)));
}

pub fn push_items(host: &mut dyn ServerHost, level: LevelRef, p: Pos, way: usize, item: &str, count: u32) -> u32 {
    let Some(end) = level.capability(host, &ITEMS, relative(p, way), Some(DIRS[opposite(way)])) else { return 0 };
    let Some(s) = stack(&*host, item, 1) else { return 0 };
    let resource = ItemResource::of(&s);
    attempt(host, true, |h, tx| end.insert(h, tx, &resource, count).unwrap_or(0))
}

/// Turns a port, and its opposite number in a heat exchanger.
pub fn set_direction(host: &mut dyn ServerHost, level: LevelRef, p: Pos, inward: bool) {
    let set = |host: &mut dyn ServerHost, p: Pos, inward: bool| {
        set_props(host, level, p, &[("portdirection", if inward { "inlet" } else { "outlet" }), ("port_direction", if inward { "true" } else { "false" })], ALL);
    };
    set(host, p, inward);
    let d = dim(&*host, level);
    let other = with_machine(&d, p, |m| m.exchanger().and_then(|b| b.ports.iter().find(|l| l.contains(&p)).and_then(|l| l.iter().find(|o| **o != p).copied()))).flatten();
    if let Some(o) = other {
        set(host, o, !inward);
    }
    for p in std::iter::once(p).chain(other) {
        if viewed(&*host, level, p) {
            show(host, level, p, Compound::new());
        }
    }
}

// ---- Screens

pub fn viewed(host: &dyn Host, level: LevelRef, p: Pos) -> bool {
    host.block_entity(level, p).and_then(|e| e.viewers(host)).is_some_and(|v| !v.is_empty())
}
pub fn show(host: &mut dyn ServerHost, level: LevelRef, p: Pos, view: Compound) {
    if !view.is_empty() {
        let mut c = Compound::new();
        nbt::put(&mut c, "view", Tag::Compound(view));
        merge(host, level, p, c);
    }
    sync(host, level, p);
}
pub fn show_tank(v: &mut Compound, t: &Tank, name: &str) {
    nbt::put(v, &format!("{name}In"), nbt::text(&t.fluid_in));
    nbt::put(v, &format!("{name}InAmount"), Tag::Long(t.amount_in));
    nbt::put(v, &format!("{name}Out"), nbt::text(&t.fluid_out));
    nbt::put(v, &format!("{name}OutAmount"), Tag::Long(t.amount_out));
    nbt::put(v, &format!("{name}Capacity"), Tag::Long(t.capacity));
}

// ---- In: what pipes reach

pub fn register(r: &mut dyn Registrar, ty: &BlockEntityTypeKey, kind: Kind) {
    match kind {
        Kind::AccessPort => {
            r.block_entity_capability_before_game(&ITEMS, ty, |_, at, _, _, offer| offer.offer(|| Box::new(Items { at })));
        }
        Kind::CoolantPort | Kind::FluidPort => {
            r.block_entity_capability_before_game(&FLUIDS, ty, |_, at, _, _, offer| offer.offer(|| Box::new(Fluids { at })));
        }
        Kind::PowerTap => {
            r.block_entity_capability_before_game(&ENERGY, ty, |_, at, _, _, offer| offer.offer(|| Box::new(Power { at })));
        }
        _ => {}
    }
}

fn shared(host: &dyn Host, at: &BlockSide) -> Option<Arc<Shared>> {
    multi::port(&dim(host, at.level), at.pos)
}
fn mail(host: &dyn Host, at: &BlockSide, s: &Shared, key: &str) -> i64 {
    s.ports.iter().filter_map(|p| data(host, at.level, *p)).map(|c| nbt::long(&c, key)).sum()
}
fn post(host: &mut dyn ServerHost, at: &BlockSide, key: &str, n: i64, fluid: Option<&str>) -> bool {
    let have = data(&*host, at.level, at.pos).map_or(0, |c| nbt::long(&c, key));
    let mut c = Compound::new();
    nbt::put(&mut c, key, Tag::Long(have + n));
    if let Some(f) = fluid {
        nbt::put(&mut c, "mailFluid", nbt::text(f));
    }
    merge(host, at.level, at.pos, c)
}
fn is_inlet(host: &dyn Host, at: &BlockSide) -> bool {
    at.level.block_state(host, at.pos).is_some_and(|s| inlet(host, s))
}
fn cap(n: i64) -> u32 {
    n.clamp(0, i64::from(i32::MAX)) as u32
}

struct Power {
    at: BlockSide,
}

impl EnergyHandler for Power {
    fn amount(&self, host: &mut dyn ServerHost) -> u32 {
        shared(&*host, &self.at).map_or(0, |s| cap(s.energy.0 - mail(&*host, &self.at, &s, "mailEnergy")))
    }
    fn capacity(&self, host: &mut dyn ServerHost) -> u32 {
        shared(&*host, &self.at).map_or(0, |s| cap(s.energy.1))
    }
    fn insert(&self, _: &mut dyn ServerHost, _: &TransactionContext, _: u32) -> Result<u32, TransactionError<Overanswered>> {
        Ok(0)
    }
    fn extract(&self, host: &mut dyn ServerHost, _: &TransactionContext, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        let n = self.amount(host).min(amount);
        Ok(if n > 0 && post(host, &self.at, "mailEnergy", i64::from(n), None) { n } else { 0 })
    }
}

struct Fluids {
    at: BlockSide,
}

impl Fluids {
    fn tank(&self, host: &dyn Host) -> Option<(Arc<Shared>, Tank)> {
        let s = shared(host, &self.at)?;
        let t = s.tank.clone()?;
        Some((s, t))
    }
    /// What an empty tank has been promised this tick, if anything.
    fn promised(&self, host: &dyn Host, s: &Shared) -> Option<String> {
        s.ports.iter().filter_map(|p| data(host, self.at.level, *p)).find(|c| nbt::long(c, "mailIn") > 0).and_then(|c| nbt::string(&c, "mailFluid"))
    }
}

fn name(host: &dyn Host, r: &FluidResource) -> Option<String> {
    match r.fluid() {
        FluidIdentity::Resolved(k) => k.id(host).map(str::to_owned),
        _ => None,
    }
}

impl ResourceHandler<FluidResource> for Fluids {
    fn size(&self, host: &mut dyn ServerHost) -> usize {
        if self.tank(&*host).is_some() { 2 } else { 0 }
    }
    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<FluidResource> {
        let (_, t) = self.tank(&*host)?;
        let fluid = if index == 0 { &t.fluid_in } else { &t.fluid_out };
        if self.amount(host, index) == 0 {
            return None;
        }
        Some(FluidResource::of(&FluidStack::new(host.fluid_key(fluid)?, 1)))
    }
    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u32 {
        let Some((s, t)) = self.tank(&*host) else { return 0 };
        cap(if index == 0 { t.amount_in + mail(&*host, &self.at, &s, "mailIn") } else { t.amount_out - mail(&*host, &self.at, &s, "mailOut") })
    }
    fn capacity(&self, host: &mut dyn ServerHost, _: usize, _: Option<&FluidResource>) -> u32 {
        self.tank(&*host).map_or(0, |(_, t)| cap(t.capacity))
    }
    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &FluidResource) -> bool {
        let (Some((_, t)), Some(f)) = (self.tank(&*host), name(&*host, resource)) else { return false };
        let all = registry::transitions(&*host);
        let empty = Tank { condenser: t.condenser, turbine: t.turbine, capacity: 1, ..Tank::default() };
        if index == 0 { empty.clone().fill(&all, &f, 1, 0, true) > 0 } else { t.gives(&f) }
    }
    fn insert_at(&self, host: &mut dyn ServerHost, _: &TransactionContext, index: usize, resource: &FluidResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        if index != 0 || !is_inlet(&*host, &self.at) {
            return Ok(0);
        }
        let (Some((s, mut t)), Some(f)) = (self.tank(&*host), name(&*host, resource)) else { return Ok(0) };
        let promised = self.promised(&*host, &s);
        if promised.as_ref().is_some_and(|p| *p != f) {
            return Ok(0);
        }
        let all = registry::transitions(&*host);
        let n = cap(t.fill(&all, &f, i64::from(amount), mail(&*host, &self.at, &s, "mailIn"), true));
        Ok(if n > 0 && post(host, &self.at, "mailIn", i64::from(n), Some(&f)) { n } else { 0 })
    }
    fn extract_at(&self, host: &mut dyn ServerHost, _: &TransactionContext, index: usize, resource: &FluidResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        if index != 1 || is_inlet(&*host, &self.at) {
            return Ok(0);
        }
        let (Some((_, t)), Some(f)) = (self.tank(&*host), name(&*host, resource)) else { return Ok(0) };
        if f != t.fluid_out {
            return Ok(0);
        }
        let n = self.amount(host, 1).min(amount);
        Ok(if n > 0 && post(host, &self.at, "mailOut", i64::from(n), None) { n } else { 0 })
    }
}

/// Slot 0 is the fuel in the reactor, 1 the waste, and 2 takes fuel.
struct Items {
    at: BlockSide,
}

const FUEL: &str = "biggerreactors:uranium_ingot";
const WASTE: &str = "biggerreactors:cyanite_ingot";

/// How much fuel an item is.
pub fn fuel_value(host: &dyn Host, item: ItemKey) -> i64 {
    let id = item.id(host).unwrap_or("");
    if id == "biggerreactors:blutonium_ingot" || item_in(host, item, "c:ingots/uranium") {
        FUEL_PER_INGOT
    } else if id == "biggerreactors:blutonium_block" || item_in(host, item, "c:storage_blocks/uranium") {
        FUEL_PER_INGOT * 9
    } else {
        0
    }
}

impl Items {
    fn fuel_mode(&self, host: &dyn Host) -> bool {
        data(host, self.at.level, self.at.pos).is_some_and(|c| nbt::flag(&c, "fuelMode"))
    }
}

impl ResourceHandler<ItemResource> for Items {
    fn size(&self, _: &mut dyn ServerHost) -> usize {
        3
    }
    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
        if self.amount(host, index) == 0 {
            return None;
        }
        let s = stack(&*host, if index == 0 { FUEL } else { WASTE }, 1)?;
        Some(ItemResource::of(&s))
    }
    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u32 {
        let Some(s) = shared(&*host, &self.at) else { return 0 };
        match index {
            0 => cap((s.fuel - mail(&*host, &self.at, &s, "mailFuelOut")) / FUEL_PER_INGOT),
            1 => cap((s.waste - mail(&*host, &self.at, &s, "mailWaste")) / FUEL_PER_INGOT),
            _ => 0,
        }
    }
    fn capacity(&self, host: &mut dyn ServerHost, _: usize, _: Option<&ItemResource>) -> u32 {
        shared(&*host, &self.at).map_or(0, |s| cap(s.capacity / FUEL_PER_INGOT))
    }
    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &ItemResource) -> bool {
        let item = resource.as_stack().item();
        match index {
            2 => fuel_value(&*host, item) > 0,
            0 => item.id(&*host) == Some(FUEL),
            _ => item.id(&*host) == Some(WASTE),
        }
    }
    fn insert_at(&self, host: &mut dyn ServerHost, _: &TransactionContext, index: usize, resource: &ItemResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        let value = fuel_value(&*host, resource.as_stack().item());
        if index != 2 || value == 0 || !is_inlet(&*host, &self.at) {
            return Ok(0);
        }
        let Some(s) = shared(&*host, &self.at) else { return Ok(0) };
        let sum = |k: &str| mail(&*host, &self.at, &s, k);
        let room = s.capacity - s.fuel - s.waste - sum("mailFuel") + sum("mailFuelOut") + sum("mailWaste");
        let n = cap((room / value).min(i64::from(amount)));
        Ok(if n > 0 && post(host, &self.at, "mailFuel", i64::from(n) * value, None) { n } else { 0 })
    }
    fn extract_at(&self, host: &mut dyn ServerHost, _: &TransactionContext, index: usize, resource: &ItemResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        if index > 1 || is_inlet(&*host, &self.at) || self.fuel_mode(&*host) != (index == 0) || !self.is_valid(host, index, resource) {
            return Ok(0);
        }
        let n = self.amount(host, index).min(amount);
        let key = if index == 0 { "mailFuelOut" } else { "mailWaste" };
        Ok(if n > 0 && post(host, &self.at, key, i64::from(n) * FUEL_PER_INGOT, None) { n } else { 0 })
    }
}
