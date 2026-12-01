//! Bigger Reactors 0.6.0-beta.10.5 for Sunrise. Blocks, items, recipes and ore are data (tools/import.py); the code here
//! is what they do.

mod client;
mod exchanger;
mod generated;
mod menus;
mod multi;
mod nbt;
mod net;
mod ports;
mod reactor;
mod registry;
mod reprocessor;
mod sim;
mod turbine;
mod util;

use std::collections::HashMap;
use std::sync::OnceLock;

use mod_api::*;

use multi::{Family, Kind, PARTS};

/// What the reprocessor takes, for hoppers.
pub static CYANITE: OnceLock<ItemKey> = OnceLock::new();

#[derive(Default)]
struct Mod;

fn has_menu(family: Family, kind: Kind) -> bool {
    matches!(kind, Kind::Terminal | Kind::FluidPort) || (family == Family::Reactor && matches!(kind, Kind::AccessPort | Kind::CoolantPort | Kind::ControlRod | Kind::RedstonePort))
}

#[mod_api::sunrise_mod]
impl Hooks for Mod {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        let _ = CYANITE.set(r.item_key("biggerreactors:cyanite_ingot"));
        for (name, bucket) in [("steam", true), ("liquid_obsidian", true), ("liquid_uranium", false)] {
            r.declare_world_fluid(name, {
                let mut f = WorldFluid::default();
                f.flowing = Some(format!("{name}_flowing"));
                f.bucket = bucket;
                if bucket {
                    f.bucket_item = Some(format!("{name}_bucket"));
                }
                f
            });
        }
        let mut keys = HashMap::new();
        for (name, family, kind) in PARTS {
            let id = util::id(name);
            let key = r.block_key(&id);
            keys.insert(key, (family, kind));
            r.block_part(key, multi::PartBlock);
            let menu = has_menu(family, kind);
            let entity = menu || matches!(kind, Kind::FuelRod | Kind::PowerTap | Kind::Bearing);
            if menu {
                r.block_container(&key, ModContainer {
                    slots: 0,
                    faces: std::array::from_fn(|_| Vec::new()),
                    inputs: Vec::new(),
                    outputs: Vec::new(),
                    insert_rules: Vec::new(),
                    menu: Some(id.clone()),
                });
            }
            if entity {
                let ty = r.block_entity_type(&id).blocks(&[id.as_str()]).build();
                let _ = r.block_entity_part(&ty, multi::PartEntity);
                ports::register(r, &ty, kind);
                if kind == Kind::Bearing {
                    let _ = r.block_entity_part(&ty, client::Rotor);
                }
            }
        }
        multi::set_keys(keys);
        reprocessor::register(r);
        menus::register(r);
        net::register(r);
    }

    fn server_started(&self, _: &mut dyn ServerHost, _: &mut ServerStartedEvent) {
        registry::forget();
    }
    fn server_stopped(&self, _: &mut dyn ServerHost, _: &mut ServerStoppedEvent) {
        multi::forget();
        reactor::forget();
    }
    fn datapack_sync(&self, _: &mut dyn ServerHost, _: &mut DatapackSyncEvent<'_>) {
        registry::forget();
    }
    fn level_tick_post(&self, host: HostSide, event: &mut LevelTickPostEvent) {
        if let HostSide::Server(host) = host {
            multi::tick(host, event.level);
        }
    }
    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        net::send(host);
    }
    fn item_tooltip(&self, host: &dyn ClientHost, event: &mut ItemTooltipEvent<'_>) {
        client::tooltip(host, event);
    }
    fn screen_key_pressed_pre(&self, host: &dyn ClientHost, event: &mut ScreenKeyPressedPreEvent<'_>) -> Flow {
        if menus::key(host, event) { Flow::Cancel } else { Flow::Continue }
    }
    fn screen_char_typed_pre(&self, _: &dyn ClientHost, event: &mut ScreenCharTypedPreEvent<'_>) -> Flow {
        if menus::typed(event) { Flow::Cancel } else { Flow::Continue }
    }
    fn screen_closing(&self, _: &dyn ClientHost, _: &mut ScreenClosingEvent<'_>) {
        menus::closing();
    }
}
