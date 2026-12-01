//! The reactor, turbine and heat exchanger simulations (upstream's time-sliced reactor and modern turbine, with the
//! default configuration). No host: plain numbers, tested at the end of this file.

use std::sync::OnceLock;

/// Moderator properties of a block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moderator {
    pub absorption: f64,
    pub efficiency: f64,
    pub moderation: f64,
    pub conductivity: f64,
}
pub const EMPTY: Moderator = Moderator { absorption: 0.0, efficiency: 0.0, moderation: 1.0, conductivity: 0.0 };

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coil {
    pub efficiency: f64,
    pub extraction: f64,
    pub bonus: f64,
}

/// A liquid boiling to a gas, and back.
#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    pub liquids: Vec<String>,
    pub gases: Vec<String>,
    pub latent_heat: f64,
    pub boiling_point: f64,
    pub liquid_rfmkt: f64,
    pub gas_rfmkt: f64,
    pub turbine: f64,
}

// Upstream's Config (its floats are widened to doubles).
pub const FUEL_PER_INGOT: i64 = 1000;
const PASSIVE_OUTPUT: f64 = 0.5;
const PER_FUEL_ROD: i64 = 4000;
const FERTILITY_MINIMUM_DECAY: f64 = 0.1f32 as f64;
const FERTILITY_DECAY: f64 = 20.0;
const FERTILITY_INACTIVE: f64 = 200.0;
const CASING_RFMKT: f64 = 0.6;
const STACK_TO_COOLANT: f64 = 0.6;
const STACK_TO_AMBIENT: f64 = 0.001;
const BATTERY_PER_BLOCK: i64 = 100_000;
const PASSIVE_COOLING: f64 = 0.2f32 as f64;
const COOLANT_PER_ROD: i64 = 10_000;
const ROD_FE_PER_KELVIN: f64 = 10.0;
const REACTIVITY: f64 = 1.05f32 as f64;
const FISSION_EVENTS: f64 = 0.1f32 as f64;
const FE_PER_RADIATION: f64 = 10.0;
const FUEL_PER_RADIATION: f64 = 0.0007f32 as f64;
const IRRADIATION: f64 = 4.0;
const FUEL_ABSORPTION: f64 = 0.5;
const FUEL_MODERATION: f64 = 1.5;
const RAD_INTENSITY: (f64, f64, f64) = (0.95f32 as f64, 1.2f32 as f64, 1.0);
const RAD_PENALTY: (f64, f64) = (15.0, 2.5);
const ABSORPTION_SCALING: (f64, f64, f64) = (0.95f32 as f64, 1.0, 2.2f32 as f64);
const RAYS: usize = 64;

/// `HeatBody`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Heat {
    pub infinite: bool,
    pub rf_per_kelvin: f64,
    pub temperature: f64,
}

impl Heat {
    pub fn absorb(&mut self, rf: f64) {
        if !self.infinite {
            self.temperature += rf / self.rf_per_kelvin;
        }
    }
    pub fn transfer(&mut self, other: &mut Heat, rfkt: f64) -> f64 {
        if self.infinite && other.infinite {
            return 0.0;
        }
        if !self.infinite && other.infinite {
            return -other.transfer(self, rfkt);
        }
        if self.infinite {
            let new = (other.temperature - self.temperature) * (-rfkt / other.rf_per_kelvin).exp() + self.temperature;
            let moved = (new - other.temperature) * other.rf_per_kelvin;
            other.temperature = new;
            return moved;
        }
        let target = self.rf_per_kelvin * (self.temperature - other.temperature) / (self.rf_per_kelvin + other.rf_per_kelvin) + other.temperature;
        let decay = (-(rfkt * (self.rf_per_kelvin + other.rf_per_kelvin) / (self.rf_per_kelvin * other.rf_per_kelvin))).exp();
        let this_new = (self.temperature - target) * decay + target;
        let other_new = (other.temperature - target) * decay + target;
        let moved = (other_new - other.temperature) * other.rf_per_kelvin;
        self.temperature = this_new;
        other.temperature = other_new;
        moved
    }
}

// ---- Fluids

/// `FluidTransitionTank`: one side in, the other out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tank {
    /// Takes gas and gives liquid.
    pub condenser: bool,
    /// Only fluids a turbine runs on.
    pub turbine: bool,
    pub capacity: i64,
    pub transition: Option<Transition>,
    pub fluid_in: String,
    pub amount_in: i64,
    pub fluid_out: String,
    pub amount_out: i64,
    pub transitioned: i64,
}

