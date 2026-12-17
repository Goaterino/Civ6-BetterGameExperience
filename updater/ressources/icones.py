#!/usr/bin/env python3
"""Génère les icônes de l'installeur à partir du logo (ressources/BetterGameExperience.png, carré
1024 × 1024, fond transparent) :

- ressources/BetterGameExperience.ico : icône de l'exe Windows (ressources/BetterGameExperience.rc) ;
- macos/BetterGameExperience.icns : icône du bundle macOS (macos/bundle.sh, CFBundleIconFile).

Les deux fichiers sont versionnés : la release ne les régénère pas. Après un changement du logo :

    python3 updater/ressources/icones.py

Demande ImageMagick (`magick`) pour les réductions (filtre Lanczos). Chaque taille est une image PNG
dans le conteneur : Windows en lit dans un .ico depuis Vista, macOS dans un .icns depuis 10.7.
"""

import struct
import subprocess
from pathlib import Path

ICI = Path(__file__).resolve().parent
LOGO = ICI / "BetterGameExperience.png"
ICO = ICI / "BetterGameExperience.ico"
ICNS = ICI.parent / "macos" / "BetterGameExperience.icns"

ICO_SIZES = [256, 128, 64, 48, 40, 32, 24, 20, 16]
# Types ICNS à contenu PNG : (type, taille en pixels). ic11, ic12 et ic13 sont les versions Retina
# (@2x) de 16, 32 et 256 ; ic10 sert à la fois de 1024 et de 512@2x.
ICNS_TYPES = [
    (b"icp4", 16), (b"icp5", 32), (b"ic11", 32),
    (b"ic12", 64), (b"ic07", 128), (b"ic08", 256),
    (b"ic13", 512), (b"ic09", 512), (b"ic10", 1024),
]


def png(size: int) -> bytes:
    """Le logo réduit à size × size, en PNG sans métadonnées (sortie reproductible)."""
    return subprocess.run(
        ["magick", str(LOGO), "-filter", "Lanczos", "-resize", f"{size}x{size}", "-strip",
         "-define", "png:exclude-chunks=date,time", f"PNG32:-"],
        check=True, capture_output=True,
    ).stdout


def ico() -> bytes:
    images = [png(s) for s in ICO_SIZES]
    out = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    for size, data in zip(ICO_SIZES, images):
        dim = 0 if size >= 256 else size  # 0 signifie 256
        out += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    return out + b"".join(images)


def icns() -> bytes:
    cache: dict[int, bytes] = {}
    body = b""
    for kind, size in ICNS_TYPES:
        data = cache.setdefault(size, png(size))
        body += kind + struct.pack(">I", 8 + len(data)) + data
    return b"icns" + struct.pack(">I", 8 + len(body)) + body


if __name__ == "__main__":
    ICO.write_bytes(ico())
    ICNS.write_bytes(icns())
    for path in (ICO, ICNS):
        print(f"{path} : {path.stat().st_size} octets")
