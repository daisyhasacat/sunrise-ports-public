//! Multiblocks: which blocks are parts, finding and checking the box they make, and the assembled machines.
//!
//! Upstream gives every part a tile and a shared controller. Here the assembled machine lives in memory by the place of
//! one of its parts (a terminal, a bearing or a fluid port, which every machine of its kind must have), whose block
//! entity saves it.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

use mod_api::*;

use crate::exchanger::ExchangerBody;
use crate::nbt;
use crate::reactor::ReactorBody;
use crate::sim::Tank;
use crate::turbine::TurbineBody;
use crate::util::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Family {
    Reactor,
    Turbine,
    Exchanger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Casing,
    Glass,
    FuelRod,
    Manifold,
    ControlRod,
    Terminal,
    AccessPort,
    CoolantPort,
    PowerTap,
    RedstonePort,
    ComputerPort,
    Shaft,
    Blade,
    Bearing,
    FluidPort,
    Condenser,
    Evaporator,
}

impl Kind {
    pub fn interior(self) -> bool {
        matches!(self, Kind::FuelRod | Kind::Manifold | Kind::Shaft | Kind::Blade | Kind::Condenser | Kind::Evaporator)
    }
}

pub const PARTS: [(&str, Family, Kind); 27] = [
    ("reactor_casing", Family::Reactor, Kind::Casing),
    ("reactor_glass", Family::Reactor, Kind::Glass),
    ("reactor_fuel_rod", Family::Reactor, Kind::FuelRod),
    ("reactor_manifold", Family::Reactor, Kind::Manifold),
    ("reactor_control_rod", Family::Reactor, Kind::ControlRod),
    ("reactor_terminal", Family::Reactor, Kind::Terminal),
    ("reactor_access_port", Family::Reactor, Kind::AccessPort),
    ("reactor_coolant_port", Family::Reactor, Kind::CoolantPort),
    ("reactor_power_tap", Family::Reactor, Kind::PowerTap),
    ("reactor_redstone_port", Family::Reactor, Kind::RedstonePort),
    ("reactor_computer_port", Family::Reactor, Kind::ComputerPort),
    ("turbine_casing", Family::Turbine, Kind::Casing),
    ("turbine_glass", Family::Turbine, Kind::Glass),
    ("turbine_rotor_shaft", Family::Turbine, Kind::Shaft),
    ("turbine_rotor_blade", Family::Turbine, Kind::Blade),
    ("turbine_rotor_bearing", Family::Turbine, Kind::Bearing),
    ("turbine_terminal", Family::Turbine, Kind::Terminal),
    ("turbine_fluid_port", Family::Turbine, Kind::FluidPort),
    ("turbine_power_tap", Family::Turbine, Kind::PowerTap),
    ("turbine_computer_port", Family::Turbine, Kind::ComputerPort),
    ("heat_exchanger_casing", Family::Exchanger, Kind::Casing),
    ("heat_exchanger_glass", Family::Exchanger, Kind::Glass),
    ("heat_exchanger_condenser_channel", Family::Exchanger, Kind::Condenser),
    ("heat_exchanger_evaporator_channel", Family::Exchanger, Kind::Evaporator),
    ("heat_exchanger_terminal", Family::Exchanger, Kind::Terminal),
    ("heat_exchanger_fluid_port", Family::Exchanger, Kind::FluidPort),
    ("heat_exchanger_computer_port", Family::Exchanger, Kind::ComputerPort),
];

static KEYS: OnceLock<HashMap<BlockKey, (Family, Kind)>> = OnceLock::new();
pub fn set_keys(keys: HashMap<BlockKey, (Family, Kind)>) {
    let _ = KEYS.set(keys);
}
pub fn part(state: BlockState) -> Option<(Family, Kind)> {
    KEYS.get()?.get(&state.block()).copied()
}

pub fn core_kind(f: Family) -> Kind {
    match f {
        Family::Reactor => Kind::Terminal,
        Family::Turbine => Kind::Bearing,
        Family::Exchanger => Kind::FluidPort,
    }
}

/// A checked box of parts.
#[derive(Clone, Debug)]
pub struct Plan {
    pub family: Family,
    pub min: Pos,
    pub max: Pos,
    pub core: Pos,
    pub parts: BTreeMap<Kind, Vec<Pos>>,
}

