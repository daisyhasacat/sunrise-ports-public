//! The screens, drawn from what the block entity is sent while its menu is open (`view`), and their buttons.

use std::sync::{Arc, Mutex};

use mod_api::client::widgets::{EditKey, TextEdit};
use mod_api::*;

use crate::multi::{self, with_machine};
use crate::util::*;
use crate::{net, nbt, ports, reactor, reprocessor};

const MENUS: [&str; 10] = [
    reprocessor::BLOCK,
    "biggerreactors:reactor_terminal",
    "biggerreactors:reactor_control_rod",
    "biggerreactors:reactor_access_port",
    "biggerreactors:reactor_coolant_port",
    "biggerreactors:reactor_redstone_port",
    "biggerreactors:turbine_terminal",
    "biggerreactors:turbine_fluid_port",
    "biggerreactors:heat_exchanger_terminal",
    "biggerreactors:heat_exchanger_fluid_port",
];

struct Menus;

pub fn register(r: &mut dyn Registrar) {
    for menu in MENUS {
        r.menu_part(menu, Menus);
        if let Err(e) = r.register_menu_screen(menu, Arc::new(create)) {
            eprintln!("biggerreactors: {menu}: {e}");
        }
    }
}

// Buttons: what they ask of the server.
const ACTIVE: i32 = 1;
const EJECT: i32 = 3;
const DIRECTION: i32 = 5;
const FUEL_MODE: i32 = 7;
const PUSH: i32 = 9;
const DUMP: i32 = 10;
const COILS: i32 = 11;
const VENT: i32 = 13;
/// Control rods: 8 steps, then 8 for all rods.
const ROD: i32 = 20;
const ROD_STEPS: [f64; 8] = [1.0, 10.0, 50.0, 100.0, -1.0, -10.0, -50.0, -100.0];
const FLOW: i32 = 40;
const FLOW_STEPS: [i64; 8] = [10, 100, 500, 1000, -10, -100, -500, -1000];

#[mod_api::sunrise_part]
impl MenuPart for Menus {
    fn menu_slot_rules(&self, host: &dyn Host, event: &mut MenuSlotRulesEvent<'_>) {
        if event.container == MenuContainer::Main && event.menu == reprocessor::BLOCK {
            event.may_place = reprocessor::lookup(event.menu, event.slot, host, event.stack);
        }
    }

    fn menu_button_valid(&self, _: &dyn Host, event: &mut MenuButtonValidEvent<'_>) -> Flow {
        if event.block.is_some() && (1..=47).contains(&event.id) { Flow::Cancel } else { Flow::Continue }
    }

    fn menu_button(&self, event: &mut MenuButtonEvent<'_>) {
        let (Some(p), id) = (event.context.pos, event.context.id) else { return };
        let Some(level) = event.subject.with_view(|v| v.level()) else { return };
        let host = event.subject.host();
        press(host, level, p, id);
    }
}

fn press(host: &mut dyn ServerHost, level: LevelRef, p: Pos, id: i32) {
    let d = dim(&*host, level);
    let on = |first: i32| id == first + 1;
    match id {
        1 | 2 => {
            with_machine(&d, p, |m| {
                if let Some(b) = m.reactor() {
                    b.active = on(ACTIVE);
                } else if let Some(b) = m.turbine() {
                    b.sim.active = on(ACTIVE);
                }
            });
        }
        3 | 4 => {
            with_machine(&d, p, |m| m.reactor().map(|b| b.auto_eject = on(EJECT)));
        }
        5 | 6 => ports::set_direction(host, level, p, !on(DIRECTION)),
        7 | 8 => {
            let mut c = Compound::new();
            nbt::put(&mut c, "fuelMode", Tag::Byte(i8::from(on(FUEL_MODE))));
            merge(host, level, p, c);
            sync(host, level, p);
        }
        PUSH => {
            let fuel = data(&*host, level, p).is_some_and(|c| nbt::flag(&c, "fuelMode"));
            multi::with_taken(host, level, p, |host, m| {
                let plan = m.plan.clone();
                if let Some(b) = m.reactor() {
                    b.push(host, level, &plan, p, fuel);
                }
            });
        }
        DUMP => {
            with_machine(&d, p, |m| {
                if let Some(t) = m.reactor().and_then(|b| b.sim.tank.as_mut()) {
                    (t.amount_in, t.amount_out) = (0, 0);
                }
                if let Some(b) = m.exchanger() {
                    let t = if b.ports[0].contains(&p) { &mut b.sim.condenser } else { &mut b.sim.evaporator };
                    (t.amount_in, t.amount_out) = (0, 0);
                }
            });
        }
        11 | 12 => {
            with_machine(&d, p, |m| m.turbine().map(|b| b.sim.coil_engaged = on(COILS)));
        }
        VENT..=15 => {
            with_machine(&d, p, |m| m.turbine().map(|b| b.sim.vent = id - VENT));
        }
        20..=35 => {
            let delta = ROD_STEPS[((id - ROD) % 8) as usize];
            let to = (reactor::rod(&*host, level, p) + delta).clamp(0.0, 100.0);
            multi::with_taken(host, level, p, |host, m| {
                let plan = m.plan.clone();
                let Some(b) = m.reactor() else { return };
                if id >= ROD + 8 {
                    b.set_all_rods(host, level, &plan, to);
                } else {
                    reactor::set_rod(host, level, p, to);
                    b.update_rods(&*host, level, &plan);
                }
            });
            sync(host, level, p);
        }
        40..=47 => {
            with_machine(&d, p, |m| m.turbine().map(|b| b.sim.set_flow(b.sim.flow + FLOW_STEPS[(id - FLOW) as usize])));
        }
        _ => {}
    }
}

// ---- Screens

const TEXT: u32 = 0xff40_4040;

