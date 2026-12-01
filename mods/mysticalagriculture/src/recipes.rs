//! Crafting rules Cucumber and Mystical Agriculture add, and the altars' and machines' recipes.

use std::sync::{Arc, Mutex, OnceLock};

use mod_api::*;
use mod_api::serde_json::{self, Value};

use crate::util::*;
use crate::{generated, nbt};

pub const TYPES: [&str; 6] = ["infusion", "awakening", "reprocessor", "soul_extraction", "soulium_spawner", "enchanter"];

pub fn register(r: &mut dyn Registrar) {
    for kind in TYPES {
        let kind = id(kind);
        r.register_recipe_type(&kind);
        r.register_raw_recipe_serializer(&kind, &kind);
    }
    let keys = Arc::new(Keys { registrar: Mutex::new(Default::default()) });
    let _ = KEYS.set(keys);
    r.register_crafting_recipe_serializer(&id("shaped"), Shaped);
    r.register_crafting_recipe_serializer(&id("farmland_till"), Till);
    r.register_crafting_recipe_serializer(&id("soul_jar_empty"), EmptyJar);
}

/// Item and tag keys by name, found at registration for every name the recipes use (`names`).
struct Keys {
    registrar: Mutex<std::collections::HashMap<String, Match>>,
}
static KEYS: OnceLock<Arc<Keys>> = OnceLock::new();

#[derive(Clone, Copy)]
pub enum Match {
    Item(ItemKey),
    Tag(TagKey<ItemKey>),
}

impl Match {
    fn test(&self, cx: &dyn LoopContext, s: &ItemStack) -> bool {
        match self {
            Match::Item(k) => s.item() == *k,
            Match::Tag(t) => cx.is_in_tag(s.item(), *t).unwrap_or(false),
        }
    }
}

/// Finds the keys the crafting rules name. Asked in `register`, where keys can be made.
pub fn note_names(r: &mut dyn Registrar, loaded: &dyn Fn(&str) -> bool, names: &[&str]) {
    let Some(keys) = KEYS.get() else { return };
    let mut map = keys.registrar.lock().unwrap();
    for n in names {
        // Other mods' items can only be named when those are there; their recipes' load conditions say so too.
        let space = n.split(':').next().unwrap_or("");
        if !n.starts_with('#') && space != "minecraft" && space != NS && !loaded(space) {
            continue;
        }
        let m = match n.strip_prefix('#') {
            Some(tag) => Match::Tag(r.tag_key(tag).typed()),
            None => Match::Item(r.item_key(n)),
        };
        map.insert((*n).to_owned(), m);
    }
}

fn key(name: &str) -> Result<Match, String> {
    KEYS.get().and_then(|k| k.registrar.lock().ok()?.get(name).copied()).ok_or_else(|| format!("unknown ingredient {name}"))
}

fn item(name: &str) -> Result<ItemKey, String> {
    match key(name)? {
        Match::Item(k) => Ok(k),
        Match::Tag(_) => Err("a tag is no result".into()),
    }
}

enum Outcome {
    Item(ItemKey, u32),
    Tag(TagKey<ItemKey>, u32),
}

enum Transfer {
    None,
    /// `ShapedTransferDamageRecipe`: the first damageable input's damage, or all its data.
    Damage,
    Nbt,
    /// `ShapedTransferNBTRecipe`: the data of the given cell.
    Slot(usize),
}

pub struct ShapedValue {
    json: String,
    width: usize,
    cells: Vec<Option<Match>>,
    outcome: Outcome,
    transfer: Transfer,
}

/// A shaped recipe that does not match mirrored.
struct Shaped;