impl Plan {
    pub fn of(&self, k: Kind) -> &[Pos] {
        self.parts.get(&k).map_or(&[], Vec::as_slice)
    }
    pub fn contains(&self, p: Pos) -> bool {
        (0..3).all(|i| p[i] >= self.min[i] && p[i] <= self.max[i])
    }
    /// The inside's size.
    pub fn inside(&self) -> [i32; 3] {
        std::array::from_fn(|i| self.max[i] - self.min[i] - 1)
    }
    /// The way out of the box through the wall `p` is in.
    pub fn outward(&self, p: Pos) -> usize {
        if p[0] == self.min[0] {
            4
        } else if p[0] == self.max[0] {
            5
        } else if p[1] == self.min[1] {
            0
        } else if p[1] == self.max[1] {
            1
        } else if p[2] == self.min[2] {
            2
        } else {
            3
        }
    }
}

pub enum Body {
    Reactor(Box<ReactorBody>),
    Turbine(Box<TurbineBody>),
    Exchanger(Box<ExchangerBody>),
}

pub struct Machine {
    pub plan: Plan,
    pub body: Body,
}

impl Machine {
    pub fn reactor(&mut self) -> Option<&mut ReactorBody> {
        if let Body::Reactor(b) = &mut self.body { Some(b) } else { None }
    }
    pub fn turbine(&mut self) -> Option<&mut TurbineBody> {
        if let Body::Turbine(b) = &mut self.body { Some(b) } else { None }
    }
    pub fn exchanger(&mut self) -> Option<&mut ExchangerBody> {
        if let Body::Exchanger(b) = &mut self.body { Some(b) } else { None }
    }
    fn save(&self) -> Compound {
        let mut c = match &self.body {
            Body::Reactor(b) => b.save(),
            Body::Turbine(b) => b.save(),
            Body::Exchanger(b) => b.save(),
        };
        nbt::put(&mut c, "box", Tag::IntArray(self.plan.min.iter().chain(&self.plan.max).copied().collect()));
        nbt::put(&mut c, "gone", Tag::Byte(0));
        c
    }
}

/// What a port's capability answers from: the machine as of its last tick. What has gone through the ports since is in
/// their block entities (`mail…`), where an aborted transaction takes it back.
#[derive(Clone, Debug, Default)]
pub struct Shared {
    /// The ports that share it.
    pub ports: Vec<Pos>,
    pub tank: Option<Tank>,
    pub energy: (i64, i64),
    pub fuel: i64,
    pub waste: i64,
    pub capacity: i64,
}

#[derive(Default)]
struct World {
    dirty: HashSet<Pos>,
    /// Places to look at again: their surroundings were not loaded.
    waiting: HashSet<Pos>,
    machines: HashMap<Pos, Machine>,
    ports: HashMap<Pos, Arc<Shared>>,
    /// Saved states of machines taken apart, with their boxes.
    lost: Vec<(Family, Pos, Pos, Compound)>,
    ticks: u64,
}

static WORLDS: Mutex<Option<HashMap<String, World>>> = Mutex::new(None);

fn world<R>(dim: &str, f: impl FnOnce(&mut World) -> R) -> R {
    let mut all = WORLDS.lock().unwrap();
    let all = all.get_or_insert_default();
    if !all.contains_key(dim) {
        all.insert(dim.to_owned(), World::default());
    }
    f(all.get_mut(dim).unwrap())
}

pub fn forget() {
    *WORLDS.lock().unwrap() = None;
}
pub fn dirty(dim: &str, p: Pos) {
    world(dim, |w| w.dirty.insert(p));
}
pub fn port(dim: &str, p: Pos) -> Option<Arc<Shared>> {
    world(dim, |w| w.ports.get(&p).cloned())
}
pub fn set_shared(dim: &str, s: Shared) {
    let s = Arc::new(s);
    world(dim, |w| {
        for p in &s.ports {
            w.ports.insert(*p, s.clone());
        }
    });
}
/// The assembled machine `p` is a part of.
pub fn with_machine<R>(dim: &str, p: Pos, f: impl FnOnce(&mut Machine) -> R) -> Option<R> {
    world(dim, |w| w.machines.values_mut().find(|m| m.plan.contains(p) && m.plan.parts.values().any(|l| l.contains(&p))).map(f))
}

/// As [`with_machine`], with the host: the machine is out of the world's list meanwhile.
pub fn with_taken(host: &mut dyn ServerHost, level: LevelRef, p: Pos, f: impl FnOnce(&mut dyn ServerHost, &mut Machine)) {
    let dim = dim(&*host, level);
    let Some(core) = with_machine(&dim, p, |m| m.plan.core) else { return };
    let Some(mut m) = world(&dim, |w| w.machines.remove(&core)) else { return };
    collect(host, level, &mut m);
    f(host, &mut m);
    share(&dim, &m);
    world(&dim, |w| w.machines.insert(core, m));
}

// ---- Finding and checking

type Found = HashMap<Pos, Kind>;

enum Search {
    Found(Found),
    NotLoaded,
}

