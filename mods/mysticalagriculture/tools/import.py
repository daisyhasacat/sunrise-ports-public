"""Builds this port's data and assets from Mystical Agriculture 7.0.24 (Forge 1.20.1) and its source (MIT).

    python3 -I tools/import.py MysticalAgriculture-1.20.1-7.0.24.jar <MysticalAgriculture source> <Cucumber source>

Writes assets/, data/ and src/generated.rs beside this folder.
"""
import json
import re
import shutil
import struct
import sys
from pathlib import Path
from zipfile import ZipFile

JAR, SRC, CSRC = Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3])
OUT = Path(__file__).resolve().parent.parent
NS = "mysticalagriculture"
A, D = f"assets/{NS}", f"data/{NS}"
JAVA = SRC / "src/main/java/com/blakebr0/mysticalagriculture"
TIERS = ("inferium", "prudentium", "tertium", "imperium", "supremium", "awakened_supremium")
HORIZONTAL = ("north", "south", "west", "east")
RENAMED = {"minecraft:grass": "minecraft:short_grass", "minecraft:scute": "minecraft:turtle_scute",
           "minecraft:chain": "minecraft:iron_chain"}
ENCHANTMENTS = {"minecraft:sweeping": "minecraft:sweeping_edge"}
TAGS = {"forge:glass": "c:glass_blocks", "forge:glass/colorless": "c:glass_blocks/colorless",
        "forge:leather": "c:leathers", "forge:stone": "c:stones"}
TAG_ITEMS = {"forge:storage_blocks/quartz": "minecraft:quartz_block"}

for folder in ("assets", "data"):
    shutil.rmtree(OUT / folder, ignore_errors=True)

jar = ZipFile(JAR)
names = [n for n in jar.namelist() if not n.endswith("/")]


def read(path):
    return json.loads(jar.read(path))


def write(path, data):
    dest = OUT / path
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_bytes(data)


def put(path, data):
    write(path, (json.dumps(data, indent=2, ensure_ascii=False) + "\n").encode())


def java(name):
    return (JAVA / f"{name}.java").read_text()


def rid(x):
    return RENAMED.get(x, x)


def tag(x):
    if x in TAGS:
        return TAGS[x]
    return "c:" + x[6:] if x.startswith("forge:") else x


# ---- Crops

TIER_VALUE = {"ELEMENTAL": 1, "ONE": 1, "TWO": 2, "THREE": 3, "FOUR": 4, "FIVE": 5}
crops = {}
src = java("lib/ModCrops")
for m in re.finditer(r'Crop (\w+) = new Crop\(new ResourceLocation\(MOD_ID, "(\w+)"\), CropTier\.(\w+), CropType\.(\w+), (.*)\);', src):
    const, name, tier, kind, rest = m.groups()
    color = re.search(r"0x([0-9A-F]{6})", rest)
    mat = re.search(r'LazyIngredient\.(item|tag)\("([^"]+)"(?:, (.*))?\)$', rest)
    how, what, nbt = mat.groups()
    if nbt and "MobSoul" in nbt:
        soul = re.search(r"ModMobSoulTypes\.(\w+)", nbt).group(1)
        material = {"item": f"{NS}:soul_jar", "soul": soul}
    elif nbt:
        material = {"item": f"{NS}:experience_capsule", "experience": 1200}
    elif how == "tag":
        material = {"item": TAG_ITEMS[what]} if what in TAG_ITEMS else {"tag": tag(what)}
    else:
        material = {"item": rid(what)}
    crops[const] = {"name": name, "tier": tier, "kind": kind, "color": int(color.group(1), 16) if color else None,
                    "material": material, "mods": []}
order = []
for m in re.finditer(r"registry\.register\((?:withRequiredMods\()?(\w+)((?:, \"\w+\")*)\)", src):
    c = crops[m.group(1)]
    c["mods"] = re.findall(r'"(\w+)"', m.group(2))
    order.append(c)
order.sort(key=lambda c: TIER_VALUE[c["tier"]])
by_name = {c["name"]: c for c in order}

souls = []
ssrc = java("lib/ModMobSoulTypes")
sets = {m.group(1): re.findall(r'"(\w+:\w+)"', m.group(2)) for m in re.finditer(r"(\w+_IDS) = Sets\.newHashSet\((.*)\);", ssrc)}
for m in re.finditer(r'MobSoulType (\w+) = new MobSoulType\(new ResourceLocation\(MOD_ID, "(\w+)"\), (?:(\w+_IDS), "(\w+)"|new ResourceLocation\("([^"]+)"\)), (\d+), (\w+)\);', ssrc):
    const, name, ids, label, one, need, color = m.groups()
    souls.append({"const": const, "name": name, "ids": sets[ids] if ids else [one], "label": label or "",
                  "need": int(need), "color": int(color, 0),
                  "mods": ["thermal"] if name in ("blizz", "blitz", "basalz") else []})
soul_by_const = {s["const"]: s for s in souls}
for c in order:
    if "soul" in c["material"]:
        s = soul_by_const[c["material"]["soul"]]
        c["material"] = {"item": f"{NS}:soul_jar", "soul": f"{NS}:{s['name']}", "souls": float(s["need"])}

ESSENCE = {1: "inferium", 2: "prudentium", 3: "tertium", 4: "imperium", 5: "supremium"}


def crop_mods(c):
    return [{"type": "neoforge:or", "values": [{"type": "neoforge:mod_loaded", "modid": m} for m in c["mods"]]}] if c["mods"] else []


def has_material(c):
    m = c["material"]
    if "tag" in m:
        return [{"type": "neoforge:not", "value": {"type": "neoforge:tag_empty", "tag": m["tag"]}}]
    if "soul" in m or "experience" in m:
        return []
    if "item" in m and m["item"].split(":")[0] not in ("minecraft", NS):
        return [{"type": "neoforge:mod_loaded", "modid": m["item"].split(":")[0]}]
    return []


# ---- Recipes

def ingredient(x):
    """This port's own machine recipes: {item}, {tag}, {soul, souls} or {experience}."""
    if x.get("type", "").endswith(":crop_component"):
        c = by_name[x["crop"].split(":")[1]]
        what = x["component"]
        if what == "material":
            return c["material"]
        if what == "essence":
            return {"item": f"{NS}:{ESSENCE[TIER_VALUE[c['tier']]]}_essence"}
        return {"item": f"{NS}:{'prosperity' if c['kind'] == 'RESOURCE' else 'soulium'}_seed_base"}
    if x.get("type") == "forge:partial_nbt":
        return {"item": f"{NS}:soul_jar", "soul": x["nbt"]["Type"], "souls": x["nbt"]["Souls"]}
    if "tag" in x:
        return {"item": TAG_ITEMS[x["tag"]]} if x["tag"] in TAG_ITEMS else {"tag": tag(x["tag"])}
    return {"item": rid(x["item"])}