impl Tank {
    fn sides<'a>(&self, t: &'a Transition) -> (&'a [String], &'a [String]) {
        if self.condenser { (&t.gases, &t.liquids) } else { (&t.liquids, &t.gases) }
    }
    fn select<'a>(&self, all: &'a [Transition], fluid: &str) -> Option<&'a Transition> {
        all.iter().rev().find(|t| self.sides(t).0.iter().any(|f| f == fluid)).filter(|t| !self.turbine || t.turbine != 0.0)
    }
    /// Takes up to `amount` of `fluid`: how much went. `taken` is what other ports have promised this tick.
    pub fn fill(&mut self, all: &[Transition], fluid: &str, amount: i64, taken: i64, simulate: bool) -> i64 {
        let known = match &self.transition {
            Some(t) if fluid == self.fluid_in || self.sides(t).0.iter().any(|f| f == fluid) => Some(t.clone()),
            Some(_) if self.amount_in != 0 || self.amount_out != 0 || taken != 0 => return 0,
            _ => self.select(all, fluid).cloned(),
        };
        let Some(t) = known else { return 0 };
        let n = amount.min(self.capacity - self.amount_in - taken).max(0);
        if !simulate && n > 0 {
            self.fluid_in = fluid.to_owned();
            if self.transition.as_ref() != Some(&t) {
                self.fluid_out = self.sides(&t).1[0].clone();
                self.transition = Some(t);
            }
            self.amount_in += n;
        }
        n
    }
    /// Whether `fluid` is what comes out.
    pub fn gives(&self, fluid: &str) -> bool {
        self.transition.as_ref().is_some_and(|t| fluid == self.fluid_out || self.sides(t).1.iter().any(|f| f == fluid))
    }
    /// Restores the fluids named in a save.
    pub fn restore(&mut self, all: &[Transition], fluid_in: &str, amount_in: i64, fluid_out: &str, amount_out: i64) {
        let Some(t) = self.select(all, fluid_in).cloned() else { return };
        let outs = self.sides(&t).1;
        self.fluid_out = outs.iter().find(|f| *f == fluid_out).unwrap_or(&outs[0]).clone();
        self.fluid_in = fluid_in.to_owned();
        self.amount_in = amount_in;
        self.amount_out = amount_out;
        self.transition = Some(t);
    }
    /// Boils or condenses against `body`.
    pub fn transfer(&mut self, body: &mut Heat, mut rfkt: f64) -> f64 {
        let Some(t) = &self.transition else {
            self.transitioned = 0;
            return 0.0;
        };
        rfkt *= if self.condenser { t.gas_rfmkt } else { t.liquid_rfmkt };
        rfkt *= (self.amount_in as f64 / self.capacity as f64).max(0.01);
        let new = (body.temperature - t.boiling_point) * (-rfkt / body.rf_per_kelvin).exp() + t.boiling_point;
        let rf = self.absorb((new - body.temperature) * body.rf_per_kelvin);
        body.absorb(rf);
        -rf
    }
    fn absorb(&mut self, rf: f64) -> f64 {
        let Some(t) = &self.transition else { return 0.0 };
        if (rf > 0.0 && !self.condenser) || (rf < 0.0 && self.condenser) {
            // The reactor's tank forgets its rate; the exchanger's keeps its last, as upstream's two classes do.
            return 0.0;
        }
        let wanted = (rf.abs() / t.latent_heat) as i64;
        let n = wanted.min(self.amount_in.min(self.capacity - self.amount_out));
        self.transitioned = n;
        self.amount_in -= n;
        self.amount_out += n;
        let moved = n as f64 * t.latent_heat;
        if self.condenser { moved } else { -moved }
    }
    /// The turbine's.
    pub fn flow(&mut self, amount: i64, vent_excess: bool) -> i64 {
        let mut most = self.amount_in;
        if !vent_excess {
            most = most.min(self.capacity - self.amount_out);
        }
        let n = most.min(amount);
        self.transitioned = n;
        self.amount_in -= n;
        self.amount_out += n;
        if vent_excess {
            self.amount_out = self.amount_out.min(self.capacity);
        }
        n
    }
}

// ---- The reactor

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cell {
    Rod,
    Manifold,
    Block(Moderator),
}

struct RayStep {
    offset: [i32; 3],
    length: f64,
}

fn rays() -> &'static [Vec<RayStep>] {
    static ALL: OnceLock<Vec<Vec<RayStep>>> = OnceLock::new();
    ALL.get_or_init(|| {
        let phi = std::f64::consts::PI * (3.0 - 5f64.sqrt());
        (0..RAYS)
            .map(|i| {
                let y = 1.0 - i as f64 * 2.0 / (RAYS as f64 - 1.0);
                let radius = (1.0 - y * y).sqrt();
                let theta = phi * i as f64;
                ray(normal([theta.cos() * radius, y, theta.sin() * radius]))
            })
            .collect()
    })
}
fn length(v: [f64; 3]) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}
fn normal(v: [f64; 3]) -> [f64; 3] {
    let l = length(v);
    v.map(|x| x / l)
}
fn ray(unit: [f64; 3]) -> Vec<RayStep> {
    let most = unit.iter().fold(0f64, |a, x| a.max(x.abs()));
    let start = length(unit.map(|x| x / most * 0.5));
    let d = unit.map(|x| x * (IRRADIATION + start));
    let total = length(d);
    let mut planes = d.map(|x| x.abs() / x * 0.5);
    let mut from = [0f64; 3];
    let mut done = 0.0;
    let mut steps = Vec::new();
    let mut first = true;
    loop {
        // The next block face the ray crosses. An axis it never moves along has no crossing (upstream's NaN).
        let mut best = (0usize, f64::INFINITY, [0f64; 3]);
        for i in 0..3 {
            let at = d.map(|x| x * (planes[i] / d[i]));
            let l = at.iter().map(|x| x * x).sum::<f64>();
            if l < best.1 {
                best = (i, l, at);
            }
        }
        let (axis, _, to) = best;
        planes[axis] += planes[axis].signum();
        let segment = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        let block: [i32; 3] = std::array::from_fn(|k| (segment[k] * 0.5 + 0.5 + from[k]).floor() as i32);
        let mut l = length(segment);
        let last = done + l >= total;
        l = l.min(total - done);
        if !first && l != 0.0 {
            steps.push(RayStep { offset: block, length: l });
        }
        first = false;
        done += l;
        if last {
            return steps;
        }
        from = to;
    }
}