fn size(menu: &str, active_reactor: bool) -> [f32; 2] {
    match own(menu) {
        "reactor_terminal" if active_reactor => [198.0, 152.0],
        "reactor_terminal" | "turbine_terminal" => [176.0, 152.0],
        "reactor_control_rod" => [136.0, 126.0],
        "reactor_access_port" => [142.0, 72.0],
        "reactor_coolant_port" => [142.0, 56.0],
        "reactor_redstone_port" => [200.0, 178.0],
        "turbine_fluid_port" => [142.0, 40.0],
        "heat_exchanger_terminal" => [144.0, 144.0],
        "heat_exchanger_fluid_port" => [176.0, 72.0],
        _ => [176.0, 175.0],
    }
}

/// What the open screen keeps on the client.
#[derive(Default)]
struct Open {
    fields: Vec<TextEdit>,
    focus: Option<usize>,
    /// The redstone port's choices, until they are applied: setting, pulse or signal, mode.
    tab: i32,
    trigger: bool,
    mode: i32,
    filled: bool,
    frames: i32,
    menu: String,
}
static OPEN: Mutex<Option<Open>> = Mutex::new(None);
fn state<R>(f: impl FnOnce(&mut Open) -> R) -> R {
    f(OPEN.lock().unwrap().get_or_insert_default())
}

fn entity(host: &dyn ClientHost, p: Pos) -> Option<(Compound, BlockState)> {
    let level = host.local_player()?.level(host)?;
    let c = host.block_entity(level, p)?.data(host).unwrap_or_default();
    Some((c, level.block_state(host, p)?))
}

fn create(host: &dyn ClientHost, context: MenuScreenOpen<'_>) -> Option<MenuScreen> {
    let menu = *MENUS.iter().find(|m| **m == context.menu)?;
    let pos = context.pos;
    let data = pos.and_then(|p| entity(host, p)).map(|e| e.0).unwrap_or_default();
    let boiling = nbt::flag(&data, "boils");
    state(|s| {
        *s = Open { menu: menu.to_owned(), tab: -1, ..Open::default() };
        let count = match own(menu) {
            "reactor_control_rod" => 1,
            "reactor_redstone_port" => 2,
            _ => 0,
        };
        s.fields = (0..count).map(|_| TextEdit::new(16)).collect();
    });
    let [width, height] = size(menu, boiling);
    let machine = menu == reprocessor::BLOCK;
    let layout = MenuScreenLayout {
        width,
        height,
        slots: if machine { vec![[44.0, 41.0], [116.0, 41.0]] } else { vec![[-9000.0, -9000.0]; context.backing_slots] }
            .into_iter()
            .map(|at| Some(ScreenSlot { position: at, ..ScreenSlot::default() }))
            .collect(),
        inventory_x: if machine { 8.0 } else { -9000.0 },
        inventory_y: if machine { 93.0 } else { -9000.0 },
        own_labels: true,
        own_background: true,
        ..MenuScreenLayout::default()
    };
    Some(
        MenuScreen::new(layout)
            .with_draw(move |host, frame, draw| {
                let mut ui = Ui::new(host, menu, pos, &frame, boiling);
                ui.draw = Some(draw);
                ui.run();
            })
            .with_tooltip(move |host, frame, _, lines| {
                let mut ui = Ui::new(host, menu, pos, &frame, boiling);
                ui.run();
                for l in std::mem::take(&mut ui.tips) {
                    for part in l.split('\n') {
                        lines.push((Text::literal(part), 0xffff_ffff));
                    }
                }
            })
            .with_click(move |host, frame, _| {
                let mut ui = Ui::new(host, menu, pos, &frame, boiling);
                ui.clicked = true;
                ui.run();
                if ui.pressed {
                    let _ = host.play_local_sound(&SoundPlay::ui("minecraft:ui.button.click").with_volume(0.25), 0);
                }
                ui.answer
            }),
    )
}

/// One pass over a screen's elements: drawing them, finding the pointer's tooltip, or answering a click.
struct Ui<'a> {
    host: &'a dyn ClientHost,
    menu: &'a str,
    pos: Option<Pos>,
    origin: [f32; 2],
    at: [f32; 2],
    slots: &'a [i32],
    boiling: bool,
    draw: Option<&'a mut dyn DrawContext>,
    tips: Vec<String>,
    clicked: bool,
    pressed: bool,
    answer: Option<i32>,
    nbt: Compound,
    view: Compound,
    block: Option<BlockState>,
}

const COMMON: &str = "biggerreactors:gui/common";
// `SelectorColors`.
const RED: f32 = 0.0;
const CYAN: f32 = 14.0;
const GREEN: f32 = 28.0;
const YELLOW: f32 = 42.0;
const BLUE: f32 = 56.0;
const DISABLED: f32 = 84.0;