def shown(i):
    """An ingredient as recipe viewers read one."""
    return i["item"] if "item" in i else "#" + i["tag"]


def plain(x):
    i = ingredient(x)
    assert "soul" not in i and "experience" not in i
    return i["item"] if "item" in i else "#" + i["tag"]


def result(x):
    r = {"id": rid(x["item"])}
    if x.get("count", 1) != 1:
        r["count"] = x["count"]
    return r


dropped = {}
written = 0


def foreign(x):
    """Items of mods that may be absent."""
    return x.split(":")[0] not in ("minecraft", NS)


def conditions(j):
    out = []
    for c in j.get("conditions", []):
        t = c["type"].split(":")[1]
        if t == "crop_enabled":
            out += crop_mods(by_name[c["crop"].split(":")[1]])
        elif t == "crop_has_material":
            out += has_material(by_name[c["crop"].split(":")[1]])
        elif t == "augment_enabled":
            pass
        elif t == "mod_loaded":
            out.append({"type": "neoforge:mod_loaded", "modid": c["modid"]})
        elif t == "not":
            v = c["value"]
            assert v["type"] == "forge:tag_empty", v
            out.append({"type": "neoforge:not", "value": {"type": "neoforge:tag_empty", "tag": tag(v["tag"])}})
        elif t in ("seed_crafting_recipes_enabled", "item_exists"):
            return None
        else:
            raise ValueError(c)
    return [c for i, c in enumerate(out) if c not in out[:i]]


for n in names:
    if not n.startswith(f"{D}/recipes/") or not n.endswith(".json"):
        continue
    j = read(n)
    t = j["type"].split(":")[-1]
    cond = conditions(j)
    if cond is None:
        dropped[n] = "off in the configuration" if "seed/crafting" in n else "needs Patchouli"
        continue
    if t == "shaped_tag":
        wanted = tag(j["result"]["tag"])
        cond.append({"type": "neoforge:not", "value": {"type": "neoforge:tag_empty", "tag": wanted}})
    r = None
    if t in ("crafting_shaped", "shaped_no_mirror", "shaped_transfer_damage", "shaped_transfer_nbt", "shaped_tag"):
        w = max(map(len, j["pattern"]))
        pattern = [row.ljust(w) for row in j["pattern"]]
        # Cucumber's rule neither mirrors nor trims: where the items lie in the grid tells recipes apart.
        edges = (pattern[0], pattern[-1], "".join(r[0] for r in pattern), "".join(r[-1] for r in pattern))
        mirror_same = all(row == row[::-1] for row in pattern) and all(e.strip() for e in edges)
        r = {"pattern": pattern, "key": {k: plain(v) for k, v in j["key"].items()}}
        # The custom rule needs its items' keys at startup, so other mods' items stay with the game's rule.
        others = [i for i in (*r["key"].values(), j["result"].get("item", "")) if i and not i.startswith("#") and foreign(i)]
        for m in {i.split(":")[0] for i in others}:
            cond.append({"type": "neoforge:mod_loaded", "modid": m})
        if t == "crafting_shaped" or t == "shaped_no_mirror" and (mirror_same or others):
            r = {"type": "minecraft:crafting_shaped", "category": "misc", **r, "result": result(j["result"])}
        else:
            r = {"type": f"{NS}:shaped", **r}
            if t == "shaped_tag":
                r["result_tag"] = wanted
                r["count"] = j["result"].get("count", 1)
            else:
                r["result"] = result(j["result"])
            if t == "shaped_transfer_damage":
                r["transfer"] = "nbt" if j.get("transfer_nbt") else "damage"
            if t == "shaped_transfer_nbt":
                r["transfer"] = "slot"
                r["transfer_slot"] = j.get("transfer_slot", 4)
    elif t == "crafting_shapeless":
        r = {"type": "minecraft:crafting_shapeless", "category": "misc",
             "ingredients": [plain(x) for x in j["ingredients"]], "result": result(j["result"])}
    elif t == "smelting":
        r = {"type": "minecraft:smelting", "category": "misc", "ingredient": plain(j["ingredient"]),
             "result": {"id": j["result"]}, "experience": j["experience"], "cookingtime": j["cookingtime"]}
    elif t == "stonecutting":
        r = {"type": "minecraft:stonecutting", "ingredient": plain(j["ingredient"]),
             "result": {"id": j["result"], **({"count": j["count"]} if j["count"] != 1 else {})}}
    elif t == "farmland_till":
        r = {"type": f"{NS}:farmland_till", "ingredients": ["#minecraft:hoes", *(plain(x) for x in j["ingredients"][1:])],
             "result": result(j["result"])}
    elif t == "soul_jar_empty":
        r = {"type": f"{NS}:soul_jar_empty"}
    elif t == "infusion":
        r = {"type": j["type"], "input": ingredient(j["input"]), "ingredients": [ingredient(x) for x in j["ingredients"]],
             "result": result(j["result"])}
        if j.get("transfer_nbt"):
            r["transfer_nbt"] = True
    elif t == "awakening":
        r = {"type": j["type"], "input": ingredient(j["input"]), "ingredients": [ingredient(x) for x in j["ingredients"]],
             "essences": [result(x) for x in j["essences"]],
             "sized": [{"ingredient": x["item"], "count": x["count"]} for x in j["essences"]], "result": result(j["result"])}
        if j.get("transfer_nbt"):
            r["transfer_nbt"] = True
    elif t == "reprocessor":
        r = {"type": j["type"], "input": ingredient(j["input"]), "result": result(j["result"])}
    elif t == "soul_extraction":
        soul = next(x for x in souls if f"{NS}:{x['name']}" == j["output"]["type"])
        r = {"type": j["type"], "input": ingredient(j["input"]), "output": j["output"], "jar": {"id": f"{NS}:soul_jar", "components": {
            "minecraft:custom_data": {"Type": j["output"]["type"], "Souls": j["output"]["souls"]}}}}
        if foreign(str(r["input"].get("item", "minecraft:x"))):
            cond.append({"type": "neoforge:mod_loaded", "modid": r["input"]["item"].split(":")[0]})
        s = next(s for s in souls if f"{NS}:{s['name']}" == j["output"]["type"])
        if s["mods"]:
            cond.append({"type": "neoforge:mod_loaded", "modid": s["mods"][0]})
    elif t == "soulium_spawner":
        r = {"type": j["type"], "input": ingredient(j["input"]), "count": j["input"].get("count", 1), "entities": j["entities"],
             "sized": {"ingredient": shown(ingredient(j["input"])), "count": j["input"].get("count", 1)},
             "eggs": [{"id": e["entity"] + "_spawn_egg"} for e in j["entities"]]}
    elif t == "enchanter":
        r = {"type": j["type"], "ingredients": [ingredient(x) for x in j["ingredients"]],
             "counts": [x.get("count", 1) for x in j["ingredients"]],
             "sized": [{"ingredient": shown(ingredient(x)), "count": min(x.get("count", 1), 99)} for x in j["ingredients"]],
             "enchantment": ENCHANTMENTS.get(j["enchantment"], j["enchantment"])}
        r["name"] = "enchantment." + r["enchantment"].replace(":", ".")
        r["book"] = {"id": "minecraft:enchanted_book", "components": {"minecraft:stored_enchantments": {r["enchantment"]: 1}}}
    else:
        raise ValueError(j)
    cond = [c for i, c in enumerate(cond) if c not in cond[:i]]
    if t in ("infusion", "awakening", "reprocessor", "soul_extraction"):
        r["show"] = [shown(r["input"]), *map(shown, r.get("ingredients", []))]
    if cond:
        r = {"neoforge:conditions": cond, **r}
    put(n.replace("/recipes/", "/recipe/"), r)
    written += 1
