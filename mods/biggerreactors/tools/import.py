"""Builds this port's data and assets from Bigger Reactors 0.6.0-beta.10.5 and the few Phosphophyllite textures it uses
(Forge 1.20.1, LGPL 2.1).

    python3 -I tools/import.py biggerreactors-1.20.1-0.6.0-beta.10.5.jar phosphophyllite-1.20.1-0.7.0-alpha.0.2.jar

Writes assets/, data/ and src/generated.rs beside this folder.
"""
import json
import re
import shutil
import sys
from pathlib import Path
from zipfile import ZipFile

JAR, PHOS = Path(sys.argv[1]), Path(sys.argv[2])
OUT = Path(__file__).resolve().parent.parent
NS = "biggerreactors"
A, D = f"assets/{NS}", f"data/{NS}"
TAGS = {"forge:glass": "c:glass_blocks"}

for folder in ("assets", "data"):
    shutil.rmtree(OUT / folder, ignore_errors=True)

jar, phos = ZipFile(JAR), ZipFile(PHOS)
names = [n for n in jar.namelist() if not n.endswith("/")]


def write(path, data):
    dest = OUT / path
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_bytes(data)


def put(path, data):
    write(path, (json.dumps(data, indent=2, ensure_ascii=False) + "\n").encode())


def read(path):
    return json.loads(jar.read(path))


def json5(path):
    """The registries' files: comments, bare keys, leading dots and trailing commas."""
    s = re.sub(r"//[^\n]*", "", jar.read(path).decode())
    s = re.sub(r"([{,]\s*)(\w+)\s*:", r'\1"\2":', s)
    s = re.sub(r":\s*\.(\d)", r": 0.\1", s)
    return json.loads(re.sub(r",\s*}", "}", s))


def tag(x):
    return TAGS.get(x, "c:" + x[6:] if x.startswith("forge:") else x)


# ---- Blocks

FACING = {"type": "enum", "values": ["down", "up", "north", "south", "west", "east"]}
AXIS = {"type": "enum", "values": ["lower", "middle", "upper"]}
BOOL = {"type": "boolean"}


def enum(*values):
    return {"type": "enum", "values": list(values)}


def ints(high):
    return enum(*(str(i) for i in range(high + 1)))