fn shaped_at(cx: &dyn LoopContext, v: &ShapedValue, grid: &CraftingGrid) -> Option<(usize, usize)> {
    let (w, h) = (grid.width as usize, grid.height as usize);
    let (pw, ph) = (v.width, v.cells.len() / v.width);
    if pw > w || ph > h {
        return None;
    }
    for oy in 0..=h - ph {
        for ox in 0..=w - pw {
            let fits = (0..h).all(|y| {
                (0..w).all(|x| {
                    let want = (x >= ox && y >= oy && x < ox + pw && y < oy + ph).then(|| v.cells[(y - oy) * pw + x - ox]).flatten();
                    match (want, &grid.cells[y * w + x]) {
                        (None, None) => true,
                        (Some(m), Some(s)) => m.test(cx, s),
                        _ => false,
                    }
                })
            });
            if fits {
                return Some((ox, oy));
            }
        }
    }
    None
}

impl CraftingRecipeKind for Shaped {
    type Value = ShapedValue;

    fn decode(&self, json: &str) -> Result<ShapedValue, String> {
        let j: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let pattern: Vec<&str> = j["pattern"].as_array().ok_or("pattern")?.iter().filter_map(Value::as_str).collect();
        let width = pattern.iter().map(|r| r.len()).max().unwrap_or(0);
        if width == 0 {
            return Err("empty pattern".into());
        }
        let mut cells = Vec::new();
        for row in &pattern {
            for c in format!("{row:<width$}").chars() {
                cells.push(if c == ' ' { None } else { Some(key(j["key"][c.to_string()].as_str().ok_or("key")?)?) });
            }
        }
        let outcome = match j["result_tag"].as_str() {
            Some(t) => match key(&format!("#{t}"))? {
                Match::Tag(t) => Outcome::Tag(t, j["count"].as_u64().unwrap_or(1) as u32),
                Match::Item(_) => return Err("result_tag".into()),
            },
            None => Outcome::Item(item(j["result"]["id"].as_str().ok_or("result")?)?, j["result"]["count"].as_u64().unwrap_or(1) as u32),
        };
        let transfer = match j["transfer"].as_str() {
            Some("damage") => Transfer::Damage,
            Some("nbt") => Transfer::Nbt,
            Some("slot") => Transfer::Slot(j["transfer_slot"].as_u64().unwrap_or(4) as usize),
            _ => Transfer::None,
        };
        Ok(ShapedValue { json: json.to_owned(), width, cells, outcome, transfer })
    }

    fn write(&self, v: &ShapedValue) -> Result<String, String> {
        Ok(v.json.clone())
    }

    fn matches(&self, cx: &dyn LoopContext, v: &ShapedValue, grid: CraftingGrid) -> bool {
        shaped_at(cx, v, &grid).is_some()
    }

    fn assemble(&self, cx: &dyn LoopContext, v: &ShapedValue, grid: CraftingGrid) -> Option<ItemStack> {
        let mut out = match &v.outcome {
            Outcome::Item(k, n) => ItemStack::new(*k, *n)?,
            Outcome::Tag(t, n) => ItemStack::new(*cx.items_in_tag(*t)?.first()?, *n)?,
        };
        // The gear that is turned into other gear stands in the middle of every such pattern.
        let gear = || grid.cells.iter().flatten().find(|s| s.damage_component().is_some() || !s.components().is_none_or(|c| c.as_nbt().is_empty()));
        let from = match v.transfer {
            Transfer::None => None,
            Transfer::Damage | Transfer::Nbt => gear(),
            Transfer::Slot(i) => grid.cells.get(i).and_then(Option::as_ref),
        };
        if let Some(from) = from {
            match v.transfer {
                Transfer::Damage => {
                    if from.damage() > 0 {
                        out.set_damage(from.damage());
                    }
                }
                _ => copy_data(from, &mut out),
            }
        }
        Some(out)
    }
}

/// `result.setTag(tag.copy())`: names, enchantments, damage and this mod's own data.
pub fn copy_data(from: &ItemStack, to: &mut ItemStack) {
    for c in ["minecraft:custom_data", "minecraft:enchantments", "minecraft:custom_name", "minecraft:lore", "minecraft:repair_cost", "minecraft:trim", "minecraft:unbreakable"] {
        to.copy_component_from(from, c);
    }
    if from.damage() > 0 {
        to.set_damage(from.damage());
    }
}

