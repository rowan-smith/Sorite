"""Make the small fonts of the tests. Needs fontTools."""
import sys
from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.t2CharStringPen import T2CharStringPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTCollection, TTFont
from fontTools.ttLib.tables import otTables

HERE = Path(__file__).parent
ORDER = [".notdef", "space", "A", "B", "f", "i", "f_i", "eacute", "alef", "smile", "spare"]
CHARS = {0x20: "space", 0x41: "A", 0x42: "B", 0x66: "f", 0x69: "i", 0xE9: "eacute", 0x5D0: "alef", 0x1F642: "smile"}
FEATURES = """
languagesystem DFLT dflt; languagesystem latn dflt;
feature liga { sub f i by f_i; } liga;
feature ss01 { sub A by B; } ss01;
"""


def box(pen, wide, tall):
    for a in (0, 1):
        x, y = 50 + a * 60, a * 60
        corners = [(x, y), (x, tall - y), (x + wide - 2 * a * 60, tall - y), (x + wide - 2 * a * 60, y)]
        corners = corners[::-1] if a else corners
        pen.moveTo(corners[0])
        for p in corners[1:]:
            pen.lineTo(p)
        pen.closePath()


def sizes(bold):
    return {name: (300 + i * 20 + bold, 700 if i % 2 else 500) for i, name in enumerate(ORDER) if name != "space"}


def start(family, style, is_ttf):
    fb = FontBuilder(1000, isTTF=is_ttf)
    fb.setupGlyphOrder(ORDER)
    fb.setupCharacterMap(CHARS)
    return fb


def finish(fb, family, style, weight):
    shapes = sizes(0)
    fb.setupHorizontalMetrics({n: (shapes.get(n, (200, 0))[0] + 100, 50 if n in shapes else 0) for n in ORDER})
    fb.setupHorizontalHeader(ascent=800, descent=-200)
    fb.setupNameTable({
        "familyName": family, "styleName": style, "uniqueFontIdentifier": f"{family} {style}", "fullName": f"{family} {style}",
        "psName": f"{family} {style}".replace(" ", ""), "version": "Version 1.5", "designer": "Example Designer",
        "licenseDescription": "Made for Sorite's tests.",
    })
    fb.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200, usWeightClass=weight, sxHeight=500, sCapHeight=700, fsType=4)
    fb.setupPost()


def ttf(family, bold=0, weight=400):
    fb = start(family, "Regular", True)
    glyphs = {}
    for name in ORDER:
        pen = TTGlyphPen(None)
        if name in sizes(bold):
            box(pen, *sizes(bold)[name])
        glyphs[name] = pen.glyph()
    fb.setupGlyf(glyphs)
    finish(fb, family, "Regular", weight)
    fb.addOpenTypeFeatures(FEATURES)
    return fb


def main():
    plain = ttf("Sorite Boxes")
    plain.save(HERE / "boxes.ttf")

    fb = ttf("Sorite Axes")
    fb.setupFvar([("wght", 400, 400, 700, "Weight"), ("SPAC", 0, 0, 100, "Spacing")], [
        {"stylename": "Regular", "location": {"wght": 400, "SPAC": 0}}, {"stylename": "Bold", "location": {"wght": 700, "SPAC": 0}},
    ])
    from fontTools.ttLib.tables.TupleVariation import TupleVariation
    fb.setupGvar({name: [TupleVariation({"wght": (0, 1, 1)}, [(0, 0)] * 2 + [(200, 0)] * 2 + [(200, 0)] * 2 + [(0, 0)] * 2 + [(0, 0), (200, 0), (0, 0), (0, 0)])] for name in sizes(0)})
    fb.save(HERE / "axes.ttf")

    fb = start("Sorite Curves", "Regular", False)
    strings = {}
    for name in ORDER:
        pen = T2CharStringPen(600, None)
        if name in sizes(0):
            box(pen, *sizes(0)[name])
        strings[name] = pen.getCharString()
    fb.setupCFF("SoriteCurves", {"FullName": "Sorite Curves"}, strings, {})
    finish(fb, "Sorite Curves", "Regular", 400)
    fb.save(HERE / "curves.otf")

    both = TTCollection()
    both.fonts = [TTFont(HERE / "boxes.ttf"), TTFont(HERE / "axes.ttf")]
    both.save(HERE / "both.ttc")
    for flavour in ("woff", "woff2"):
        font = TTFont(HERE / "boxes.ttf")
        font.flavor = flavour
        font.save(HERE / f"boxes.{flavour}")


main()
