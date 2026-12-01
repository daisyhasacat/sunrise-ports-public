//! Mob categories by name.

use mod_api::*;

const CREATURES: &str = "allay armadillo bee camel cat chicken cow donkey fox frog goat happy_ghast horse llama mooshroom mule ocelot panda parrot pig polar_bear rabbit sheep skeleton_horse sniffer strider trader_llama turtle wandering_trader wolf zombie_horse camel_husk";
const OTHERS: &str = "axolotl bat cod dolphin glow_squid pufferfish salmon squid tadpole tropical_fish nautilus iron_golem snow_golem villager copper_golem";

pub fn category(_: &dyn Host, kind: &str) -> Option<MobCategory> {
    let path = kind.strip_prefix("minecraft:")?;
    let named = |list: &str| list.split(' ').any(|n| n == path);
    Some(if named(CREATURES) {
        MobCategory::Creature
    } else if named(OTHERS) {
        MobCategory::Misc
    } else {
        MobCategory::Monster
    })
}
