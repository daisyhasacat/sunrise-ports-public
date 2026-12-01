//! Dank Storage 16 for Sunrise.

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::*;

mod bag;
mod client;
mod commands;
mod contents;
mod dock;
mod items;
mod menu;
mod nbt;
mod net;
mod recipe;
mod store;

/// What each player's dank was last said to have selected.
static SELECTED: Mutex<Option<HashMap<u128, Option<store::Stack>>>> = Mutex::new(None);

fn sync_selected(host: &mut dyn ServerHost) {
    for player in host.players().server_players() {
        let uuid = player.uuid();
        let now = match bag::held(host, uuid) {
            Some((_, stack, _)) => bag::selected(host, &stack).map(|x| x.2),
            None => None,
        };
        let changed = {
            let mut guard = SELECTED.lock().unwrap_or_else(|e| e.into_inner());
            let map = guard.get_or_insert_with(HashMap::new);
            let changed = map.get(&uuid) != Some(&now);
            if changed {
                map.insert(uuid, now.clone());
            }
            changed
        };
        if changed {
            net::send_selected(host, player, now.as_ref());
        }
    }
}

fn item_stack(host: &dyn Host, item: ItemEntityRef) -> Option<ItemStack> {
    item.with_stack(host, |s| s.project()).flatten()
}

#[derive(Default)]
struct Mod;

#[mod_api::sunrise_mod]
impl Hooks for Mod {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        let _ = contents::TAGS.set(contents::ItemTags {
            unstackable: r.tag_key("dankstorage:unstackable").typed(),
            no_storage: r.tag_key("dankstorage:blacklisted_storage").typed(),
            no_usage: r.tag_key("dankstorage:blacklisted_usage").typed(),
            wrenches: r.tag_key("c:wrenches").typed(),
        });
        store::register(r);
        dock::register(r);
        for tier in 1..=7 {
            let key = r.item_key(&format!("dankstorage:dank_{tier}"));
            r.item_part(key, items::DankItem(tier));
        }
        for tier in 1..=6 {
            let key = r.item_key(&format!("dankstorage:{tier}_to_{}", tier + 1));
            r.item_part(key, items::Upgrade(tier));
        }
        let print = r.item_key("dankstorage:red_print");
        r.item_part(print, items::RedPrint);
        recipe::register(r);
        net::register(r);
        client::register(r);
    }

    // ---- The server

    fn server_started(&self, host: &mut dyn ServerHost, _: &mut ServerStartedEvent) {
        store::load(host);
    }

    fn level_save(&self, host: &mut dyn ServerHost, _: &mut LevelSaveEvent<'_>) {
        store::save(host);
    }

    fn server_stopping(&self, host: &mut dyn ServerHost, _: &mut ServerStoppingEvent) {
        store::save(host);
    }

    fn server_stopped(&self, host: &mut dyn ServerHost, _: &mut ServerStoppedEvent) {
        store::save(host);
        store::unload();
        menu::clear();
        SELECTED.lock().unwrap_or_else(|e| e.into_inner()).take();
    }

    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        if matches!(event.phase, ServerTickPhase::ServerTickEnd { .. }) {
            menu::refresh_all(host);
            sync_selected(host);
        }
    }

    fn level_tick_post(&self, host: HostSide, _: &mut LevelTickPostEvent) {
        if let HostSide::Server(host) = host {
            items::do_waiting(host);
        }
    }

    fn player_logged_out(&self, _: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        if let Some(map) = SELECTED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            map.remove(&event.player);
        }
    }

    /// `interceptItem`: danks take what their carrier touches.
    fn item_picked_up(&self, host: &mut dyn ServerHost, event: &mut ItemPickedUpEvent<'_>) {
        let item = event.item;
        let ready = item.pickup_delay(host) == Some(0) && item.target(host).is_none_or(|t| t == event.player);
        if !ready || *event.can_pickup == TriState::False {
            return;
        }
        let (Some(player), Some(stack)) = (host.player(event.player), item_stack(host, item)) else { return };
        let left = bag::pick_up(host, player, &stack);
        if left == stack.count() {
            return;
        }
        let rest = stack.clone().split(left).taken;
        let _ = item.set_stack(host, rest);
        *event.can_pickup = TriState::False;
        if let (Some(level), Some(at)) = (player.level(host), player.entity().position(host)) {
            let pitch = level.with_random(host, |r| ((r.next_float() - r.next_float()) * 0.7 + 1.0) * 2.0).unwrap_or(2.0);
            level.play_sound(host, "minecraft:entity.item.pickup", at, SoundSource::Players, 0.2, pitch, None);
        }
    }

    /// A dropped dank does not despawn.
    fn item_expire(&self, host: &mut dyn ServerHost, event: &mut ItemExpireEvent) {
        if item_stack(host, event.item).is_some_and(|s| bag::tier_of(host, &s).is_some()) {
            event.extra_life = 6000;
        }
    }

    fn block_drops(&self, level: &dyn LevelHost, event: &mut BlockDropsEvent<'_>) -> Flow {
        dock::drops(level, event);
        Flow::Continue
    }

    fn register_commands(&self, _: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        commands::register(event);
    }

    // ---- The client

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        client::tick(host);
    }

    fn mouse_scrolling(&self, host: &mut dyn ClientHost, event: &mut MouseScrollingEvent) -> Flow {
        if client::scrolled(host, event) { Flow::Cancel } else { Flow::Continue }
    }

    fn interaction_key_mapping_triggered(&self, host: &mut dyn ClientHost, event: &mut InteractionKeyMappingTriggeredEvent) -> Flow {
        if event.key == InteractionKey::PickBlock && client::picked(host) { Flow::Cancel } else { Flow::Continue }
    }

    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        client::preview(host, event.draw);
    }

    fn register_client_tooltip_component_factories(&self, _: &RegistrationContext, event: &mut RegisterClientTooltipComponentFactoriesEvent<'_>) {
        event.factories.register::<client::Grid, client::GridView>(client::GridView::new);
    }

    fn screen_key_pressed_pre(&self, host: &dyn ClientHost, event: &mut ScreenKeyPressedPreEvent<'_>) -> Flow {
        if client::key(host, event) { Flow::Cancel } else { Flow::Continue }
    }

    fn screen_char_typed_pre(&self, _: &dyn ClientHost, event: &mut ScreenCharTypedPreEvent<'_>) -> Flow {
        if client::typed(event) { Flow::Cancel } else { Flow::Continue }
    }

    fn screen_render_post(&self, _: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        client::counts(event.draw, event.screen);
    }
}