/// The parts of `family` joined to `seed`, keeping inside `limit` and out of `others`.
fn flood(host: &dyn Host, level: LevelRef, family: Family, seed: Pos, limit: Option<(Pos, Pos)>, others: &[(Pos, Pos)]) -> Search {
    let inside = |p: Pos, b: &(Pos, Pos)| (0..3).all(|i| p[i] >= b.0[i] && p[i] <= b.1[i]);
    let mut found = Found::new();
    let mut seen = HashSet::from([seed]);
    let mut queue = VecDeque::from([seed]);
    while let Some(p) = queue.pop_front() {
        let Some(state) = level.block_state(host, p) else { return Search::NotLoaded };
        let Some((f, kind)) = part(state) else { continue };
        if f != family || others.iter().any(|b| inside(p, b)) {
            continue;
        }
        found.insert(p, kind);
        if found.len() > 400_000 {
            return Search::Found(found);
        }
        for i in 0..6 {
            let n = relative(p, i);
            if limit.as_ref().is_none_or(|b| inside(n, b)) && seen.insert(n) {
                if !level.is_loaded(host, n) {
                    return Search::NotLoaded;
                }
                queue.push_back(n);
            }
        }
    }
    Search::Found(found)
}

fn error(key: &str, args: &[String]) -> Text {
    Text::translate(format!("multiblock.error.{key}"), args.iter().map(|a| Text::literal(a.clone())).collect())
}
pub fn fail<T>(key: &str, args: &[i32]) -> Result<T, Text> {
    Err(error(&format!("biggerreactors.{key}"), &args.iter().map(i32::to_string).collect::<Vec<_>>()))
}

fn limits(f: Family) -> (Pos, Pos) {
    match f {
        Family::Reactor => ([3; 3], [128, 192, 128]),
        Family::Turbine => ([5, 4, 5], [32, 192, 32]),
        Family::Exchanger => ([4, 3, 3], [64, 96, 64]),
    }
}

fn check(host: &dyn Host, level: LevelRef, family: Family, found: &Found) -> Result<Plan, Text> {
    let mut min = [i32::MAX; 3];
    let mut max = [i32::MIN; 3];
    let mut parts: BTreeMap<Kind, Vec<Pos>> = BTreeMap::new();
    for (p, k) in found {
        for i in 0..3 {
            min[i] = min[i].min(p[i]);
            max[i] = max[i].max(p[i]);
        }
        parts.entry(*k).or_default().push(*p);
    }
    parts.values_mut().for_each(|l| l.sort_unstable());
    let size: Pos = std::array::from_fn(|i| max[i] - min[i] + 1);
    let (low, high) = limits(family);
    let turns = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
    if !turns.iter().any(|t| (0..3).all(|i| (low[i]..=high[i]).contains(&size[t[i]]))) {
        let all: Vec<_> = size.iter().chain(&low).chain(&high).map(i32::to_string).collect();
        return Err(error("phosphophyllite.dimensions", &all));
    }
    let mut plan = Plan { family, min, max, core: [0; 3], parts };
    match family {
        Family::Reactor => crate::reactor::stage1(&plan)?,
        Family::Turbine => crate::turbine::stage1(&plan)?,
        Family::Exchanger => crate::exchanger::stage1(&plan)?,
    }
    plan.core = plan.of(core_kind(family))[0];
    let mut counted = 0usize;
    for x in min[0]..=max[0] {
        for y in min[1]..=max[1] {
            for z in min[2]..=max[2] {
                let p = [x, y, z];
                let Some(state) = level.block_state(host, p) else { return Err(error("phosphophyllite.unknown", &[])) };
                let extremes = (0..3).filter(|i| p[*i] == min[*i] || p[*i] == max[*i]).count();
                let ours = part(state).filter(|o| o.0 == family).map(|o| o.1);
                let place = match extremes {
                    0 => "interior",
                    1 => "exterior",
                    _ => "frame",
                };
                let good = match (extremes, ours) {
                    (0, Some(k)) => k.interior(),
                    (0, None) => match family {
                        Family::Reactor => crate::registry::moderator(host, state.block()).is_some(),
                        Family::Turbine => is_air(host, state) || crate::registry::coil(host, state.block()).is_some(),
                        Family::Exchanger => is_air(host, state),
                    },
                    (1, Some(k)) => !k.interior(),
                    (_, Some(k)) => k == Kind::Casing,
                    _ => false,
                };
                if !good {
                    let name = state.block().id(host).unwrap_or("").replace(':', ".");
                    return Err(Text::translate(
                        format!("multiblock.error.phosphophyllite.invalid_block.{place}"),
                        vec![Text::translate(format!("block.{name}"), Vec::new()), Text::literal(format!("({x}, {y}, {z})"))],
                    ));
                }
                if ours.is_some() {
                    counted += 1;
                    if !found.contains_key(&p) {
                        return fail("dangling_internal_part", &p);
                    }
                }
            }
        }
    }
    match family {
        Family::Reactor => crate::reactor::stage2(&plan)?,
        Family::Turbine => {}
        Family::Exchanger => crate::exchanger::stage2(host, level, &plan)?,
    }
    if counted != found.len() {
        return Err(error("phosphophyllite.mismatched_block_count", &[counted.to_string(), found.len().to_string()]));
    }
    if family == Family::Turbine {
        crate::turbine::stage3(host, level, &plan)?;
    }
    Ok(plan)
}

