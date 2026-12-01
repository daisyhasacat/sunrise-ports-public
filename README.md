# Sunrise ports

Native Sunrise ports of Minecraft mods whose licences allow publishing. Each folder in `mods/` keeps its own licence in
`LICENSE`; `PARITY.md` lists what differs from the Java mod. The ports are written with AI assistance and are not
affiliated with the original authors.

## Releasing

1. Edit the port in `sunrise-mod-ports`, then `python3 -I tools/stage.py` here. It copies only what `ports.toml` marks
   ready, adds the licence, and refuses Minecraft's own files, private paths, binaries and packages over 64 MiB.
2. Commit and push. The repository must be public, with Actions on.
3. Once: register it with the [Register a repository](https://github.com/sunrise-org/sunrise-mods/issues/new?template=register.yml)
   issue, and wait for that to merge.
4. In the mod's folder: `cargo sunrise-mod release <version> --check`, then without `--check`. The tag starts the shared
   workflow, which publishes the signed package; the registry then opens its own review.

A new port: an entry in `ports.toml`, `pages/<id>/page.toml` with a screenshot, then `cargo sunrise-mod release setup`
in its folder for the workflow file.