pub struct Reactor {
    pub size: [i32; 3],
    cells: Vec<Cell>,
    /// Control rods: x, z, insertion.
    pub rods: Vec<(i32, i32, f64)>,
    rod_at: Vec<Option<usize>>,
    default: Moderator,
    /// What the coolant in the tank moderates as.
    coolant: Option<Moderator>,
    pub fuel_heat: Heat,
    pub stack_heat: Heat,
    ambient: Heat,
    /// Passive reactors: stored, capacity, generated.
    pub battery: Option<(i64, i64, i64)>,
    pub tank: Option<Tank>,
    pub capacity: i64,
    pub fuel: i64,
    pub waste: i64,
    pub partial: f64,
    pub burned: f64,
    pub raw_fertility: f64,
    fuel_to_casing: f64,
    fuel_to_manifold: f64,
    stack_to_coolant: f64,
    casing_to_ambient: f64,
    level: i32,
    rod: i32,
    offset: i32,
    order: Vec<usize>,
}

const AMBIENT: f64 = 293.15;

impl Reactor {
    /// `cells` is x, then y, then z; rods are columns. A passive reactor has no coolant ports.
    pub fn new(size: [i32; 3], mut cells: Vec<Cell>, rods: &[(i32, i32)], default: Moderator, passive: bool, shuffle: u64) -> Reactor {
        let [x, y, z] = size;
        let at = |i: i32, j: i32, k: i32| ((i * y + j) * z + k) as usize;
        let mut columns = rods.to_vec();
        columns.sort_unstable();
        let rods: Vec<_> = columns.iter().map(|r| (r.0, r.1, 0.0)).collect();
        let mut rod_at = vec![None; (x * z) as usize];
        for (n, r) in rods.iter().enumerate() {
            rod_at[(r.0 * z + r.1) as usize] = Some(n);
            for j in 0..y {
                cells[at(r.0, j, r.1)] = Cell::Rod;
            }
        }
        let count = rods.len() as i64;
        let manifolds = cells.iter().filter(|c| **c == Cell::Manifold).count() as i64;
        let volume = i64::from(x) * i64::from(y) * i64::from(z);
        let outer = i64::from(x + 2) * i64::from(y + 2) * i64::from(z + 2);
        let mut casing = 0.0;
        let mut manifold_area = 0.0;
        for (rx, rz, _) in &rods {
            for j in 0..y {
                for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, nz) = (rx + dx, rz + dz);
                    if nx < 0 || nx >= x || nz < 0 || nz >= z {
                        casing += CASING_RFMKT;
                        continue;
                    }
                    match cells[at(nx, j, nz)] {
                        Cell::Rod => {}
                        Cell::Manifold => manifold_area += 1.0,
                        Cell::Block(m) => casing += m.conductivity,
                    }
                }
            }
        }
        let mut coolant_area = f64::from(2 * (x * y + x * z + z * y));
        for i in 0..x {
            for j in 0..y {
                for k in 0..z {
                    if cells[at(i, j, k)] != Cell::Manifold {
                        continue;
                    }
                    for d in [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]] {
                        let (a, b, c) = (i + d[0], j + d[1], k + d[2]);
                        if a < 0 || a >= x || b < 0 || b >= y || c < 0 || c >= z {
                            coolant_area -= 1.0;
                        } else if cells[at(a, b, c)] != Cell::Manifold {
                            coolant_area += 1.0;
                        }
                    }
                }
            }
        }
        let mut stack_to_coolant = coolant_area * STACK_TO_COOLANT;
        if passive {
            stack_to_coolant *= PASSIVE_COOLING;
        }
        let mut order: Vec<usize> = (0..rods.len()).collect();
        let mut s = shuffle | 1;
        for i in (1..order.len()).rev() {
            s = s.wrapping_mul(0x5DEE_CE66D).wrapping_add(11);
            order.swap(i, (s >> 17) as usize % (i + 1));
        }
        let warm = |rf: f64| Heat { infinite: false, rf_per_kelvin: rf, temperature: AMBIENT };
        Reactor {
            size,
            rod_at,
            default,
            coolant: None,
            fuel_heat: warm((count * i64::from(y)) as f64 * ROD_FE_PER_KELVIN),
            stack_heat: warm(volume as f64 * ROD_FE_PER_KELVIN),
            ambient: Heat { infinite: true, rf_per_kelvin: 0.0, temperature: AMBIENT },
            battery: passive.then_some((0, (outer - volume) * BATTERY_PER_BLOCK, 0)),
            tank: (!passive).then(|| Tank { capacity: (count * i64::from(y) + manifolds) * COOLANT_PER_ROD, ..Tank::default() }),
            capacity: PER_FUEL_ROD * count * i64::from(y),
            fuel: 0,
            waste: 0,
            partial: 0.0,
            burned: 0.0,
            raw_fertility: 1.0,
            fuel_to_casing: casing,
            fuel_to_manifold: manifold_area,
            stack_to_coolant,
            casing_to_ambient: f64::from(2 * ((x + 2) * (y + 2) + (x + 2) * (z + 2) + (z + 2) * (y + 2))) * STACK_TO_AMBIENT,
            level: -1,
            rod: -1,
            offset: 0,
            order,
            cells,
            rods,
        }
    }

    /// The coolant's moderator (its fluid's block), or none.
    pub fn set_coolant(&mut self, m: Option<Moderator>) {
        self.coolant = m;
    }
    pub fn set_insertion(&mut self, x: i32, z: i32, insertion: f64) {
        if let Some(r) = self.rods.iter_mut().find(|r| r.0 == x && r.1 == z) {
            r.2 = insertion;
        }
    }
    pub fn stored(&self) -> i64 {
        self.fuel + self.waste
    }
    pub fn insert_fuel(&mut self, amount: i64) -> i64 {
        let n = amount.min(self.capacity - self.stored()).max(0);
        self.fuel += n;
        n
    }
    pub fn insert_waste(&mut self, amount: i64) -> i64 {
        let n = amount.min(self.capacity - self.stored()).max(0);
        self.waste += n;
        n
    }
    pub fn fertility(&self) -> f64 {
        if self.raw_fertility <= 1.0 { 1.0 } else { self.raw_fertility.log10() + 1.0 }
    }
    /// What fills the manifolds (and, in an active reactor, what the rods heat).
    fn manifold(&self) -> Moderator {
        let Some(tank) = &self.tank else { return self.default };
        let Some(c) = self.coolant.filter(|_| tank.capacity != 0) else { return self.default };
        let (full, empty) = (tank.amount_in as f64, (tank.capacity - tank.amount_in) as f64);
        let mix = |a: f64, b: f64| (a * empty + b * full) / tank.capacity as f64;
        Moderator {
            absorption: mix(self.default.absorption, c.absorption),
            efficiency: mix(self.default.efficiency, c.efficiency),
            moderation: mix(self.default.moderation, c.moderation),
            conductivity: mix(self.default.conductivity, c.conductivity),
        }
    }
    fn burn(&mut self, amount: f64) {
        if !amount.is_finite() || amount == 0.0 {
            self.burned = 0.0;
            return;
        }
        let mut doing = (self.partial + amount).min(self.fuel as f64);
        self.burned = doing - self.partial;
        if doing >= 1.0 {
            let n = doing as i64;
            self.fuel -= n;
            self.waste += n;
            doing -= n as f64;
        }
        self.partial = doing;
    }

    pub fn tick(&mut self, active: bool) {
        let mut to_burn = 0.0;
        if active {
            to_burn = self.radiate();
        } else {
            self.burn(0.0);
        }
        let decay = FERTILITY_DECAY * if active { 1.0 } else { FERTILITY_INACTIVE };
        self.raw_fertility = (self.raw_fertility - FERTILITY_MINIMUM_DECAY.max(self.raw_fertility / decay)).max(0.0);
        let rfkt = self.fuel_to_casing + self.fuel_to_manifold * self.manifold().conductivity;
        self.fuel_heat.transfer(&mut self.stack_heat, rfkt);
        if let Some((stored, capacity, generated)) = &mut self.battery {
            let new = (self.stack_heat.temperature - AMBIENT) * (-self.stack_to_coolant / self.stack_heat.rf_per_kelvin).exp() + AMBIENT;
            let moved = (new - self.stack_heat.temperature) * self.stack_heat.rf_per_kelvin;
            *generated = (-moved * PASSIVE_OUTPUT) as i64;
            *stored = (*stored + *generated).min(*capacity);
            self.stack_heat.temperature = new;
        }
        if let Some(tank) = &mut self.tank {
            tank.transitioned = 0;
            tank.transfer(&mut self.stack_heat, self.stack_to_coolant);
        }
        self.stack_heat.transfer(&mut self.ambient, self.casing_to_ambient);
        if active {
            self.burn(to_burn);
        }
    }

    fn radiate(&mut self) -> f64 {
        if self.fuel <= 0 || self.rods.is_empty() {
            return 0.0;
        }
        let [x, y, z] = self.size;
        let count = self.rods.len() as i32;
        self.level += 1;
        if self.level >= y {
            self.offset = (self.offset + 1) % count;
            self.rod = -1;
        }
        self.level %= y;
        self.rod = (self.rod + 1) % count;
        let rod = self.rods[self.order[((self.rod + self.offset) % count) as usize]];
        let t = self.fuel_heat.temperature - 273.15;
        let penalty = (-RAD_PENALTY.0 * (-0.001 * RAD_PENALTY.1 * t).exp()).exp();
        let base = self.fuel + self.waste / 100;
        let raw = base as f64 * FISSION_EVENTS;
        let scaled = (raw.powf(REACTIVITY) / f64::from(count)).powf(REACTIVITY) * f64::from(count);
        let hardness0 = (0.2f32 as f64 + 0.8 * penalty).min(1.0);
        let raw_intensity = 1.0 - RAD_INTENSITY.0 * (-10.0 * RAD_INTENSITY.2 * (-0.001f32 as f64 * RAD_INTENSITY.1 * t).exp()).exp();
        let absorption_coefficient = 1.0 - ABSORPTION_SCALING.0 * (-10.0 * ABSORPTION_SCALING.1 * (-0.001 * ABSORPTION_SCALING.2 * t).exp()).exp();
        let modifier = (100.0 - rod.2) / 100.0;
        let intensity0 = scaled * modifier * raw_intensity;
        let usage = FUEL_PER_RADIATION * raw * modifier / self.fertility();
        let mut fuel_rf = FE_PER_RADIATION * intensity0;
        let mut fuel_rad = 0.0;
        let mut case_rf = 0.0;
        let manifold = self.manifold();
        for steps in rays() {
            let mut hardness = hardness0;
            let mut intensity = intensity0 / RAYS as f64;
            for s in steps {
                let (cx, cy, cz) = (rod.0 + s.offset[0], self.level + s.offset[1], rod.1 + s.offset[2]);
                if cx < 0 || cx >= x || cy < 0 || cy >= y || cz < 0 || cz >= z {
                    break;
                }
                let m = match self.cells[((cx * y + cy) * z + cz) as usize] {
                    Cell::Block(m) => m,
                    Cell::Manifold => manifold,
                    Cell::Rod => {
                        let insertion = self.rod_at[(cx * z + cz) as usize].map_or(0.0, |n| self.rods[n].2) * 0.001;
                        let scaled = absorption_coefficient * (1.0 - hardness) * FUEL_ABSORPTION * s.length;
                        let bonus = (1.0 - scaled) * insertion * 0.5;
                        let cut = scaled * insertion * 0.5;
                        let absorbed = (scaled + bonus) * intensity;
                        let fertility = (scaled - cut) * intensity;
                        let moderation = FUEL_MODERATION + (FUEL_MODERATION * insertion + insertion);
                        intensity = (intensity - absorbed).max(0.0);
                        hardness /= (moderation - 1.0) * s.length + 1.0;
                        fuel_rf += absorbed * FE_PER_RADIATION;
                        fuel_rad += fertility;
                        continue;
                    }
                };
                let absorbed = intensity * m.absorption * (1.0 - hardness) * s.length;
                intensity = (intensity - absorbed).max(0.0);
                hardness /= (m.moderation - 1.0) * s.length + 1.0;
                case_rf += m.efficiency * absorbed * FE_PER_RADIATION;
            }
        }
        if !fuel_rad.is_nan() {
            self.raw_fertility += fuel_rad * (PER_FUEL_ROD as f64 / (self.stored() as f64).max(1.0));
        }
        if !fuel_rf.is_nan() {
            self.fuel_heat.absorb(fuel_rf);
        }
        if !case_rf.is_nan() {
            self.stack_heat.absorb(case_rf);
        }
        usage
    }
}