pub fn is_air(host: &dyn Host, state: BlockState) -> bool {
    matches!(state.block().id(host), Some("minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"))
}

/// What is wrong with the unassembled parts at `p` (for a player's click).
pub fn complaint(host: &dyn Host, level: LevelRef, p: Pos) -> Option<Text> {
    let (family, _) = part(level.block_state(host, p)?)?;
    let dim = dim(host, level);
    let others = world(&dim, |w| w.machines.values().filter(|m| m.plan.family == family).map(|m| (m.plan.min, m.plan.max)).collect::<Vec<_>>());
    match flood(host, level, family, p, None, &others) {
        Search::NotLoaded => Some(error("phosphophyllite.unknown", &[])),
        Search::Found(f) => Some(check(host, level, family, &f).err().unwrap_or_else(|| error("phosphophyllite.unknown", &[]))),
    }
}

// ---- Assembly

fn part_states(host: &mut dyn ServerHost, level: LevelRef, places: &[(Pos, Kind)], assembled: Option<&Plan>) {
    let flag = if assembled.is_some() { "true" } else { "false" };
    for (p, kind) in places {
        let Some(state) = level.block_state(&*host, *p) else { continue };
        if part(state).is_none_or(|o| o.1 != *kind) {
            continue;
        }
        let mut props = vec![("assembled", flag)];
        if let Some(plan) = assembled {
            let place = |i: usize| if p[i] == plan.min[i] { "lower" } else if p[i] == plan.max[i] { "upper" } else { "middle" };
            match kind {
                Kind::Casing => props.extend([("x_axis", place(0)), ("y_axis", place(1)), ("z_axis", place(2))]),
                k if !k.interior() && *k != Kind::Glass => props.push(("facing", NAMES[plan.outward(*p)])),
                _ => {}
            }
        }
        let new = with(&host.block_states(), state, &props);
        if new != state {
            let _ = level.set_block(host, *p, new, QUIET);
        }
    }
}

/// Marks a saved machine as another part's now (fields merge, so it cannot be emptied).
fn gone() -> Compound {
    let mut c = Compound::new();
    nbt::put(&mut c, "gone", Tag::Byte(1));
    nbt::put(&mut c, "box", Tag::IntArray(Vec::new()));
    c
}

fn places(plan: &Plan) -> Vec<(Pos, Kind)> {
    plan.parts.iter().flat_map(|(k, l)| l.iter().map(|p| (*p, *k))).collect()
}

fn overlaps(a: (&Pos, &Pos), b: (&Pos, &Pos)) -> bool {
    (0..3).all(|i| a.0[i] <= b.1[i] && b.0[i] <= a.1[i])
}

fn assemble(host: &mut dyn ServerHost, level: LevelRef, dim: &str, plan: Plan) {
    // What an earlier machine here left: in memory, or in a part's block entity.
    let lost = world(dim, |w| {
        let at = w.lost.iter().rposition(|l| l.0 == plan.family && overlaps((&l.1, &l.2), (&plan.min, &plan.max)));
        let best = at.map(|i| w.lost[i].3.clone());
        w.lost.retain(|l| !(l.0 == plan.family && overlaps((&l.1, &l.2), (&plan.min, &plan.max))));
        best
    });
    let mut saved = lost;
    for p in plan.of(core_kind(plan.family)).to_vec() {
        let Some(c) = data(&*host, level, p) else { continue };
        if let Some(m) = nbt::compound(&c, "machine").filter(|m| !m.is_empty() && !nbt::flag(m, "gone")) {
            saved = saved.or_else(|| Some(m.clone()));
            if p != plan.core {
                let mut none = Compound::new();
                nbt::put(&mut none, "machine", Tag::Compound(gone()));
                merge(host, level, p, none);
            }
        }
    }
    let all = places(&plan);
    part_states(host, level, &all, Some(&plan));
    let saved = saved.unwrap_or_default();
    let body = match plan.family {
        Family::Reactor => Body::Reactor(Box::new(ReactorBody::assemble(host, level, &plan, &saved))),
        Family::Turbine => Body::Turbine(Box::new(TurbineBody::assemble(host, level, &plan, &saved))),
        Family::Exchanger => Body::Exchanger(Box::new(ExchangerBody::assemble(host, level, &plan, &saved))),
    };
    let machine = Machine { plan, body };
    store(host, level, &machine);
    share(dim, &machine);
    world(dim, |w| w.machines.insert(machine.plan.core, machine));
}

