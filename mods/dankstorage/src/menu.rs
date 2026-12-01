//! The open menus, on the server (`AbstractDankMenu`, `ChangeFrequencyMenu`).
//!
//! A dank's slots are display slots: they show one of each item, the client draws the counts sent
//! beside them, and their clicks are done here.

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::*;

use crate::{
    bag::{self, Settings},
    contents::{self, Rules},
    dock, net, store,
};

/// Where the open dank is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Opener {
    Hand(Hand),
    Dock { level: LevelRef, pos: [i32; 3] },
}

#[derive(Clone, Debug)]
struct Session {
    window: i32,
    freq: i32,
    tier: usize,
    /// The frequency's own tier is higher: only the frequency can be changed.
    mismatch: bool,
    opener: Opener,
    seen: Option<(u64, [i32; 4])>,
}

static OPEN: Mutex<Option<HashMap<u128, Session>>> = Mutex::new(None);

fn sessions<R>(f: impl FnOnce(&mut HashMap<u128, Session>) -> R) -> R {
    f(OPEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

pub fn clear() {
    sessions(HashMap::clear);
}

fn key(host: &dyn Host, id: &str) -> Option<MenuKey> {
    host.menu_keys().into_iter().find(|k| k.id(host).is_some_and(|n| n.as_str() == id))
}

pub fn open_bag(host: &mut dyn ServerHost, uuid: u128, hand: Hand) {
    let place = bag::place(uuid, hand);
    let Some(freq) = bag::assign(host, &place) else { return };
    let (Some(player), Some(stack)) = (host.player(uuid), bag::at(host, &place)) else { return };
    let Some(tier) = bag::tier_of(host, &stack) else { return };
    let title = host.hover_name(&stack).unwrap_or_else(|_| Text::translate(format!("container.dankstorage.dank_{tier}"), Vec::new()));
    open(host, player, freq, tier, title, Opener::Hand(hand));
}

pub fn open_dock(host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, pos: [i32; 3]) {
    let (Some(tier), Some(data)) = (dock::tier_at(host, level, pos), dock::data(host, level, pos)) else { return };
    let Some(freq) = data.settings.freq() else { return };
    store::with(host, |s| {
        s.ensure(freq, tier);
    });
    let title = Text::translate(format!("container.dankstorage.dank_{tier}"), Vec::new());
    open(host, player, freq, tier, title, Opener::Dock { level, pos });
}

fn open(host: &mut dyn ServerHost, player: PlayerRef, freq: i32, tier: usize, title: Text, opener: Opener) {
    let Some(own) = store::read(host, freq, |d| d.tier) else { return };
    let mismatch = tier < own;
    if own < tier {
        store::edit(host, freq, |d| d.set_tier(tier));
    }
    let id = if mismatch { "dankstorage:change_frequency".to_owned() } else { format!("dankstorage:dank_{tier}") };
    let Some(menu) = key(host, &id) else { return };
    let mut request = ModMenuOpen::new(menu, title);
    request.data = vec![freq, -1, 1, 0];
    request.extra = vec![match opener {
        Opener::Hand(Hand::Main) => 1,
        _ => 0,
    }];
    match player.open_mod_menu(host, request) {
        Ok(Some(menu)) => {
            let Some(window) = menu.container_id(host).or_else(|| player.container_menu(host)?.container_id(host)) else { return };
            store::edit(host, freq, |d| d.text_color = -1);
            sessions(|s| s.insert(player.uuid(), Session { window, freq, tier, mismatch, opener, seen: None }));
            refresh(host, player);
        }
        Ok(None) => {}
        Err(e) => eprintln!("dankstorage: the menu did not open: {e:?}"),
    }
}

/// The session of the menu a player has open now.
fn session(host: &dyn Host, player: PlayerRef) -> Option<(Session, MenuRef)> {
    let s = sessions(|s| s.get(&player.uuid()).cloned())?;
    let menu = player.container_menu(host)?;
    (menu.container_id(host) == Some(s.window) && menu.kind(host).flatten().is_some_and(|k| k.starts_with("dankstorage:"))).then_some((s, menu))
}

/// The settings of what opened the menu, if it is still there with the same frequency.
fn settings(host: &mut dyn ServerHost, player: PlayerRef, s: &Session) -> Option<Settings> {
    let found = match s.opener {
        Opener::Hand(hand) => {
            let stack = bag::at(host, &bag::place(player.uuid(), hand))?;
            bag::tier_of(host, &stack).filter(|t| *t == s.tier)?;
            Settings::of(&stack)
        }
        Opener::Dock { level, pos } => {
            if dock::tier_at(host, level, pos) != Some(s.tier) {
                return None;
            }
            let eye = player.entity().eye_position(host)?;
            let d: f64 = (0..3).map(|i| (eye[i] - f64::from(pos[i]) - 0.5).powi(2)).sum();
            if player.level(host) != Some(level) || d > 100.0 {
                return None;
            }
            dock::data(host, level, pos)?.settings
        }
    };
    (found.freq() == Some(s.freq)).then_some(found)
}

fn change_settings(host: &mut dyn ServerHost, player: PlayerRef, s: &Session, f: impl FnOnce(&mut Settings)) {
    match s.opener {
        Opener::Hand(hand) => {
            bag::change(host, player.uuid(), hand, f);
        }
        Opener::Dock { level, pos } => {
            if let Some(mut data) = dock::data(host, level, pos) {
                f(&mut data.settings);
                dock::set_data(host, level, pos, &data);
            }
        }
    }
}

/// Sends what changed; closes the menu when its dank is gone.
pub fn refresh(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some((s, menu)) = session(host, player) else { return };
    let Some(now) = settings(host, player, &s) else {
        menu.close_container(host);
        sessions(|x| x.remove(&player.uuid()));
        return;
    };
    let Some(dank) = store::read(host, s.freq, Clone::clone) else { return };
    let data = [s.freq, dank.text_color, i32::from(dank.locked), now.mode() as i32];
    if s.seen == Some((dank.rev, data)) {
        return;
    }
    if s.seen.map(|x| x.1) != Some(data) {
        for (i, v) in data.into_iter().enumerate() {
            let _ = menu.set_data_slot(host, i, v);
        }
    }
    if !s.mismatch && s.seen.map(|x| x.0) != Some(dank.rev) {
        let items = dank.slots.iter().map(|x| x.as_ref().map(|x| x.kind.clone())).collect();
        if let Err(e) = menu.set_items(host, items) {
            eprintln!("dankstorage: the menu's items were not shown: {e:?}");
        }
        net::send_contents(host, player, s.window, &dank);
    }
    sessions(|x| {
        if let Some(x) = x.get_mut(&player.uuid()) {
            x.seen = Some((dank.rev, data));
        }
    });
}

pub fn refresh_all(host: &mut dyn ServerHost) {
    let open: Vec<u128> = sessions(|s| s.keys().copied().collect());
    for uuid in open {
        match host.player(uuid) {
            Some(p) => refresh(host, p),
            None => {
                sessions(|s| s.remove(&uuid));
            }
        }
    }
}

pub struct DankMenu;

fn set_cursor(host: &mut dyn ServerHost, menu: MenuRef, stack: Option<ItemStack>) -> bool {
    let place = ItemPlace::PlayerCursor { menu };
    let old = bag::at(host, &place);
    host.transaction(|host, tx| {
        if let Some(old) = &old {
            let n = old.count();
            if place.extract(host, tx, &ItemResource::of(old), n) != Ok(n) {
                return Err(());
            }
        }
        if let Some(new) = &stack {
            let n = new.count();
            if place.insert(host, tx, &ItemResource::of(new), n) != Ok(n) {
                return Err(());
            }
        }
        Ok(())
    })
    .is_ok()
}

fn pickup(host: &mut dyn ServerHost, menu: MenuRef, s: &Session, slot: usize, right: bool) {
    let carried = menu.carried(host).flatten();
    let Some(in_slot) = store::read(host, s.freq, |d| d.slots.get(slot).cloned()).flatten() else { return };
    match (carried, in_slot) {
        (None, Some(x)) => {
            let max = Rules::of(host, &x.kind).max;
            // `extractItem` gives no more than one of the item's own stacks.
            let want = if right { x.count.div_ceil(2) } else { x.count }.min(max);
            if let Some(out) = x.take(want)
                && set_cursor(host, menu, Some(out))
            {
                store::edit(host, s.freq, |d| d.take(slot, want));
            }
        }
        (Some(c), there) if there.as_ref().is_none_or(|x| x.is(&c)) => {
            let rules = Rules::of(host, &c);
            let want = if right { 1 } else { c.count() };
            let n = store::read(host, s.freq, |d| d.room(slot, &c, rules).min(want)).unwrap_or(0);
            if n > 0 && set_cursor(host, menu, c.clone().shrink(n)) {
                store::edit(host, s.freq, |d| d.insert(slot, &c, n, rules));
            }
        }
        (Some(c), Some(x)) => {
            // Swapped, when what comes out is one ordinary stack.
            let (rules, max) = (Rules::of(host, &c), Rules::of(host, &x.kind).max);
            let fits = rules.storable && x.count <= max && store::read(host, s.freq, |d| c.count() <= d.limit_for(rules) && d.ghosts[slot].as_ref().is_none_or(|g| g.same_item(&c))) == Some(true);
            if fits
                && let Some(out) = x.take(x.count)
                && set_cursor(host, menu, Some(out))
            {
                store::edit(host, s.freq, |d| {
                    d.slots[slot] = None;
                    d.insert(slot, &c, c.count(), rules);
                });
            }
        }
        (None, None) => {}
        _ => {}
    }
}

/// The player's inventory slots in the order a shift-click fills them, the hotbar's end first.
fn fill_order(main: Option<usize>) -> Vec<i32> {
    let hotbar = (0..9).rev().filter(|i| Some(*i) != main);
    hotbar.chain((9..36).rev()).map(|i| i as i32).collect()
}

/// `quickMoveStack` out of the dank: as much as the inventory takes.
fn quick_out(host: &mut dyn ServerHost, player: PlayerRef, s: &Session, slot: usize) {
    let Some(x) = store::read(host, s.freq, |d| d.slots.get(slot).cloned().flatten()).flatten() else { return };
    let max = Rules::of(host, &x.kind).max;
    let locked = match s.opener {
        Opener::Hand(Hand::Main) => player.selected_slot(host),
        _ => None,
    };
    let kind = ItemResource::of(&x.kind);
    let mut left = x.count;
    for merging in [true, false] {
        for slot in fill_order(locked) {
            if left == 0 {
                break;
            }
            let place = ItemPlace::PlayerSlot { player: player.uuid(), slot };
            let there = bag::at(host, &place);
            let room = match &there {
                Some(t) if merging && x.is(t) => max.saturating_sub(t.count()),
                None if !merging => max,
                _ => 0,
            };
            let n = room.min(left);
            if n > 0 {
                let moved = host.transaction(|host, tx| place.insert(host, tx, &kind, n)).unwrap_or(0);
                left -= moved.min(left);
            }
        }
    }
    let taken = x.count - left;
    if taken > 0 {
        store::edit(host, s.freq, |d| {
            let gone = match d.slots.get_mut(slot).and_then(Option::as_mut) {
                Some(y) => {
                    y.count = y.count.saturating_sub(taken);
                    y.count == 0
                }
                None => false,
            };
            if gone {
                d.slots[slot] = None;
            }
        });
    }
}

/// A shift-click in the player's inventory: into the dank.
fn quick_in(host: &mut dyn ServerHost, player: PlayerRef, s: &Session, inventory: i32) {
    if s.opener == Opener::Hand(Hand::Main) && player.selected_slot(host).map(|x| x as i32) == Some(inventory) {
        return;
    }
    let place = ItemPlace::PlayerSlot { player: player.uuid(), slot: inventory };
    let Some(stack) = bag::at(host, &place) else { return };
    let rules = Rules::of(host, &stack);
    let Some(room) = store::read(host, s.freq, |d| (0..d.slots.len()).map(|i| u64::from(d.room(i, &stack, rules))).sum::<u64>()) else { return };
    let n = room.min(u64::from(stack.count())) as u32;
    if n == 0 {
        return;
    }
    let kind = ItemResource::of(&stack);
    let taken = host.transaction(|host, tx| match place.extract(host, tx, &kind, n) {
        Ok(m) if m == n => Ok(()),
        _ => Err(()),
    });
    if taken.is_ok() {
        store::edit(host, s.freq, |d| d.quick_insert(&stack, n, rules));
    }
}

/// `PICKUP_ALL` over the dank's slots; the game gathers the inventory's.
fn gather(host: &mut dyn ServerHost, menu: MenuRef, s: &Session) {
    let Some(mut c) = menu.carried(host).flatten() else { return };
    let max = Rules::of(host, &c).max;
    let want = max.saturating_sub(c.count());
    let Some(slots) = store::read(host, s.freq, |d| d.slots.clone()) else { return };
    let mut left = want;
    let mut takes = Vec::new();
    for (i, x) in slots.iter().enumerate() {
        if let Some(x) = x.as_ref().filter(|x| x.is(&c)) {
            let n = x.count.min(left);
            left -= n;
            takes.push((i, n));
        }
    }
    if left < want && c.grow(want - left).is_ok() && set_cursor(host, menu, Some(c)) {
        store::edit(host, s.freq, |d| {
            for (i, n) in takes {
                d.take(i, n);
            }
        });
    }
}

#[mod_api::sunrise_part]
impl MenuPart for DankMenu {
    fn menu_clicked(&self, host: &mut dyn ServerHost, event: &mut MenuClickedEvent<'_>) -> Flow {
        let Some(player) = host.player(event.uuid) else { return Flow::Continue };
        let Some((s, menu)) = session(host, player) else { return Flow::Continue };
        if s.mismatch || s.window != event.window {
            return Flow::Continue;
        }
        if settings(host, player, &s).is_none() {
            menu.close_container(host);
            return Flow::Cancel;
        }
        let slots = store::SLOTS[s.tier] as i32;
        if (0..slots).contains(&event.slot) {
            let slot = event.slot as usize;
            match event.mode {
                0 => pickup(host, menu, &s, slot, event.button == 1),
                1 => quick_out(host, player, &s, slot),
                3 if player.is_creative(host) == Some(true) && menu.carried(host) == Some(None) => {
                    let kind = store::read(host, s.freq, |d| d.slots[slot].clone()).flatten();
                    if let Some(x) = kind {
                        let max = Rules::of(host, &x.kind).max;
                        let mut copy = x.kind.clone();
                        if copy.set_count(max).is_ok() {
                            set_cursor(host, menu, Some(copy));
                        }
                    }
                }
                4 if menu.carried(host) == Some(None) => {
                    if let Some(x) = store::read(host, s.freq, |d| d.slots[slot].clone()).flatten() {
                        let max = Rules::of(host, &x.kind).max;
                        let want = if event.button == 0 { 1 } else { x.count.min(max) };
                        if let Some(out) = store::edit(host, s.freq, |d| d.take(slot, want)).flatten() {
                            let _ = player.drop_stack(host, out, true);
                        }
                    }
                }
                6 => {
                    gather(host, menu, &s);
                    refresh(host, player);
                    return Flow::Continue;
                }
                _ => {}
            }
            refresh(host, player);
            return Flow::Cancel;
        }
        // Menu order: the main inventory's three rows, then the hotbar.
        if event.mode == 1 && event.slot >= slots {
            let i = event.slot - slots;
            let inventory = if i < 27 { i + 9 } else { i - 27 };
            if inventory < 36 {
                quick_in(host, player, &s, inventory);
                refresh(host, player);
            }
            return Flow::Cancel;
        }
        if event.mode == 6 {
            gather(host, menu, &s);
            refresh(host, player);
        }
        Flow::Continue
    }

    /// The hotbar slot of the open dank is locked (`LockedSlot`).
    fn menu_slot_rules(&self, host: &dyn Host, event: &mut MenuSlotRulesEvent<'_>) {
        if event.container != MenuContainer::Player {
            return;
        }
        let Some(player) = event.context.player.and_then(|p| host.player(p)) else { return };
        let locked = crate::client::locks_hand() || sessions(|s| s.get(&player.uuid()).is_some_and(|s| s.opener == Opener::Hand(Hand::Main)));
        if locked && player.selected_slot(host) == Some(event.slot) {
            event.may_pickup = false;
            event.may_place = false;
        }
    }

    fn menu_button_valid(&self, _: &dyn Host, event: &mut MenuButtonValidEvent<'_>) -> Flow {
        let known = if event.menu == "dankstorage:change_frequency" { event.id == 0 } else { matches!(event.id, 0 | 1 | 3 | 4) };
        if known { Flow::Cancel } else { Flow::Continue }
    }

    fn menu_button(&self, event: &mut MenuButtonEvent<'_>) {
        let (uuid, id) = (event.context.player, event.context.id);
        let host = event.subject.host();
        let Some(player) = host.player(uuid) else { return };
        let Some((s, _)) = session(host, player) else { return };
        if settings(host, player, &s).is_none() {
            return;
        }
        match id {
            0 => {
                store::edit(host, s.freq, |d| d.locked = !d.locked);
            }
            1 if !s.mismatch => contents::sort(host, s.freq),
            3 if !s.mismatch => change_settings(host, player, &s, |x| x.set_mode((x.mode() + 1) % bag::MODES.len())),
            4 if !s.mismatch => contents::compress(host, s.freq, player),
            _ => {}
        }
        refresh(host, player);
    }

    fn menu_removed(&self, _: &mut dyn ServerHost, event: &mut MenuRemovedEvent<'_>) {
        sessions(|s| {
            if s.get(&event.uuid).is_some_and(|x| x.window == event.window) {
                s.remove(&event.uuid);
            }
        });
    }
}

/// `C2SLockSlotPacket`.
pub fn lock_slot(host: &mut dyn ServerHost, player: PlayerRef, slot: usize) {
    if let Some((s, _)) = session(host, player).filter(|(s, _)| !s.mismatch)
        && settings(host, player, &s).is_some()
    {
        store::edit(host, s.freq, |d| d.toggle_ghost(slot));
        refresh(host, player);
    }
}

/// `setTxtColor`: says whether a frequency can be used, and with `set` changes to it.
pub fn frequency(host: &mut dyn ServerHost, player: PlayerRef, freq: i32, set: bool) {
    let Some((s, menu)) = session(host, player) else { return };
    if settings(host, player, &s).is_none() {
        return;
    }
    let target = store::with(host, |st| (freq < st.max_id, st.danks.get(&freq).map(|d| (d.tier, d.locked)))).unwrap_or((false, None));
    let color = match target {
        _ if freq < 0 => 0xff_5555,
        (false, _) => 0xff_aa00,
        (true, Some((tier, locked))) if tier == s.tier => {
            if locked {
                0x55_55ff
            } else {
                if set {
                    change_settings(host, player, &s, |x| x.set_freq(freq));
                    menu.close_container(host);
                    return;
                }
                0x55_ff55
            }
        }
        _ => 0xff_ff55,
    };
    store::edit(host, s.freq, |d| d.text_color = color);
    refresh(host, player);
}
