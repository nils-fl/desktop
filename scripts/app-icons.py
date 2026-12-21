#!/usr/bin/env python3
"""The app icon and its alternates (Settings › Appearance › App Icon), and the pictures
made from them.

The icon is an Icon Composer document, assets/AppIcon.icon, with a Default (light), a Dark
and a Tinted look. Its layers are designed in Figma (🎨 Brand · App icon: "Icon 1 · Square
· Light" and "· Dark", built from the AppIcon/Fill, Glow, Corona, Eclipse and Flap
components), each a full 1024 px square picture with its colours and shading in it. The
alternates are the Alternate app icons grid: each one a single 1024 px picture.

    scripts/app-icons.py                  # write icon.json and render the pictures
    scripts/app-icons.py --import <dir>   # first take the layers from a Figma export

An export is a folder holding default-light/ and default-dark/, each with every layer as
<layer>.png (backdrop, glow, corona, eclipse, flap: 1024 px, transparent around the art),
and each alternate as <key>.png (1024 px, square, opaque). The alternates' pictures are
not kept in the repository: without --import only the default is rendered again.

Rendering needs Xcode's Icon Composer (ictool) and ImageMagick. It writes:
  assets/app-icons/<key>.png (nimbra-light, nimbra-dark too)  the Dock pictures (512 px, the
                                                            icon 412 px, the Dock's margin)
  assets/app-icon.png, app-icon-dark.png                    Settings › About (192 px)
  assets/windows/nimbra.ico                                 Windows (16 to 256 px)
  .github/assets/app-icon-512.png                           listings (512 px, a shadow)
Linux's are made by scripts/linux-icons.sh, from the same document.
"""

import argparse
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BASE = ROOT / "assets/AppIcon.icon"
OUT = ROOT / "assets/app-icons"
ICTOOL = Path(
    "/Applications/Xcode.app/Contents/Applications/Icon Composer.app"
    "/Contents/Executables/ictool"
)
SIZE = 512
# The icon itself, centred in SIZE: the margin every Dock icon has (824 of 1024).
BODY = 412

# The default's backgrounds (top, bottom): under the backdrop, as on its Figma boards.
DEFAULT_BG = {"light": ("#FDFCFA", "#E3DAF7"), "dark": ("#2C2559", "#35225A")}
# The alternates, in the order Settings shows them (src/app_icon.rs).
THEMES = ["daybreak", "borealis", "ember", "tide", "graphite", "paper", "full-moon",
          "synthwave", "sakura", "spectrum", "luxe", "blue-moon", "lunar-tide", "starlight"]

# Groups top to bottom, each with its layers; Icon Composer draws the first on top.
GROUPS = [("Flap", ["flap"]), ("Eclipse", ["eclipse"]), ("Light", ["corona", "glow"]),
          ("Background", ["backdrop"])]
# Tinted (and Clear) show only the mark, in white, drawn as two shapes of their own: the
# art's flap carries its shading and the rim is a hairline that tapers at its ends, so the
# flap (flap-mark.svg) and a ring on the rim's circle (eclipse-ring.svg) take their place.
TINTED = {}
# The flap's outline, a filled shape, as Figma has it (the Chevron's fill on the square
# boards, "Icon 1 · Square", node 7799:1020), and where it sits on the 1024 px canvas.
FLAP_AT = (126.3887, 571.2797)
FLAP_PATH = (
    "M51.6713 7.4503L363.8413 148.8803C377.4313 154.9103 393.0213 154.8103 406.4713 148.6603"
    "L715.4813 3.5903C733.6913 -5.1697 755.6013 2.6603 764.1613 20.9903"
    "C772.5313 38.9103 765.3513 60.1903 747.7313 69.2703L412.9913 240.3903"
    "C397.7013 248.2203 379.6513 248.4003 364.1613 240.8803L20.5213 73.8103"
    "C2.6213 65.0903 -4.9587 43.7903 3.3913 25.6903C11.6813 7.7103 32.7113 -1.1997 51.6713 7.3803Z"
)
# The rim's circle in the art (centre, radius), the ring's width and where its ends sit.
CENTRE, RADIUS, RING, END_Y = (507.5, 510.1), 278.5, 40, 636


