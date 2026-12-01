# Mystical Agriculture for Sunrise

A native Sunrise port of Mystical Agriculture 7.0.24 (Forge 1.20.1, BlakeBr0, MIT), with the parts of Cucumber
7.0.16 (MIT) it uses. Pinned to Sunrise Dev `ba1f24e`, game 26.3. Crops for other mods come in when those mods do.

## What is here

- All 136 crops with their seeds and essences, essence farmland, growth accelerators, fertilizers, watering cans.
- Infusion and awakening altars with pedestals, essence vessels, wand, ghost blocks and the crosshair overlay.
- Seed reprocessor, soul extractor, harvester, soulium spawner, six furnaces, machine upgrades.
- Tinkering table and 55 augments, enchanter and its 39 recipes, the two enchantments.
- All essence tools, bows, armour, sickles and scythes; soul jars, daggers, experience capsules.
- Ores, soulstone and its blocks, world generation, loot, recipes, languages, JEI categories.

See [PARITY.md](PARITY.md) for what was tested and what differs.

## Building

`tools/import.py` writes `assets/`, `data/`, `src/generated.rs` and `LICENSE` from the released jar and the two
upstream sources (branch `1.20`, Mystical Agriculture `84f16934`, Cucumber `08ccd69`):

```sh
python3 -I tools/import.py MysticalAgriculture-1.20.1-7.0.24.jar <MysticalAgriculture checkout> <Cucumber checkout>
cargo sunrise-mod build
```

Configuration is fixed at the values of the reference instance, which are the mod's defaults.