PORT = {"assembled": (BOOL, "false"), "facing": (FACING, "up")}
CASING = {"assembled": (BOOL, "false"), **{f"{a}_axis": (AXIS, "middle") for a in "xyz"}}
SIDES = {f"{s}_connected": (BOOL, "false") for s in ("top", "bottom", "north", "south", "east", "west")}
GLASS = {"assembled": (BOOL, "false"), **SIDES}
ROTOR = {"assembled": (BOOL, "false"), "turbineshaftrotation": (enum("x", "y", "z"), "y")}
DIRECTION = {"portdirection": (enum("inlet", "outlet"), "inlet")}
CONNECTION = {"connectionstate": (enum("connected", "disconnected"), "disconnected")}
blocks = {
    "reactor_casing": ("solid", CASING),
    "reactor_glass": ("glass", GLASS),
    "reactor_fuel_rod": ("glass", {"fuel_level": (ints(16), "0"), "waste_level": (ints(16), "0")}),
    "reactor_manifold": ("glass", SIDES),
    "reactor_control_rod": ("solid", PORT),
    "reactor_terminal": ("solid", {**PORT, "reactoractivity": (enum("active", "inactive"), "inactive")}),
    "reactor_access_port": ("solid", {**PORT, **DIRECTION}),
    "reactor_coolant_port": ("solid", {**PORT, **DIRECTION}),
    "reactor_power_tap": ("solid", {**PORT, **CONNECTION}),
    "reactor_redstone_port": ("solid", {**PORT, "is_lit": (BOOL, "false")}),
    "reactor_computer_port": ("solid", PORT),
    "turbine_casing": ("solid", CASING),
    "turbine_glass": ("metal_glass", GLASS),
    "turbine_rotor_shaft": ("metal_glass", ROTOR),
    "turbine_rotor_blade": ("metal_glass", {**ROTOR, "blade_position": (ints(3), "0")}),
    "turbine_rotor_bearing": ("solid", PORT),
    "turbine_terminal": ("solid", {**PORT, "turbinestate": (enum("active", "inactive"), "inactive")}),
    "turbine_fluid_port": ("solid", {**PORT, **DIRECTION}),
    "turbine_power_tap": ("solid", {**PORT, **CONNECTION}),
    "turbine_computer_port": ("solid", PORT),
    "heat_exchanger_casing": ("solid", CASING),
    "heat_exchanger_glass": ("glass", GLASS),
    "heat_exchanger_condenser_channel": ("glass", SIDES),
    "heat_exchanger_evaporator_channel": ("glass", SIDES),
    "heat_exchanger_terminal": ("solid", PORT),
    "heat_exchanger_fluid_port": ("solid", {**PORT, "port_direction": (BOOL, "true"), "condenser": (BOOL, "false")}),
    "heat_exchanger_computer_port": ("solid", PORT),
    "cyanite_reprocessor": ("machine", {"facing": (enum("north", "south", "west", "east"), "north"), "enabled": (BOOL, "false")}),
    "uranium_ore": ("ore", {}), "deepslate_uranium_ore": ("deepslate", {}),
    "uranium_block": ("block", {}), "raw_uranium_block": ("block", {}), "blutonium_block": ("block", {}),
    "cyanite_block": ("block", {}), "graphite_block": ("block", {}), "ludicrite_block": ("block", {}),
}
KIND = {
    "solid": ("minecraft:iron_block", "minecraft:iron_block", 2.0, 10.0), "glass": ("minecraft:glass", "minecraft:glass", 2.0, 2.0),
    "metal_glass": ("minecraft:glass", "minecraft:iron_block", 2.0, 2.0), "machine": ("minecraft:iron_block", "minecraft:iron_block", 2.0, 10.0),
    "ore": ("minecraft:iron_ore", "minecraft:stone", 3.0, 3.0), "deepslate": ("minecraft:deepslate_iron_ore", "minecraft:deepslate", 4.5, 3.0),
    "block": ("minecraft:stone", "minecraft:stone", 2.0, 3.0),
}
for name, (kind, states) in blocks.items():
    template, sounds, hardness, resistance = KIND[kind]
    b = {"template": template, "properties": {"hardness": hardness, "explosion_resistance": resistance, "requires_tool": True, "sounds": sounds}}
    if kind.endswith("glass"):
        b["properties"]["occludes"] = False
    if states:
        b["state_properties"] = {k: v[0] for k, v in states.items()}
        b["default_state"] = {k: v[1] for k, v in states.items()}
    put(f"{D}/sunrise/block/{name}.json", b)
    drops = [{"type": "minecraft:item", "name": f"{NS}:{name}"}]
    if kind in ("ore", "deepslate"):
        drops = [{"type": "minecraft:alternatives", "children": [
            {"type": "minecraft:item", "name": f"{NS}:{name}", "condition": "minecraft:tool/can_silk_touch"},
            {"type": "minecraft:item", "name": f"{NS}:uranium_chunk", "modifier": [
                {"type": "minecraft:apply_bonus", "enchantment": "minecraft:fortune", "formula": "minecraft:ore_drops"},
                {"type": "minecraft:explosion_decay"}]}]}]
    put(f"{D}/loot_table/blocks/{name}.json", {"type": "minecraft:block", "pools": [
        {"rolls": 1, "entries": drops, **({} if kind in ("ore", "deepslate") else {"condition": {"type": "minecraft:survives_explosion"}})}]})
put("data/minecraft/tags/block/mineable/pickaxe.json", {"values": [f"{NS}:{b}" for b in blocks]})

# ---- Fluids

fluids = {"steam": {"density": -1000, "bucket": True}, "liquid_obsidian": {"bucket": True}, "liquid_uranium": {"color": 0xFFBCBA50}}
for name, f in fluids.items():
    put(f"{D}/sunrise/fluid/{name}.json", {"sprite": f"{NS}:block/fluid/{name}_still", "temperature": 300,
                                           "density": f.get("density", 1000), "viscosity": 1000,
                                           **({"tint": f["color"]} if "color" in f else {})})
    put(f"{A}/blockstates/{name}.json", {"variants": {"": {"model": f"{NS}:block/fluid/{name}"}}})
    put(f"{A}/models/block/fluid/{name}.json", {"textures": {"particle": f"{NS}:block/fluid/{name}_still"}})
put("data/c/tags/fluid/steam.json", {"values": [{"id": f"{NS}:steam", "required": False}]})

# ---- Items