def srgb(hex_colour):
    r, g, b = (int(hex_colour[i:i + 2], 16) / 255 for i in (1, 3, 5))
    return f"srgb:{r:.5f},{g:.5f},{b:.5f},1.00000"


def gradient(top, bottom):
    return {"linear-gradient": [srgb(top), srgb(bottom)],
            "orientation": {"start": {"x": 0.5, "y": 0}, "stop": {"x": 0.5, "y": 1}}}


# Importing from Figma

def import_figma(export):
    """The default's layers, with a -dark twin for each that differs in Dark."""
    assets = BASE / "Assets"
    shutil.rmtree(assets, ignore_errors=True)
    assets.mkdir(parents=True)
    for _, layers in GROUPS:
        for layer in layers:
            light = (export / "default-light" / f"{layer}.png").read_bytes()
            dark = (export / "default-dark" / f"{layer}.png").read_bytes()
            (assets / f"{layer}.png").write_bytes(light)
            if dark != light:
                (assets / f"{layer}-dark.png").write_bytes(dark)


def ring_svg():
    """The ring Clear and Tinted show: a filled outline (an open stroke can't be filled the
    same everywhere), RING px wide, its ends rounded under the flap."""
    from math import asin, cos, pi, sin
    cx, cy = CENTRE
    outer, inner, half = RADIUS + RING / 2, RADIUS - RING / 2, RING / 2
    a = asin((END_Y - cy) / RADIUS)  # below the horizontal, where each end's middle sits

    def at(r, angle):
        return f"{cx + r * cos(angle):.2f} {cy + r * sin(angle):.2f}"

    left, right = pi - a, a
    d = (f"M{at(outer, left)} A{outer} {outer} 0 1 1 {at(outer, right)} "
         f"A{half} {half} 0 0 1 {at(inner, right)} "
         f"A{inner} {inner} 0 1 0 {at(inner, left)} "
         f"A{half} {half} 0 0 1 {at(outer, left)}Z")
    return ('<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" '
            f'viewBox="0 0 1024 1024" fill="none"><path d="{d}" fill="#FFFFFF"/></svg>\n')


def flap_svg():
    """The flap Clear and Tinted show: the art's outline, filled. Never a stroke: Icon
    Composer fills an open stroke as a closed shape, which turns the V into a triangle."""
    x, y = FLAP_AT
    return ('<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" '
            'viewBox="0 0 1024 1024" fill="none">'
            f'<path transform="translate({x} {y})" d="{FLAP_PATH}" fill="#FFFFFF"/>'
            '</svg>\n')


def mark_layer(name):
    """A layer only Clear and Tinted show, in white."""
    return {"name": name, "image-name": f"{name}.svg", "glass": False,
            "hidden-specializations": [{"value": True}, {"appearance": "tinted", "value": False}],
            "fill-specializations": [
                {"appearance": "tinted", "value": {"solid": "extended-gray:1.00000,1.00000"}}]}


# icon.json

def group(name, layers):
    g = {"name": name, "layers": layers,
         "shadow": {"kind": "layer-color" if name == "Flap" else "none", "opacity": 0.5},
         "translucency": {"enabled": False, "value": 0.5}}
    if name == "Flap":
        g["specular-specializations"] = [{"value": True}]
    return g


def default_document():
    """The default. The art carries its own shading, so no layer is glass; a layer that
    differs in Dark has a -dark twin, shown only there."""
    assets = BASE / "Assets"
    groups = []
    for name, names in GROUPS:
        layers = []
        for layer in names:
            in_tinted = layer in TINTED
            if (assets / f"{layer}-dark.png").exists():
                layers.append({"name": f"{layer}-dark", "image-name": f"{layer}-dark.png",
                               "glass": False,
                               "hidden-specializations": [
                                   {"value": True}, {"appearance": "dark", "value": False},
                                   {"appearance": "tinted", "value": True}]})
                hidden = [{"appearance": "dark", "value": True}]
            else:
                hidden = []
            entry = {"name": layer, "image-name": f"{layer}.png", "glass": False}
            if in_tinted:
                grey = f"extended-gray:{TINTED[layer]:.5f},1.00000"
                entry["fill-specializations"] = [
                    {"appearance": "tinted", "value": {"solid": grey}}]
            entry["hidden-specializations"] = hidden + [
                {"appearance": "tinted", "value": not in_tinted}]
            layers.append(entry)
        if name == "Eclipse":
            layers.insert(0, mark_layer("eclipse-ring"))
        if name == "Flap":
            layers.insert(0, mark_layer("flap-mark"))
        groups.append(group(name, layers))
    return {"fill-specializations": [{"value": gradient(*DEFAULT_BG["light"])},
                                     {"appearance": "dark", "value": gradient(*DEFAULT_BG["dark"])}],
            "groups": groups, "supported-platforms": {"squares": "shared"}}