print("recipes", written, "left out", len(dropped))

# ---- Loot

def loot_condition(c):
    if c["condition"] == "minecraft:match_tool":
        return "minecraft:tool/can_silk_touch"
    return {"type": c["condition"], **{k: v for k, v in c.items() if k != "condition"}}


def loot(x):
    if isinstance(x, list):
        return [loot(v) for v in x]
    if not isinstance(x, dict):
        return x
    x = {k: loot(v) for k, v in x.items() if k not in ("conditions", "functions")} | {
        k: v for k, v in x.items() if k in ("conditions", "functions")}
    if "conditions" in x:
        cs = [loot_condition(c) for c in x.pop("conditions")]
        x["condition"] = cs[0] if len(cs) == 1 else {"type": "minecraft:all_of", "terms": cs}
    if "functions" in x:
        fs = [{"type": f["function"], **{k: v for k, v in f.items() if k not in ("function", "conditions")}} for f in x.pop("functions")]
        x["modifier"] = fs[0] if len(fs) == 1 else fs
    return x


for n in names:
    if n.startswith(f"{D}/loot_tables/blocks/"):
        j = loot(read(n))
        for p in j["pools"]:
            p.pop("name", None)
        put(n.replace("/loot_tables/", "/loot_table/"), j)

# ---- Assets

BLANKS = {}
for n in names:
    if n.startswith(f"{A}/textures/models/armor/"):
        m = re.match(r".*/(\w+)_layer_(\d)\.png", n)
        for sub in ("humanoid", "humanoid_baby") if m.group(2) == "1" else ("humanoid_leggings",):
            write(f"{A}/textures/entity/equipment/{sub}/{m.group(1)}.png", jar.read(n))
    elif n.startswith((f"{A}/textures/block/", f"{A}/textures/item/", f"{A}/textures/gui/", f"{A}/textures/jei/")):
        write(n, jar.read(n))
for n in names:
    if n.startswith(f"{A}/blockstates/"):
        put(n, read(n))
    elif n.startswith(f"{A}/models/"):
        m = read(n)
        m.pop("render_type", None)
        m.pop("overrides", None)
        put(n, m)
for t in TIERS:
    put(f"{A}/equipment/{t}.json", {"layers": {k: [{"texture": f"{NS}:{t}"}] for k in ("humanoid", "humanoid_baby", "humanoid_leggings")}})

cres = CSRC / "src/main/resources/assets/cucumber"
write(f"{A}/textures/gui/widgets.png", (cres / "textures/gui/widgets.png").read_bytes())
write(f"{A}/sounds/watering_can.ogg", (cres / "sounds/watering_can.ogg").read_bytes())
put(f"{A}/sounds.json", {"watering_can": {"sounds": [f"{NS}:watering_can"]}})

AUG = {}
TYPES = {}
for f in (JAVA / "augment").glob("*.java"):
    s = f.read_text()
    m = re.search(r"super\(id, tier, EnumSet\.of\(([^)]*)\), (.*)\);", s)
    kinds = re.findall(r"AugmentType\.(\w+)", m.group(1))
    colors = re.findall(r"(getColor\()?0x([0-9A-F]+)", m.group(2))
    div = re.search(r"\(float\) tier / (\d)", s)
    TYPES[f.stem] = (kinds, [int(c, 16) for _, c in colors], int(div.group(1)) if div else None)


def saturate(color, by):
    """ColorHelper.saturate: scales HSB saturation."""
    import colorsys
    r, g, b = ((color >> s & 255) / 255 for s in (16, 8, 0))
    h, s, v = colorsys.rgb_to_hsv(r, g, b)
    r, g, b = colorsys.hsv_to_rgb(h, s * by, v)
    return int(r * 255 + .5) << 16 | int(g * 255 + .5) << 8 | int(b * 255 + .5)


print((CSRC / "src/main/java/com/blakebr0/cucumber/helper/ColorHelper.java").read_text().split("saturate")[1][:400])
augments = []
for m in re.finditer(r'new (\w+Augment)\(new ResourceLocation\(MOD_ID, "(\w+)"\), (\d)(?:,\s+(\d))?\)', java("lib/ModAugments")):
    cls, name, tier, amp = m.groups()
    kinds, colors, div = TYPES[cls]
    by = min(int(tier) / div, 1) if div else 1
    augments.append({"name": name, "class": cls[:-7], "tier": int(tier), "amp": int(amp or 0), "kinds": kinds,
                     "colors": [saturate(c, by) if div else c for c in colors]})


def model(name):
    return {"type": "minecraft:model", "model": f"{NS}:item/{name}"}


def constant(rgb):
    return {"type": "minecraft:constant", "value": rgb - (1 << 24)}


def item_model(name, tints=None, m=None):
    m = m or model(name)
    if tints:
        m["tints"] = tints
    put(f"{A}/items/{name}.json", {"model": m})


def stages(name, count):
    return {"type": "minecraft:range_dispatch", "property": f"{NS}:fill", "fallback": model(name),
            "entries": [{"threshold": i, "model": model(f"{name}_{i}")} for i in range(1, count + 1)]}


def drop(name, **extra):
    return {"type": "minecraft:item", "name": name, **extra}


for c in order:
    put(f"{D}/loot_table/blocks/{c['name']}_crop.json", {"type": "minecraft:block", "pools": [
        {"rolls": 1, "entries": [drop(f"{NS}:{c['name']}_seeds")]},
        {"rolls": 1, "entries": [drop(f"{NS}:{c['name']}_essence")], "condition": {
            "type": "minecraft:match_block", "blocks": f"{NS}:{c['name']}_crop", "state": {"age": "7"}}}]})