fn share(dim: &str, m: &Machine) {
    match &m.body {
        Body::Reactor(b) => b.share(dim, &m.plan),
        Body::Turbine(b) => b.share(dim, &m.plan),
        Body::Exchanger(b) => b.share(dim, &m.plan),
    }
}

fn store(host: &mut dyn ServerHost, level: LevelRef, m: &Machine) {
    let mut c = Compound::new();
    nbt::put(&mut c, "machine", Tag::Compound(m.save()));
    merge(host, level, m.plan.core, c);
}

fn disassemble(host: &mut dyn ServerHost, level: LevelRef, dim: &str, mut m: Machine) {
    collect(host, level, &mut m);
    let all = places(&m.plan);
    part_states(host, level, &all, None);
    match &mut m.body {
        Body::Reactor(b) => b.disassembled(host, level, &m.plan),
        Body::Turbine(b) => b.disassembled(host, level, &m.plan),
        Body::Exchanger(_) => {}
    }
    let mut c = m.save();
    nbt::put(&mut c, "box", Tag::IntArray(Vec::new()));
    let mut stored = Compound::new();
    nbt::put(&mut stored, "machine", Tag::Compound(c.clone()));
    merge(host, level, m.plan.core, stored);
    world(dim, |w| {
        w.ports.retain(|p, _| !m.plan.contains(*p));
        w.lost.push((m.plan.family, m.plan.min, m.plan.max, c));
        if w.lost.len() > 64 {
            w.lost.remove(0);
        }
    });
}

/// Takes what went through the ports since the last tick.
fn collect(host: &mut dyn ServerHost, level: LevelRef, m: &mut Machine) {
    match &mut m.body {
        Body::Reactor(b) => b.collect(host, level, &m.plan),
        Body::Turbine(b) => b.collect(host, level, &m.plan),
        Body::Exchanger(b) => b.collect(host, level, &m.plan),
    }
}

/// One part's mail, read and cleared.
pub fn take_mail(host: &mut dyn ServerHost, level: LevelRef, p: Pos, keys: &[&str]) -> Option<Vec<i64>> {
    let c = data(&*host, level, p)?;
    let got: Vec<i64> = keys.iter().map(|k| nbt::long(&c, k)).collect();
    if got.iter().all(|n| *n == 0) {
        return None;
    }
    let mut none = Compound::new();
    for k in keys {
        nbt::put(&mut none, k, Tag::Long(0));
    }
    merge(host, level, p, none);
    Some(got)
}
pub fn take_fluid_mail(host: &mut dyn ServerHost, level: LevelRef, p: Pos, tank: &mut Tank, all: &[crate::sim::Transition]) {
    let fluid = data(&*host, level, p).and_then(|c| nbt::string(&c, "mailFluid")).unwrap_or_default();
    if let Some(got) = take_mail(host, level, p, &["mailIn", "mailOut"]) {
        if got[0] > 0 {
            tank.fill(all, &fluid, got[0], 0, false);
        }
        tank.amount_out = (tank.amount_out - got[1]).max(0);
    }
}

fn loaded(host: &dyn Host, level: LevelRef, min: Pos, max: Pos) -> bool {
    let mut x = min[0] >> 4;
    while x <= max[0] >> 4 {
        let mut z = min[2] >> 4;
        while z <= max[2] >> 4 {
            if !level.is_loaded(host, [x << 4, min[1], z << 4]) {
                return false;
            }
            z += 1;
        }
        x += 1;
    }
    true
}

// ---- The tick

pub fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    let dim = dim(&*host, level);
    let (mut seeds, ticks) = world(&dim, |w| {
        w.ticks += 1;
        let mut s: Vec<Pos> = w.dirty.drain().collect();
        if w.ticks % 20 == 0 {
            s.extend(w.waiting.drain());
        }
        (s, w.ticks)
    });
    seeds.sort_unstable();
    seeds.dedup();
    if !seeds.is_empty() {
        examine(host, level, &dim, &seeds);
    }
    let cores: Vec<Pos> = world(&dim, |w| w.machines.keys().copied().collect());
    for core in cores {
        let Some(mut m) = world(&dim, |w| w.machines.remove(&core)) else { continue };
        if !level.is_loaded(&*host, core) {
            // Saved with its chunk; found again when that loads.
            world(&dim, |w| w.ports.retain(|p, _| !m.plan.contains(*p)));
            continue;
        }
        if loaded(&*host, level, m.plan.min, m.plan.max) {
            collect(host, level, &mut m);
            match &mut m.body {
                Body::Reactor(b) => b.tick(host, level, &dim, &m.plan),
                Body::Turbine(b) => b.tick(host, level, &dim, &m.plan, ticks),
                Body::Exchanger(b) => b.tick(host, level, &dim, &m.plan),
            }
            if ticks % 2 == 0 {
                store(host, level, &m);
            }
            share(&dim, &m);
        }
        world(&dim, |w| w.machines.insert(core, m));
    }
}

