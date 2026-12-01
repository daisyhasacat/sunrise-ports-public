//! The dank items, the red print and the upgrades.

use mod_api::*;

use crate::{
    bag::{self, Settings},
    contents::{self, Rules},
    dock, menu, nbt, store,
};

pub struct DankItem(pub usize);

fn face_of(normal: [i32; 3]) -> BlockFace {
    match normal {
        [0, -1, 0] => BlockFace::Down,
        [0, 0, -1] => BlockFace::North,
        [0, 0, 1] => BlockFace::South,
        [-1, 0, 0] => BlockFace::West,
        [1, 0, 0] => BlockFace::East,
        _ => BlockFace::Up,
    }
}

/// The connectionless player that uses what a dank places, as the player holding it.
const HELPER: u128 = 0x6461_6e6b_7374_4f72_8167_6521_0000_0001;

/// Uses waiting for their level's tick: the helper can act only then.
static WAITING: std::sync::Mutex<Vec<(u128, Hand, PlayerAction)>> = std::sync::Mutex::new(Vec::new());

/// Uses the selected item later in the tick, if there is one.
fn ask(host: &mut dyn ServerHost, uuid: u128, hand: Hand, action: PlayerAction) -> bool {
    let Some(stack) = bag::at(host, &bag::place(uuid, hand)) else { return false };
    if bag::selected(host, &stack).is_none() {
        return false;
    }
    let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    if waiting.len() < 1024 {
        waiting.push((uuid, hand, action));
    }
    true
}

/// Does what was asked for in the level now ticking.
pub fn do_waiting(host: &mut dyn ServerHost) {
    let all = std::mem::take(&mut *WAITING.lock().unwrap_or_else(|e| e.into_inner()));
    if all.is_empty() {
        return;
    }
    let here = host.level(host.dimension());
    let mut later = Vec::new();
    for (uuid, hand, action) in all {
        match host.player(uuid).and_then(|p| p.level(host)) {
            None => {}
            level if level == here => {
                use_selected(host, uuid, hand, action);
            }
            _ => later.push((uuid, hand, action)),
        }
    }
    WAITING.lock().unwrap_or_else(|e| e.into_inner()).extend(later);
}

/// Uses one of the selected item as `player` would: in the air, on a block or on a mob.
fn use_selected(host: &mut dyn ServerHost, uuid: u128, hand: Hand, action: PlayerAction) -> bool {
    let Some(player) = host.player(uuid) else { return false };
    let Some(stack) = bag::at(host, &bag::place(uuid, hand)).filter(|s| Settings::of(s).construction()) else { return false };
    let Some((freq, slot, selected)) = bag::selected(host, &stack) else { return false };
    let Some(given) = selected.take(1) else { return false };
    let Some(level) = player.level(host) else { return false };
    let (Some(eye), Some([yaw, pitch])) = (player.entity().eye_position(host), player.entity().rotation(host)) else { return false };
    if let PlayerAction::UseOn { pos, hit, .. } = &action {
        let face = face_of(hit.face);
        let at = [pos[0] + hit.face[0], pos[1] + hit.face[1], pos[2] + hit.face[2]];
        if player.may_use_item_at(host, at, face, &given) != Some(true) {
            return false;
        }
    }
    let sneaking = player.entity().is_shift_key_down(host).unwrap_or(false);
    let creative = player.is_creative(host) == Some(true);
    let Some(helper) = host.fake_player(level, HELPER, "dankstorage") else { return false };
    let setup = PlayerActionSetup::new(Some(given.clone()), eye, yaw, pitch, sneaking);
    let result = match helper.perform_action_scoped(host, action, setup) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("dankstorage: the item was not used: {e:?}");
            return false;
        }
    };
    if creative {
        return result.outcome == ActionOutcome::Consumed;
    }
    // One was lent: what came back says whether it was used up, changed or not touched.
    let kept = result.held.as_ref().is_some_and(|h| h.same_item(&given) && h.same_components(&given));
    let mut back: Vec<ItemStack> = result.other;
    if !kept {
        store::edit(host, freq, |d| {
            d.take(slot, 1);
        });
        back.extend(result.held);
    }
    for extra in back {
        let rules = Rules::of(host, &extra);
        let left = store::edit(host, freq, |d| d.quick_insert(&extra, extra.count(), rules)).unwrap_or(extra.count());
        contents::give(host, player, &extra, left, rules.max);
    }
    result.outcome == ActionOutcome::Consumed || !kept
}

