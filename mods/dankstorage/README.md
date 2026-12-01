# Dank Storage for Sunrise

A port of [Dank Storage](https://github.com/Tfarcenim/Dank-Storage) 16 (Forge 1.20.1, branch `1.20.1-multiloader`, commit `cb05800`), the successor of /dank/null, to Sunrise Dev `ba1f24e`, game 26.3. CC0-1.0, see `licenses/`.

`assets/` and `data/` are generated from the unpacked jar: `python3 -I tools/import.py JAR_DIR`.

- `src/store.rs`: every dank's contents, by frequency, saved in the world's `data/dankstorage.dat`; machines' transactions can be rolled back.
- `src/contents.rs`: inserting, sorting, compressing. `src/bag.rs`: the item's settings, pickup and selection.
- `src/menu.rs`, `src/client.rs`: the menus and screens. `src/dock.rs`, `src/items.rs`, `src/recipe.rs`, `src/commands.rs`, `src/net.rs`: the rest.

Differences from upstream:

- What the dank places or uses is used by a helper player at the holder's position. Items that must know their user (an ender pearl) act for the helper. Food, potions and shields cannot be used from the bag.
- Dragging a stack across dank slots does not spread it.
- Pickup is at the moment of touching an item; `/give` and other ways into the inventory are not intercepted. A touched item goes to its matching slot before an empty one.
- The pickup glint has one color, and the config options are fixed at their defaults.
- A dank placed in the world keeps its name only when the dock is broken by a player or emptied.
- `set_tier`, `lock` and `unlock` work; upstream's always failed.
- The tooltip shows the contents only of danks the player carries.
- Worlds' Java danks (`data/dankstorage/*.dat`) are not converted.
