//! The machines' menus: what their slots take, and their screens.

use std::sync::{Arc, OnceLock};

use mod_api::*;

use crate::util::*;
use crate::{gear, machines, recipes, souls, stations};

const MENUS: [&str; 7] = [
    machines::M_FURNACE, machines::M_REPROCESSOR, machines::EXTRACTOR, machines::HARVESTER, machines::SPAWNER, stations::TABLE, stations::ENCHANTER,
];

struct Menus;

/// Items whose place in a slot is known without a host (`can_place_item` has none).
pub struct Keys {
    upgrades: Vec<ItemKey>,
    jar: ItemKey,
}
static KEYS: OnceLock<Keys> = OnceLock::new();

pub fn register(r: &mut dyn Registrar) {
    let upgrades = machines::UPGRADES.iter().map(|u| r.item_key(&id(&format!("{}_upgrade", u.0)))).collect();
    let jar = r.item_key(souls::JAR);
    let _ = KEYS.set(Keys { upgrades, jar });
    for menu in MENUS {
        r.menu_part(menu, Menus);
        if let Err(e) = r.register_menu_screen(menu, Arc::new(create)) {
            eprintln!("mysticalagriculture: {menu}: {e}");
        }
    }
}

/// Hoppers' rule: by the items the last server tick knew as inputs and fuels.
pub fn takes(menu: &str, slot: usize, s: &ItemStack) -> bool {
    let Some(k) = KEYS.get() else { return false };
    let known = crate::known();
    let fuel = || known.fuel.contains(&s.item());
    match (menu, slot) {
        (machines::M_FURNACE, 0) => true,
        (machines::M_FURNACE, 1) => fuel(),
        (_, 0) => k.upgrades.contains(&s.item()),
        (machines::HARVESTER, 1) => fuel(),
        (machines::M_REPROCESSOR, 1) => known.reprocessor.contains(&s.item()),
        (machines::EXTRACTOR, 1) => known.extractor.contains(&s.item()),
        (machines::SPAWNER, 1) => known.spawner.contains(&s.item()),
        (machines::M_REPROCESSOR | machines::EXTRACTOR | machines::SPAWNER, 2) => fuel(),
        (machines::EXTRACTOR, 3) => s.item() == k.jar,
        _ => false,
    }
}

fn rule(host: &dyn Host, menu: &str, slot: usize, s: &ItemStack, at: &dyn Fn(usize) -> Option<ItemStack>) -> (bool, u32) {
    let item = item_id(host, s);
    let fuel = || machines::burn_time(host, s) > 0;
    match (menu, slot) {
        (machines::M_FURNACE, 0) => (true, 64),
        (machines::M_FURNACE, 1) => (fuel() || item == "minecraft:bucket", 64),
        (machines::M_FURNACE, _) => (false, 64),
        (stations::TABLE, 0) => (gear::of(&item).is_some(), 1),
        (stations::TABLE, 1 | 2) => {
            let fits = gear::augment_item(&item).zip(at(0).and_then(|t| gear::of(&item_id(host, &t)))).is_some_and(|(a, g)| slot <= g.slots && g.accepts(a));
            (fits, 1)
        }
        (stations::TABLE, 3..=6) => {
            let staff = at(0).and_then(|t| gear::of(&item_id(host, &t))).is_some_and(|g| g.kind == "staff");
            (staff && own(&item) == ["air_essence", "earth_essence", "water_essence", "fire_essence"][slot - 3], 1)
        }
        (stations::ENCHANTER, 0 | 1) => (recipes::server(host).enchanting.is_empty() || recipes::server(host).enchanting.iter().any(|r| r.ingredients.get(slot).is_some_and(|i| i.test(host, s))), 64),
        // Java takes anything; this keeps shift-clicked ingredients out of the way.
        (stations::ENCHANTER, 2) => (item == "minecraft:book" || most(host, s) == 1, 64),
        (stations::ENCHANTER, _) => (false, 64),
        (_, 0) => (machines::upgrade_of(&item).is_some(), 1),
        (machines::HARVESTER, 1) => (fuel(), 64),
        (machines::HARVESTER, _) => (false, 64),
        (_, 1) => (machines::accepts(host, menu, s), 64),
        (_, 2) => (fuel(), 64),
        (machines::EXTRACTOR, 3) => (item == souls::JAR, 1),
        _ => (false, 64),
    }
}

#[mod_api::sunrise_part]
impl MenuPart for Menus {
    fn menu_slot_rules(&self, host: &dyn Host, event: &mut MenuSlotRulesEvent<'_>) {
        if event.container != MenuContainer::Main {
            return;
        }
        let context = event.context;
        let (takes, most) = rule(host, event.menu, event.slot, event.stack, &|i| context.slot(MenuContainer::Main, i));
        event.may_place = takes;
        if event.menu == stations::TABLE && event.slot <= 2 && !stations::in_step(host, &|i| context.slot(MenuContainer::Main, i)) {
            event.may_pickup = false;
            event.may_place = false;
        }
        event.max_stack = event.max_stack.min(most);
    }

