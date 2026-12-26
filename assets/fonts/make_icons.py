"""Makes nabytune-icons.ttf: the glyphs NabyTune uses, out of Uno Platform's Fluent icons
(Apache 2.0, uno-fluent-LICENSE.md), which sit at the same codepoints as Segoe Fluent Icons.

    python assets/fonts/make_icons.py uno-fluentui-assets.ttf

Run it again when the source starts using another icon (needs fontTools). The font comes from
github.com/unoplatform/uno.fonts, "webfonts/Uno Fluent Icons".
"""
import pathlib
import re
import sys

from fontTools import subset
from fontTools.ttLib import TTFont

here = pathlib.Path(__file__).resolve().parent
used = set()
for source in (here.parent.parent / "src").glob("*.rs"):
    if not source.name.startswith("romaji"):  # Arabic and Thai letters, not icons
        used |= {int(x, 16) for x in re.findall(r"u\{([EF][0-9A-F]{3})\}", source.read_text("utf-8"))}

font = TTFont(sys.argv[1])
missing = used - font.getBestCmap().keys()
if missing:
    sys.exit("not in the font: " + ", ".join(f"{c:X}" for c in sorted(missing)))
options = subset.Options()
options.layout_features = []
subsetter = subset.Subsetter(options)
subsetter.populate(unicodes=used)
subsetter.subset(font)
# GPUI's Linux text system throws away any font without an "m", taking it for a broken one.
for table in font["cmap"].tables:
    table.cmap[ord("m")] = table.cmap[0xE921]
names = font["name"]
names.names = []
for number, value in ((1, "NabyTune Icons"), (2, "Regular"), (3, "NabyTune Icons"), (4, "NabyTune Icons"), (6, "NabyTuneIcons")):
    names.setName(value, number, 3, 1, 0x409)
font.save(here / "nabytune-icons.ttf")
print(len(used), "icons")