for t in TIERS[:5]:
    put(f"{D}/loot_table/blocks/{t}_farmland.json", {"type": "minecraft:block", "pools": [{"rolls": 1, "entries": [
        {"type": "minecraft:alternatives", "children": [drop(f"{NS}:{t}_farmland", condition="minecraft:tool/can_silk_touch"), drop("minecraft:dirt")]}]}]})
# No loot table in the jar: soul glass drops nothing.
put(f"{D}/loot_table/blocks/soul_glass.json", {"type": "minecraft:block", "pools": []})

# ---- Languages

for n in names:
    if not n.startswith(f"{A}/lang/"):
        continue
    l = read(n)
    en = read(f"{A}/lang/en_us.json")
    get = lambda k: l.get(k, en.get(k, k))
    out = {k: v for k, v in l.items() if not k.startswith(("book.", "config.jade", "jei.desc.mysticalagriculture.crux"))}
    for c in order:
        label = get(f"crop.{NS}.{c['name']}")
        out[f"block.{NS}.{c['name']}_crop"] = get(f"block.{NS}.mystical_crop").replace("%s", label)
        if c["name"] != "inferium":
            out[f"item.{NS}.{c['name']}_essence"] = get(f"item.{NS}.mystical_essence").replace("%s", label)
        out[f"item.{NS}.{c['name']}_seeds"] = get(f"item.{NS}.mystical_seeds").replace("%s", label)
    for a in augments:
        out[f"item.{NS}.{a['name']}_augment"] = get(f"item.{NS}.augment").replace("%s", get(f"augment.{NS}.{a['name']}"))
    for k in ("passive", "hostile", "creative"):
        out[f"item.{NS}.{k}_soulium_dagger"] = get(f"item.{NS}.soulium_dagger")
    put(n, out)

# ---- Blocks

BLOCKS = []


def block(name, template, hardness=None, resistance=None, sounds=None, tool=True, item=True, **extra):
    props = {}
    if hardness is not None:
        props = {"hardness": hardness, "explosion_resistance": resistance, "requires_tool": tool}
    if sounds:
        props["sounds"] = f"minecraft:{sounds}"
    props.update(extra.pop("properties", {}))
    j = {"template": f"minecraft:{template}", **({"properties": props} if props else {}), **extra}
    if not item:
        j["item"] = False
    put(f"{D}/sunrise/block/{name}.json", j)
    BLOCKS.append(name)
    if item and not (OUT / f"{A}/items/{name}.json").exists():
        assert f"{A}/models/item/{name}.json" in names, name
        item_model(name)


def boxes(text):
    out = []
    for f, v in re.findall(r"(cuboid|Shapes\.box)\(([^)]*)\)", text):
        n = [float(x) for x in v.split(",")]
        out.append([round(x / 16, 6) if f == "cuboid" else x for x in n])
    for v in re.findall(r"Block\.box\(([^)]*)\)", text):
        out.append([float(x.strip().rstrip("D")) / 16 for x in v.split(",")])
    return [b for b in out if all(b[i] < b[i + 3] for i in range(3))]


def shaped(name):
    b = boxes(java(f"block/{name}"))
    assert b, name
    return {"shapes": {"default": b}, "collision_shapes": {"default": b}}


for t in ("prosperity", *TIERS, "soulium"):
    block(f"{t}_block", "stone", 4.0, 5.0 if t == "imperium" else 6.0)
    block(f"{t}_ingot_block", "iron_block", 5.0, 6.0)
    block(f"{t}_gemstone_block", "iron_block", 5.0, 6.0)
for t in TIERS[:5]:
    item_model(f"{t}_farmland", [constant({"inferium": 0x748E00, "prudentium": 0x008C23, "tertium": 0xB74900,
                                           "imperium": 0x007FDB, "supremium": 0xC40000}[t])])
    block(f"{t}_farmland", "farmland")
    block(f"{t}_growth_accelerator", "stone", 5.0, 8.0)
facing = {"facing": {"type": "enum", "values": list(HORIZONTAL)}}
running = {**facing, "running": {"type": "boolean"}}
for t in TIERS:
    block(f"{t}_furnace", "stone", 3.5, 3.5, state_properties={**facing, "lit": {"type": "boolean"}},
          default_state={"facing": "north", "lit": "false"})
for t, d in (("prosperity", "lapis_ore"), ("inferium", "lapis_ore")):
    block(f"{t}_ore", d, 3.0, 3.0)
    block(f"deepslate_{t}_ore", f"deepslate_{d}", 4.5, 3.0)
block("soulium_ore", "diamond_ore", 3.0, 3.0)
for s, h in (("soulstone", 1.5), ("soulstone_cobble", 2.0), ("soulstone_bricks", 1.5), ("soulstone_cracked_bricks", 1.5),
             ("soulstone_chiseled_bricks", 1.5), ("soulstone_smooth", 1.5)):
    block(s, "stone", h, 6.0)
block("soul_glass", "glass", 0.3, 0.3, tool=False)
for s, h in (("soulstone", 1.5), ("soulstone_cobble", 2.0), ("soulstone_bricks", 1.5), ("soulstone_smooth", 1.5)):
    block(f"{s}_slab", "stone_slab", h, 6.0)
for s, h in (("soulstone", 1.5), ("soulstone_cobble", 2.0), ("soulstone_bricks", 1.5)):
    block(f"{s}_stairs", "stone_stairs", h, 6.0)
for s, h in (("soulstone_cobble", 2.0), ("soulstone_bricks", 1.5)):
    block(f"{s}_wall", "cobblestone_wall", h, 6.0)
block("witherproof_block", "stone", 20.0, 2000.0)
block("witherproof_bricks", "stone", 20.0, 2000.0)
block("witherproof_glass", "glass", 18.0, 2000.0)
clear = {"properties": {"occludes": False}}
block("infusion_pedestal", "stone", 10.0, 12.0, **clear, **shaped("InfusionPedestalBlock"))
block("infusion_altar", "stone", 10.0, 12.0, **clear, **shaped("InfusionAltarBlock"))
block("awakening_pedestal", "stone", 10.0, 12.0, **clear, **shaped("AwakeningPedestalBlock"))
block("awakening_altar", "stone", 10.0, 12.0, **clear, **shaped("AwakeningAltarBlock"))
block("essence_vessel", "stone", 10.0, 12.0, **clear, **shaped("EssenceVesselBlock"))
north = {"default_state": {"facing": "north"}, "state_properties": facing}
block("tinkering_table", "stone", 10.0, 12.0, **clear, **north, **shaped("TinkeringTableBlock"))
block("enchanter", "stone", 3.5, 3.5, **clear, **north, **shaped("EnchanterBlock"))
block("machine_frame", "stone", 1.5, 6.0, **clear)
for m in ("seed_reprocessor", "soul_extractor", "harvester"):
    block(m, "iron_block", 3.5, 3.5, state_properties=running, default_state={"facing": "north", "running": "false"})