fn examine(host: &mut dyn ServerHost, level: LevelRef, dim: &str, seeds: &[Pos]) {
    let mut done: HashSet<Pos> = HashSet::new();
    let near = |p: Pos| std::iter::once(p).chain((0..6).map(move |i| relative(p, i)));
    // Assembled machines first: still whole?
    let touched: Vec<Pos> = world(dim, |w| w.machines.iter().filter(|(_, m)| seeds.iter().any(|s| m.plan.contains(*s))).map(|(c, _)| *c).collect());
    for core in touched {
        let Some(m) = world(dim, |w| w.machines.remove(&core)) else { continue };
        if !loaded(&*host, level, m.plan.min, m.plan.max) {
            world(dim, |w| {
                w.waiting.extend(seeds.iter().filter(|s| m.plan.contains(**s)));
                w.machines.insert(core, m);
            });
            continue;
        }
        let family = m.plan.family;
        let (min, max) = (m.plan.min, m.plan.max);
        let others = world(dim, |w| w.machines.values().filter(|o| o.plan.family == family).map(|o| (o.plan.min, o.plan.max)).collect::<Vec<_>>());
        // From any part still there, keeping to the box it had.
        let start = places(&m.plan).into_iter().find(|(p, k)| level.block_state(&*host, *p).and_then(part) == Some((family, *k))).map(|s| s.0);
        let found = start.map(|s| flood(&*host, level, family, s, Some((min, max)), &others));
        let plan = match found {
            Some(Search::Found(f)) => check(&*host, level, family, &f).ok().filter(|p| p.min == min && p.max == max),
            _ => None,
        };
        disassembled_or(host, level, dim, m, plan);
    }
    let boxed = |p: Pos, dim: &str| world(dim, |w| w.machines.values().any(|m| m.plan.contains(p)));
    for seed in seeds {
        for p in near(*seed) {
            let Some(state) = level.block_state(&*host, p) else {
                world(dim, |w| w.waiting.insert(*seed));
                continue;
            };
            let Some((family, _)) = part(state) else { continue };
            if done.contains(&p) || boxed(p, dim) {
                continue;
            }
            let others = world(dim, |w| w.machines.values().filter(|o| o.plan.family == family).map(|o| (o.plan.min, o.plan.max)).collect::<Vec<_>>());
            match flood(&*host, level, family, p, None, &others) {
                Search::NotLoaded => {
                    // A saved machine may be whole within what is loaded.
                    if saved_box(&*host, level, p).is_none() || !assemble_saved(host, level, dim, family, p) {
                        world(dim, |w| w.waiting.insert(p));
                    }
                }
                Search::Found(mut f) => {
                    // Machines that touch were each whole when saved: those first, then what is left.
                    let mut cores: Vec<Pos> = f.iter().filter(|(_, k)| **k == core_kind(family)).map(|(p, _)| *p).collect();
                    cores.sort_unstable();
                    let mut waits = false;
                    let mut some = false;
                    for c in cores {
                        if let Some(b) = saved_box(&*host, level, c)
                            && !boxed(c, dim)
                        {
                            waits |= !loaded(&*host, level, b.0, b.1);
                            some |= assemble_saved(host, level, dim, family, c);
                        }
                    }
                    if waits {
                        world(dim, |w| w.waiting.insert(p));
                    }
                    if some {
                        if boxed(p, dim) {
                            continue;
                        }
                        let others = world(dim, |w| w.machines.values().filter(|o| o.plan.family == family).map(|o| (o.plan.min, o.plan.max)).collect::<Vec<_>>());
                        match flood(&*host, level, family, p, None, &others) {
                            Search::Found(rest) => f = rest,
                            Search::NotLoaded => continue,
                        }
                    }
                    done.extend(f.keys());
                    match check(&*host, level, family, &f) {
                        Ok(plan) => assemble(host, level, dim, plan),
                        Err(_) if !waits => {
                            // Parts that were whole when saved and are not now.
                            let all: Vec<_> = f.iter().map(|(p, k)| (*p, *k)).collect();
                            part_states(host, level, &all, None);
                        }
                        Err(_) => {}
                    }
                }
            }
        }
    }
}