items = [f"{n}_{k}" for n in ("uranium", "cyanite", "graphite", "blutonium", "ludicrite") for k in ("ingot", "dust")] + ["uranium_chunk"]
for name in items:
    put(f"{D}/sunrise/item/{name}.json", {"template": "minecraft:iron_ingot"})
put(f"{D}/sunrise/item/wrench.json", {"template": "minecraft:iron_ingot", "max_stack_size": 1})
models = ["wrench", *items, *blocks, "steam_bucket", "liquid_obsidian_bucket"]
for name in models:
    put(f"{A}/items/{name}.json", {"model": {"type": "minecraft:model", "model": f"{NS}:item/{name}"}})
tab = ["wrench", *items, *[b for b in blocks if not b.endswith("computer_port")], "steam_bucket", "liquid_obsidian_bucket"]
put(f"{D}/sunrise/creative_tab/{NS}.json", {"title": "item_group.biggerreactors", "icon": f"{NS}:cyanite_ingot",
                                            "items": [f"{NS}:{t}" for t in tab]})

# ---- Assets


def skip(n):
    return "reactor2" in n or "debug_tool" in n or "/fuel_rod/gold" in n or "/fuel_rod/iron" in n or "/fuel_rod/copper" in n


def swap(s):
    return s.replace("phosphophyllite:item/debug_tool", f"{NS}:item/wrench").replace("phosphophyllite:block/transparent", f"{NS}:block/transparent") \
        .replace("phosphophyllite:block/invisible", f"{NS}:block/invisible")


for n in names:
    if skip(n):
        continue
    if n.startswith((f"{A}/models/block/", f"{A}/models/item/")):
        if n.startswith(f"{A}/models/item/") and n.split("/")[-1][:-5] not in models:
            continue
        m = json.loads(swap(jar.read(n).decode()))
        m.pop("render_type", None)
        put(n, m)
    elif n.startswith(f"{A}/blockstates/") and n.split("/")[-1][:-5] in blocks:
        put(n, json.loads(swap(jar.read(n).decode())))
    elif n.startswith((f"{A}/textures/block/", f"{A}/textures/item/")):
        write(n, jar.read(n))
    elif n.startswith(f"{A}/textures/screen/"):
        write(n.replace("/screen/", "/gui/"), jar.read(n))
    elif n.startswith(f"{A}/textures/jei/"):
        write(f"{A}/textures/gui/jei_{n.split('/')[-1]}", jar.read(n))
for src, dest in (("item/debug_tool.png", "item/wrench.png"), ("block/transparent.png", "block/transparent.png")):
    write(f"{A}/textures/{dest}", phos.read(f"assets/phosphophyllite/textures/{src}"))
put(f"{A}/models/block/invisible.json", {"textures": {"particle": f"{NS}:block/transparent"}})

lang = {}
for n in names:
    if n.startswith(f"{A}/lang/") and n.endswith(".json"):
        try:
            table = {k: v for k, v in read(n).items() if isinstance(v, str)}
        except ValueError:
            continue
        if n.endswith("/en_us.json"):
            extra = json.loads(phos.read("assets/phosphophyllite/lang/en_us.json"))
            table |= {k: v for k, v in extra.items() if k.startswith("multiblock.error")}
            # Upstream throws these without naming them.
            table |= {
                "multiblock.error.phosphophyllite.mismatched_block_count": "Found %s multiblock parts, expected %s",
                "multiblock.error.biggerreactors.disconnected_manifold": "Reactor coolant manifolds must connect to the casing (%s, %s, %s)",
                "multiblock.error.biggerreactors.reactor.dangling_rod": "Fuel rod outside of this reactor at %s",
                "multiblock.error.biggerreactors.reactor.dangling_manifold": "Manifold outside of this reactor at %s",
                "multiblock.error.biggerreactors.turbine.rotor_shaft_off_shaft": "All rotor shafts must be in one line between the bearings",
                "multiblock.error.biggerreactors.turbine.rotor_shaft_bearing_ends": "The rotor shaft must end at a bearing",
                "multiblock.error.biggerreactors.turbine.rotor_blade_off_blade": "All rotor blades must be attached to the rotor shaft",
                "multiblock.error.biggerreactors.turbine.rotor_bearing_position_undefined": "Rotor bearings must be in the turbine's walls",
                "block.biggerreactors.steam": "Steam", "block.biggerreactors.liquid_uranium": "Liquid Uranium",
                "block.biggerreactors.liquid_obsidian": "Liquid Obsidian",
            }
        # The game's text wants %s only.
        table = {k: v.replace("%%s", "%s").replace("%d", "%s") for k, v in table.items()}
        lang[n] = table
        put(n, table)