pub struct TillValue {
    json: String,
    parts: Vec<Match>,
    hoe: TagKey<ItemKey>,
    result: (ItemKey, u32),
}

struct Till;

impl CraftingRecipeKind for Till {
    type Value = TillValue;

    fn decode(&self, json: &str) -> Result<TillValue, String> {
        let j: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let parts = j["ingredients"].as_array().ok_or("ingredients")?.iter().map(|i| key(i.as_str().unwrap_or(""))).collect::<Result<Vec<_>, _>>()?;
        let Match::Tag(hoe) = key("#minecraft:hoes")? else { return Err("hoes".into()) };
        let result = (item(j["result"]["id"].as_str().ok_or("result")?)?, j["result"]["count"].as_u64().unwrap_or(1) as u32);
        Ok(TillValue { json: json.to_owned(), parts, hoe, result })
    }

    fn write(&self, v: &TillValue) -> Result<String, String> {
        Ok(v.json.clone())
    }

    fn matches(&self, cx: &dyn LoopContext, v: &TillValue, grid: CraftingGrid) -> bool {
        let mut left: Vec<&Match> = v.parts.iter().collect();
        for s in grid.cells.iter().flatten() {
            let Some(i) = left.iter().position(|m| m.test(cx, s)) else { return false };
            left.remove(i);
        }
        left.is_empty()
    }

    fn assemble(&self, _: &dyn LoopContext, v: &TillValue, _: CraftingGrid) -> Option<ItemStack> {
        ItemStack::new(v.result.0, v.result.1)
    }

    fn remaining_items(&self, cx: &dyn CraftingRemainders, v: &TillValue, grid: CraftingGrid) -> Option<Vec<Option<ItemStack>>> {
        Some(
            grid.cells
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let s = s.as_ref()?;
                    if !cx.is_in_tag(s.item(), v.hoe).unwrap_or(false) {
                        return cx.default_remainder(i as u32);
                    }
                    let mut hoe = ItemStack::from_scalars(s.item(), std::num::NonZeroU32::MIN, None);
                    if let Some(c) = s.components() {
                        let _ = hoe.apply_components(c.as_nbt());
                    }
                    // Supremium hoes do not wear.
                    let Some(max) = crate::gear::hoe_uses(s.item()) else { return Some(hoe) };
                    let unbreaking = enchantment(s, "minecraft:unbreaking");
                    let damage = s.damage() + u32::from(unbreaking == 0 || chance(1.0 / f64::from(unbreaking + 1)));
                    hoe.set_damage(damage);
                    (damage < max).then_some(hoe)
                })
                .collect(),
        )
    }
}

struct EmptyJar;

impl CraftingRecipeKind for EmptyJar {
    type Value = ItemKey;

    fn decode(&self, _: &str) -> Result<ItemKey, String> {
        item("mysticalagriculture:soul_jar")
    }

    fn write(&self, _: &ItemKey) -> Result<String, String> {
        Ok("{}".into())
    }

    fn matches(&self, _: &dyn LoopContext, jar: &ItemKey, grid: CraftingGrid) -> bool {
        let mut it = grid.cells.iter().flatten();
        match (it.next(), it.next()) {
            (Some(s), None) => s.item() == *jar && crate::souls::souls(s) > 0.0,
            _ => false,
        }
    }

    fn assemble(&self, _: &dyn LoopContext, jar: &ItemKey, _: CraftingGrid) -> Option<ItemStack> {
        ItemStack::new(*jar, 1)
    }
}

// ---- The altars' and machines' recipes

#[derive(Clone, Debug)]
pub enum Part {
    Item(String),
    Tag(String),
    Soul(String, f64),
    Experience(i32),
}

