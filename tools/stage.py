"""Copies the ports in ports.toml from ../sunrise-mod-ports and checks them. Publishes nothing.

    python3 -I tools/stage.py [--all]     ready ports, or with --all the others too, to see what they lack
"""
import hashlib
import os
import re
import shutil
import sys
import tomllib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT.parent / "sunrise-mod-ports" / "mods"
conf = tomllib.loads((ROOT / "ports.toml").read_text())
refused = conf.pop("refused")
KEEP = ("src", "data", "assets", "tools")
FILES = ("Cargo.toml", "Cargo.lock", "sunrise-mod.toml", "README.md", "PARITY.md", "icon.png")
PRIVATE = re.compile(rb"/Users/|/private/tmp/|[\w.+-]+@(gmail|icloud|outlook)\.")
LIMIT = 64 * 1024 * 1024


def vanilla():
    """Hashes of Minecraft's own pictures, sounds and models, from the installed client jars."""
    home = Path.home() / "Library/Application Support"
    found = {}
    jars = [*home.glob("PrismLauncher/libraries/com/mojang/minecraft/*/*client.jar"), *home.glob("sunrise/jars/**/*.jar")]
    for jar in jars:
        try:
            z = zipfile.ZipFile(jar)
        except zipfile.BadZipFile:
            continue
        for n in z.namelist():
            if n.startswith("assets/minecraft/") and n.endswith((".png", ".ogg", ".json")):
                b = z.read(n)
                if len(b) > 60:
                    found[hashlib.sha256(b).digest()] = n
    return found


game = vanilla()
failed = False
for mod, p in conf.items():
    if not p["ready"] and "--all" not in sys.argv:
        print(f"skip  {mod}: {p['why']}")
        continue
    src, dest, wrong = SRC / p["source"], ROOT / "mods" / mod, []
    if p["source"] in refused:
        sys.exit(f"{mod} is refused: {refused[p['source']]}")
    shutil.rmtree(dest, ignore_errors=True)
    dest.mkdir(parents=True, exist_ok=True)
    for k in KEEP:
        if (src / k).is_dir():
            shutil.copytree(src / k, dest / k, ignore=shutil.ignore_patterns(".DS_Store", "__pycache__", "target"))
    for f in FILES:
        if (src / f).is_file():
            shutil.copy2(src / f, dest / f)
    manifest = tomllib.loads((dest / "sunrise-mod.toml").read_text())
    if manifest["id"] != mod:
        wrong.append(f"its ID is {manifest['id']}")
    if manifest.get("license") != p["license"]:
        wrong.append(f"its manifest says {manifest.get('license')}, not {p['license']}")
    if not (dest / "Cargo.lock").is_file():
        wrong.append("no Cargo.lock")
    # The licence goes in the folder and, as only assets are packed, in the package.
    for index, lic in enumerate(p["licenses"]):
        if not (src / lic).is_file():
            wrong.append(f"no {lic}")
            continue
        name = "LICENSE" if index == 0 else Path(lic).name
        shutil.copy2(src / lic, dest / name)
        packed = dest / "assets" / mod / "licenses"
        packed.mkdir(parents=True, exist_ok=True)
        packed_name = f"{mod}-license.txt" if index == 0 else name.lower()
        shutil.copy2(src / lic, packed / packed_name)
    page = ROOT / "pages" / mod
    if (page / "page.toml").is_file():
        shutil.copy2(page / "page.toml", dest / "page.toml")
        (dest / "page").mkdir()
        for s in tomllib.loads((page / "page.toml").read_text())["screenshots"]:
            name = Path(s["path"]).name
            if (page / name).is_file():
                shutil.copy2(page / name, dest / s["path"])
            else:
                wrong.append(f"no screenshot {name}")
    else:
        wrong.append("no page")
    size = 0
    for f in sorted(dest.rglob("*")):
        if not f.is_file():
            continue
        b = f.read_bytes()
        size += len(b)
        at = f.relative_to(dest)
        if hashlib.sha256(b).digest() in game:
            wrong.append(f"{at} is Minecraft's own {game[hashlib.sha256(b).digest()]}")
        if f.suffix in (".rs", ".py", ".md", ".toml", ".json", ".txt") and PRIVATE.search(b):
            wrong.append(f"{at} names a private path or address")
        if f.suffix in (".class", ".jar", ".dylib", ".so", ".dll"):
            wrong.append(f"{at} is a binary")
    if size > LIMIT:
        wrong.append(f"{size >> 20} MiB, over the registry's 64")
    failed |= bool(wrong) and p["ready"]
    print(f"{'FAIL' if wrong else 'ok  '}  {mod} {manifest['version']} ({size / 1e6:.1f} MB)", *(f"\n        {w}" for w in wrong))
    if wrong and not p["ready"]:
        print(f"        {p['why']}")
    if wrong or not p["ready"]:
        shutil.rmtree(dest, ignore_errors=True)
for s, why in refused.items():
    print(f"never {s}: {why}")
print(f"{len(game)} Minecraft files compared")
sys.exit(failed)