    fn menu_slot_take(&self, event: &mut MenuSlotTakeEvent<'_>) {
        let (menu, slot, player) = (event.menu, event.slot, event.player);
        let taken = event.taken;
        if menu == machines::M_FURNACE && slot == 2 {
            edit(&mut event.subject, |host, level, p, e| machines::furnace_taken(host, level, p, player, e));
        }
        if menu == stations::ENCHANTER && slot == 3 {
            edit(&mut event.subject, |host, _, _, e| stations::taken(host, e, taken));
        }
    }
}

// ---- Screens

const TEXT: u32 = 0xff40_4040;

fn size(menu: &str) -> [f32; 2] {
    match menu {
        machines::M_FURNACE => [176.0, 166.0],
        stations::TABLE => [176.0, 197.0],
        stations::ENCHANTER => [176.0, 177.0],
        _ => [176.0, 194.0],
    }
}
fn inventory(menu: &str) -> f32 {
    match menu {
        machines::M_FURNACE => 84.0,
        stations::TABLE => 115.0,
        stations::ENCHANTER => 95.0,
        _ => 112.0,
    }
}
fn texture(menu: &str) -> String {
    format!("mysticalagriculture:gui/{}", own(menu))
}

fn slots(menu: &str) -> Vec<[f32; 2]> {
    match menu {
        machines::M_FURNACE => vec![[56.0, 17.0], [56.0, 53.0], [116.0, 35.0]],
        machines::HARVESTER => {
            let mut v = vec![[152.0, 9.0], [30.0, 56.0]];
            v.extend((0..15).map(|i| [80.0 + (i % 5) as f32 * 18.0, 42.0 + (i / 5) as f32 * 18.0]));
            v
        }
        machines::SPAWNER => vec![[152.0, 9.0], [74.0, 52.0], [30.0, 56.0]],
        stations::TABLE => vec![[80.0, 49.0], [140.0, 36.0], [140.0, 62.0], [20.0, 18.0], [20.0, 39.0], [20.0, 60.0], [20.0, 81.0]],
        stations::ENCHANTER => vec![[17.0, 41.0], [39.0, 41.0], [79.0, 41.0], [139.0, 41.0]],
        _ => vec![[152.0, 9.0], [74.0, 52.0], [30.0, 56.0], [134.0, 52.0]],
    }
}

fn create(_: &dyn ClientHost, context: MenuScreenOpen<'_>) -> Option<MenuScreen> {
    let menu = *MENUS.iter().find(|m| **m == context.menu)?;
    let [width, height] = size(menu);
    let layout = MenuScreenLayout {
        width,
        height,
        slots: slots(menu).into_iter().map(|at| Some(ScreenSlot { position: at, ..ScreenSlot::default() })).collect(),
        inventory_x: 8.0,
        inventory_y: inventory(menu),
        own_labels: true,
        own_background: true,
        ..MenuScreenLayout::default()
    };
    let title = match menu {
        machines::M_FURNACE => {
            let t = context.block.map(|b| own(b).to_owned()).filter(|b| b.ends_with("_furnace"));
            t.map_or("block.mysticalagriculture.inferium_furnace".to_owned(), |t| format!("container.mysticalagriculture.{t}"))
        }
        m => format!("container.mysticalagriculture.{}", own(m)),
    };
    Some(
        MenuScreen::new(layout)
            .with_draw(move |host, frame, draw| screen(host, menu, &title, &frame, draw))
            .with_tooltip(move |host, frame, _, lines| {
                let at = frame.at;
                let get = |i: usize| frame.data.get(i).copied().unwrap_or(0);
                let wide = |i: usize| get(i) | get(i + 1) << 15;
                let machine = !matches!(menu, machines::M_FURNACE | stations::TABLE | stations::ENCHANTER);
                let inside = |x: f32, y: f32, w: f32, h: f32| at[0] >= x && at[0] < x + w && at[1] >= y && at[1] < y + h;
                if machine && inside(7.0, 17.0, 14.0, 78.0) {
                    lines.push((Text::literal(format!("{} / {} FE", number(wide(5)), number(get(7) * 1000))), 0xffff_ffff));
                }
                if machine && inside(31.0, 40.0, 14.0, 13.0) && wide(2) > 0 {
                    lines.push((Text::literal(format!("{} FE", number(wide(2)))), 0xffff_ffff));
                }
                if menu == machines::SPAWNER && inside(134.0, 52.0, 16.0, 16.0) {
                    let _ = host;
                    for t in crate::client::spawner_lines(host) {
                        lines.push((t, 0xffff_ffff));
                    }
                }
            }),
    )
}

