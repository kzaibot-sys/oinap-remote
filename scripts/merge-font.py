#!/usr/bin/env python3
"""Builds branding/fonts/GolosText-Variable.ttf from the four Golos Text unicode-range subsets
(design/system/fonts/golos-*.woff2) with fontTools.merge.

    python3 -m venv /tmp/ft && /tmp/ft/bin/pip install fonttools brotli
    /tmp/ft/bin/python scripts/merge-font.py design/system/fonts branding/fonts/GolosText-Variable.ttf

fontTools.merge cannot merge variation tables, so this script does it around the merge:
  - HVAR, VVAR, STAT, vhea and vmtx are dropped (advances stay in gvar's phantom points);
  - GDEF's VarStore is dropped and the GPOS kerning keeps its default (Regular) values: the
    VariationIndex device tables are removed, because they point into that VarStore;
  - fvar is copied from the first subset and gvar is rebuilt glyph by glyph, because the merged
    glyph order is the subsets' glyph orders one after the other.
The result keeps the wght axis (400 to 900). Output is deterministic for the same inputs.
"""
import sys
from pathlib import Path

from fontTools import merge
from fontTools.ttLib import TTFont, newTable
from fontTools.ttLib.tables import otTables

SUBSETS = ["golos-latin.woff2", "golos-latin-ext.woff2", "golos-cyrillic.woff2", "golos-cyrillic-ext.woff2"]
KAZAKH = "ӘәҒғҚқҢңӨөҰұҮүҺһІі"  # the Kazakh letters beyond the Russian alphabet


def strip_variation_indexes(node, seen=None):
    """Sets every VariationIndex device table in a GPOS tree to None."""
    seen = seen if seen is not None else set()
    if id(node) in seen:
        return
    seen.add(id(node))
    if isinstance(node, list):
        for item in node:
            strip_variation_indexes(item, seen)
        return
    if not hasattr(node, "__dict__"):
        return
    for key, value in list(node.__dict__.items()):
        if isinstance(value, otTables.Device) and getattr(value, "DeltaFormat", None) == 0x8000:
            setattr(node, key, None)
        else:
            strip_variation_indexes(value, seen)


def load_subset(path):
    font = TTFont(path)
    for tag in ("HVAR", "VVAR", "STAT", "vhea", "vmtx"):
        if tag in font:
            del font[tag]
    gdef = font["GDEF"].table
    gdef.VarStore = None
    gdef.Version = 0x00010002
    strip_variation_indexes(font["GPOS"].table)
    return font


def main(src_dir, out_path):
    fonts = [load_subset(Path(src_dir) / name) for name in SUBSETS]
    originals = [(font.getGlyphOrder(), font["gvar"].variations, font["fvar"]) for font in fonts]
    merged = merge.Merger().merge(fonts)
    order = merged.getGlyphOrder()
    assert len(order) == sum(len(o[0]) for o in originals), "merge changed the glyph count"

    merged["fvar"] = originals[0][2]


    gvar = newTable("gvar")
    gvar.version = 1
    gvar.reserved = 0
    gvar.variations = {}
    offset = 0
    for names, variations, _ in originals:
        for index, name in enumerate(names):
            if name in variations:
                gvar.variations[order[offset + index]] = variations[name]
        offset += len(names)
    merged["gvar"] = gvar

    merged["name"].setName("Golos Text", 1, 3, 1, 0x409)
    merged.flavor = None
    merged.save(out_path)

    cmap = merged.getBestCmap()
    missing = [c for c in KAZAKH if ord(c) not in cmap]
    if missing:
        sys.exit(f"merge-font: missing Kazakh letters: {''.join(missing)}")
    print(f"merge-font: {out_path}: {len(order)} glyphs, axes {[a.axisTag for a in merged['fvar'].axes]}")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2])