impl Part {
    fn read(j: &Value) -> Option<Part> {
        if let Some(t) = j["soul"].as_str() {
            return Some(Part::Soul(t.to_owned(), j["souls"].as_f64()?));
        }
        if let Some(n) = j["experience"].as_i64() {
            return Some(Part::Experience(n as i32));
        }
        if let Some(t) = j["tag"].as_str() {
            return Some(Part::Tag(t.to_owned()));
        }
        j["item"].as_str().map(|t| Part::Item(t.to_owned()))
    }

    pub fn test(&self, host: &dyn Host, s: &ItemStack) -> bool {
        match self {
            Part::Item(i) => item_id(host, s) == *i,
            Part::Tag(t) => in_tag(host, s, t),
            Part::Soul(kind, n) => {
                item_id(host, s) == "mysticalagriculture:soul_jar" && nbt::string(&custom(s), "Type").as_deref() == Some(kind) && crate::souls::souls(s) == *n
            }
            Part::Experience(n) => item_id(host, s) == "mysticalagriculture:experience_capsule" && crate::souls::experience(s) == *n,
        }
    }

    /// Stacks to show for it.
    pub fn shown(&self, host: &dyn Host) -> Vec<ItemStack> {
        match self {
            Part::Item(i) => stack(host, i, 1).into_iter().collect(),
            Part::Tag(t) => tag_items(host, t).into_iter().filter_map(|k| ItemStack::new(k, 1)).collect(),
            Part::Soul(kind, n) => crate::souls::jar(host, kind, *n).into_iter().collect(),
            Part::Experience(n) => crate::souls::capsule(host, *n).into_iter().collect(),
        }
    }
}

pub fn tag_items(host: &dyn Host, tag: &str) -> Vec<ItemKey> {
    let tags = host.tags();
    let Some(key) = Identifier::parse(tag).ok().and_then(|i| tags.key(&i)) else { return Vec::new() };
    match tags.items(key.typed()) {
        TagMembers::Members(v) => v,
        _ => Vec::new(),
    }
}

pub fn in_tag(host: &dyn Host, s: &ItemStack, tag: &str) -> bool {
    let tags = host.tags();
    let Some(key) = Identifier::parse(tag).ok().and_then(|i| tags.key(&i)) else { return false };
    s.item().is_in_tag(tags, key.typed()).unwrap_or(false)
}

#[derive(Clone, Debug)]
pub struct Infusion {
    pub id: String,
    pub input: Part,
    pub ingredients: Vec<Part>,
    /// Awakening only: item and count.
    pub essences: Vec<(String, u32)>,
    pub result: (String, u32),
    pub transfer: bool,
}

#[derive(Clone, Debug)]
pub struct Enchanting {
    pub id: String,
    pub ingredients: Vec<Part>,
    pub counts: Vec<u32>,
    pub enchantment: String,
}

#[derive(Clone, Debug)]
pub struct Spawning {
    pub id: String,
    pub input: Part,
    pub count: u32,
    pub entities: Vec<(String, u32)>,
}

#[derive(Clone, Debug)]
pub struct Extraction {
    pub id: String,
    pub input: Part,
    pub soul: String,
    pub souls: f64,
}

#[derive(Clone, Debug)]
pub struct Reprocessing {
    pub id: String,
    pub input: Part,
    pub result: (String, u32),
}

#[derive(Default)]
pub struct Book {
    pub infusion: Vec<Infusion>,
    pub awakening: Vec<Infusion>,
    pub reprocessor: Vec<Reprocessing>,
    pub extraction: Vec<Extraction>,
    pub spawning: Vec<Spawning>,
    pub enchanting: Vec<Enchanting>,
}

static SERVER: Mutex<Option<Arc<Book>>> = Mutex::new(None);
static CLIENT: Mutex<Option<Arc<Book>>> = Mutex::new(None);

pub fn forget() {
    *SERVER.lock().unwrap() = None;
    *CLIENT.lock().unwrap() = None;
}

