//! The client: keys, the preview over the hotbar, tooltips, and the menus' screens.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use mod_api::*;

use crate::{
    bag::{self, Settings},
    nbt,
    net::{self, Act},
    store::{self, Stack},
};

const KEYS: [(&str, &str); 3] = [("construction", "i"), ("lock_slot", "left.control"), ("pickup_mode", "o")];

type Slots = Vec<Option<Stack>>;

#[derive(Default)]
struct State {
    selected: Option<Stack>,
    /// The open menu: its window, counts by slot and ghosts.
    window: i32,
    counts: Vec<u32>,
    ghosts: Vec<Option<ItemStack>>,
    /// Whether the open menu locks the main hand.
    locks_hand: bool,
    data: Vec<i32>,
    tiers: usize,
    /// The frequency box.
    text: String,
    focused: bool,
    /// Contents shown in tooltips, by frequency, and those to ask for.
    contents: HashMap<i32, Slots>,
    wanted: Vec<i32>,
    queue: Vec<Act>,
    ticks: u32,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut guard: MutexGuard<'_, Option<State>> = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(State::default))
}

pub fn has_selected() -> bool {
    with(|s| s.selected.is_some())
}

pub fn locks_hand() -> bool {
    with(|s| s.locks_hand)
}

pub fn register(r: &mut dyn Registrar) {
    for (id, key) in KEYS {
        let context = if id == "lock_slot" { KeyConflictContext::Gui } else { KeyConflictContext::InGame };
        r.register_key_mapping(KeyRegistration::new(id, &format!("key.keyboard.{key}")).label(&format!("key.dankstorage.{id}")).category("key.categories.dankstorage").context(context));
    }
    for tier in 1..=7 {
        let menu = format!("dankstorage:dank_{tier}");
        if let Err(e) = r.register_menu_screen(&menu, Arc::new(move |_: &dyn ClientHost, open: MenuScreenOpen<'_>| Some(dank_screen(tier, &open)))) {
            eprintln!("dankstorage: {e}");
        }
        r.menu_part(&menu, crate::menu::DankMenu);
    }
    if let Err(e) = r.register_menu_screen("dankstorage:change_frequency", Arc::new(|_: &dyn ClientHost, open: MenuScreenOpen<'_>| Some(frequency_screen(&open)))) {
        eprintln!("dankstorage: {e}");
    }
    r.menu_part("dankstorage:change_frequency", crate::menu::DankMenu);
}

pub fn received(host: &dyn ClientHost, c: &Compound) {
    let kind_of = |c: &Compound| {
        let mut c = c.clone();
        for k in ["Slot", "Amount"] {
            c.remove(&k.into());
        }
        nbt::put(&mut c, "count", Tag::Int(1));
        ItemStack::from_nbt(host, &c)
    };
    let amount = |c: &Compound| nbt::num(c, "Amount").unwrap_or(0) as u32;
    match nbt::num(c, "kind") {
        Some(0) => {
            let size = nbt::num(c, "size").unwrap_or(0).clamp(0, 81) as usize;
            let mut counts = vec![0; size];
            let mut ghosts = vec![None; size];
            for s in nbt::list(c, "slots") {
                if let Some(x) = counts.get_mut(nbt::num(s, "Slot").unwrap_or(-1) as usize) {
                    *x = amount(s);
                }
            }
            for s in nbt::list(c, "ghosts") {
                if let Some(x) = ghosts.get_mut(nbt::num(s, "Slot").unwrap_or(-1) as usize) {
                    *x = kind_of(s);
                }
            }
            with(|s| {
                s.window = nbt::num(c, "id").unwrap_or(0) as i32;
                s.counts = counts;
                s.ghosts = ghosts;
            });
        }
        Some(1) => {
            let size = nbt::num(c, "size").unwrap_or(0).clamp(0, 81) as usize;
            let mut slots: Slots = vec![None; size];
            for s in nbt::list(c, "slots") {
                if let (Some(x), Some(kind)) = (slots.get_mut(nbt::num(s, "Slot").unwrap_or(-1) as usize), kind_of(s)) {
                    *x = Some(Stack { kind, count: amount(s) });
                }
            }
            let id = nbt::num(c, "id").unwrap_or(-1) as i32;
            with(|s| {
                s.contents.insert(id, slots);
            });
        }
        Some(2) => {
            let selected = nbt::compound(c, "item").and_then(kind_of).map(|kind| Stack { kind, count: amount(c) });
            with(|s| s.selected = selected);
        }
        _ => {}
    }
}

fn held(host: &dyn ClientHost) -> Option<ItemStack> {
    let player = host.local_player()?;
    let main = player.selected_slot(host)? as u32;
    player
        .with_inventory(host, |view| [main, 40].into_iter().find_map(|i| view.get(i)?.project().filter(|s| bag::tier_of(host, s).is_some())))
        .flatten()
}

pub fn tick(host: &mut dyn ClientHost) {
    if host.local_player().is_none() {
        with(|s| *s = State::default());
        return;
    }
    for (id, act) in [("construction", Act::ToggleUse), ("pickup_mode", Act::TogglePickup)] {
        let pressed = match host.mod_key_mapping("dankstorage", id) {
            Ok(k) => k.consume_click(host).unwrap_or(false),
            Err(_) => false,
        };
        if pressed && host.observed_screen_id().is_none() {
            net::ask(host, act);
        }
    }
    let (queue, wanted) = with(|s| {
        s.ticks = s.ticks.wrapping_add(1);
        // A tooltip asks every frame; the server is asked a few times a second.
        let wanted = if s.ticks % 5 == 0 { std::mem::take(&mut s.wanted) } else { Vec::new() };
        (std::mem::take(&mut s.queue), wanted)
    });
    for act in queue.into_iter().chain(wanted.into_iter().map(Act::Contents)) {
        net::ask(host, act);
    }
}

fn later(act: Act) {
    with(|s| s.queue.push(act));
}

/// Sneaking with a placing dank, the wheel selects.
pub fn scrolled(host: &mut dyn ClientHost, event: &MouseScrollingEvent) -> bool {
    let sneaking = host.local_player().is_some_and(|p| p.entity().is_crouching(host) == Some(true));
    if !sneaking || host.observed_screen_id().is_some() || !held(host).is_some_and(|s| Settings::of(&s).construction()) || event.scroll[1] == 0.0 {
        return false;
    }
    net::ask(host, Act::Scroll(event.scroll[1] < 0.0));
    true
}

pub fn picked(host: &mut dyn ClientHost) -> bool {
    if held(host).is_none() {
        return false;
    }
    net::ask(host, Act::Pick);
    true
}

// ---- The preview

/// `formatLargeNumber`.
pub fn short(n: u32) -> String {
    let cut = |v: f64, unit: &str| {
        let s = format!("{v:.2}");
        format!("{}{unit}", s.trim_end_matches('0').trim_end_matches('.'))
    };
    match n {
        1_000_000_000.. => cut(f64::from(n) / 1e9, "b"),
        1_000_000.. => cut(f64::from(n) / 1e6, "m"),
        1000.. => cut(f64::from(n) / 1e3, "k"),
        _ => n.to_string(),
    }
}

/// `StackSizeRenderer`: the count in half-size text in the slot's corner.
fn size_label(draw: &mut dyn DrawContext, at: [f32; 2], n: u32) {
    let text = short(n);
    let w = draw.text_width(&text) * 0.5;
    draw.text_scaled(&text, [at[0] + 15.0 - w, at[1] + 11.5], 0.5, 0xffff_ffff, true);
}

pub fn preview(host: &dyn ClientHost, draw: &mut dyn DrawContext) {
    if host.observed_screen_id().is_some() {
        return;
    }
    let Some(dank) = held(host) else { return };
    let [w, h] = draw.size();
    let (x, y) = ((w / 2.0).floor() - 140.0, h - 25.0);
    if let Some(s) = with(|s| s.selected.clone()) {
        draw.gui_draw_item_with(&s.kind, [x, y], None);
        if s.count > 1 {
            size_label(draw, [x, y], s.count);
        }
    }
    let mode = tr(host, &format!("dankstorage.usetype.{}", bag::USES[usize::from(Settings::of(&dank).construction())]));
    let tw = draw.text_width(&mode);
    draw.text(&mode, [(x + 8.0 - tw / 2.0).floor(), y + 16.0], 0xffff_ffff, true);
}

// ---- Tooltips

fn colored(mut text: Text, color: &str) -> Text {
    text.style.color = Some(color.to_owned());
    text
}

fn tr(host: &dyn ClientHost, key: &str) -> String {
    host.translate(key).unwrap_or_else(|| key.to_owned())
}

fn key_name(host: &dyn ClientHost, id: &str) -> Text {
    host.mod_key_mapping("dankstorage", id).ok().and_then(|k| k.translated_key_message(host).ok()).unwrap_or_else(|| Text::literal("?"))
}

/// `appendHoverText`.
pub fn dank_lines(host: &dyn ClientHost, stack: &ItemStack, tier: usize) -> Vec<Text> {
    let s = Settings::of(stack);
    let mut out = vec![Text::literal(format!("ID: {}", s.freq().unwrap_or(-1)))];
    let line = |key: &str, arg: Text, color: &str| colored(Text::translate(format!("text.dankstorage.{key}"), vec![colored(arg, color)]), "gray");
    if host.modifiers().bits & 1 == 0 {
        out.push(line("shift", Text::literal("Shift"), "yellow"));
        return out;
    }
    let mode = Text::translate(format!("dankstorage.mode.{}", bag::MODES[s.mode()]), Vec::new());
    let kind = Text::translate(format!("dankstorage.usetype.{}", bag::USES[usize::from(s.construction())]), Vec::new());
    out.push(line("change_pickup_mode", key_name(host, "pickup_mode"), "yellow"));
    out.push(line("current_pickup_mode", mode, "yellow"));
    out.push(line("changeusetype", key_name(host, "construction"), "yellow"));
    out.push(line("currentusetype", kind, "yellow"));
    out.push(line("stacklimit", Text::literal(store::LIMITS[tier].to_string()), "green"));
    out
}

/// What a dank's tooltip shows of it.
#[derive(Clone)]
pub struct Grid {
    slots: Arc<Slots>,
    selected: Option<usize>,
}

pub fn tooltip_image(stack: &ItemStack) -> Option<TooltipComponent> {
    let s = Settings::of(stack);
    let freq = s.freq()?;
    let slots = with(|st| {
        if !st.wanted.contains(&freq) {
            st.wanted.push(freq);
        }
        st.contents.get(&freq).cloned()
    })?;
    Some(TooltipComponent::custom(Grid { slots: Arc::new(slots), selected: s.selected() }))
}

impl TooltipComponentData for Grid {}

pub struct GridView(Grid);

impl GridView {
    pub fn new(g: &Grid) -> Self {
        Self(g.clone())
    }
}

impl ClientTooltipComponent for GridView {
    fn height(&self, _: &dyn TooltipFont) -> i32 {
        (self.0.slots.len() as i32 / 9) * 18 + 4
    }
    fn width(&self, _: &dyn TooltipFont) -> i32 {
        162
    }
    fn draw_image(&self, _: &dyn TooltipFont, x: i32, y: i32, _: i32, _: i32, draw: &mut dyn DrawContext) {
        for (i, s) in self.0.slots.iter().enumerate() {
            let at = [(x + (i as i32 % 9) * 18) as f32, (y + (i as i32 / 9) * 18) as f32];
            draw.fill([at[0], at[1], 18.0, 18.0], 0xff37_3737);
            draw.fill([at[0] + 1.0, at[1] + 1.0, 17.0, 17.0], 0xffff_ffff);
            draw.fill([at[0] + 1.0, at[1] + 1.0, 16.0, 16.0], 0xff8b_8b8b);
            if let Some(s) = s {
                let at = [at[0] + 1.0, at[1] + 1.0];
                draw.gui_draw_item_with(&s.kind, at, None);
                if s.count > 1 {
                    size_label(draw, at, s.count);
                }
            }
            if self.0.selected == Some(i) {
                draw.fill([at[0] + 1.0, at[1] + 1.0, 16.0, 16.0], 0x80ff_ffff);
            }
        }
    }
}

// ---- The screens

/// A button: its place from the panel's corner, its menu button id.
struct Button {
    rect: [f32; 4],
    id: i32,
    label: &'static str,
}

const SAVE: i32 = 100;

fn inside(at: [f32; 2], r: [f32; 4]) -> bool {
    at[0] >= r[0] && at[0] < r[0] + r[2] && at[1] >= r[1] && at[1] < r[1] + r[3]
}

fn buttons(tier: usize, height: f32) -> Vec<Button> {
    if tier == 0 {
        return vec![Button { rect: [170.0, 72.0, 12.0, 12.0], id: 0, label: "" }, Button { rect: [155.0, 72.0, 12.0, 12.0], id: SAVE, label: "s" }];
    }
    vec![
        Button { rect: [143.0, 4.0, 26.0, 12.0], id: 1, label: "Sort" },
        Button { rect: [101.0, 4.0, 12.0, 12.0], id: 3, label: "P" },
        Button { rect: [115.0, 4.0, 12.0, 12.0], id: 0, label: "" },
        Button { rect: [155.0, height - 96.0, 12.0, 12.0], id: SAVE, label: "s" },
        Button { rect: [129.0, 4.0, 12.0, 12.0], id: 4, label: "C" },
    ]
}

/// The frequency box, from the panel's corner.
fn field(tier: usize, height: f32) -> [f32; 4] {
    if tier == 0 { [84.0, 72.0, 64.0, 12.0] } else { [92.0, height - 94.0, 56.0, 12.0] }
}

fn rows(tier: usize) -> usize {
    store::SLOTS[tier] / 9
}

fn panel_height(tier: usize) -> f32 {
    114.0 + rows(tier) as f32 * 18.0
}

fn opened(open: &MenuScreenOpen<'_>, tier: usize) {
    let hand = open.extra.first() == Some(&1);
    with(|s| {
        s.window = open.window;
        s.counts.clear();
        s.ghosts.clear();
        s.locks_hand = hand;
        s.tiers = tier;
        s.text.clear();
        s.focused = false;
        s.data = vec![-1, -1, 1, 0];
    });
}

fn draw_buttons(frame: &MenuScreenFrame<'_>, draw: &mut dyn DrawContext, tier: usize, height: f32) {
    let locked = frame.data.get(2).copied().unwrap_or(1) != 0;
    let mode = frame.data.get(3).copied().unwrap_or(0).clamp(0, 3) as usize;
    for b in buttons(tier, height) {
        let hovered = inside(frame.at, b.rect);
        let rect = [frame.origin[0] + b.rect[0], frame.origin[1] + b.rect[1], b.rect[2], b.rect[3]];
        draw.gui_nine_slice(if hovered { "minecraft:widget/button_highlighted" } else { "minecraft:widget/button" }, rect, 0xffff_ffff);
        let (label, color) = match b.id {
            0 if locked => ("X", 0xffff_5555),
            0 => ("O", 0xffff_ffff),
            3 => ("P", bag::MODE_COLORS[mode]),
            _ => (b.label, 0xffff_ffff),
        };
        let w = draw.text_width(label);
        draw.text(label, [(rect[0] + (rect[2] - w) / 2.0).round(), rect[1] + 2.0], color, true);
    }
    let f = field(tier, height);
    let at = [frame.origin[0] + f[0], frame.origin[1] + f[1]];
    let (text, focused) = with(|s| {
        s.data = frame.data.to_vec();
        (s.text.clone(), s.focused)
    });
    if tier == 0 {
        draw.fill([at[0] - 1.0, at[1] - 1.0, f[2] + 2.0, f[3] + 2.0], if focused { 0xffff_ffff } else { 0xffa0_a0a0 });
        draw.fill([at[0], at[1], f[2], f[3]], 0xff00_0000);
    }
    let color = frame.data.get(1).map_or(0xffff_ffff, |c| 0xff00_0000 | (*c as u32 & 0xff_ffff));
    let shown = if focused { format!("{text}_") } else { text };
    draw.text(&shown, [at[0] + if tier == 0 { 3.0 } else { 0.0 }, at[1] + if tier == 0 { 2.0 } else { 0.0 }], color, true);
}

fn background(tier: usize) -> (Identifier, [i32; 2]) {
    let id = if tier == 6 { "minecraft:textures/gui/container/generic_54.png".to_owned() } else { format!("dankstorage:textures/container/gui/dank{tier}.png") };
    (Identifier::parse(&id).unwrap_or_else(|_| unreachable!("a fixed id")), if tier == 7 { [256, 512] } else { [256, 256] })
}

fn dank_screen(tier: usize, open: &MenuScreenOpen<'_>) -> MenuScreen {
    opened(open, tier);
    let height = panel_height(tier);
    let slots = (0..store::SLOTS[tier]).map(|i| Some(ScreenSlot { position: [8.0 + (i % 9) as f32 * 18.0, 18.0 + (i / 9) as f32 * 18.0], no_item_icon: None })).collect();
    let layout = MenuScreenLayout { width: 176.0, height, slots, inventory_y: 32.0 + 18.0 * rows(tier) as f32, inventory_x: 8.0, own_labels: true, own_background: true, ..MenuScreenLayout::default() };
    let title = open.title.cloned();
    MenuScreen::new(layout)
        .with_draw(move |host, frame, draw| {
            let (texture, size) = background(tier);
            let o = frame.origin;
            let _ = draw.draw_gui(&mut |c| c.texture(&texture, [o[0], o[1], 176.0, height], GuiBlitRegion::new([0.0, 0.0], [176, height as i32], size), 0xffff_ffff));
            let ghosts = with(|s| s.ghosts.clone());
            for (i, g) in ghosts.iter().enumerate() {
                if let Some(g) = g {
                    let at = [o[0] + 8.0 + (i % 9) as f32 * 18.0, o[1] + 18.0 + (i / 9) as f32 * 18.0];
                    draw.fill([at[0], at[1], 16.0, 16.0], 0xffff_0000);
                    if with(|s| s.counts.get(i).copied().unwrap_or(0)) == 0 {
                        draw.gui_draw_item_with(g, at, None);
                        draw.fill([at[0], at[1], 16.0, 16.0], 0x80ff_0000);
                    }
                }
            }
            if let Some(t) = &title {
                draw.text(&host.text_string(t), [o[0] + 8.0, o[1] + 6.0], 0xff40_4040, false);
            }
            draw.text(&tr(host, "container.inventory"), [o[0] + 8.0, o[1] + height - 94.0], 0xff40_4040, false);
            draw.text(&format!("ID: {}", frame.data.first().copied().unwrap_or(-1)), [o[0] + 62.0, o[1] + height - 94.0], 0xff00_8000, false);
            draw_buttons(&frame, draw, tier, height);
        })
        .with_click(move |_, frame, _| clicked(&frame, tier, height))
        .with_tooltip(move |host, frame, slot, lines| tooltip(host, &frame, slot, lines, tier, height))
}

fn frequency_screen(open: &MenuScreenOpen<'_>) -> MenuScreen {
    opened(open, 0);
    let layout = MenuScreenLayout { width: 236.0, height: 166.0, slots: Vec::new(), inventory_y: 1000.0, inventory_x: 8.0, own_labels: true, own_background: false, ..MenuScreenLayout::default() };
    let title = open.title.cloned();
    MenuScreen::new(layout)
        .with_draw(move |host, frame, draw| {
            let o = frame.origin;
            if let Some(t) = &title {
                draw.text(&host.text_string(t), [o[0] + 8.0, o[1] + 6.0], 0xff40_4040, false);
            }
            let id = format!("ID: {}", frame.data.first().copied().unwrap_or(-1));
            let w = draw.text_width(&id);
            draw.text(&id, [o[0] + 62.0 - w, o[1] + 73.0], 0xff00_8000, false);
            let warning = tr(host, "text.dankstorage.tier_mismatch");
            for (i, line) in wrap(draw, &warning, 220.0).into_iter().enumerate() {
                draw.text(&line, [o[0] + 8.0, o[1] + 90.0 + 9.0 * i as f32], 0xff40_4040, false);
            }
            draw_buttons(&frame, draw, 0, 166.0);
        })
        .with_click(move |_, frame, _| clicked(&frame, 0, 166.0))
        .with_tooltip(move |host, frame, slot, lines| tooltip(host, &frame, slot, lines, 0, 166.0))
}

fn wrap(draw: &dyn DrawContext, text: &str, width: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(l) if draw.text_width(&format!("{l} {word}")) <= width => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

fn clicked(frame: &MenuScreenFrame<'_>, tier: usize, height: f32) -> Option<i32> {
    let focus = inside(frame.at, field(tier, height));
    with(|s| s.focused = focus);
    let b = buttons(tier, height).into_iter().find(|b| inside(frame.at, b.rect))?;
    if b.id == SAVE {
        let locked = frame.data.get(2).copied().unwrap_or(1) != 0;
        if (tier == 0 || !locked)
            && let Some(f) = with(|s| s.text.parse::<i32>().ok())
        {
            later(Act::Frequency(f, true));
        }
        // Nothing for the menu itself to do.
        return Some(SAVE);
    }
    Some(b.id)
}

fn tooltip(host: &dyn ClientHost, frame: &MenuScreenFrame<'_>, slot: Option<u32>, lines: &mut Vec<(Text, u32)>, tier: usize, height: f32) {
    let white = 0xffff_ffff;
    if let Some(slot) = slot {
        if (slot as usize) < store::SLOTS[tier] {
            let n = with(|s| s.counts.get(slot as usize).copied().unwrap_or(0));
            if n > 0 {
                lines.push((colored(Text::translate("text.dankstorage.lock", vec![colored(key_name(host, "lock_slot"), "yellow")]), "gray"), white));
            }
            if n >= 1000 {
                lines.push((colored(Text::translate("text.dankstorage.exact", vec![colored(Text::literal(n.to_string()), "aqua")]), "gray"), white));
            }
        }
        return;
    }
    let Some(b) = buttons(tier, height).into_iter().find(|b| inside(frame.at, b.rect)) else { return };
    let locked = frame.data.get(2).copied().unwrap_or(1) != 0;
    let mode = frame.data.get(3).copied().unwrap_or(0).clamp(0, 3) as usize;
    let mut say = |key: &str| lines.push((Text::translate(key.to_owned(), Vec::new()), white));
    match b.id {
        0 => say(if locked { "text.dankstorage.unlock_button" } else { "text.dankstorage.lock_button" }),
        1 => say("text.dankstorage.sort_button"),
        3 => say(&format!("dankstorage.mode.{}", bag::MODES[mode])),
        4 => say("text.dankstorage.compress_button"),
        _ => {
            // Upstream's one long message, a line to each color.
            let key = "text.dankstorage.save_frequency_button";
            lines.push((Text::literal(tr(host, key).lines().next().unwrap_or_default().trim().to_owned()), white));
            for (k, color) in [("invalid", "red"), ("too_high", "gold"), ("different_tier", "yellow"), ("good", "green"), ("locked_frequency", "blue")] {
                let detail = colored(Text::translate(format!("{key}.{k}txt"), Vec::new()), "gray");
                lines.push((colored(Text::translate(format!("{key}.{k}"), vec![detail]), color), white));
            }
        }
    }
}

fn ours(screen: &ScreenView<'_>) -> bool {
    screen.menu.is_some_and(|m| m.starts_with("dankstorage:"))
}

/// The slot of the dank under the pointer.
fn pointed(screen: &ScreenView<'_>) -> Option<usize> {
    let tier = with(|s| s.tiers);
    let at = [screen.mouse[0] - screen.rect[0] - 8.0, screen.mouse[1] - screen.rect[1] - 18.0];
    if at[0] < 0.0 || at[1] < 0.0 || at[0] >= 162.0 {
        return None;
    }
    let slot = (at[1] / 18.0) as usize * 9 + (at[0] / 18.0) as usize;
    (slot < store::SLOTS[tier]).then_some(slot)
}

fn edited() {
    let f = with(|s| s.text.parse::<i32>().unwrap_or(-1));
    later(Act::Frequency(f, false));
}

/// Whether the key was taken.
pub fn key(host: &dyn ClientHost, event: &ScreenKeyPressedPreEvent<'_>) -> bool {
    if !ours(event.screen) {
        return false;
    }
    let lock = host.mod_key_mapping("dankstorage", "lock_slot").ok().and_then(|k| k.binding(host).ok().map(|b| b.0.to_owned()));
    if lock.as_deref() == Some(event.key)
        && let Some(slot) = pointed(event.screen)
    {
        if !event.repeat {
            later(Act::LockSlot(slot as u8));
        }
        return true;
    }
    if !with(|s| s.focused) || event.key == "key.keyboard.escape" {
        return false;
    }
    match event.key {
        "key.keyboard.backspace" => {
            with(|s| s.text.pop());
            edited();
            true
        }
        "key.keyboard.enter" | "key.keyboard.tab" => {
            with(|s| s.focused = false);
            true
        }
        // A digit is text here, not a hotbar slot.
        k => k.len() == "key.keyboard.0".len() && k.ends_with(|c: char| c.is_ascii_digit()),
    }
}

/// Whether the character was taken.
pub fn typed(event: &ScreenCharTypedPreEvent<'_>) -> bool {
    if !ours(event.screen) || !with(|s| s.focused) {
        return false;
    }
    if event.c.is_ascii_digit() {
        let added = with(|s| {
            let room = s.text.len() < 10;
            if room {
                s.text.push(event.c);
            }
            room
        });
        if added {
            edited();
        }
    }
    true
}

/// The counts, over the items.
pub fn counts(draw: &mut dyn DrawContext, screen: &ScreenView<'_>) {
    if !ours(screen) {
        return;
    }
    let counts = with(|s| s.counts.clone());
    for (i, n) in counts.into_iter().enumerate() {
        if n > 1 {
            size_label(draw, [screen.rect[0] + 8.0 + (i % 9) as f32 * 18.0, screen.rect[1] + 18.0 + (i / 9) as f32 * 18.0], n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::short;

    #[test]
    fn numbers_are_shortened_as_upstream_does() {
        for (n, s) in [(5, "5"), (999, "999"), (1000, "1k"), (1500, "1.5k"), (16384, "16.38k"), (2_000_000, "2m"), (2_147_483_647, "2.15b")] {
            assert_eq!(short(n), s);
        }
    }
}