def alternate_document(doc, picture):
    """An alternate as a throwaway Icon Composer document: its picture, edge to edge, one
    look in every appearance. Icon Composer gives it the system's shape and edge."""
    (doc / "Assets").mkdir(parents=True)
    shutil.copyfile(picture, doc / "Assets/art.png")
    art = {"name": "art", "image-name": "art.png", "glass": False}
    (doc / "icon.json").write_text(json.dumps(
        {"groups": [group("Art", [art])], "supported-platforms": {"squares": "shared"}},
        indent=2) + "\n")


# Rendering

def ictool(doc, out, body, rendition="Default"):
    """Icon Composer's picture of `doc`, `body` px, edge to edge."""
    subprocess.run([str(ICTOOL), str(doc), "--export-image", "--output-file", str(out),
                    "--platform", "macOS", "--rendition", rendition,
                    "--width", str(body), "--height", str(body), "--scale", "1"],
                   check=True, stdout=subprocess.DEVNULL)


def render(doc, out, size, body, rendition="Default"):
    """`doc` at `body` px, centred in a `size` px transparent picture."""
    ictool(doc, out, body, rendition)
    subprocess.run(["magick", str(out), "-background", "none", "-gravity", "center",
                    "-extent", f"{size}x{size}", "-strip", f"PNG32:{out}"], check=True)


def render_extras(scratch):
    # Settings › About: the icon edge to edge, light and dark.
    render(BASE, ROOT / "assets/app-icon.png", 192, 192)
    render(BASE, ROOT / "assets/app-icon-dark.png", 192, 192, "Dark")
    # Windows: every size from one large picture, with a hair of margin like the old one.
    big = scratch / "windows.png"
    render(BASE, big, 256, 248)
    frames = []
    for s in (256, 128, 64, 48, 32, 24, 16):
        f = scratch / f"ico-{s}.png"
        subprocess.run(["magick", str(big), "-filter", "Lanczos", "-resize", f"{s}x{s}",
                        f"PNG32:{f}"], check=True)
        frames.append(str(f))
    subprocess.run(["magick", *frames, str(ROOT / "assets/windows/nimbra.ico")], check=True)
    # Listings: the dark icon on a soft shadow.
    listing = scratch / "listing.png"
    ictool(BASE, listing, 432, "Dark")
    subprocess.run(["magick", str(listing), "(", "+clone", "-background", "black",
                    "-shadow", "35x10+0+6", ")", "+swap", "-background", "none", "-layers",
                    "merge", "+repage", "-gravity", "center", "-extent", "512x512", "-strip",
                    f"PNG32:{ROOT / '.github/assets/app-icon-512.png'}"], check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--import", dest="export", type=Path,
                        help="a Figma export to take the layers from first")
    args = parser.parse_args()
    if not ICTOOL.exists():
        sys.exit(f"Icon Composer's ictool not found at {ICTOOL}")
    if args.export:
        import_figma(args.export)

    (BASE / "Assets/eclipse-ring.svg").write_text(ring_svg())
    (BASE / "Assets/flap-mark.svg").write_text(flap_svg())
    (BASE / "icon.json").write_text(json.dumps(default_document(), indent=2) + "\n")

    render(BASE, OUT / "nimbra-light.png", SIZE, BODY)
    render(BASE, OUT / "nimbra-dark.png", SIZE, BODY, "Dark")
    with tempfile.TemporaryDirectory() as scratch:
        scratch = Path(scratch)
        for key in THEMES if args.export else []:
            doc = scratch / f"{key}.icon"
            alternate_document(doc, args.export / f"{key}.png")
            render(doc, OUT / f"{key}.png", SIZE, BODY)
            print(f"{key}: {OUT / f'{key}.png'}")
        render_extras(scratch)


if __name__ == "__main__":
    main()