block("soulium_spawner", "iron_block", 3.5, 3.5, **clear, state_properties=running,
      default_state={"facing": "north", "running": "false"})
for c in order:
    block(f"{c['name']}_crop", "wheat", item=False, block_item=f"{NS}:{c['name']}_seeds",
          shapes={"default": [[0, 0, 0, 1, .25, 1]]}, collision_shapes={"default": []})

for f in (OUT / A / "blockstates").glob("*.json"):
    if f.stem not in BLOCKS:
        f.unlink()

# ---- Items

ITEMS = {}


def item(name, template="brick", tints=None, m=None, **extra):
    put(f"{D}/sunrise/item/{name}.json", {"template": f"minecraft:{template}", **extra})
    ITEMS[name] = template
    if not (OUT / f"{A}/items/{name}.json").exists():
        if m is None:
            assert f"{A}/models/item/{name}.json" in names, name
        item_model(name, tints, m)


SPECIAL = re.findall(r'register\("(\w+)"(?:, (.*))?\);', java("init/ModItems"))
AGGLO = {"air": "AIR", "earth": "EARTH", "water": "WATER", "fire": "FIRE"}
TOOL_TIER = {"inferium": (2000, 9, 4, 12), "prudentium": (2800, 11, 6, 14), "tertium": (4000, 14, 9, 16),
             "imperium": (6000, 19, 13, 18), "supremium": (0, 25, 20, 20), "awakened_supremium": (0, 30, 25, 22)}


def attributes(damage, speed):
    return [{"type": "minecraft:attack_damage", "id": "minecraft:base_attack_damage", "amount": damage, "operation": "add_value", "slot": "mainhand"},
            {"type": "minecraft:attack_speed", "id": "minecraft:base_attack_speed", "amount": speed, "operation": "add_value", "slot": "mainhand"}]


def held(animation):
    """Lets the item be used for as long as it is held; the code does the rest."""
    return {"minecraft:consumable": {"consume_seconds": 3600.0, "animation": animation, "has_consume_particles": False,
                                     "sound": "minecraft:intentionally_empty"}}


def durable(uses):
    return {"minecraft:max_damage": uses} if uses else {"!minecraft:max_damage": {}, "!minecraft:damage": {}}


for name, code in SPECIAL:
    if name == "infusion_crystal":
        item(name, "iron_pickaxe", [{"type": f"{NS}:crystal"}], max_stack_size=1, components={
            "minecraft:max_damage": 999, "!minecraft:tool": {}, "!minecraft:attribute_modifiers": {},
            "!minecraft:enchantable": {}, "!minecraft:repairable": {}, "!minecraft:weapon": {}})
    elif name == "master_infusion_crystal":
        item(name, max_stack_size=1, components={"minecraft:enchantment_glint_override": True})
    elif name == "soul_jar":
        item(name, max_stack_size=1, m=stages(name, 9))
        j = json.loads((OUT / f"{A}/items/{name}.json").read_text())
        for e in j["model"]["entries"]:
            e["model"]["tints"] = [constant(0xFFFFFF), {"type": f"{NS}:soul"}]
        put(f"{A}/items/{name}.json", j)
    elif name == "experience_capsule":
        item(name, max_stack_size=1, m=stages(name, 10))
    elif name.endswith("_agglomeratio") and name.split("_")[0] in AGGLO:
        item(name, tints=[constant(crops[AGGLO[name.split("_")[0]]]["color"])])
    elif name == "wand":
        item(name, max_stack_size=1)
    elif name == "watering_can":
        item(name, max_stack_size=1, components=held("none"))
    elif "soulium_dagger" in name:
        basic = name == "soulium_dagger"
        damage = {"soulium_dagger": 3, "creative_soulium_dagger": 65}.get(name, 6) + 3
        uses = {"soulium_dagger": 400, "creative_soulium_dagger": 0}.get(name, 800)
        item(name, "iron_sword", components={"minecraft:attribute_modifiers": attributes(damage, -2.4), **durable(uses),
             "minecraft:enchantable": 15, "minecraft:repairable": {"items": f"{NS}:soulium_ingot"}})
    elif name == "diamond_sickle":
        item(name, "diamond_hoe", components={"minecraft:attribute_modifiers": attributes(7, -3.0), "minecraft:tool": {"rules": [
            {"blocks": f"#{NS}:mineable/sickle", "speed": 4.0, "correct_for_drops": True}]}})
    elif name == "diamond_scythe":
        item(name, "diamond_sword", components={"minecraft:attribute_modifiers": attributes(7, -2.8)})
    else:
        item(name)

for t in TIERS:
    uses, speed, bonus, ench = TOOL_TIER[t]
    n = TIERS.index(t) + 1
    level = min(n, 5)
    common = {**durable(uses), "minecraft:enchantable": ench, "minecraft:repairable": {"items": f"{NS}:{t}_ingot"}}

    def tool(kind, template, damage, rate, mine=None, mult=1.0):
        c = {**common, "minecraft:attribute_modifiers": attributes(damage, rate)}
        if mine:
            rules = [{"blocks": "#minecraft:incorrect_for_netherite_tool", "correct_for_drops": False}] if kind != "sickle" else []
            c["minecraft:tool"] = {"rules": rules + [{"blocks": mine, "speed": speed * mult, "correct_for_drops": True}]}
        item(f"{t}_{kind}", template, max_stack_size=1, components=c)

    tool("sword", "netherite_sword", 3 + bonus, -2.4)
    for k, d, s in (("pickaxe", 1, -2.8), ("shovel", 1.5, -3.0), ("axe", 6, -3.0)):
        tool(k, f"netherite_{k}", d + bonus, s, f"#minecraft:mineable/{k}")
    tool("hoe", "netherite_hoe", bonus, level - 1.0, "#minecraft:mineable/hoe")
    item(f"{t}_staff")
    item(f"{t}_watering_can", max_stack_size=1, components=held("none"))
    bow = model(f"{t}_bow")
    pulls = [model(f"{t}_bow_pulling_{i}") for i in range(3)]
    item(f"{t}_bow", "bow", max_stack_size=1, components={**common, **held("bow")}, m={
        "type": "minecraft:condition", "property": "minecraft:using_item", "on_false": bow,
        "on_true": {"type": "minecraft:range_dispatch", "property": "minecraft:use_duration", "scale": 0.05, "fallback": pulls[0],
                    "entries": [{"threshold": 0.65, "model": pulls[1]}, {"threshold": 0.9, "model": pulls[2]}]}})
    pulls = [model(f"{t}_crossbow_pulling_{i}") for i in range(3)]
    item(f"{t}_crossbow", "crossbow", max_stack_size=1, components={**common, **held("crossbow")}, m={
        "type": "minecraft:select", "property": "minecraft:charge_type",
        "cases": [{"when": "arrow", "model": model(f"{t}_crossbow_arrow")}, {"when": "rocket", "model": model(f"{t}_crossbow_firework")}],
        "fallback": {"type": "minecraft:condition", "property": "minecraft:using_item", "on_false": model(f"{t}_crossbow"),
                     "on_true": {"type": "minecraft:range_dispatch", "property": "minecraft:crossbow/pull", "fallback": pulls[0],
                                 "entries": [{"threshold": 0.58, "model": pulls[1]}, {"threshold": 1.0, "model": pulls[2]}]}}})
    item(f"{t}_shears", "shears", max_stack_size=1, components=dict(common))
    item(f"{t}_fishing_rod", "fishing_rod", max_stack_size=1, components=dict(common), m={
        "type": "minecraft:condition", "property": "minecraft:fishing_rod/cast", "on_false": model(f"{t}_fishing_rod"),
        "on_true": model(f"{t}_fishing_rod_cast")})
    tool("sickle", "netherite_hoe", 4 + bonus, -3.0, f"#{NS}:mineable/sickle", .5)
    tool("scythe", "netherite_sword", 4 + bonus, -2.8)