impl<'a> Ui<'a> {
    fn new(host: &'a dyn ClientHost, menu: &'a str, pos: Option<Pos>, frame: &MenuScreenFrame<'a>, boiling: bool) -> Ui<'a> {
        let (nbt, block) = pos.and_then(|p| entity(host, p)).map_or((Compound::new(), None), |e| (e.0, Some(e.1)));
        let view = nbt::compound(&nbt, "view").cloned().unwrap_or_default();
        Ui {
            host,
            menu,
            pos,
            origin: frame.origin,
            at: frame.at,
            slots: frame.data,
            boiling,
            draw: None,
            tips: Vec::new(),
            clicked: false,
            pressed: false,
            answer: None,
            nbt,
            view,
            block,
        }
    }
    fn long(&self, key: &str) -> i64 {
        nbt::long(&self.view, key)
    }
    fn real(&self, key: &str) -> f64 {
        nbt::double(&self.view, key)
    }
    fn word(&self, key: &str) -> String {
        nbt::string(&self.view, key).unwrap_or_default()
    }
    fn tr(&self, key: &str) -> String {
        self.host.text_string(&Text::translate(format!("screen.biggerreactors.{key}"), Vec::new()))
    }
    fn over(&self, r: [f32; 4]) -> bool {
        self.at[0] >= r[0] && self.at[0] < r[0] + r[2] && self.at[1] >= r[1] && self.at[1] < r[1] + r[3]
    }
    fn blit(&mut self, tex: &str, at: [f32; 2], uv: [f32; 2], size: [f32; 2]) {
        let o = self.origin;
        if let Some(d) = &mut self.draw
            && size[0] > 0.0
            && size[1] > 0.0
        {
            d.sprite(tex, [uv[0], uv[1], size[0], size[1]], [o[0] + at[0], o[1] + at[1], size[0], size[1]], None);
        }
    }
    fn sheet(&self) -> String {
        match own(self.menu) {
            "reactor_terminal" if self.boiling => "biggerreactors:gui/reactor_terminal_active".into(),
            "reactor_terminal" => "biggerreactors:gui/reactor_terminal_passive".into(),
            m => format!("biggerreactors:gui/{m}"),
        }
    }
    fn own_blit(&mut self, at: [f32; 2], uv: [f32; 2], size: [f32; 2]) {
        let t = self.sheet();
        self.blit(&t, at, uv, size);
    }
    fn text(&mut self, s: &str, x: f32, y: f32) {
        let o = self.origin;
        if let Some(d) = &mut self.draw {
            d.text(s, [o[0] + x, o[1] + y], TEXT, false);
        }
    }
    fn label(&mut self, key: &str, x: f32, y: f32) {
        let s = self.tr(key);
        self.text(&s, x, y);
    }
    fn tip(&mut self, r: [f32; 4], s: impl Into<String>) {
        if self.draw.is_none() && !self.clicked && self.over(r) {
            let s = s.into();
            if !s.is_empty() {
                self.tips.push(s);
            }
        }
    }
    fn hint(&mut self, r: [f32; 4], key: &str) {
        let s = self.tr(key);
        self.tip(r, s);
    }
    fn hit(&mut self, r: [f32; 4]) -> bool {
        let hit = self.clicked && self.over(r);
        self.pressed |= hit;
        hit
    }
    /// `Biselector`: which side it stands at, its colours, whether it can be pressed. Answers a press.
    fn two(&mut self, x: f32, y: f32, right: bool, colors: [f32; 2], enabled: bool, tip: &str) -> bool {
        let r = [x, y, 31.0, 14.0];
        self.hint(r, tip);
        let v = if self.over(r) { 118.0 } else { 106.0 };
        self.blit(COMMON, [x, y], [0.0, if right { 78.0 } else { 64.0 }], [31.0, 14.0]);
        let u = if enabled { colors[usize::from(right)] } else { DISABLED };
        self.blit(COMMON, [x + if right { 16.0 } else { 1.0 }, y + 1.0], [u, v], [14.0, 12.0]);
        enabled && self.hit(r)
    }
    /// `Triselector`: the third that was pressed.
    fn three(&mut self, x: f32, y: f32, at: i32, colors: [f32; 3], enabled: bool, tip: &str) -> Option<i32> {
        let r = [x, y, 46.0, 14.0];
        self.hint(r, tip);
        let i = at.clamp(0, 2);
        let v = if self.over(r) { 118.0 } else { 106.0 };
        self.blit(COMMON, [x, y], [31.0, 64.0 + 14.0 * i as f32], [46.0, 14.0]);
        self.blit(COMMON, [x + 1.0 + 15.0 * i as f32, y + 1.0], [if enabled { colors[i as usize] } else { DISABLED }, v], [14.0, 12.0]);
        (enabled && self.hit(r)).then(|| (((self.at[0] - x) / 15.0) as i32).clamp(0, 2))
    }
    /// A button of the screen's own sheet, with another picture under the pointer.
    fn button(&mut self, r: [f32; 4], uv: [f32; 2], over: [f32; 2], tip: &str) -> bool {
        self.hint(r, tip);
        let at = if self.over(r) { over } else { uv };
        self.own_blit([r[0], r[1]], at, [r[2], r[3]]);
        self.hit(r)
    }
    /// `CommonButton`: the tick beside a text box.
    fn enter(&mut self, x: f32, y: f32, enabled: bool) -> bool {
        let r = [x, y, 17.0, 14.0];
        self.hint(r, "reactor_redstone_port.apply.tooltip");
        let v = if !enabled { 158.0 } else if self.over(r) { 144.0 } else { 130.0 };
        self.blit(COMMON, [x, y], [61.0, v], [17.0, 14.0]);
        enabled && self.hit(r)
    }
    fn battery(&mut self, x: f32, y: f32, stored: i64, capacity: i64) {
        if capacity > 0 {
            let n = (64 * stored / capacity) as f32;
            self.blit(COMMON, [x, y], [54.0, 0.0], [18.0, 64.0]);
            self.blit(COMMON, [x, y], [36.0, 0.0], [18.0, 64.0 - n]);
        }
        self.blit(COMMON, [x, y], [0.0, 0.0], [18.0, 64.0]);
        self.tip([x, y, 18.0, 64.0], format!("{}/{}", value(stored as f64, 1, "RF", false), value(capacity as f64, 1, "RF", false)));
    }
    fn fluid_column(&mut self, fluid: &str, x: f32, y: f32, rows: i32) {
        let o = self.origin;
        if let Some(d) = &mut self.draw
            && !fluid.is_empty()
            && fluid != "minecraft:empty"
        {
            for i in 0..rows {
                d.fluid(fluid, [o[0] + x, o[1] + y + 16.0 * i as f32], 16.0);
            }
        }
    }
    fn fluid_gauge(&mut self, x: f32, y: f32, stored: i64, capacity: i64, fluid: &str) {
        if capacity > 0 {
            let n = (64 * stored / capacity) as f32;
            self.fluid_column(fluid, x + 1.0, y, 4);
            self.blit(COMMON, [x, y], [18.0, 0.0], [18.0, 64.0 - n]);
            self.blit(COMMON, [x, y], [0.0, 0.0], [18.0, 64.0]);
        } else {
            self.blit(COMMON, [x, y], [72.0, 0.0], [18.0, 64.0]);
        }
        let name = match fluid {
            "" | "minecraft:empty" => self.host.text_string(&Text::translate("block.minecraft.air", Vec::new())),
            f => self.host.text_string(&Text::translate(format!("block.{}", f.replace(':', ".")), Vec::new())),
        };
        self.tip(
            [x, y, 18.0, 64.0],
            format!("{}/{} of {}", value(stored as f64 / 1000.0, 1, "B", true), value(capacity as f64 / 1000.0, 1, "B", true), name.to_lowercase()),
        );
    }
    /// A fluid behind one of the sheet's masks.
    fn masked(&mut self, x: f32, y: f32, uv: [f32; 2], fluid: &str) {
        self.fluid_column(fluid, x, y, 1);
        self.own_blit([x, y], uv, [16.0, 16.0]);
    }
    /// A gauge of the screen's own sheet: frame at 0, then empty, then full.
    fn gauge(&mut self, x: f32, y: f32, v: f32, part: f64, full: f32) {
        if part > 0.0 {
            let n = (64.0 * part) as i32 as f32;
            self.own_blit([x, y], [full, v], [18.0, 64.0]);
            self.own_blit([x, y], [18.0, v], [18.0, 64.0 - n]);
        }
        self.own_blit([x, y], [0.0, v], [18.0, 64.0]);
    }
    fn heat_gauge(&mut self, x: f32, y: f32, v: f32, heat: f64, full: f32) {
        self.gauge(x, y, v, heat / 2000.0, full);
        self.tip([x, y, 18.0, 64.0], format!("{heat:.1}/2000.0 K"));
    }
    /// `TextBox`: a click puts the cursor in it.
    fn text_box(&mut self, i: usize, x: f32, y: f32, enabled: bool) {
        let o = self.origin;
        self.blit(COMMON, [x, y], [0.0, 172.0], [3.0, 16.0]);
        for n in 0..=16 {
            self.blit(COMMON, [x + 3.0 + 6.0 * n as f32, y], [6.0, 172.0], [6.0, 16.0]);
        }
        self.blit(COMMON, [x + 6.0 + 96.0, y], [3.0, 172.0], [3.0, 16.0]);
        let (text, cursor, anchor, focus, frames) = state(|s| {
            s.frames += 1;
            let (a, b) = s.fields.get(i).map_or((0, 0), TextEdit::selected);
            (s.fields.get(i).map(|f| f.value.to_owned()).unwrap_or_default(), a, b, s.focus == Some(i), s.frames)
        });
        if let Some(d) = &mut self.draw {
            let width = |d: &dyn DrawContext, n: usize| d.text_width(&text.chars().take(n).collect::<String>());
            d.text(&text, [o[0] + x + 3.0, o[1] + y + 4.0], 0xffff_ffff, false);
            if focus {
                let (from, to) = (width(&**d, cursor), width(&**d, anchor));
                if cursor != anchor {
                    d.fill([o[0] + x + 3.0 + from, o[1] + y + 2.0, to - from, 12.0], 0x800_000ff);
                } else if frames / 30 % 2 == 0 {
                    d.fill([o[0] + x + 2.0 + from, o[1] + y + 3.0, 1.0, 10.0], 0xffff_ffff);
                }
            }
        }
        if self.clicked && enabled && self.over([x, y, 102.0, 16.0]) {
            state(|s| s.focus = Some(i));
        }
    }

    fn run(&mut self) {
        let [w, h] = size(self.menu, self.boiling);
        self.own_blit([0.0, 0.0], [0.0, 0.0], [w, h]);
        if self.clicked {
            state(|s| s.focus = None);
        }
        let title = match own(self.menu) {
            m @ ("reactor_terminal" | "turbine_terminal" | "heat_exchanger_terminal") => self.tr(m),
            m => self.host.text_string(&Text::translate(format!("block.biggerreactors.{m}"), Vec::new())),
        };
        let left = matches!(own(self.menu), "reactor_terminal" | "turbine_terminal");
        let width = self.draw.as_ref().map_or(0.0, |d| d.text_width(&title));
        self.text(&title, if left { 8.0 } else { ((w - width) / 2.0).floor() }, 6.0);
        match own(self.menu) {
            "reactor_terminal" => self.reactor(),
            "reactor_control_rod" => self.control_rod(),
            "reactor_access_port" => self.access_port(),
            "reactor_coolant_port" => self.coolant_port(),
            "reactor_redstone_port" => self.redstone_port(),
            "turbine_terminal" => self.turbine(),
            "turbine_fluid_port" => self.turbine_port(),
            "heat_exchanger_terminal" => self.exchanger(),
            "heat_exchanger_fluid_port" => self.exchanger_port(),
            _ => self.reprocessor(),
        }
    }

    fn inward(&self) -> bool {
        self.block.is_none_or(|b| multi::inlet(self.host, b))
    }
    fn direction(&mut self, y: f32, colors: [f32; 2], name: &str) {
        let inward = self.inward();
        if self.two(8.0, y, !inward, colors, true, &format!("{name}.direction_toggle.tooltip")) {
            self.answer = Some(DIRECTION + i32::from(inward));
        }
        self.label(&format!("{name}.direction_toggle.{}", if inward { "input" } else { "output" }), 42.0, y + 4.0);
    }

    fn reprocessor(&mut self) {
        let get = |i: usize| self.slots.get(i).copied().unwrap_or(0);
        let (work, total, energy, water) = (get(0), get(1), get(2), get(3));
        self.hint([8.0, 6.0, 16.0, 16.0], "cyanite_reprocessor.internal_battery.tooltip");
        self.battery(7.0, 25.0, i64::from(energy), 5000);
        self.fluid_gauge(151.0, 25.0, i64::from(water), 5000, "minecraft:water");
        if work > 0 && total > 0 {
            self.own_blit([75.0, 40.0], [24.0, 175.0], [(24 * work / total) as f32, 18.0]);
        }
        self.masked(152.0, 6.0, [48.0, 175.0], "minecraft:water");
        self.hint([152.0, 6.0, 16.0, 16.0], "cyanite_reprocessor.water_tank.tooltip");
    }

    fn reactor(&mut self) {
        let t = |k: &str| format!("reactor_terminal.{k}");
        let (heat, case) = (self.real("fuelHeat"), self.real("caseHeat"));
        let (usage, reactivity) = (self.real("usage"), self.real("reactivity"));
        let (fuel, waste, capacity) = (self.long("fuel"), self.long("waste"), self.long("capacity"));
        let output = self.long("output");
        let (active, eject) = (nbt::flag(&self.view, "active"), nbt::flag(&self.view, "eject"));
        self.hint([8.0, 19.0, 16.0, 16.0], &t("temperature.tooltip"));
        self.tip([26.0, 19.0, 53.0, 16.0], format!("{heat:.3} K"));
        self.hint([8.0, 57.0, 16.0, 16.0], &t("fuel_usage_rate.tooltip"));
        self.tip([26.0, 57.0, 53.0, 16.0], format!("{usage:.3} mB/t"));
        self.hint([8.0, 76.0, 16.0, 16.0], &t("reactivity_rate.tooltip"));
        self.tip([26.0, 76.0, 53.0, 16.0], format!("{:.1}%", reactivity * 100.0));
        self.hint([86.0, 6.0, 16.0, 16.0], &t("fuel_mix.tooltip"));
        self.hint([108.0, 6.0, 16.0, 16.0], &t("case_heat.tooltip"));
        self.hint([130.0, 6.0, 16.0, 16.0], &t("fuel_heat.tooltip"));
        if self.two(8.0, 98.0, active, [RED, GREEN], true, &t("activity_toggle.tooltip")) {
            self.answer = Some(ACTIVE + i32::from(!active));
        }
        if self.two(8.0, 114.0, eject, [RED, CYAN], true, &t("auto_eject_toggle.tooltip")) {
            self.answer = Some(EJECT + i32::from(!eject));
        }
        if capacity > 0 && fuel + waste > 0 {
            let (w, f) = ((64 * waste / capacity) as f32, (64 * fuel / capacity) as f32);
            self.own_blit([85.0, 25.0], [54.0, 152.0], [18.0, 64.0]);
            self.own_blit([85.0, 25.0], [36.0, 152.0], [18.0, 64.0 - w]);
            self.own_blit([85.0, 25.0], [18.0, 152.0], [18.0, 64.0 - (w + f)]);
        }
        self.own_blit([85.0, 25.0], [0.0, 152.0], [18.0, 64.0]);
        let b = |n: i64| Text::literal(value(n as f64 / 1000.0, 1, "B", true));
        let mix = self.host.text_string(&Text::translate(
            "screen.biggerreactors.reactor_terminal.fuel_mix_gauge.tooltip",
            vec![b(fuel + waste), b(capacity), b(fuel), b(waste)],
        ));
        self.tip([85.0, 25.0, 18.0, 64.0], mix);
        self.heat_gauge(107.0, 25.0, 152.0, case, 72.0);
        self.heat_gauge(129.0, 25.0, 152.0, heat, 72.0);
        self.text(&format!("{heat:.0} K"), 27.0, 23.0);
        self.text(&value(usage / 1000.0, 3, "B/t", true), 27.0, 61.0);
        self.text(&format!("{:.1}%", reactivity * 100.0), 27.0, 80.0);
        self.label(&t(&format!("activity_toggle.{}", if active { "online" } else { "offline" })), 42.0, 102.0);
        self.label(&t(&format!("auto_eject_toggle.{}", if eject { "enabled" } else { "disabled" })), 42.0, 118.0);
        if !self.boiling {
            self.hint([8.0, 38.0, 16.0, 16.0], &t("energy_generation_rate.tooltip"));
            self.tip([26.0, 38.0, 53.0, 16.0], format!("{:.3} RF/t", output as f64));
            self.hint([152.0, 6.0, 16.0, 16.0], &t("internal_battery.tooltip"));
            let (stored, most) = (self.long("energy"), self.long("energyCapacity"));
            self.battery(151.0, 25.0, stored, most);
            self.text(&value(output as f64, 1, "RF/t", false), 27.0, 42.0);
            return;
        }
        let (coolant, exhaust) = (self.word("tankIn"), self.word("tankOut"));
        let (have, out, most) = (self.long("tankInAmount"), self.long("tankOutAmount"), self.long("tankCapacity"));
        self.tip([26.0, 38.0, 53.0, 16.0], format!("{:.3} mB/t", output as f64));
        self.fluid_gauge(151.0, 25.0, have, most, &coolant);
        self.fluid_gauge(173.0, 25.0, out, most, &exhaust);
        if have > 0 {
            let n = if active { state(|s| { s.frames += 1; s.frames % 400 }) * 26 / 400 } else { 0 };
            if n > 0 {
                self.own_blit([173.0, 90.0], [108.0, 152.0], [18.0, 26.0]);
            }
            self.own_blit([173.0, 90.0], [90.0, 152.0], [18.0, 26.0 - n as f32]);
            self.masked(174.0, 116.0, [126.0, 152.0], &coolant);
        }
        self.masked(152.0, 6.0, [174.0, 152.0], &coolant);
        self.hint([152.0, 6.0, 16.0, 16.0], &t("coolant_intake_tank.tooltip"));
        self.masked(174.0, 6.0, [158.0, 152.0], &exhaust);
        self.hint([174.0, 6.0, 16.0, 16.0], &t("exhaust_tank.tooltip"));
        self.masked(8.0, 38.0, [142.0, 152.0], &exhaust);
        self.hint([8.0, 38.0, 16.0, 16.0], &t("exhaust_generation_rate.tooltip"));
        self.text(&value(output as f64 / 1000.0, 1, "B/t", false), 27.0, 42.0);
    }

    fn control_rod(&mut self) {
        let insertion = nbt::double(&self.nbt, "insertion");
        let name = nbt::string(&self.nbt, "name").unwrap_or_default();
        state(|s| {
            if !s.filled {
                s.filled = true;
                s.fields[0].set_value(&name);
            }
        });
        self.text_box(0, 6.0, 26.0, true);
        if self.enter(114.0, 27.0, true)
            && let Some(p) = self.pos
        {
            let name = state(|s| s.fields[0].value.to_owned());
            net::send_name(p, &name);
        }
        let m = self.host.modifiers();
        let step = match (m.shift(), m.control()) {
            (true, true) => 3,
            (false, true) => 2,
            (true, false) => 1,
            _ => 0,
        } + if m.alt() { 8 } else { 0 };
        if self.button([58.0, 82.0, 14.0, 15.0], [228.0, 0.0], [242.0, 0.0], "reactor_control_rod.retract_rod.tooltip") {
            self.answer = Some(ROD + 4 + step);
        }
        if self.button([58.0, 64.0, 14.0, 15.0], [228.0, 15.0], [242.0, 15.0], "reactor_control_rod.insert_rod.tooltip") {
            self.answer = Some(ROD + step);
        }
        self.fluid_column("biggerreactors:liquid_uranium", 37.0, 50.0, 4);
        self.own_blit([36.0, 50.0], [18.0, 126.0], [18.0, (64.0 * insertion / 100.0) as i32 as f32]);
        self.own_blit([36.0, 50.0], [0.0, 126.0], [18.0, 64.0]);
        self.tip([36.0, 50.0, 18.0, 64.0], format!("{insertion:.1}%"));
        self.label("reactor_control_rod.name", 8.0, 17.0);
        self.text(&format!("{insertion:.1}%"), 76.0, 77.0);
    }

    fn access_port(&mut self) {
        self.direction(18.0, [YELLOW, BLUE], "reactor_access_port");
        let (inward, fuel) = (self.inward(), nbt::flag(&self.nbt, "fuelMode"));
        if self.two(8.0, 34.0, fuel, [CYAN, YELLOW], !inward, "reactor_access_port.fuel_mode_toggle.tooltip") {
            self.answer = Some(FUEL_MODE + i32::from(!fuel));
        }
        if self.button([8.0, 50.0, 15.0, 15.0], [226.0, 0.0], [241.0, 0.0], "reactor_access_port.manual_eject.tooltip") {
            self.answer = Some(PUSH);
        }
        let what = match (inward, fuel) {
            (true, _) => "nope",
            (_, true) => "fuel",
            _ => "waste",
        };
        self.label(&format!("reactor_access_port.fuel_mode_toggle.{what}"), 42.0, 38.0);
        self.label("reactor_access_port.manual_eject", 26.0, 54.0);
    }

    fn coolant_port(&mut self) {
        self.direction(18.0, [CYAN, RED], "reactor_coolant_port");
        if self.button([8.0, 34.0, 15.0, 15.0], [226.0, 0.0], [241.0, 0.0], "reactor_coolant_port.manual_dump.tooltip") {
            self.answer = Some(DUMP);
        }
        self.label("reactor_coolant_port.manual_dump", 26.0, 38.0);
    }

    fn turbine_port(&mut self) {
        self.direction(18.0, [RED, BLUE], "turbine_fluid_port");
    }

    fn exchanger_port(&mut self) {
        self.direction(33.0, [RED, BLUE], "heat_exchanger_fluid_port");
        if self.button([8.0, 49.0, 15.0, 15.0], [226.0, 0.0], [241.0, 0.0], "heat_exchanger_fluid_port.manual_dump.tooltip") {
            self.answer = Some(DUMP);
        }
        let condenser = self.block.and_then(|b| prop(self.host, b, "condenser")).as_deref() == Some("true");
        self.label(&format!("heat_exchanger_fluid_port.channel_type.{}", if condenser { "condenser" } else { "evaporator" }), 8.0, 22.0);
        self.label("heat_exchanger_fluid_port.manual_dump", 26.0, 53.0);
    }

    fn redstone_port(&mut self) {
        const TABS: [&str; 9] = [
            "input_reactor_activity", "input_control_rod_insertion", "input_eject_waste", "output_fuel_temp", "output_casing_temp",
            "output_fuel_enrichment", "output_fuel_amount", "output_waste_amount", "output_output_stored",
        ];
        let t = |k: &str| format!("reactor_redstone_port.{k}");
        let saved = self.nbt.clone();
        let (tab, trigger, mode) = state(|s| {
            if !s.filled {
                s.filled = true;
                s.tab = nbt::num(&saved, "settingId").unwrap_or(0) as i32;
                s.trigger = nbt::flag(&saved, if s.tab < 3 { "triggerPulseOrSignal" } else { "triggerAboveOrBelow" });
                s.mode = nbt::num(&saved, "mode").unwrap_or(2) as i32;
                s.fields[0].set_value(&nbt::string(&saved, "mainBuffer").unwrap_or_default());
                s.fields[1].set_value(&nbt::string(&saved, "secondBuffer").unwrap_or_default());
            }
            (s.tab, s.trigger, s.mode)
        });
        for (i, name) in TABS.iter().enumerate() {
            let (x, y) = if i < 3 { (0.0, i as f32 * 25.0) } else { (175.0, (i - 3) as f32 * 25.0) };
            let r = [x, y, 25.0, 24.0];
            self.own_blit([x, y], [if tab == i as i32 { 231.0 } else { 206.0 }, i as f32 * 24.0], [25.0, 24.0]);
            self.hint(r, &t(&format!("{name}.tooltip")));
            if self.hit(r) {
                state(|s| s.tab = i as i32);
            }
        }
        let input = tab < 3;
        let signal = trigger;
        // Which of the boxes and the mode the setting uses.
        let (box_a, box_b, modes) = match tab {
            1 => (true, signal, !signal),
            3.. => (true, false, false),
            _ => (false, false, false),
        };
        state(|s| {
            if !box_a {
                s.fields[0].set_value("");
            }
            if !box_b {
                s.fields[1].set_value("");
            }
        });
        let kind = if input { "ps" } else { "ab" };
        if self.two(29.0, 42.0, trigger, [YELLOW, RED], true, &t(&format!("trigger_type_toggle.{kind}.tooltip"))) {
            state(|s| s.trigger = !trigger);
        }
        let what = match (input, trigger) {
            (true, false) => "on_pulse",
            (true, true) => "on_signal",
            (false, false) => "while_above",
            (false, true) => "while_below",
        };
        self.label(&t(&format!("trigger_type_toggle.{kind}.{what}")), 63.0, 45.0);
        if let Some(m) = self.three(29.0, 58.0, mode, [GREEN, RED, YELLOW], modes, &t("trigger_mode_toggle.tooltip")) {
            state(|s| s.mode = m);
        }
        self.text_box(0, 27.0, 91.0, box_a);
        self.text_box(1, 27.0, 122.0, box_b);
        self.enter(135.0, 92.0, box_a);
        self.enter(135.0, 123.0, box_b);
        let name = self.tr(&t(TABS[tab.clamp(0, 8) as usize]));
        self.own_blit([92.0, 20.0], [if input { 235.0 } else { 236.0 }, tab as f32 * 24.0 + 4.0], [16.0, 16.0]);
        self.tip([92.0, 20.0, 16.0, 16.0], name);
        if modes {
            let m = ["a", "b", "c"][mode.clamp(0, 2) as usize];
            self.label(&t(&format!("trigger_mode_toggle.mode_{m}")), 80.0, 62.0);
            self.label(&t(&format!("text_buffer_a.mode_{m}")), 29.0, 82.0);
        } else if tab == 1 {
            self.label(&t("input_control_rod_insertion.while_on"), 29.0, 82.0);
            self.label(&t("input_control_rod_insertion.while_off"), 29.0, 113.0);
        }
        if tab >= 3 {
            self.label(&t("text_buffer_a.trigger_at"), 29.0, 82.0);
            self.text(["\u{b0}C", "\u{b0}C", "%", "mB", "mB", "%"][(tab - 3).clamp(0, 5) as usize], 155.0, 96.0);
        }
        if self.button([156.0, 156.0, 15.0, 15.0], [226.0, 216.0], [241.0, 216.0], &t("apply_changes.tooltip"))
            && let Some(p) = self.pos
        {
            let (a, b) = state(|s| (s.fields[0].value.to_owned(), s.fields[1].value.to_owned()));
            net::send_redstone(p, tab, trigger, mode, &a, &b);
        }
    }

    fn turbine(&mut self) {
        let t = |k: &str| format!("turbine_terminal.{k}");
        let (rpm, output, flow, efficiency) = (self.real("rpm"), self.long("output"), self.long("flow"), self.real("efficiency"));
        let (active, coils, vent) = (nbt::flag(&self.view, "active"), nbt::flag(&self.view, "coils"), self.long("vent") as i32);
        self.hint([8.0, 19.0, 16.0, 16.0], &t("tachometer.tooltip"));
        self.tip([26.0, 19.0, 53.0, 16.0], format!("{rpm:.3} RPM"));
        self.hint([8.0, 38.0, 16.0, 16.0], &t("energy_generation_rate.tooltip"));
        self.tip([26.0, 38.0, 53.0, 16.0], format!("{:.3} RF/t", output as f64));
        self.hint([8.0, 57.0, 16.0, 16.0], &t("flow_rate_governor.tooltip"));
        self.tip([26.0, 57.0, 53.0, 16.0], format!("{flow} mB/t"));
        self.hint([8.0, 76.0, 16.0, 16.0], &t("rotor_efficiency.tooltip"));
        self.tip([26.0, 76.0, 53.0, 16.0], format!("{:.1}%", efficiency * 100.0));
        self.hint([86.0, 6.0, 16.0, 16.0], &t("tachometer.tooltip"));
        self.hint([152.0, 6.0, 16.0, 16.0], &t("internal_battery.tooltip"));
        if self.two(8.0, 98.0, active, [RED, GREEN], true, &t("activity_toggle.tooltip")) {
            self.answer = Some(ACTIVE + i32::from(!active));
        }
        if self.two(8.0, 114.0, coils, [RED, GREEN], true, &t("coil_engage_toggle.tooltip")) {
            self.answer = Some(COILS + i32::from(!coils));
        }
        if let Some(v) = self.three(8.0, 130.0, vent, [YELLOW, RED, GREEN], true, &t("vent_state_toggle.tooltip")) {
            self.answer = Some(VENT + v);
        }
        let m = self.host.modifiers();
        let step = match (m.shift(), m.control()) {
            (true, true) => 3,
            (false, true) => 2,
            (true, false) => 1,
            _ => 0,
        };
        for (y, v, first, name) in [(92.0, 0.0, 0, "increase"), (108.0, 15.0, 4, "decrease")] {
            let r = [153.0, y, 14.0, 15.0];
            let over = self.over(r);
            self.own_blit([153.0, y], [if over { 242.0 } else { 228.0 }, v], [14.0, 15.0]);
            let lit = |n: i32| Text::literal(n.to_string());
            let s = self.host.text_string(&Text::translate(format!("screen.biggerreactors.turbine_terminal.flow_rate_{name}.tooltip"), vec![lit(100), lit(500), lit(1000)]));
            self.tip(r, s);
            if self.hit(r) {
                self.answer = Some(FLOW + first + step);
            }
        }
        self.gauge(85.0, 25.0, 152.0, (rpm / 2200.0).min(1.0), 36.0);
        self.tip([85.0, 25.0, 18.0, 64.0], format!("{rpm:.1}/2200.0 RPM"));
        let (intake, exhaust) = (self.word("tankIn"), self.word("tankOut"));
        let (have, out, most) = (self.long("tankInAmount"), self.long("tankOutAmount"), self.long("tankCapacity"));
        self.fluid_gauge(107.0, 25.0, have, most, &intake);
        self.fluid_gauge(129.0, 25.0, out, most, &exhaust);
        let (stored, full) = (self.long("energy"), self.long("energyCapacity"));
        self.battery(151.0, 25.0, stored, full);
        self.masked(108.0, 6.0, [54.0, 152.0], &intake);
        self.hint([108.0, 6.0, 16.0, 16.0], &t("intake_tank.tooltip"));
        self.masked(130.0, 6.0, [70.0, 152.0], &exhaust);
        self.hint([130.0, 6.0, 16.0, 16.0], &t("exhaust_tank.tooltip"));
        self.text(&value(rpm, 1, "RPM", false), 27.0, 23.0);
        self.text(&value(output as f64, 1, "RF/t", false), 27.0, 42.0);
        self.text(&value(flow as f64 / 1000.0, 1, "B/t", true), 27.0, 61.0);
        self.text(&format!("{:.1}%", efficiency * 100.0), 27.0, 80.0);
        self.label(&t(&format!("activity_toggle.{}", if active { "online" } else { "offline" })), 42.0, 102.0);
        self.label(&t(&format!("coil_engage_toggle.{}", if coils { "engaged" } else { "disengaged" })), 42.0, 118.0);
        self.label(&t(&format!("vent_state_toggle.{}", ["overflow", "all", "closed"][vent.clamp(0, 2) as usize])), 58.0, 134.0);
    }

    fn exchanger(&mut self) {
        let t = |k: &str| format!("heat_exchanger_terminal.{k}");
        for (x, y, k) in [
            (9.0, 103.0, "temperature.condenser"), (9.0, 122.0, "temperature.evaporator"), (75.0, 103.0, "flow_rate.condenser"),
            (75.0, 122.0, "flow_rate.evaporator"), (9.0, 17.0, "intake_gauge.condenser"), (31.0, 17.0, "intake_gauge.evaporator"),
            (53.0, 17.0, "temperature.condenser"), (75.0, 17.0, "temperature.evaporator"), (97.0, 17.0, "exhaust_gauge.condenser"),
            (119.0, 17.0, "exhaust_gauge.evaporator"),
        ] {
            self.hint([x, y, 16.0, 16.0], &t(&format!("{k}.tooltip")));
        }
        for (i, side) in ["condenser", "evaporator"].into_iter().enumerate() {
            let x = 22.0 * i as f32;
            let k = |s: &str| format!("{side}{s}");
            let (a, b, most) = (self.long(&k("InAmount")), self.long(&k("OutAmount")), self.long(&k("Capacity")));
            let (fa, fb) = (self.word(&k("In")), self.word(&k("Out")));
            self.fluid_gauge(8.0 + x, 36.0, a, most, &fa);
            self.fluid_gauge(96.0 + x, 36.0, b, most, &fb);
            let (heat, flow) = (self.real(&k("Heat")), self.long(&k("Flow")));
            self.heat_gauge(52.0 + x, 36.0, 144.0, heat, 36.0);
            let y = 107.0 + 20.0 * i as f32;
            self.text(&format!("{heat:.0} K"), 27.0, y);
            self.text(&value(flow as f64 / 1000.0, 1, "B/t", true), 93.0, y);
        }
    }
}

/// `RenderHelper.formatValue`.
pub fn value(n: f64, precision: usize, suffix: &str, milli: bool) -> String {
    if n.abs() < 1.0 && milli {
        return format!("{:.precision$} m{suffix}", n * 1000.0);
    }
    let mut n = n;
    for p in ["", "Ki", "Me", "Gi", "Te", "Pe", "Ex"] {
        if n.abs() < 1000.0 {
            return format!("{n:.precision$} {p}{suffix}");
        }
        n /= 1000.0;
    }
    format!("{n:.precision$} Ze{suffix}")
}

// ---- Typing

fn editing(screen: &ScreenView<'_>) -> bool {
    let _ = screen;
    state(|s| s.focus.is_some() && !s.menu.is_empty())
}
pub fn closing() {
    *OPEN.lock().unwrap() = None;
}
pub fn key(host: &dyn ClientHost, event: &ScreenKeyPressedPreEvent<'_>) -> bool {
    if !editing(event.screen) || event.key == "key.keyboard.escape" {
        return false;
    }
    let m = host.modifiers();
    state(|s| {
        let Some(f) = s.focus.and_then(|i| s.fields.get_mut(i)) else { return };
        let k = match event.key {
            "key.keyboard.backspace" => EditKey::Backspace,
            "key.keyboard.delete" => EditKey::Delete,
            "key.keyboard.left" => EditKey::Left,
            "key.keyboard.right" => EditKey::Right,
            "key.keyboard.home" => EditKey::Home,
            "key.keyboard.end" => EditKey::End,
            "key.keyboard.a" if m.control() => {
                f.select_all();
                return;
            }
            _ => return,
        };
        f.key(k, m.control(), m.shift());
    });
    true
}
pub fn typed(event: &ScreenCharTypedPreEvent<'_>) -> bool {
    if !editing(event.screen) {
        return false;
    }
    state(|s| {
        if let Some(f) = s.focus.and_then(|i| s.fields.get_mut(i)) {
            f.insert_text(&event.c.to_string());
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::value;

    #[test]
    fn values_read_as_upstream_writes_them() {
        assert_eq!(value(0.25, 1, "B", true), "250.0 mB");
        assert_eq!(value(0.25, 1, "RF", false), "0.2 RF");
        assert_eq!(value(12.0, 1, "B", true), "12.0 B");
        assert_eq!(value(1500.0, 1, "RF/t", false), "1.5 KiRF/t");
        assert_eq!(value(9_800_000.0, 1, "RF", false), "9.8 MeRF");
    }
}
