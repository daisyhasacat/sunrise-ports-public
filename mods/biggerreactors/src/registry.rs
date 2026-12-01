//! What moderates, what makes a coil, and which fluids boil into which: upstream's registries, resolved against the
//! game's tags.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use mod_api::*;

use crate::generated::{COILS, MODERATORS, TRANSITIONS};
use crate::sim::{Coil, EMPTY, Moderator, Transition};
use crate::util::*;

#[derive(Default)]
struct Cache {
    moderators: HashMap<BlockKey, Option<Moderator>>,
    coils: HashMap<BlockKey, Option<Coil>>,
    transitions: Option<Arc<Vec<Transition>>>,
}
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

pub fn forget() {
    *CACHE.lock().unwrap() = None;
}

fn fluid_in(host: &dyn Host, fluid: &str, tag: &str) -> bool {
    let tags = host.tags();
    let Some(key) = host.fluid_key(fluid) else { return false };
    Identifier::parse(tag).ok().and_then(|t| tags.key(&t)).is_some_and(|t| tags.fluid_in_tag(key, t.typed()) == Some(true))
}

pub fn moderator(host: &dyn Host, block: BlockKey) -> Option<Moderator> {
    if let Some(m) = CACHE.lock().unwrap().get_or_insert_default().moderators.get(&block) {
        return *m;
    }
    let name = block.id(host).unwrap_or("").to_owned();
    // A later entry replaces an earlier one, and a block named itself wins over its tags.
    let found = MODERATORS
        .iter()
        .filter(|m| match m.0 {
            "tag" => block_in(host, block, m.1),
            "fluidtag" => fluid_in(host, &name, m.1),
            _ => name == m.1,
        })
        .max_by_key(|m| matches!(m.0, "registry" | "fluid"))
        .map(|m| Moderator { absorption: m.2, efficiency: m.3, moderation: m.4, conductivity: m.5 });
    CACHE.lock().unwrap().get_or_insert_default().moderators.insert(block, found);
    found
}

/// Air's, which is what an empty space or an empty tank moderates as.
pub fn air(host: &dyn Host) -> Moderator {
    host.block_key("minecraft:air").and_then(|k| moderator(host, k)).unwrap_or(EMPTY)
}

/// A fluid's, by its block.
pub fn fluid_moderator(host: &dyn Host, fluid: &str) -> Moderator {
    host.block_key(fluid).and_then(|k| moderator(host, k)).unwrap_or_else(|| air(host))
}

pub fn coil(host: &dyn Host, block: BlockKey) -> Option<Coil> {
    if let Some(c) = CACHE.lock().unwrap().get_or_insert_default().coils.get(&block) {
        return *c;
    }
    let name = block.id(host).unwrap_or("").to_owned();
    let found = COILS
        .iter()
        .filter(|c| if c.0 == "tag" { block_in(host, block, c.1) } else { name == c.1 })
        .max_by_key(|c| c.0 == "registry")
        .map(|c| Coil { efficiency: c.2, extraction: c.3, bonus: c.4 });
    CACHE.lock().unwrap().get_or_insert_default().coils.insert(block, found);
    found
}

fn fluids(host: &dyn Host, kind: &str, name: &str) -> Vec<String> {
    if kind == "registry" {
        return host.fluid_key(name).map(|_| name.to_owned()).into_iter().collect();
    }
    let tags = host.tags();
    let Some(key) = Identifier::parse(name).ok().and_then(|t| tags.key(&t)) else { return Vec::new() };
    let TagMembers::Members(all) = tags.fluids(key.typed()) else { return Vec::new() };
    let mut out: Vec<String> = all.iter().filter_map(|f| f.id(host).map(str::to_owned)).filter(|f| !f.contains("flowing")).collect();
    // This mod's steam first, as the only one its own machines make.
    out.sort_by_key(|f| !f.starts_with("biggerreactors:"));
    out
}

pub fn transitions(host: &dyn Host) -> Arc<Vec<Transition>> {
    if let Some(t) = &CACHE.lock().unwrap().get_or_insert_default().transitions {
        return t.clone();
    }
    let mut out = Vec::new();
    for t in TRANSITIONS {
        let (liquids, gases) = (fluids(host, t.0, t.1), fluids(host, t.2, t.3));
        if !liquids.is_empty() && !gases.is_empty() {
            out.push(Transition { liquids, gases, latent_heat: t.4, boiling_point: t.5, liquid_rfmkt: t.6, gas_rfmkt: t.7, turbine: t.8 });
        }
    }
    let out = Arc::new(out);
    CACHE.lock().unwrap().get_or_insert_default().transitions = Some(out.clone());
    out
}
