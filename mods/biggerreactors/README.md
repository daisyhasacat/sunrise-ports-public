# Bigger Reactors for Sunrise

A native Sunrise port of Bigger Reactors 0.6.0-beta.10.5 (Forge 1.20.1, RogueLogix, LGPL 2.1), with the parts of
Phosphophyllite 0.7.0-alpha.0.2 and Quartz 0.2.0-alpha.0.1 it uses. Pinned to Sunrise Dev `ba1f24e`, game 26.3.

## What is here

- Reactors, passively or actively cooled, 3×3×3 to 128×192×128: rods, manifolds, moderators, access, coolant, power and
  redstone ports, control rods, terminals and their screens.
- Turbines with the turning rotor, coils, vents and flow control; heat exchangers with their channels.
- Cyanite reprocessor, uranium ore, every material, steam, liquid obsidian and liquid uranium.
- Upstream's moderators, coils and fluid transitions, answering other mods through `c:` tags.
- Recipes, loot, ore generation, English and Chinese, and the three JEI pages.

See [PARITY.md](PARITY.md) for what was tested and what differs.

## Building

`tools/import.py` writes `assets/`, `data/` and `src/generated.rs` from the released jars:

```sh
python3 -I tools/import.py biggerreactors-1.20.1-0.6.0-beta.10.5.jar phosphophyllite-1.20.1-0.7.0-alpha.0.2.jar
cargo sunrise-mod build
```

Configuration is fixed at the mod's defaults, which the reference server uses.