// ---- The turbine

#[derive(Clone, Debug)]
pub struct Turbine {
    size: [i64; 3],
    pub active: bool,
    coils: i64,
    efficiency: f64,
    drag: f64,
    exponent: f64,
    capacity_per_rpm: f64,
    /// -1 until a rotor sets it.
    pub flow: i64,
    pub flow_limit: i64,
    shafts: i64,
    axial_mass: f64,
    mass: f64,
    linear: f64,
    /// 0 overflow, 1 all, 2 closed.
    pub vent: i32,
    pub coil_engaged: bool,
    pub energy: f64,
    pub tank: Tank,
    pub stored: i64,
    pub battery: i64,
    pub generated: f64,
    pub blade_efficiency: f64,
}

const FLOW_PER_BLOCK: i64 = 5000;
const TURBINE_TANK: i64 = 10_000;
const FLUID_PER_BLADE_KM: f64 = 20.0;
const SHAFT_MASS: f64 = 100.0;
const BLADE_MASS: f64 = 100.0;
const FRICTION: f64 = 0.0005;
const AERODYNAMIC: f64 = 0.0005;
const COIL_DRAG: f64 = 10.0;
const BATTERY_PER_COIL: i64 = 300_000;
const GRID: f64 = 30.0;
const PEAKS: f64 = 2.0;