# ---- Tags, recipes, worldgen


def entry(v):
    if isinstance(v, dict):
        return {**v, "id": entry(v["id"])}
    return "#" + tag(v[1:]) if v.startswith("#") else v


for n in names:
    m = re.fullmatch(r"data/forge/tags/(items|blocks)/(.+)\.json", n)
    if m:
        put(f"data/c/tags/{m[1][:-1]}/{m[2]}.json", {"values": [entry(v) for v in read(n)["values"]]})
# Graphite is what Java's own recipes call it; the wrench tags answer other ports' wrenches.
put(f"{D}/tags/item/wrenches.json", {"values": [f"{NS}:wrench", {"id": "#c:tools/wrench", "required": False}, {"id": "#c:wrenches", "required": False}]})


def ingredient(x):
    if isinstance(x, list):
        return [ingredient(i) for i in x] if len(x) > 1 else ingredient(x[0])
    return "#" + tag(x["tag"]) if "tag" in x else x["item"]


ID = {"thermal_expansion": "thermal"}
for n in names:
    m = re.fullmatch(rf"{D}/recipes/(blasting|smelting|crafting)/(.+)\.json", n)
    if not m:
        continue
    r = read(n)
    conditions = [{"type": "neoforge:mod_loaded", "modid": c["modid"]} for c in r.get("conditions", []) if c["type"] == "forge:mod_loaded"]
    if any(c["modid"] in ("thermal_expansion", "computercraft") for c in conditions):
        continue
    if m[1] == "crafting":
        out = {"type": r["type"], "category": "misc"}
        if "pattern" in r:
            out["pattern"] = r["pattern"]
            out["key"] = {k: ingredient(v) for k, v in r["key"].items()}
        else:
            out["ingredients"] = [ingredient(i) for i in r["ingredients"]]
        out["result"] = {"id": r["result"]["item"], "count": r["result"].get("count", 1)}
    else:
        out = {"type": r["type"], "category": "misc", "ingredient": ingredient(r["ingredient"]), "result": {"id": r["result"]},
               "experience": r.get("experience", 0.0), "cookingtime": r["cookingtime"]}
    put(f"{D}/recipe/{m[1]}/{m[2]}.json", out)

ore = read(f"{D}/worldgen/configured_feature/uranium_ore.json")["config"]
put(f"{D}/worldgen/feature/uranium_ore.json", {"type": "minecraft:ore", "size": ore["size"], "discard_chance_on_air_exposure": 0.0,
                                              "targets": [{"target": t["target"], "state": t["state"]["Name"]} for t in ore["targets"]]})
put(f"{D}/worldgen/placed_feature/uranium_ore.json", read(f"{D}/worldgen/placed_feature/uranium_ore.json"))
put(f"{D}/neoforge/biome_modifier/uranium_ore.json", {"type": "neoforge:add_features", "biomes": "#minecraft:is_overworld",
                                                     "features": f"{NS}:uranium_ore", "step": "underground_ores"})

# ---- The reactors' registries, for the code


def rs(x):
    return json.dumps(x)


def num(x):
    return repr(float(x))


moderators, coils, transitions = [], [], []
for n in sorted(names):
    if re.match(rf"{D}/ebcr/moderators/.*\.json5$", n):
        m = json5(n)
        kind = m["type"]
        loc = tag(m["location"]) if kind in ("tag", "fluidtag") else m["location"]
        moderators.append((kind, loc, m["absorption"], m["efficiency"], m["moderation"], m["conductivity"]))
    elif re.match(rf"{D}/ebest/coils/.*\.json5$", n):
        m = json5(n)
        coils.append((m["type"], tag(m["location"]) if m["type"] == "tag" else m["location"], m["efficiency"], m["extractionRate"], m["bonus"]))
    elif re.match(rf"{D}/transitions/.*\.json5$", n):
        m = json5(n)
        loc = lambda k: (m[f"{k}Type"], tag(m[k]) if m[f"{k}Type"] == "tag" else m[k])
        transitions.append((*loc("liquid"), *loc("gas"), m["latentHeat"], m["boilingPoint"], m["liquidThermalConductivity"],
                            m["gasThermalConductivity"], m["turbineMultiplier"]))


