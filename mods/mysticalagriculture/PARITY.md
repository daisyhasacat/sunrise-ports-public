# Mystical Agriculture parity

| Field | Value |
| --- | --- |
| Java release | `MysticalAgriculture-1.20.1-7.0.24.jar`, SHA-256 `f9c5f8ac46d354e00b8ec0d5abfc3a224a78d15c521928f788b21bbe7792206d` |
| Library | `Cucumber-1.20.1-7.0.16.jar`, SHA-256 `b586a3cd1de362c365f923e5c325273916822f4b3a792c0d9ff6747d7deb2be6` |
| Loader, game | Forge 47.1+, Minecraft 1.20.1 |
| Source | BlakeBr0/MysticalAgriculture `84f16934`, BlakeBr0/Cucumber `08ccd69`, branch `1.20` |
| Licence | MIT, code and assets |
| Target | Sunrise Dev `ba1f24e4ad41246b558230aa665539dc768b1287`, game 26.3 |
| Saves | Fresh worlds. IDs and data names follow Java's; Java worlds are not converted |

## Verified in game (Dec 1, 2026, disposable worlds, muted)

| Feature | Evidence |
| --- | --- |
| Crops | All 136 placed and drawn; drops over 20-40 breaks match Java's rates on each farmland; planting |
| Farmland, essence conversion | Converts and swaps tiers, keeps moisture, refuses its own tier, essence used up |
| Fertilizers | Both, on resource crops, wheat and a sapling; dispenser; bone meal is used up and does nothing |
| Growth accelerator, watering can | Grow the plants above and around; can fills, waters, moistens |
| Scythe, sickle | Harvest area and seed kept; area cut and wear |
| Infusion, awakening | Wand and redstone, soul jars matched, essence counts, overlay, ghosts, particles |
| Machines | Reprocessor, extractor, harvester, spawner, furnaces: fuel, speed, output, upgrades, screens, broken contents |
| Hoppers | Reprocessor fed from above and the side, emptied below, wrong items refused |
| Tinkering | Two augments in and out by shift-click, nothing lost or doubled, sword damage follows |
| Enchanter | Book and sword offers, payment, store beyond 64, broken contents |
| Augments | Effects, cures, health, step, flight, fall, speed, mining and tilling areas |
| Armour | Drawn when worn, awakened set bonus grows crops |
| Bows, crossbows | Draw time, added damage, ammunition, reload |
| Shears, rod | Sheep, leaves; cast drawn, rod restored when put away |
| Souls, capsules, droplets | Jars fill one after another; capsule takes orbs, gives and takes |
| Crafting | All 449 recipes without conditions, by crafter; data and wear carried; crystal and hoe wear |
| World generation | Ore counts by height; soulium ore 5.0% of soulstone |
| Save and reopen | Machines, upgrades, enchanter store, vessel, tinkered tool, altar, furnace |
| Other mods | Loaded with AE2 15.4.15, Draconic 0.1.0, Tinkers', JEI: sky stone, certus, fluix, draconium, cobalt infused; 18 of their recipes crafted |
| JEI | Infusion, awakening, reprocessing, extraction, spawner, enchanter, crafting pages |

## Differs

- Soulium spawner shows the mob's spawn egg, not the mob.
- Enchanter slots hold 512 as Java's do, as a stack of up to 64 and a stored count under it; the middle slot takes
  only single items and books.
- An essence fishing rod is a vanilla rod with its look while it is held, and an essence shears is vanilla shears
  for the moment of a break: declared items get no rod or shears behaviour at this pin.
- A draining cable or FE source may fill a machine to the largest upgrade's capacity.
- Shaped recipes whose result is a tag (other mods' metals), and those of this mod's own rule with other mods'
  items, have no JEI card or ignore position in the grid.
- Soulium spawner inputs stack to the item's limit.
- Forge tags are read by their `c:` names.

## Not here

- The Patchouli guide book; Jade, The One Probe, CraftTweaker and KubeJS integrations; the configuration file.
- Seed crafting recipes (off in the configuration); essence staffs do nothing, as in Java.

## Not tested

Wither and dragon drops, Mystical Enlightenment, projectile enchantments on essence bows, rockets in crossbows, FE
cables into machines, fish caught with an essence rod, tooltips beyond those seen in JEI, multiplayer, the whole
installed mod set together.
