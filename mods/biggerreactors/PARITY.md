# Bigger Reactors parity

| Field | Value |
| --- | --- |
| Java release | `biggerreactors-1.20.1-0.6.0-beta.10.5.jar`, SHA-256 `191b777594ccdd3370ca5a5dafea0ed9fef001e6415d80ea0574674ed69d4e3b` |
| Libraries | `phosphophyllite-1.20.1-0.7.0-alpha.0.2.jar` `9e9aab3a1751cc6a309b3fb55cc7c5545b3af5ae22d7d7566571e49851fe651e`, `quartz-1.20.1-0.2.0-alpha.0.1.jar` `d36eb4bf742a083bcf7c2aaae27f7d038eaca3413feae644b0f2e2bc0b6cd7ba` |
| Loader, game | Forge, Minecraft 1.20.1 |
| Source | BiggerReactors `1cd2fe29` (tag 0.6.0-beta.10.5), Phosphophyllite `bd58c0dd` (tag 0.7.0-alpha.0.2) |
| Licence | LGPL 2.1, code and assets |
| Target | Sunrise Dev `ba1f24e4ad41246b558230aa665539dc768b1287`, game 26.3 |
| Saves | Fresh worlds. IDs and block states follow Java's; Java worlds are not converted |

## Simulation, against upstream's own classes

The jar's reactor, turbine and fluid tank classes were run by themselves with the same machines. `src/sim.rs` asserts their answers:
two passive reactors (tick 1, 100, 3000), an active one with a manifold (1, 100, 600, 3000), a turbine (1, 200, 1000, 4000)
and a heat exchanger (1, 100, 3000). Integers are equal; temperatures, speed and rates agree to a millionth.
The time-sliced simulation, which the default configuration uses, is the one ported.

## Verified in game (Dec 1, 2026, disposable worlds, muted)

| Feature | Evidence |
| --- | --- |
| Assembly | Reactor, turbine, exchanger form; casing, rod and shaft states; two reactors wall to wall; what is wrong is told to an empty hand |
| Taking apart | Broken by hand in survival: drops, rods keep their fuel and waste, power and heat kept, formed again by hand; terminal replaced |
| Save and reopen, unload | All three kinds after a restart; a running 32×32×32 reactor after leaving and coming back |
| Size | 32×32×32 with 49 rods: 1.3 ms a tick for the whole server |
| Access port | Hopper in; fuel out through a hopper; waste pushed to a chest, by the fallback upstream has for inlets; wrench |
| Power tap | Cyanite reprocessor and AE2 15.4.15 energy acceptor filled; connected state |
| Coolant, fluid ports | Active reactor and turbine joined port to port, water and steam going round |
| Control rods | Insert, name; the shown insertion |
| Redstone port | Screen and typed value; fuel temperature out (wire, lamp, through a block); activity by signal and pulse; rods by pulse |
| Turbine | Spins up, makes power; flow with Ctrl+Shift; rotor drawn, lit and turning |
| Heat exchanger | Condenses, heats the other side; ports paired and turned together |
| Reprocessor | Water bucket, work, output, hopper below, facing |
| Screens | Reprocessor, both reactor terminals, rod, access, redstone, turbine, exchanger, exchanger port |
| Crafting | Casing, uranium block, blade, exchanger casing, ingots, cyanite dust, by crafter |
| Ore | Drops, silk touch, feature placed |
| Other mods | Beside AE2, JEI, Jade, Tinkers', Draconic, Iron Furnaces, Mystical Agriculture |
| JEI, tooltips, tab | Moderator blocks, coil and moderator lines, creative tab |

## Differs

- What other blocks put in or take out through a port counts at the machine's next tick.
- A port's fluid and energy amounts show at most 2,147,483,647 to pipes.
- A machine broken up keeps its state in its terminal, bearing or port; if all of those are broken too, only until the
  game closes.
- The exchanger keeps its temperatures over a restart. Upstream reads them back and resets them.
- A manifold joined to nothing, and parts outside the rotor, name their trouble. Upstream shows a bare key.
- Moderators, coils and transitions are fixed in the code instead of datapack files.
- The JEI texts start at the left instead of being centred, and list only this mod's and the game's blocks.
- The reactor terminal's screen is chosen when it opens.

## Not ported

- Computer ports work as plain walls (no ComputerCraft); no Mekanism gases. Both mods' recipes are left out, as are
  AE2's old grindstone's and Thermal's.
- The unused `reactor2` blocks, which upstream does not register, and Phosphophyllite's creative test blocks.
- Mob spawning on the blocks is not refused.

## Untested

- Recipes beyond those above; fuel pulled while pipes fill other ports at once; servers with several players.
- Reactors near the largest size; horizontal turbines; exchanger channels with bends; worldgen counts.
- Coolants other than water; ludicrite coils in a world; the Nether's warmer exchanger.