def table(name, kind, rows):
    out = [f"pub const {name}: &[{kind}] = &["]
    out += ["    (" + ", ".join(rs(x) if isinstance(x, str) else num(x) for x in r) + ")," for r in rows]
    return "\n".join([*out, "];"])


(OUT / "src").mkdir(exist_ok=True)
(OUT / "src/generated.rs").write_text("\n".join([
    "//! Written by tools/import.py.", "",
    "/// Kind, place; absorption, heat efficiency, moderation, heat conductivity.",
    table("MODERATORS", "(&str, &str, f64, f64, f64, f64)", moderators), "",
    "/// Kind, place; efficiency, extraction rate, bonus.", table("COILS", "(&str, &str, f64, f64, f64)", coils), "",
    "/// Liquid, gas; latent heat, boiling point, conductivities, turbine multiplier.",
    table("TRANSITIONS", "(&str, &str, &str, &str, f64, f64, f64, f64, f64)", transitions), ""]))

# ---- JEI: what moderates and what coils, of this mod's and the game's own

SHOWN = {f"c:storage_blocks/{k}" for k in ("iron", "gold", "copper", "diamond", "emerald", "graphite")}


def shown(kind, place):
    if kind == "tag":
        return "#" + place if place in SHOWN else None
    if kind == "fluid" or place in ("minecraft:water", "minecraft:lava"):
        return place + "_bucket"
    return place if place.split(":")[0] in ("minecraft", NS) and not place.endswith("air") else None


def category(name, title, icon, size, uv, slot_y, cards, texts):
    put(f"{A}/jei/categories/{name}.json", {
        "id": f"{NS}:{name}", "title": f"jei.{NS}.classic.{title}", "icon": f"{NS}:{icon}", "catalysts": [f"{NS}:{icon}"],
        "recipes": cards, "size": size, "shapeless": False, "background": {"sprite": f"{NS}:gui/jei_common", "uv": uv},
        "slots": [{"x": 1, "y": slot_y, "role": "input", "path": "block", "max": 1, "one": True}],
        "texts": [{"x": 34, "y": 12 * i, "text": f"jei.{NS}.classic.{t}", "args": [a], "color": 4278190080} for i, (t, a) in enumerate(texts)]})


def cards(rows, names, wanted):
    out = []
    for r in rows:
        block = shown(r[0], r[1])
        if block and wanted(block):
            out.append({"id": f"{NS}:{r[1].replace(':', '/')}", "block": block, **{n: str(float(v)) for n, v in zip(names, r[2:])}})
    return out


M = ("absorption", "efficiency", "moderation", "conductivity")
MT = [("reactor_moderator_moderation", "moderation"), ("reactor_moderator_absorption", "absorption"),
      ("reactor_moderator_conductivity", "conductivity"), ("reactor_moderator_efficiency", "efficiency")]
category("moderator_block", "reactor_moderator_block", "reactor_terminal", [144, 46], [0, 0, 144, 46], 15,
         cards(moderators, M, lambda b: not b.endswith("_bucket")), MT)
category("moderator_fluid", "reactor_moderator_fluid", "reactor_terminal", [144, 46], [0, 0, 144, 46], 15,
         cards(moderators, M, lambda b: b.endswith("_bucket")), MT)
category("coil", "turbine_coil_block", "turbine_terminal", [144, 34], [0, 6, 144, 34], 9,
         cards(coils, ("efficiency", "extraction", "bonus"), lambda b: True),
         [("turbine_coil_bonus", "bonus"), ("turbine_coil_efficiency", "efficiency"), ("turbine_coil_extraction", "extraction")])

# ---- Menus

for menu, slots, data in (("cyanite_reprocessor", 2, 4), ("reactor_terminal", 0, 40), ("reactor_control_rod", 0, 2), ("reactor_access_port", 0, 2),
                          ("reactor_coolant_port", 0, 1), ("reactor_redstone_port", 0, 1), ("turbine_terminal", 0, 40),
                          ("turbine_fluid_port", 0, 1), ("heat_exchanger_terminal", 0, 40), ("heat_exchanger_fluid_port", 0, 2)):
    put(f"{D}/sunrise/menu/{menu}.json", {"slots": slots, "data_slots": data})
print(len(blocks), "blocks", len(moderators), "moderators", len(coils), "coils", len(transitions), "transitions")