impl Default for Turbine {
    fn default() -> Turbine {
        Turbine {
            size: [0; 3],
            active: false,
            coils: 0,
            efficiency: 0.0,
            drag: 0.0,
            exponent: 0.0,
            capacity_per_rpm: 0.0,
            flow: -1,
            flow_limit: 0,
            shafts: 0,
            axial_mass: 0.0,
            mass: 0.0,
            linear: 0.0,
            vent: 0,
            coil_engaged: true,
            energy: 0.0,
            tank: Tank { condenser: true, turbine: true, ..Tank::default() },
            stored: 0,
            battery: 0,
            generated: 0.0,
            blade_efficiency: 0.0,
        }
    }
}

impl Turbine {
    /// The inside (y along the shaft), each shaft's blades, and the coils by how far from the shaft they are.
    pub fn build(&mut self, size: [i64; 3], rotor: &[[i32; 4]], coils: &[(i32, Coil)]) {
        self.size = size;
        self.flow_limit = (size[0] * size[2] - 1) * FLOW_PER_BLOCK;
        self.shafts = rotor.len() as i64;
        let sum = |n: i32| i64::from(n) * (i64::from(n) + 1) / 2;
        self.linear = rotor.iter().flatten().map(|n| sum(*n)).sum::<i64>() as f64;
        let blades = rotor.iter().flatten().sum::<i32>();
        self.capacity_per_rpm = self.linear * FLUID_PER_BLADE_KM / 1000.0 * 2.0 * std::f64::consts::PI;
        self.axial_mass = self.shafts as f64 * SHAFT_MASS + self.linear * BLADE_MASS;
        self.mass = f64::from(blades) * BLADE_MASS + self.shafts as f64 * SHAFT_MASS;
        if self.flow == -1 {
            self.set_flow((self.capacity_per_rpm * 1800.0) as i64);
        }
        self.coils = coils.len() as i64;
        (self.efficiency, self.drag, self.exponent) = (0.0, 0.0, 0.0);
        for (distance, c) in coils {
            let layer = if *distance < 1 { 1.0 } else { 2.0 / f64::from(distance + 1) };
            self.efficiency += c.efficiency;
            self.exponent += c.bonus;
            self.drag += c.extraction * layer;
        }
        self.drag *= COIL_DRAG;
        self.battery = (self.coils + 1) * BATTERY_PER_COIL;
        if self.coils > 0 {
            let n = self.coils as f64;
            self.efficiency /= n;
            self.exponent = (self.exponent / n).max(1.0);
            self.drag /= n;
        }
        self.tank.capacity = (size[0] * size[1] * size[2] - (self.shafts + self.coils)) * TURBINE_TANK;
    }
    pub fn set_flow(&mut self, flow: i64) {
        self.flow = flow.max(0).min(self.flow_limit);
    }
    pub fn rpm(&self) -> f64 {
        if self.axial_mass == 0.0 { 0.0 } else { self.energy / self.axial_mass }
    }
    pub fn tick(&mut self) {
        let rpm = self.rpm();
        if self.active {
            let flow = self.tank.flow(self.flow, self.vent != 2) as f64;
            let capacity = self.capacity_per_rpm * rpm.max(100.0);
            let mut effective = flow;
            if flow > capacity {
                effective = capacity + (flow - capacity) * (capacity / flow);
            }
            self.blade_efficiency = if flow != 0.0 { effective / flow } else { 0.0 };
            if effective > 0.0
                && let Some(t) = &self.tank.transition
            {
                self.energy += t.latent_heat * effective * t.turbine;
            }
        } else {
            self.tank.flow(0, self.vent != 2);
            self.blade_efficiency = 0.0;
        }
        if self.vent == 1 {
            self.tank.amount_out = 0;
        }
        self.generated = 0.0;
        if self.coil_engaged {
            let torque = rpm * self.drag * self.coils as f64;
            let mut made = torque.powf(self.exponent) * self.efficiency;
            let peak = GRID * 60.0;
            made *= if rpm < peak / 2f64.powf(PEAKS - 0.5) {
                0.5
            } else if rpm > peak {
                let over = rpm - peak;
                (1.0 - over * over / (8.0 * GRID * peak)).max(0.0)
            } else {
                let log = -2.0 * (rpm / peak).log2() + 1.0;
                -0.25 * (log * std::f64::consts::PI).cos() + 0.75
            };
            self.generated = made;
            if made > 1.0 {
                self.stored += (made as i64).min(self.battery - self.stored);
            }
            self.energy -= torque;
        }
        self.energy -= self.mass * (rpm * FRICTION).powi(2);
        self.energy -= self.linear * (rpm * AERODYNAMIC).powi(2);
        self.energy = self.energy.max(0.0);
    }
}