ARMOR = {"inferium": (40, (3, 8, 6, 4), 2.0, 0), "prudentium": (60, (4, 8, 7, 4), 2.25, 0), "tertium": (80, (4, 9, 8, 5), 2.5, 0),
         "imperium": (140, (5, 9, 8, 5), 2.75, 0), "supremium": (280, (5, 10, 8, 6), 3.0, 0),
         "awakened_supremium": (320, (6, 12, 10, 8), 3.5, 0.1)}
for t in TIERS:
    factor, defense, tough, knock = ARMOR[t]
    for i, (kind, slot, base) in enumerate((("helmet", "head", 13), ("chestplate", "chest", 16), ("leggings", "legs", 15), ("boots", "feet", 11))):
        a = [{"type": f"minecraft:{k}", "id": f"minecraft:armor.{kind}", "amount": v, "operation": "add_value", "slot": slot}
             for k, v in (("armor", defense[i]), ("armor_toughness", tough), ("knockback_resistance", knock)) if v]
        item(f"{t}_{kind}", f"netherite_{kind}", max_stack_size=1, components={
            "minecraft:max_damage": base * factor, "minecraft:enchantable": TOOL_TIER[t][3],
            "minecraft:repairable": {"items": f"{NS}:{t}_ingot"}, "minecraft:attribute_modifiers": a, "!minecraft:damage_resistant": {},
            "minecraft:equippable": {"slot": slot, "asset_id": f"{NS}:{t}", "equip_sound": "minecraft:item.armor.equip_gold"}})

for c in order:
    tints = [constant(c["color"])] if c["color"] is not None else None
    if c["name"] != "inferium":
        item(f"{c['name']}_essence", tints=tints)
    item(f"{c['name']}_seeds", tints=[dict(t) for t in tints] if tints else None, block=f"{NS}:{c['name']}_crop")
for a in augments:
    item(f"{a['name']}_augment", tints=[constant(a["colors"][1]), constant(a["colors"][0])])

# ---- Tags

TOOL_TAGS = {"swords": "sword", "pickaxes": "pickaxe", "axes": "axe", "shovels": "shovel", "hoes": "hoe"}


def fix_tag(v):
    if isinstance(v, dict):
        return {**v, "id": fix_tag(v["id"])}
    if v.startswith("#"):
        return "#" + tag(v[1:])
    return rid(v)


gathered = {}


def add_tag(path, values):
    have = gathered.setdefault(path, [])
    have += [v for v in values if v not in have]


registered = {f"{NS}:{n}" for n in (*BLOCKS, *ITEMS)}
for n in names:
    m = re.match(r"data/(\w+)/tags/(blocks|items)/(.*)\.json", n)
    if not m:
        continue
    space, kind, path = m.groups()
    kind = kind[:-1]
    values = [fix_tag(v) for v in read(n)["values"]]
    values = [v for v in values if not (isinstance(v, str) and v.startswith(NS + ":") and v not in registered)]
    full = tag(f"{space}:{path}")
    space, path = full.split(":")
    if not values:
        continue
    if space == "c":
        # A tag of other mods' names for our things; a Forge group tag's own members.
        values = [v if not (isinstance(v, str) and v.startswith("#")) else {"id": v, "required": False} for v in values]
    add_tag(f"data/{space}/tags/{kind}/{path}.json", values)
gear = lambda *kinds: [f"{NS}:{t}_{k}" for t in TIERS for k in kinds]
daggers = [f"{NS}:{p}soulium_dagger" for p in ("", "passive_", "hostile_", "creative_")]
add_tag(f"{D}/tags/item/essence_weapons.json", gear("sword", "scythe"))
add_tag(f"{D}/tags/item/soulium_daggers.json", daggers)
farmland = [f"{NS}:{t}_farmland" for t in TIERS[:5]]
for t in ("supports_crops", "supports_stem_crops", "grows_crops", "maintains_farmland"):
    if t != "maintains_farmland":
        add_tag(f"data/minecraft/tags/block/{t}.json", farmland)
add_tag(f"data/minecraft/tags/block/mineable/hoe.json", [])
sickle = json.loads((CSRC / "src/main/resources/data/cucumber/tags/blocks/mineable/sickle.json").read_text())["values"]
add_tag(f"{D}/tags/block/mineable/sickle.json", [fix_tag(v) for v in sickle])
for path, values in {
    "enchantable/durability": gear("sword", "pickaxe", "shovel", "axe", "hoe", "bow", "crossbow", "shears", "fishing_rod", "sickle", "scythe",
                                   "helmet", "chestplate", "leggings", "boots") + daggers + [f"{NS}:diamond_sickle", f"{NS}:diamond_scythe", f"{NS}:infusion_crystal"],
    "enchantable/bow": gear("bow"), "enchantable/crossbow": gear("crossbow"), "enchantable/fishing": gear("fishing_rod"),
    "enchantable/mining": gear("pickaxe", "shovel", "axe", "hoe", "sickle", "shears") + [f"{NS}:diamond_sickle"],
    "enchantable/mining_loot": gear("pickaxe", "shovel", "axe", "hoe", "sickle") + [f"{NS}:diamond_sickle"],
    "enchantable/melee_weapon": gear("sword", "scythe") + daggers + [f"{NS}:diamond_scythe"],
    "enchantable/sharp_weapon": gear("sword", "scythe", "axe") + daggers + [f"{NS}:diamond_scythe"],
    "enchantable/weapon": gear("sword", "scythe", "axe") + daggers + [f"{NS}:diamond_scythe"],
    "enchantable/fire_aspect": gear("sword", "scythe") + daggers + [f"{NS}:diamond_scythe"],
    "enchantable/sweeping": gear("sword", "scythe") + daggers + [f"{NS}:diamond_scythe"],
    "enchantable/vanishing": gear("sword", "pickaxe", "shovel", "axe", "hoe", "bow", "crossbow", "shears", "fishing_rod", "sickle", "scythe") + daggers,
    "head_armor": gear("helmet"), "chest_armor": gear("chestplate"), "leg_armor": gear("leggings"), "foot_armor": gear("boots"),
    "enchantable/head_armor": gear("helmet"), "enchantable/chest_armor": gear("chestplate"),
    "enchantable/leg_armor": gear("leggings"), "enchantable/foot_armor": gear("boots"),
    "enchantable/armor": gear("helmet", "chestplate", "leggings", "boots"),
    "enchantable/equippable": gear("helmet", "chestplate", "leggings", "boots"),
}.items():
    add_tag(f"data/minecraft/tags/item/{path}.json", values)
