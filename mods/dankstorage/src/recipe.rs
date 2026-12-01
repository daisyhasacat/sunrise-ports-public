//! `dankstorage:upgrade`: a shaped recipe whose result keeps the old dank's settings and name.

use std::collections::HashMap;

use mod_api::serde_json::{self, Value, json};
use mod_api::*;

#[derive(Clone, Debug, Wire)]
pub struct Shaped {
    pattern: Vec<String>,
    key: Vec<Symbol>,
    result: String,
}

#[derive(Clone, Debug, Wire)]
pub struct Symbol {
    symbol: String,
    item: String,
}

pub struct Upgrade {
    pub keys: HashMap<String, ItemKey>,
}

/// Every item the upgrades name.
pub const ITEMS: [&str; 8] = [
    "minecraft:redstone_block",
    "minecraft:gold_block",
    "minecraft:emerald_block",
    "minecraft:diamond_block",
    "minecraft:crying_obsidian",
    "minecraft:amethyst_block",
    "minecraft:nether_star",
    "dankstorage:dank_1",
];

impl Upgrade {
    fn fits(&self, v: &Shaped, grid: &CraftingGrid) -> bool {
        if grid.width != 3 || grid.height != 3 {
            return false;
        }
        grid.cells.iter().enumerate().all(|(i, cell)| {
            let want = v.pattern.get(i / 3).and_then(|r| r.chars().nth(i % 3)).unwrap_or(' ').to_string();
            let item = v.key.iter().find(|k| k.symbol == want).map(|k| &k.item);
            match (cell, item) {
                (None, None) => true,
                (Some(c), Some(id)) => self.keys.get(id).is_some_and(|k| *k == c.item()),
                _ => false,
            }
        })
    }
}

impl CraftingRecipeKind for Upgrade {
    type Value = Shaped;

    fn decode(&self, text: &str) -> Result<Shaped, String> {
        let d: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let pattern = d["pattern"].as_array().ok_or("no pattern")?.iter().filter_map(|r| r.as_str().map(str::to_owned)).collect();
        let mut key = Vec::new();
        for (symbol, item) in d["key"].as_object().ok_or("no key")? {
            let item = item.as_str().ok_or("an upgrade's ingredients are single items")?.to_owned();
            if !self.keys.contains_key(&item) {
                return Err(format!("an upgrade does not take {item}"));
            }
            key.push(Symbol { symbol: symbol.clone(), item });
        }
        let result = d["result"]["id"].as_str().ok_or("no result")?.to_owned();
        if !self.keys.contains_key(&result) {
            return Err(format!("an upgrade does not make {result}"));
        }
        Ok(Shaped { pattern, key, result })
    }

    fn write(&self, v: &Shaped) -> Result<String, String> {
        let key: serde_json::Map<String, Value> = v.key.iter().map(|k| (k.symbol.clone(), json!(k.item))).collect();
        Ok(json!({"pattern": v.pattern, "key": key, "result": {"id": v.result}}).to_string())
    }

    fn matches(&self, _: &dyn LoopContext, v: &Shaped, grid: CraftingGrid) -> bool {
        self.fits(v, &grid)
    }

    fn assemble(&self, _: &dyn LoopContext, v: &Shaped, grid: CraftingGrid) -> Option<ItemStack> {
        let mut out = ItemStack::new(*self.keys.get(&v.result)?, 1)?;
        if let Some(old) = grid.cells.get(4)?.as_ref() {
            for id in ["minecraft:custom_data", "minecraft:custom_name", "minecraft:enchantment_glint_override"] {
                out.copy_component_from(old, id);
            }
        }
        Some(out)
    }
}

pub fn register(r: &mut dyn Registrar) {
    let mut keys = HashMap::new();
    for id in ITEMS {
        keys.insert(id.to_owned(), r.item_key(id));
    }
    for tier in 2..=7 {
        let id = format!("dankstorage:dank_{tier}");
        keys.insert(id.clone(), r.item_key(&id));
    }
    r.register_crafting_recipe_serializer("upgrade", Upgrade { keys });
}