// ---- The heat exchanger

#[derive(Clone, Debug, Default)]
pub struct Exchanger {
    pub condenser: Tank,
    pub evaporator: Tank,
    pub ambient: Heat,
    pub air: Heat,
    pub condenser_heat: Heat,
    pub evaporator_heat: Heat,
    channels: (f64, f64),
    channel_rfkt: f64,
    condenser_air: f64,
    evaporator_air: f64,
    air_ambient: f64,
}

const CHANNEL_TANK: i64 = 10_000;
const CHANNEL_FE_PER_KELVIN: f64 = 1000.0;
const CHANNEL_FE_PER_AREA: f64 = 50.0;
const CHANNEL_INSIDE: f64 = 80.0;
const AIR_FE_PER_KELVIN: f64 = 10.0;
const AIR_FE_PER_AREA: f64 = 0.5;
const AMBIENT_FE_PER_AREA: f64 = 0.2f32 as f64;

/// What the exchanger's channels touch.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Contacts {
    pub condenser: i64,
    pub evaporator: i64,
    pub between: i64,
    pub condenser_air: i64,
    pub evaporator_air: i64,
}

impl Exchanger {
    pub fn build(&mut self, size: [i64; 3], c: Contacts, ultra_warm: bool) {
        let t = if ultra_warm { 423.15 } else { AMBIENT };
        let heat = |rf: f64| Heat { infinite: false, rf_per_kelvin: rf, temperature: t };
        self.ambient = Heat { infinite: true, rf_per_kelvin: 0.0, temperature: t };
        self.condenser_heat = heat(c.condenser as f64 * CHANNEL_FE_PER_KELVIN);
        self.evaporator_heat = heat(c.evaporator as f64 * CHANNEL_FE_PER_KELVIN);
        let [x, y, z] = size;
        self.air = heat((x * y * z - c.condenser - c.evaporator) as f64 * AIR_FE_PER_KELVIN);
        self.condenser.condenser = true;
        self.condenser.capacity = c.condenser * CHANNEL_TANK;
        self.evaporator.capacity = c.evaporator * CHANNEL_TANK;
        self.channels = (c.condenser as f64, c.evaporator as f64);
        self.channel_rfkt = c.between as f64 * CHANNEL_FE_PER_AREA;
        self.condenser_air = c.condenser_air as f64 * AIR_FE_PER_AREA;
        self.evaporator_air = c.evaporator_air as f64 * AIR_FE_PER_AREA;
        self.air_ambient = (2 * (x * y + x * z + y * z)) as f64 * AMBIENT_FE_PER_AREA;
    }
    pub fn tick(&mut self) {
        self.condenser.transfer(&mut self.condenser_heat, self.channels.0 * CHANNEL_INSIDE);
        self.condenser_heat.transfer(&mut self.air, self.condenser_air);
        self.condenser_heat.transfer(&mut self.evaporator_heat, self.channel_rfkt);
        self.evaporator_heat.transfer(&mut self.air, self.evaporator_air);
        self.evaporator.transfer(&mut self.evaporator_heat, self.channels.1 * CHANNEL_INSIDE);
        self.air.transfer(&mut self.ambient, self.air_ambient);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AIR: Moderator = Moderator { absorption: 0.1, efficiency: 0.25, moderation: 1.1, conductivity: 0.05 };
    const GRAPHITE: Moderator = Moderator { absorption: 0.1, efficiency: 0.5, moderation: 2.0, conductivity: 2.0 };

    fn water() -> Transition {
        Transition { liquids: vec!["minecraft:water".into()], gases: vec!["biggerreactors:steam".into()], latent_heat: 4.0, boiling_point: 373.15, liquid_rfmkt: 0.6, gas_rfmkt: 0.025, turbine: 2.5 }
    }

    #[test]
    fn rays_reach_four_blocks() {
        assert_eq!(rays().len(), 64);
        for r in rays() {
            let sum: f64 = r.iter().map(|s| s.length).sum();
            assert!((3.999..4.4).contains(&sum), "{sum}");
            assert!(r.iter().all(|s| s.offset != [0, 0, 0] && s.offset.iter().all(|o| o.abs() <= 5)));
        }
        // Straight up and down.
        assert_eq!(rays()[0].iter().map(|s| s.offset).collect::<Vec<_>>(), [[0, 1, 0], [0, 2, 0], [0, 3, 0], [0, 4, 0]]);
    }

    #[test]
    fn heat_meets_in_the_middle() {
        let mut a = Heat { infinite: false, rf_per_kelvin: 10.0, temperature: 400.0 };
        let mut b = Heat { infinite: false, rf_per_kelvin: 30.0, temperature: 300.0 };
        a.transfer(&mut b, 1e9);
        assert!((a.temperature - 325.0).abs() < 1e-6 && (b.temperature - 325.0).abs() < 1e-6);
    }

    fn passive(m: Moderator) -> Reactor {
        let mut r = Reactor::new([3, 3, 3], vec![Cell::Block(m); 27], &[(1, 1)], AIR, true, 1);
        r.insert_fuel(12_000);
        r
    }

    #[test]
    fn a_passive_reactor_makes_power_and_waste() {
        let mut r = passive(GRAPHITE);
        assert_eq!((r.capacity, r.battery.unwrap().1), (12_000, 98 * 100_000));
        for _ in 0..2000 {
            r.tick(true);
        }
        let b = r.battery.unwrap();
        assert!(b.2 > 0 && b.0 > 0 && r.fuel_heat.temperature > 293.15);
        assert_eq!(r.fuel + r.waste, 12_000);
        // Rods all the way in stop it.
        let mut stopped = passive(GRAPHITE);
        stopped.set_insertion(1, 1, 100.0);
        for _ in 0..200 {
            stopped.tick(true);
        }
        assert_eq!(stopped.battery.unwrap().0, 0);
        // Graphite beats air.
        let mut air = passive(AIR);
        for _ in 0..2000 {
            air.tick(true);
        }
        assert!(air.battery.unwrap().2 < b.2);
    }

    #[test]
    fn an_active_reactor_boils_its_water() {
        let mut r = Reactor::new([3, 3, 3], vec![Cell::Block(GRAPHITE); 27], &[(1, 1)], AIR, false, 1);
        r.insert_fuel(12_000);
        let t = [water()];
        let tank = r.tank.as_mut().unwrap();
        assert_eq!(tank.fill(&t, "minecraft:lava", 1000, 0, false), 0);
        assert_eq!(tank.fill(&t, "minecraft:water", 100_000, 0, false), 30_000);
        assert!(tank.gives("biggerreactors:steam") && !tank.gives("minecraft:water"));
        for _ in 0..2000 {
            r.tick(true);
        }
        let tank = r.tank.as_ref().unwrap();
        assert!(tank.amount_out > 0);
        assert_eq!(tank.amount_in + tank.amount_out, 30_000);
        assert!(r.battery.is_none());
    }

    #[test]
    fn a_turbine_spins_up() {
        let mut t = Turbine::default();
        let coil = Coil { efficiency: 0.33, extraction: 0.1, bonus: 1.0 };
        t.build([5, 6, 5], &[[2; 4], [2; 4], [2; 4], [2; 4], [0; 4], [0; 4]], &[(1, coil); 16]);
        assert_eq!(t.flow_limit, 24 * 5000);
        assert_eq!(t.battery, 17 * 300_000);
        // Blade metres: 4 shafts of 4 arms of (1 + 2).
        assert_eq!(t.linear, 48.0);
        assert_eq!(t.flow, (48.0 * 20.0 / 1000.0 * 2.0 * std::f64::consts::PI * 1800.0) as i64);
        t.active = true;
        let all = [water()];
        for _ in 0..3000 {
            t.tank.fill(&all, "biggerreactors:steam", 4000, 0, false);
            t.tick();
        }
        assert!(t.rpm() > 100.0 && t.stored > 0 && t.tank.fluid_out == "minecraft:water");
    }

    #[test]
    fn an_exchanger_moves_heat() {
        let mut e = Exchanger::default();
        e.build([5, 3, 5], Contacts { condenser: 6, evaporator: 6, between: 6, condenser_air: 18, evaporator_air: 18 }, false);
        let all = [water()];
        e.condenser.fill(&all, "biggerreactors:steam", 10_000, 0, false);
        e.evaporator.fill(&all, "minecraft:water", 10_000, 0, false);
        for _ in 0..1000 {
            e.tick();
        }
        assert!(e.condenser.amount_out > 0);
        assert_eq!(e.condenser.amount_in + e.condenser.amount_out, 10_000);
        assert!(e.evaporator_heat.temperature > 293.15);
    }

    // What upstream's own classes (the 0.6.0-beta.10.5 jar, run by themselves) answer for the same machines.

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-6 * b.abs().max(1.0)
    }