/// The box of the machine a part saved.
fn saved_box(host: &dyn Host, level: LevelRef, p: Pos) -> Option<(Pos, Pos)> {
    match data(host, level, p).and_then(|c| nbt::compound(&c, "machine").and_then(|m| nbt::get(m, "box").cloned())) {
        Some(Tag::IntArray(b)) if b.len() == 6 => Some(([b[0], b[1], b[2]], [b[3], b[4], b[5]])),
        _ => None,
    }
}

/// Assembles the machine `p` saved, if it is still whole.
fn assemble_saved(host: &mut dyn ServerHost, level: LevelRef, dim: &str, family: Family, p: Pos) -> bool {
    let Some(b) = saved_box(&*host, level, p).filter(|b| loaded(&*host, level, b.0, b.1)) else { return false };
    let others = world(dim, |w| w.machines.values().filter(|o| o.plan.family == family).map(|o| (o.plan.min, o.plan.max)).collect::<Vec<_>>());
    if let Search::Found(f) = flood(&*host, level, family, p, Some(b), &others)
        && let Ok(plan) = check(&*host, level, family, &f)
        && (plan.min, plan.max) == b
    {
        assemble(host, level, dim, plan);
        return true;
    }
    false
}

/// Upstream's re-assembly keeps the controller; here the machine is rebuilt from what it saves.
fn disassembled_or(host: &mut dyn ServerHost, level: LevelRef, dim: &str, mut m: Machine, plan: Option<Plan>) {
    let Some(plan) = plan else {
        disassemble(host, level, dim, m);
        return;
    };
    collect(host, level, &mut m);
    let mut c = m.save();
    nbt::put(&mut c, "box", Tag::IntArray(Vec::new()));
    world(dim, |w| w.lost.push((plan.family, plan.min, plan.max, c)));
    assemble(host, level, dim, plan);
}

// ---- Parts in the world

/// Whether a `kind`'s connected texture joins to the block beside it.
fn joins(own: (Family, Kind), mine: BlockState, other: BlockState) -> Option<bool> {
    let theirs = part(other);
    Some(match own.1 {
        Kind::Glass => mine.block() == other.block(),
        Kind::Manifold => theirs.is_some_and(|t| t.0 == Family::Reactor && (t.1 == Kind::Manifold || (!t.1.interior() && t.1 != Kind::Glass))),
        Kind::Condenser | Kind::Evaporator => mine.block() == other.block() || theirs == Some((Family::Exchanger, Kind::FluidPort)),
        _ => return None,
    })
}
const JOIN: [&str; 6] = ["bottom_connected", "top_connected", "north_connected", "south_connected", "west_connected", "east_connected"];

/// Which of a channel's six sides join.
pub fn sides(host: &dyn Host, level: LevelRef, p: Pos) -> [bool; 6] {
    let Some(state) = level.block_state(host, p) else { return [false; 6] };
    let Some(own) = part(state) else { return [false; 6] };
    std::array::from_fn(|i| level.block_state(host, relative(p, i)).is_some_and(|o| joins(own, state, o) == Some(true)))
}

pub struct PartBlock;

/// Why a click on a part does nothing else: it opens the menu of an assembled part that has one, turns a port with a
/// wrench, or says what is wrong.
fn clicked(host: HostSide, state: BlockState, click: &BlockClick<'_>) -> Option<InteractionResult> {
    let (family, kind) = part(state)?;
    if click.hand != Hand::Main {
        return None;
    }
    let shared: &dyn Host = match &host {
        HostSide::Server(h) => &**h,
        HostSide::Client(h) => &**h,
    };
    let ported = matches!(kind, Kind::AccessPort | Kind::CoolantPort | Kind::FluidPort);
    if ported && click.stack.is_some_and(|s| is_wrench(shared, s)) {
        let HostSide::Server(host) = host else { return Some(InteractionResult::Success) };
        let level = host.player(click.player)?.level(host)?;
        let inlet = inlet(&*host, state);
        crate::ports::set_direction(host, level, click.pos, !inlet);
        return Some(InteractionResult::SuccessServer);
    }
    let assembled = prop(shared, state, "assembled").as_deref() == Some("true");
    let menu = matches!(
        (family, kind),
        (_, Kind::Terminal) | (_, Kind::FluidPort) | (Family::Reactor, Kind::AccessPort | Kind::CoolantPort | Kind::ControlRod | Kind::RedstonePort)
    );
    if assembled {
        if !menu {
            return None;
        }
        if let HostSide::Server(host) = host {
            let level = host.player(click.player)?.level(host)?;
            sync(host, level, click.pos);
            return open(HostSide::Server(host), click);
        }
        return Some(InteractionResult::Success);
    }
    // Only an empty hand asks what is wrong.
    let held = |host: &dyn Host, player: PlayerRef| host.living(player.entity()).is_some_and(|l| l.with_equipment(host, EquipmentSlot::MainHand, |s| s.count() > 0).unwrap_or(false));
    let host = match host {
        HostSide::Server(host) => host,
        HostSide::Client(host) => {
            let player = host.local_player()?;
            return (!held(&*host, player)).then_some(InteractionResult::Success);
        }
    };
    let player = host.player(click.player)?;
    if click.stack.is_some() || held(&*host, player) {
        return None;
    }
    let level = player.level(host)?;
    let inside = with_machine(&dim(&*host, level), click.pos, |_| ()).is_some();
    if !inside && let Some(t) = complaint(&*host, level, click.pos) {
        let _ = player.tell(host, t);
    }
    Some(InteractionResult::SuccessServer)
}

