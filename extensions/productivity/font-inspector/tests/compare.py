"""Hold this crate's reader against fontTools.

python3 tests/compare.py OUT [FOLDER...]
SORITE_FONTS=OUT cargo test -p ide-fonts -- --ignored

Writes one line of facts for each font that fontTools reads in the folders
(the system's fonts when none is named). The ignored test reads the same
files with this crate and compares. Needs fontTools; nothing is installed.
"""
import sys
from pathlib import Path

from fontTools.ttLib import TTCollection, TTFont

KINDS = {(3, 10): 5, (0, 4): 4, (0, 6): 4, (3, 1): 3, (0, 0): 2, (0, 1): 2, (0, 2): 2, (0, 3): 2, (3, 0): 1}


def coverage(font):
    """Characters of the best subtable, and the glyphs they lead to."""
    best = None
    for sub in font["cmap"].tables if "cmap" in font else []:
        rank = KINDS.get((sub.platformID, sub.platEncID))
        if rank and sub.format in (0, 4, 6, 10, 12, 13) and (best is None or rank > best[0]):
            best = (rank, sub)
    chars = {}
    for c, name in (best[1].cmap if best else {}).items():
        glyph = font.getGlyphID(name)
        if glyph and not 0xD800 <= c < 0xE000 and not (best[1].format == 4 and c == 0xFFFF):
            chars[c] = glyph
    return chars


def features(font):
    out = set()
    for tag in ("GSUB", "GPOS"):
        table = font[tag].table if tag in font else None
        if table is not None and table.FeatureList:
            out |= {r.FeatureTag.strip() for r in table.FeatureList.FeatureRecord}
    return ",".join(sorted(out))


def facts(path, index, font):
    chars = coverage(font)
    os2 = font["OS/2"] if "OS/2" in font else None
    axes, styles = "", 0
    if "fvar" in font:
        axes = ",".join(f"{a.axisTag}:{a.minValue:.3f}:{a.defaultValue:.3f}:{a.maxValue:.3f}" for a in font["fvar"].axes)
        styles = len(font["fvar"].instances)
    mixed = 0
    for c in chars:
        mixed ^= c * 2654435761 % 2**32
    return "\t".join(map(str, [
        path, index, os2.usWeightClass if os2 else "-", font["head"].unitsPerEm, font["maxp"].numGlyphs,
        len(chars), mixed, len(set(chars.values())), axes, styles, features(font),
    ]))


def main():
    out = open(sys.argv[1], "w")
    folders = sys.argv[2:] or ["/usr/share/fonts"]
    read = 0
    for folder in folders:
        for path in sorted(Path(folder).rglob("*")):
            if path.suffix.lower() not in (".ttf", ".otf", ".ttc", ".woff"):
                continue
            try:
                fonts = TTCollection(path).fonts if path.suffix.lower() == ".ttc" else [TTFont(path)]
                for index, font in enumerate(fonts):
                    print(facts(path, index, font), file=out)
                    read += 1
            except Exception as why:
                print(f"fontTools does not read {path}: {why}", file=sys.stderr)
    print(read, "fonts")


main()