#[mod_api::sunrise_part]
impl ItemPart for DankItem {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let construction = Settings::of(event.stack).construction();
        match host {
            HostSide::Client(_) => Some(if construction { InteractionResult::Pass } else { InteractionResult::Success }),
            HostSide::Server(host) => {
                if construction {
                    ask(host, event.player, event.hand, PlayerAction::UseItem { hand: Hand::Main });
                    return Some(InteractionResult::Pass);
                }
                menu::open_bag(host, event.player, event.hand);
                Some(InteractionResult::SuccessServer)
            }
        }
    }

    fn use_on(&self, host: HostSide, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        if !Settings::of(event.stack).construction() {
            return None;
        }
        match host {
            HostSide::Client(_) => crate::client::has_selected().then_some(InteractionResult::Success),
            HostSide::Server(host) => {
                let action = PlayerAction::UseOn { hand: Hand::Main, pos: event.pos, hit: event.hit };
                ask(host, event.player, event.hand, action).then_some(InteractionResult::SuccessServer)
            }
        }
    }

    fn item_interact_mob(&self, host: HostSide, event: &mut ItemInteractMobEvent<'_>) -> Option<InteractionResult> {
        if !Settings::of(event.stack).construction() {
            return None;
        }
        match host {
            HostSide::Client(_) => crate::client::has_selected().then_some(InteractionResult::Success),
            HostSide::Server(host) => {
                let player = host.players().acting_player()?;
                let target = host.entity(event.entity as u32)?;
                let action = PlayerAction::InteractOn { hand: Hand::Main, target, location: [0.0, 0.5, 0.0] };
                ask(host, player.uuid(), event.hand, action).then_some(InteractionResult::SuccessServer)
            }
        }
    }

    fn dispense_item(&self, host: &mut dyn ServerHost, event: &mut DispenseItemEvent<'_>) -> Option<Dispensed> {
        dock::dispense(host, event)
    }

    fn tooltip(&self, host: &dyn ClientHost, event: &mut TooltipEvent<'_, '_>) {
        for line in crate::client::dank_lines(host, event.stack, self.0) {
            let _ = event.lines.push((line, 0xffff_ffff));
        }
    }

    fn tooltip_image(&self, _: &dyn ClientHost, event: &mut TooltipImageEvent<'_>) -> Option<TooltipComponent> {
        crate::client::tooltip_image(event.stack)
    }
}

pub struct RedPrint;

pub fn print_freq(stack: &ItemStack) -> Option<i32> {
    nbt::num(&bag::custom(stack), bag::FREQ).map(|f| f as i32).filter(|f| *f >= 0)
}

fn with_print_freq(stack: &ItemStack, freq: i32) -> ItemStack {
    let mut out = stack.clone();
    let mut data = bag::custom(stack);
    nbt::put(&mut data, bag::FREQ, Tag::Int(freq));
    bag::set_custom(&mut out, data);
    out
}

#[mod_api::sunrise_part]
impl ItemPart for RedPrint {
    fn tooltip(&self, _: &dyn ClientHost, event: &mut TooltipEvent<'_, '_>) {
        for n in 0..2 {
            let _ = event.lines.push((Text::translate(format!("text.dankstorage.red_print.tooltip{n}"), Vec::new()), 0xffff_ffff));
        }
    }

    fn item_name(&self, _: &dyn LoopContext, event: &mut ItemNameEvent<'_>) {
        if let Some(freq) = event.stack.project().and_then(|s| print_freq(&s)) {
            let name = Text::translate("item.dankstorage.red_print", Vec::new());
            *event.name = Some(Text::literal("").append(name).append(Text::literal(format!(" ({freq})"))));
        }
    }

    /// Sneaking copies a dock's frequency; otherwise the dock takes the print's.
    fn use_on(&self, host: HostSide, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else { return None };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        let mut data = dock::data(host, level, event.pos)?;
        if player.entity().is_crouching(host) == Some(true) {
            let freq = data.settings.freq()?;
            let new = with_print_freq(event.stack, freq);
            bag::edit_custom(host, &bag::place(event.player, event.hand), bag::custom(&new));
        } else {
            let freq = print_freq(event.stack)?;
            if data.settings.freq().is_some() {
                data.settings.set_freq(freq);
                dock::set_data(host, level, event.pos, &data);
            }
        }
        Some(InteractionResult::SuccessServer)
    }

    fn item_stacked_on_other(&self, host: HostSide, event: &mut ItemStackedOnOtherEvent<'_, '_>) -> Flow {
        let tier = |s: &ItemStack| match &host {
            HostSide::Server(h) => bag::tier_of(&**h, s),
            HostSide::Client(h) => bag::tier_of(&**h, s),
        };
        let click = &mut *event.click;
        match click.direction {
            // The print clicked on a dank: the dank takes its frequency.
            StackedOnOtherDirection::CarriedOnOther => {
                let (Some(print), Some(dank)) = (click.carried().cloned(), click.clicked().cloned()) else { return Flow::Continue };
                if tier(&dank).is_none() {
                    return Flow::Continue;
                }
                if let Some(freq) = print_freq(&print) {
                    let mut new = dank;
                    let mut s = Settings::of(&new);
                    s.set_freq(freq);
                    s.write(&mut new);
                    click.set_clicked(Some(new));
                }
                Flow::Cancel
            }
            // A dank clicked on the print: the print takes the dank's.
            StackedOnOtherDirection::OtherStackedOnMe => {
                let (Some(dank), Some(print)) = (click.carried().cloned(), click.clicked().cloned()) else { return Flow::Continue };
                if tier(&dank).is_none() {
                    return Flow::Continue;
                }
                let Some(freq) = Settings::of(&dank).freq() else { return Flow::Continue };
                click.set_clicked(Some(with_print_freq(&print, freq)));
                Flow::Cancel
            }
            _ => Flow::Continue,
        }
    }
}

/// `UpgradeItem`: turns a docked dank of one tier into the next.
pub struct Upgrade(pub usize);

#[mod_api::sunrise_part]
impl ItemPart for Upgrade {
    fn use_on(&self, host: HostSide, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else { return None };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        if dock::tier_at(host, level, event.pos)? != self.0 {
            return Some(InteractionResult::Fail);
        }
        dock::upgrade(host, level, event.pos, self.0 + 1);
        if player.is_creative(host) != Some(true) {
            bag::consume(host, &bag::place(event.player, event.hand));
        }
        let mut line = Text::translate("text.dankstorage.upgrade_successful", Vec::new());
        line.style.color = Some("green".to_owned());
        bag::tell(host, player, line);
        Some(InteractionResult::SuccessServer)
    }
}