    #[test]
    fn the_reactor_matches_upstream() {
        let m = |a, e, n, c| Moderator { absorption: a, efficiency: e, moderation: n, conductivity: c };
        type Row = (u32, i64, i64, f64, f64, f64, f64, i64, i64);
        let cases: [(i32, i32, Moderator, i64, f64, &[Row]); 2] = [
            (3, 3, m(0.1, 0.5, 2.0, 2.0), 12_000, 0.0, &[
                (1, 12000, 0, 700.369181665, 345.648132564, 2.540705635, 0.839999982566, 172, 172),
                (100, 11967, 33, 2537.250316068, 2164.788659378, 1.931408397, 0.432726076469, 6140, 497011),
                (3000, 10661, 1339, 2443.0524379, 2089.747295784, 1.799805024, 0.415619566024, 5894, 9800000),
            ]),
            (5, 4, m(0.55, 0.85, 1.5, 3.0), 9000, 30.0, &[
                (1, 9000, 0, 401.003167041, 307.151911289, 2.396643926, 0.440999990847, 110, 110),
                (100, 8988, 12, 1322.780574206, 1180.941501792, 3.549407932, 0.123805517292, 6980, 452738),
                (3000, 8614, 386, 1413.805714732, 1278.219214305, 3.34736134, 0.12595969401, 7745, 19400000),
            ]),
        ];
        for (n, h, moderator, fuel, insertion, rows) in cases {
            let mid = n / 2;
            let mut r = Reactor::new([n, h, n], vec![Cell::Block(moderator); (n * h * n) as usize], &[(mid, mid)], AIR, true, 1);
            r.insert_fuel(fuel);
            r.set_insertion(mid, mid, insertion);
            for t in 1..=3000 {
                r.tick(true);
                if let Some(w) = rows.iter().find(|w| w.0 == t) {
                    let b = r.battery.unwrap();
                    assert_eq!((r.fuel, r.waste, b.2, b.0), (w.1, w.2, w.7, w.8), "tick {t}");
                    assert!(near(r.fuel_heat.temperature, w.3) && near(r.stack_heat.temperature, w.4), "tick {t}");
                    assert!(near(r.fertility(), w.5) && near(r.burned, w.6), "tick {t}");
                }
            }
        }
        // Actively cooled, with a manifold.
        let mut cells = vec![Cell::Block(GRAPHITE); 27];
        for j in 0..3 {
            cells[j * 3 + 1] = Cell::Manifold;
        }
        let mut r = Reactor::new([3, 3, 3], cells, &[(1, 1)], AIR, false, 1);
        r.insert_fuel(12_000);
        r.set_coolant(Some(m(0.33, 0.5, 1.33, 0.1)));
        r.tank.as_mut().unwrap().fill(&[water()], "minecraft:water", 40_000, 0, false);
        assert_eq!(r.tank.as_ref().unwrap().capacity, 60_000);
        for t in 1..=3000 {
            r.tick(true);
            let want = match t {
                1 => (776.09795227, 339.050217022, 40_000),
                100 => (3744.267727551, 3576.674910931, 0),
                600 => (5922.852315323, 5866.199816057, 0),
                3000 => (7326.191934301, 7282.416542571, 0),
                _ => continue,
            };
            assert!(near(r.fuel_heat.temperature, want.0) && near(r.stack_heat.temperature, want.1), "tick {t}: {}", r.fuel_heat.temperature);
            assert_eq!(r.tank.as_ref().unwrap().amount_in, want.2);
        }
    }

