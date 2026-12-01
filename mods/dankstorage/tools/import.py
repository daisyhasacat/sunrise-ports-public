#!/usr/bin/env python3
"""Generates the assets and data from Dank Storage 16's Forge 1.20.1 jar, unpacked.

Usage, from the mod folder: python3 -I tools/import.py JAR_DIR
"""
import json, re, shutil, sys
from pathlib import Path

MOD = Path(__file__).resolve().parent.parent
SRC = Path(sys.argv[1]).resolve()
NS = "dankstorage"
A_IN, A_OUT, D_OUT = SRC / "assets" / NS, MOD / "assets" / NS, MOD / "data"


def dump(p, o):
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(json.dumps(o, indent="\t", ensure_ascii=False) + "\n", encoding="utf-8")


def read(p):
    return json.loads(p.read_text(encoding="utf-8-sig"))


for d in (A_OUT, D_OUT):
    shutil.rmtree(d, ignore_errors=True)
for part in ("textures", "blockstates"):
    shutil.copytree(A_IN / part, A_OUT / part)
for f in (A_IN / "lang").glob("*.json"):
    try:
        dump(A_OUT / "lang" / f.name, read(f))
    except ValueError:  # Gson let a stray comma or an unquoted value through.
        dump(A_OUT / "lang" / f.name, dict(re.findall(r'"([^"]+)"\s*:\s*"((?:[^"\\]|\\.)*)"', f.read_text(encoding="utf-8-sig"))))
for f in (A_IN / "models").rglob("*.json"):
    m = read(f)
    m.pop("render_type", None)
    m.pop("loader", None)
    dump(A_OUT / "models" / f.relative_to(A_IN / "models"), m)

TIERS = range(1, 8)
COLOURS = ["dark_gray", "dark_red", "gold", "green", "aqua", "dark_purple", "white"]
items = {}
for t in TIERS:
    items[f"dank_{t}"] = {
        "template": "minecraft:brick",
        "max_stack_size": 1,
        "components": {
            "minecraft:item_name": {"translate": f"item.{NS}.dank_{t}", "color": COLOURS[t - 1]},
            # CDankItem.canBeHurtBy: only what bypasses invulnerability destroys a dropped dank.
            "minecraft:damage_resistant": {"types": f"#{NS}:harmless_to_danks"},
        },
    }
for t in range(1, 7):
    items[f"{t}_to_{t + 1}"] = {"template": "minecraft:brick"}
items["red_print"] = {"template": "minecraft:brick"}
for i, d in items.items():
    dump(D_OUT / NS / f"sunrise/item/{i}.json", d)
for i in [*items, "dock"]:
    dump(A_OUT / "items" / f"{i}.json", {"model": {"type": "minecraft:model", "model": f"{NS}:item/{i}"}})

px = lambda *b: [x / 16 for x in b]
ring = lambda y0, y1: [px(0, y0, 0, 16, y1, 4), px(0, y0, 12, 16, y1, 16), px(0, y0, 4, 4, y1, 12), px(12, y0, 4, 16, y1, 12)]
posts = [px(0, 4, 0, 4, 12, 4), px(12, 4, 0, 16, 12, 4), px(0, 4, 12, 4, 12, 16), px(12, 4, 12, 16, 12, 16)]
empty = ring(0, 4) + ring(12, 16) + posts
docked = empty + [px(4, 4, 4, 12, 12, 12)]
shapes = {"properties": ["tier"], "values": {"0": empty}, "default": docked}
dump(
    D_OUT / NS / "sunrise/block/dock.json",
    {
        "template": "minecraft:stone",
        "properties": {"hardness": 1.0, "explosion_resistance": 30.0, "requires_tool": False, "occludes": False},
        "state_properties": {"tier": {"type": "enum", "values": [str(n) for n in range(8)]}},
        "default_state": {"tier": "0"},
        "shapes": shapes,
        "collision_shapes": shapes,
    },
)
dump(
    D_OUT / NS / f"sunrise/creative_tab/{NS}.json",
    {"title": "Dank Storage", "icon": f"{NS}:dock", "items": [f"{NS}:{i}" for i in ["dock", "red_print", *[i for i in items if i != "red_print"]]]},
)
for t, rows in zip(TIERS, (1, 2, 3, 4, 5, 6, 9)):
    dump(D_OUT / NS / f"sunrise/menu/dank_{t}.json", {"slots": rows * 9, "data_slots": 4})
dump(D_OUT / NS / "sunrise/menu/change_frequency.json", {"slots": 0, "data_slots": 4})

ingredient = lambda i: "#" + i["tag"].replace("forge:", "c:") if "tag" in i else i["item"]
for f in (SRC / "data" / NS / "recipes").glob("*.json"):
    r = read(f)
    r.pop("show_notification", None)
    r["key"] = {k: ingredient(v) for k, v in r["key"].items()}
    r["result"] = {"id": r["result"]["item"]}
    dump(D_OUT / NS / "recipe" / f.name, r)
dump(D_OUT / "c/tags/item/barrels/wooden.json", {"values": ["minecraft:barrel"]})
dump(D_OUT / "c/tags/item/wrenches.json", {"values": []})
for name, values in (
    ("unstackable", ["#minecraft:bundles"]),
    ("blacklisted_storage", []),
    ("blacklisted_usage", []),
    ("dank_storages", [f"{NS}:dank_{t}" for t in TIERS]),
):
    dump(D_OUT / NS / f"tags/item/{name}.json", {"values": values})
dump(
    D_OUT / NS / "tags/damage_type/harmless_to_danks.json",
    {"values": ["#minecraft:is_fire", "#minecraft:is_explosion", "#minecraft:is_lightning", "#minecraft:is_projectile", "minecraft:cactus", "minecraft:falling_anvil"]},
)
dump(D_OUT / "minecraft/tags/block/mineable/pickaxe.json", {"values": [f"{NS}:dock"]})
docked_dank = lambda t: {
    "type": "minecraft:item",
    "name": f"{NS}:dank_{t}",
    "condition": {"type": "minecraft:match_block", "blocks": f"{NS}:dock", "state": {"tier": str(t)}},
    "modifier": {
        "type": "minecraft:copy_custom_data",
        "source": "block_entity",
        "ops": [{"source": "settings", "target": "settings", "op": "replace"}],
    },
}
dump(
    D_OUT / NS / "loot_table/blocks/dock.json",
    {
        "type": "minecraft:block",
        "pools": [
            {"rolls": 1, "condition": {"type": "minecraft:survives_explosion"}, "entries": [{"type": "minecraft:item", "name": f"{NS}:dock"}]},
            {"rolls": 1, "entries": [{"type": "minecraft:alternatives", "children": [docked_dank(t) for t in TIERS]}]},
        ],
    },
)