add_tag("data/c/tags/item/tools/shear.json", gear("shears"))
add_tag("data/c/tags/item/tools/fishing_rod.json", gear("fishing_rod"))
add_tag("data/c/tags/item/tools/bow.json", gear("bow"))
add_tag("data/c/tags/item/tools/crossbow.json", gear("crossbow"))
# AE2's Sunrise port keeps Fabric's names for these.
add_tag("data/c/tags/item/gems/certus_quartz.json", [{"id": "ae2:certus_quartz_crystal", "required": False}])
add_tag("data/c/tags/item/gems/fluix.json", [{"id": "ae2:fluix_crystal", "required": False}])
add_tag("data/c/tags/item/silicon.json", [{"id": "ae2:silicon", "required": False}])
for path, values in gathered.items():
    if values:
        put(path, {"values": values})
for path, values in ((f"{D}/tags/item/essence_furnaces.json", [f"{NS}:{t}_furnace" for t in TIERS]),):
    put(path, {"values": values})

# ---- Enchantments

for name, weight, supported, primary in (("mystical_enlightenment", 5, "#minecraft:enchantable/melee_weapon", f"#{NS}:essence_weapons"),
                                         ("soul_siphoner", 2, "#minecraft:enchantable/melee_weapon", f"#{NS}:soulium_daggers")):
    put(f"{D}/enchantment/{name}.json", {
        "description": {"translate": f"enchantment.{NS}.{name}"}, "supported_items": supported, "primary_items": primary,
        "weight": weight, "max_level": 5, "min_cost": {"base": 2, "per_level_above_first": 11},
        "max_cost": {"base": 22, "per_level_above_first": 11}, "anvil_cost": 2 if weight == 5 else 4, "slots": ["mainhand"], "effects": {}})
put("data/minecraft/tags/enchantment/non_treasure.json", {"values": [f"{NS}:mystical_enlightenment", f"{NS}:soul_siphoner"]})

# ---- World generation

def ore(name, states, size=8):
    put(f"{D}/worldgen/feature/{name}.json", {"type": "minecraft:ore", "size": size, "discard_chance_on_air_exposure": 0.0,
        "targets": [{"target": t, "state": f"{NS}:{s}"} for t, s in states]})


for t in ("inferium", "prosperity"):
    ore(f"{t}_ore", [({"predicate_type": "minecraft:tag_match", "tag": "minecraft:stone_ore_replaceables"}, f"{t}_ore"),
                     ({"predicate_type": "minecraft:tag_match", "tag": "minecraft:deepslate_ore_replaceables"}, f"deepslate_{t}_ore")])
# SoulstoneFeature is the ore feature with a chance (souliumOreChance) of soulium ore in each place.
ore("soulstone", [({"predicate_type": "minecraft:random_block_match", "block": "minecraft:netherrack", "probability": 0.05}, "soulium_ore"),
                  ({"predicate_type": "minecraft:block_match", "block": "minecraft:netherrack"}, "soulstone")], 64)
for n in names:
    if n.startswith(f"{D}/worldgen/placed_feature/"):
        put(n, read(n))
for name, biomes in (("inferium_ore", "is_overworld"), ("prosperity_ore", "is_overworld"), ("soulstone", "is_nether")):
    put(f"{D}/neoforge/biome_modifier/{name}.json", {"type": "neoforge:add_features", "biomes": f"#minecraft:{biomes}",
        "features": f"{NS}:{name}", "step": "underground_ores"})

# ---- Menus and the creative tab

for menu, slots, data in (("furnace", 3, 4), ("reprocessor", 4, 8), ("soul_extractor", 4, 8), ("harvester", 17, 8),
                          ("soulium_spawner", 3, 8), ("tinkering_table", 7, 1), ("enchanter", 4, 1)):
    put(f"{D}/sunrise/menu/{menu}.json", {"slots": slots, "data_slots": data})

tab = []
csrc = java("init/ModCreativeModeTabs")
consts = {}
for file in ("init/ModItems", "init/ModBlocks"):
    for m in re.finditer(r'RegistryObject<\w+> (\w+) = register\w*\("(\w+)"', java(file)):
        consts[m.group(1)] = m.group(2)
for line in csrc.splitlines():
    if "CropRegistry" in line and "for" in line:
        kind = "seeds" if "seeds" not in tab else "essence"
        tab.append(kind)
    elif "AugmentRegistry" in line and "for" in line:
        tab.append("augments")
    elif m := re.search(r"accept\(Mod(?:Items|Blocks)\.(\w+)", line):
        tab.append(consts[m.group(1)])
    elif (m := re.search(r"new ItemStack\(Mod(?:Items|Blocks)\.(\w+)\.get\(\)\)", line)) and "icon" not in line:
        tab.append(consts[m.group(1)])
print("tab", len(tab), [t for t in tab if t in ("seeds", "essence", "augments")])
shown = [c for c in order if not c["mods"]]
flat = []
for t in tab:
    flat += {"seeds": [f"{c['name']}_seeds" for c in shown], "essence": [f"{c['name']}_essence" for c in shown if c["name"] != "inferium"],
             "augments": [f"{a['name']}_augment" for a in augments]}.get(t, [t])
flat = [t for i, t in enumerate(flat) if t not in flat[:i]]
flat_missing = [n for n in (*BLOCKS, *ITEMS) if n not in flat and not n.endswith(("_crop", "_seeds", "_essence"))]
print("not in the tab", flat_missing)
put(f"{D}/sunrise/creative_tab/creative_tab.json", {"title": f"itemGroup.{NS}", "icon": f"{NS}:inferium_essence",
    "items": [f"{NS}:{t}" for t in flat if t in ITEMS or t in BLOCKS]})

# ---- JEI

for n in ("infusion", "reprocessor", "soulium_spawner", "enchanter"):
    write(f"{A}/textures/gui/jei_{n}.png", jar.read(f"{A}/textures/jei/{n}.png"))