pub fn server(host: &dyn Host) -> Arc<Book> {
    of(host, &SERVER)
}
pub fn client(host: &dyn Host) -> Arc<Book> {
    of(host, &CLIENT)
}

fn of(host: &dyn Host, cache: &Mutex<Option<Arc<Book>>>) -> Arc<Book> {
    if let Some(b) = cache.lock().unwrap().as_ref() {
        return b.clone();
    }
    let book = Arc::new(read(host));
    if !book.infusion.is_empty() {
        *cache.lock().unwrap() = Some(book.clone());
    }
    book
}

fn pair(j: &Value) -> Option<(String, u32)> {
    Some((j["id"].as_str()?.to_owned(), j["count"].as_u64().unwrap_or(1) as u32))
}

fn read(host: &dyn Host) -> Book {
    let mut book = Book::default();
    let each = |kind: &str, f: &mut dyn FnMut(String, &Value) -> Option<()>| {
        for r in host.recipes_of_type(&id(kind)).iter() {
            let _ = f(r.id.clone(), &r.json);
        }
    };
    let parts = |j: &Value| j.as_array().map(|a| a.iter().filter_map(Part::read).collect::<Vec<_>>());
    for awakening in [false, true] {
        let mut list = Vec::new();
        each(if awakening { "awakening" } else { "infusion" }, &mut |id, j| {
            list.push(Infusion {
                id,
                input: Part::read(&j["input"])?,
                ingredients: parts(&j["ingredients"])?,
                essences: j["essences"].as_array().map(|a| a.iter().filter_map(pair).collect()).unwrap_or_default(),
                result: pair(&j["result"])?,
                transfer: j["transfer_nbt"].as_bool().unwrap_or(false),
            });
            Some(())
        });
        if awakening { book.awakening = list } else { book.infusion = list }
    }
    each("reprocessor", &mut |id, j| {
        book.reprocessor.push(Reprocessing { id, input: Part::read(&j["input"])?, result: pair(&j["result"])? });
        Some(())
    });
    each("soul_extraction", &mut |id, j| {
        let o = &j["output"];
        book.extraction.push(Extraction { id, input: Part::read(&j["input"])?, soul: o["type"].as_str()?.to_owned(), souls: o["souls"].as_f64()? });
        Some(())
    });
    each("soulium_spawner", &mut |id, j| {
        let entities = j["entities"].as_array()?.iter().filter_map(|e| Some((e["entity"].as_str()?.to_owned(), e["weight"].as_u64().unwrap_or(1) as u32))).collect();
        book.spawning.push(Spawning { id, input: Part::read(&j["input"])?, count: j["count"].as_u64().unwrap_or(1) as u32, entities });
        Some(())
    });
    each("enchanter", &mut |id, j| {
        let counts = j["counts"].as_array()?.iter().map(|c| c.as_u64().unwrap_or(1) as u32).collect();
        book.enchanting.push(Enchanting { id, ingredients: parts(&j["ingredients"])?, counts, enchantment: j["enchantment"].as_str()?.to_owned() });
        Some(())
    });
    book
}

/// Whether the filled cells and the ingredients pair off, one to one (`ISpecialRecipe.matches`, a shapeless match).
pub fn pair_off(host: &dyn Host, stacks: &[&ItemStack], parts: &[&Part]) -> bool {
    if stacks.len() != parts.len() {
        return false;
    }
    fn go(host: &dyn Host, stacks: &[&ItemStack], parts: &[&Part], used: &mut [bool]) -> bool {
        let Some((first, rest)) = stacks.split_first() else { return true };
        for i in 0..parts.len() {
            if !used[i] && parts[i].test(host, first) {
                used[i] = true;
                if go(host, rest, parts, used) {
                    return true;
                }
                used[i] = false;
            }
        }
        false
    }
    go(host, stacks, parts, &mut vec![false; parts.len()])
}

pub fn crop(name: &str) -> Option<&'static generated::Crop> {
    generated::CROPS.iter().find(|c| c.name == name)
}