    #[test]
    fn the_turbine_matches_upstream() {
        let mut t = Turbine::default();
        let iron = Coil { efficiency: 0.33, extraction: 0.1, bonus: 1.0 };
        let ludicrite = Coil { efficiency: 1.15, extraction: 0.35, bonus: 1.02 };
        let mut coils = vec![(1, iron); 8];
        coils.extend([(2, ludicrite); 6]);
        t.build([5, 6, 5], &[[2; 4], [2; 4], [2; 4], [2; 4], [0; 4], [0; 4]], &coils);
        t.active = true;
        assert_eq!((t.flow, t.flow_limit, t.battery, t.tank.capacity), (10857, 120_000, 4_500_000, 1_300_000));
        for i in 1..=4000 {
            t.tank.fill(&[water()], "biggerreactors:steam", 9000, 0, false);
            t.tick();
            let want = match i {
                1 => (2.159158665, 0, 0, 0.12954952, 9000),
                200 => (940.953171993, 15016, 628_031, 0.858389966, 1_300_000),
                1000 => (3502.146367974, 0, 4_070_864, 1.0, 1_300_000),
                4000 => (3542.242057901, 0, 4_070_864, 1.0, 1_300_000),
                _ => continue,
            };
            assert!(near(t.rpm(), want.0) && near(t.blade_efficiency, want.3), "tick {i}: {}", t.rpm());
            assert_eq!((t.generated as i64, t.stored, t.tank.amount_out), (want.1, want.2, want.4), "tick {i}");
        }
    }

    #[test]
    fn the_exchanger_matches_upstream() {
        let mut e = Exchanger::default();
        e.build([5, 3, 5], Contacts { condenser: 6, evaporator: 6, between: 6, condenser_air: 18, evaporator_air: 18 }, false);
        e.condenser.fill(&[water()], "biggerreactors:steam", 50_000, 0, false);
        e.evaporator.fill(&[water()], "minecraft:water", 50_000, 0, false);
        for i in 1..=3000 {
            e.tick();
            let want = match i {
                1 => (293.276166172, 293.156296475, 293.151876362, 49_801),
                100 => (298.594299787, 297.764942812, 295.106444238, 34_078),
                3000 => (294.990297615, 294.989019608, 293.973997621, 0),
                _ => continue,
            };
            assert!(near(e.condenser_heat.temperature, want.0) && near(e.evaporator_heat.temperature, want.1) && near(e.air.temperature, want.2), "tick {i}");
            assert_eq!((e.condenser.amount_in, e.evaporator.amount_out), (want.3, 0), "tick {i}");
        }
    }
}