def category(name, title, icon, size, texture, slots, texts=()):
    put(f"{A}/jei/categories/{name}.json", {"id": f"{NS}:{name}", "title": f"jei.category.{NS}.{title}", "icon": f"{NS}:{icon}",
        "catalysts": [f"{NS}:{icon}"], "recipe_type": f"{NS}:{name}", "size": size, "shapeless": False,
        "background": {"sprite": f"{NS}:gui/jei_{texture}", "uv": [0, 0, *size]}, "slots": list(slots), "texts": list(texts)})


def slot(x, y, path, role="input"):
    return {"x": x, "y": y, "role": role, "path": path, "max": 1, "one": True}


AROUND = [(7, 7), (33, 1), (59, 7), (65, 33), (59, 59), (33, 64), (7, 59), (1, 33)]
category("infusion", "infusion", "infusion_altar", [144, 81], "infusion", [slot(33, 33, "show[0]"), *(
    slot(x, y, f"show[{i + 1}]") for i, (x, y) in enumerate(AROUND)), slot(123, 33, "result", "output")])
category("awakening", "awakening", "awakening_altar", [144, 81], "infusion", [slot(33, 33, "show[0]"), *(
    slot(x, y, f"show[{i // 2 + 1}]" if i % 2 else f"sized[{i // 2}]") for i, (x, y) in enumerate(AROUND)), slot(123, 33, "result", "output")])
category("reprocessor", "reprocessor", "seed_reprocessor", [82, 26], "reprocessor", [slot(1, 5, "show[0]"), slot(61, 5, "result", "output")])
category("soul_extraction", "soul_extractor", "soul_extractor", [82, 26], "reprocessor", [slot(1, 5, "show[0]"), slot(61, 5, "jar", "output")])
category("soulium_spawner", "soulium_spawner", "soulium_spawner", [82, 26], "soulium_spawner", [slot(1, 5, "sized"), slot(61, 5, "eggs[*]", "output")])
category("enchanter", "enchanter", "enchanter", [144, 36], "enchanter", [slot(1, 5, "sized[0]"), slot(23, 5, "sized[1]"),
    slot(123, 5, "book", "output")], [{"x": 1, "y": 27, "text": "%s", "args": ["name"], "tr_args": [0], "color": 4282400832}])
put(f"{A}/jei/categories/smelting.json", {"id": "minecraft:smelting", "catalysts": [f"{NS}:{t}_furnace" for t in TIERS]})
# JEI knows the game's own crafting rules; this mod's shaped rule gets cards of its own.
cards = []
for f in sorted((OUT / D / "recipe").rglob("*.json")):
    j = json.loads(f.read_text())
    if j["type"] == f"{NS}:shaped" and "result" in j:
        card = {f"c{y * 3 + x}": j["key"][c] for y, row in enumerate(j["pattern"]) for x, c in enumerate(row) if c != " "}
        cards.append({"id": f"{NS}:{f.relative_to(OUT / D / 'recipe').with_suffix('')}", **card, "result": j["result"]})
put(f"{A}/jei/categories/shaped.json", {"id": f"{NS}:shaped", "title": "container.crafting", "icon": "minecraft:crafting_table",
    "catalysts": ["minecraft:crafting_table", "minecraft:crafter"], "recipes": cards, "size": [116, 54], "arrow": [61, 19], "shapeless": False,
    "slots": [*(slot(x * 18 + 1, y * 18 + 1, f"c{y * 3 + x}") for y in range(3) for x in range(3)), slot(95, 19, "result", "output")]})
put(f"{A}/jei/info/cognizant_dust.json", {"items": [f"{NS}:cognizant_dust"], "text": [f"jei.desc.{NS}.cognizant_dust"]})

# ---- Code tables

vessel = read(f"{A}/essence_vessel_colors.json")
rs = ["//! Written by tools/import.py; do not edit.\n"]
rs.append("pub struct Crop { pub name: &'static str, pub tier: u8, pub elemental: bool, pub color: Option<u32>, pub mods: &'static [&'static str] }")
rs.append("pub const CROPS: &[Crop] = &[")
for c in order:
    mods = ", ".join(json.dumps(m) for m in c["mods"])
    color = f"Some(0x{c['color']:06x})" if c["color"] is not None else "None"
    rs.append(f"    Crop {{ name: \"{c['name']}\", tier: {TIER_VALUE[c['tier']]}, elemental: {str(c['tier'] == 'ELEMENTAL').lower()}, color: {color}, mods: &[{mods}] }},")
rs.append("];")
rs.append("pub struct Soul { pub name: &'static str, pub kinds: &'static [&'static str], pub label: &'static str, pub need: f64, pub color: u32, pub mods: &'static [&'static str] }")
rs.append("pub const SOULS: &[Soul] = &[")
for s in souls:
    rs.append(f"    Soul {{ name: \"{s['name']}\", kinds: &[{', '.join(json.dumps(i) for i in s['ids'])}], label: \"{s['label']}\", need: {s['need']}.0, color: 0x{s['color']:06x}, mods: &[{', '.join(json.dumps(m) for m in s['mods'])}] }},")
rs.append("];")
rs.append("pub struct Augment { pub name: &'static str, pub class: &'static str, pub tier: u8, pub amp: u8, pub kinds: &'static [&'static str] }")
rs.append("pub const AUGMENTS: &[Augment] = &[")
for a in augments:
    rs.append(f"    Augment {{ name: \"{a['name']}\", class: \"{a['class']}\", tier: {a['tier']}, amp: {a['amp']}, kinds: &[{', '.join(json.dumps(k.lower()) for k in a['kinds'])}] }},")
rs.append("];")
rs.append("pub const VESSEL_COLORS: &[(&str, u32)] = &[")
for k, v in vessel.items():
    rs.append(f"    (\"{k}\", 0x{v.lstrip('#').removeprefix('0x').lower()}),")
rs.append("];\n")
crafting = set()
for f in (OUT / D / "recipe").rglob("*.json"):
    j = json.loads(f.read_text())
    if j["type"] in (f"{NS}:shaped", f"{NS}:farmland_till"):
        crafting |= set(j.get("key", {}).values()) | set(j.get("ingredients", []))
        crafting.add(j["result"]["id"] if "result" in j else "#" + j["result_tag"])
crafting.add(f"{NS}:soul_jar")
rs.append("/// The items and tags this mod's own crafting rules name.")
rs.append("pub const CRAFTING: &[&str] = &[" + ", ".join(json.dumps(c) for c in sorted(crafting)) + "];\n")
rs.append("/// The blocks of this mod's crops.")
write("src/generated.rs", "\n".join(rs[:-1]).encode())
license_text = (SRC / "LICENSE").read_bytes()
write("LICENSE", license_text)
print("crops", len(order), "augments", len(augments), "souls", len(souls), "blocks", len(BLOCKS), "items", len(ITEMS))