/// A port's direction, from its state.
pub fn inlet(host: &dyn Host, state: BlockState) -> bool {
    prop(host, state, "portdirection").map_or_else(|| prop(host, state, "port_direction").as_deref() != Some("false"), |d| d == "inlet")
}

#[mod_api::sunrise_part]
impl BlockPart for PartBlock {
    fn on_place(&self, level: &mut dyn LevelWriteHost, event: &mut OnPlaceEvent) {
        let Some(own) = part(event.state) else { return };
        let p = at(event.pos);
        if event.old_state.block() != event.state.block() {
            dirty(event.dimension.key().id(), p);
        }
        let mut props = Vec::new();
        for i in 0..6 {
            let other = level.block_state(relative(p, i));
            if let Some(o) = other.and_then(|o| joins(own, event.state, o)) {
                props.push((JOIN[i], if o { "true" } else { "false" }));
            }
        }
        if !props.is_empty() {
            let new = with(&level.block_states(), event.state, &props);
            if new != event.state {
                level.set_block(p, new, BlockUpdateFlags::from_bits_retain(2));
            }
        }
    }

    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let own = part(event.state)?;
        let o = joins(own, event.state, event.neighbour)?;
        let i = DIRS.iter().position(|d| *d == event.direction)?;
        event.state.with(&level.block_states(), JOIN[i], if o { "true" } else { "false" }).ok()
    }

    fn affect_neighbors_after_removal(&self, _: &dyn LevelHost, event: &mut AffectNeighborsAfterRemovalEvent<'_>) {
        dirty(event.dimension.key().id(), at(event.pos));
    }

    fn use_without_item(&self, host: HostSide, event: &mut UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        clicked(host, event.state, event.click)
    }

    fn use_item_on(&self, host: HostSide, event: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        event.click.stack?;
        clicked(host, event.state, event.click)
    }

    fn is_signal_source(&self, _: &dyn LevelHost, event: &mut IsSignalSourceEvent) {
        if part(event.state).is_some_and(|o| o.1 == Kind::RedstonePort) {
            event.source = true;
        }
    }

    fn block_signal(&self, level: &dyn LevelHost, event: &mut BlockSignalEvent) {
        if part(event.state).is_some_and(|o| o.1 == Kind::RedstonePort) {
            let facing = event.state.property(&level.block_states(), "facing").ok().flatten().map(str::to_owned);
            let face = DIRS.iter().position(|d| *d == event.face).map(|i| NAMES[i].to_owned());
            event.signal = if facing == face && crate::reactor::emitting(event.dimension.key().id(), at(event.pos)) { 15 } else { 0 };
        }
    }

    fn neighbor_changed(&self, level: &mut dyn LevelWriteHost, event: &mut NeighborChangedEvent) {
        let _ = level;
        if part(event.state).is_some_and(|o| o.1 == Kind::RedstonePort) {
            crate::reactor::look_at_power(event.dimension.key().id(), at(event.pos));
        }
    }
}

pub struct PartEntity;

#[mod_api::sunrise_part]
impl BlockPart for PartEntity {}

#[mod_api::sunrise_part]
impl BlockEntityPart for PartEntity {
    fn block_entity_on_load(&self, event: &mut BlockEntityOnLoadEvent<'_>) {
        let BlockEntitySideScope::Server(scope) = &mut event.subject else { return };
        let Some((pos, level)) = scope.with_view(|v| (v.position(), v.level())) else { return };
        let dim = dim(scope.host(), level);
        world(&dim, |w| {
            if !w.machines.values().any(|m| m.plan.contains(pos)) {
                w.dirty.insert(pos);
            }
        });
    }
    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        let mut c = event.entity.nbt().clone();
        c.remove(&"machine".into());
        Some(c)
    }
}