pub fn number(n: i32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A piece of a vanilla GUI texture.
fn vanilla(draw: &mut dyn DrawContext, name: &str, at: [f32; 2], uv: [f32; 2], size: [i32; 2], whole: [i32; 2]) {
    let Ok(id) = Identifier::parse(&format!("minecraft:textures/gui/{name}.png")) else { return };
    let _ = draw.draw_gui(&mut |canvas| canvas.texture(&id, [at[0], at[1], size[0] as f32, size[1] as f32], GuiBlitRegion::new(uv, size, whole), 0xffff_ffff));
}

fn screen(host: &dyn ClientHost, menu: &str, title: &str, frame: &MenuScreenFrame<'_>, draw: &mut dyn DrawContext) {
    let o = frame.origin;
    let get = |i: usize| frame.data.get(i).copied().unwrap_or(0);
    let [width, height] = size(menu);
    let tex = texture(menu);
    let tex = tex.as_str();
    let blit = |draw: &mut dyn DrawContext, tex: &str, uv: [f32; 2], at: [f32; 2], size: [f32; 2]| {
        if size[0] > 0.0 && size[1] > 0.0 {
            draw.sprite(tex, [uv[0], uv[1], size[0], size[1]], [o[0] + at[0], o[1] + at[1], size[0], size[1]], None);
        }
    };
    if menu == machines::M_FURNACE {
        vanilla(draw, "container/furnace", [o[0], o[1]], [0.0, 0.0], [width as i32, height as i32], [256, 256]);
    } else {
        blit(draw, tex, [0.0, 0.0], [0.0, 0.0], [width, height]);
    }
    let label = host.text_string(&Text::translate(title, Vec::new()));
    let w = draw.text_width(&label);
    draw.text(&label, [(o[0] + width / 2.0 - w / 2.0).round(), o[1] + 6.0], TEXT, false);
    let inventory = host.text_string(&Text::translate("container.inventory", Vec::new()));
    draw.text(&inventory, [o[0] + 8.0, o[1] + height - 94.0], TEXT, false);
    match menu {
        machines::M_FURNACE => {
            let (cooking, total, left, whole) = (get(0), get(1), get(2), get(3));
            if left > 0 && whole > 0 {
                let n = (left * 13 / whole).clamp(0, 13) + 1;
                vanilla(draw, "sprites/container/furnace/lit_progress", [o[0] + 56.0, o[1] + 36.0 + 14.0 - n as f32], [0.0, (14 - n) as f32], [14, n], [14, 14]);
            }
            if cooking > 0 && total > 0 {
                let n = (cooking * 24 / total).clamp(1, 24);
                vanilla(draw, "sprites/container/furnace/burn_progress", [o[0] + 79.0, o[1] + 34.0], [0.0, 0.0], [n, 16], [24, 16]);
            }
        }
        stations::TABLE => {
            let n = get(0);
            for (i, at) in slots(menu).into_iter().enumerate().skip(1) {
                let on = if i <= 2 { i as i32 <= n & 7 } else { n & 8 != 0 };
                if on {
                    blit(draw, tex, [8.0, 115.0], at, [16.0, 16.0]);
                }
            }
        }
        stations::ENCHANTER => {
            for i in 0..2 {
                let n = get(0) >> (10 * i) & 1023;
                if n > 0 {
                    let text = format!("+{n}");
                    let w = draw.text_width(&text);
                    draw.text(&text, [(o[0] + 25.0 + 22.0 * i as f32 - w / 2.0).round(), o[1] + 60.0], TEXT, false);
                }
            }
        }
        _ => {
            let energy = get(5) | get(6) << 15;
            let capacity = get(7) * 1000;
            let h = if capacity > 0 { (i64::from(energy) * 78 / i64::from(capacity)).min(78) as f32 } else { 0.0 };
            blit(draw, "mysticalagriculture:gui/widgets", [0.0, 0.0], [7.0, 17.0], [14.0, 78.0]);
            blit(draw, "mysticalagriculture:gui/widgets", [14.0, 78.0 - h], [7.0, 95.0 - h], [14.0, h]);
            if get(4) > 0 {
                let i = (get(4) - 1) as f32;
                blit(draw, tex, [176.0, 12.0 - i], [31.0, 52.0 - i], [14.0, i + 1.0]);
            }
            if menu != machines::HARVESTER && get(0) > 0 && get(1) > 0 {
                blit(draw, tex, [176.0, 14.0], [98.0, 51.0], [(get(0) * 24 / get(1)) as f32 + 1.0, 16.0]);
            }
            if menu == machines::SPAWNER {
                crate::client::spawner_icon(host, draw, [o[0] + 134.0, o[1] + 52.0]);
            }
        }
    }
}
