#!/usr/bin/env python3
"""Draws every Fısıltı icon from one mark: an "f" whose bar trails off as sound.

    python3 scripts/generate-icons.py [mac-ssh-host]

Needs rsvg-convert and ImageMagick. icon.icns needs macOS's iconutil: run it
there, or name an ssh host that has it. The same mark is drawn in
src/components/icons/FisiltiMark.tsx.
"""

import math
import platform
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ICONS = ROOT / "src-tauri/icons"
TRAY = ROOT / "src-tauri/resources"

VIOLET = ("#9a6bff", "#6f3df0", "#4a1fc4")
RED = ("#ff7a6b", "#f0372c", "#c81e1e")
AMBER = ("#ffc14d", "#f09a0a", "#c97500")


def squircle(radius, n=5.0, steps=240):
    points = []
    for i in range(steps):
        angle = 2 * math.pi * i / steps
        x, y = math.cos(angle), math.sin(angle)
        points.append(
            f"{512 + radius * math.copysign(abs(x) ** (2 / n), x):.1f} "
            f"{512 + radius * math.copysign(abs(y) ** (2 / n), y):.1f}"
        )
    return "M" + "L".join(points) + "Z"


def bar(x, height, width, opacity=1.0):
    return (
        f'<rect x="{x - width / 2}" y="{500 - height / 2}" width="{width}" '
        f'height="{height}" rx="{width / 2}" opacity="{opacity}"/>'
    )


def mark(color, small, dots=False):
    """The glyph on a 1024 canvas. `small` is heavier, with one bar less."""
    if small:
        letter = "M600 284C570 238 526 230 492 240C442 254 424 300 424 356V776"
        stem, cross, start = 104, 100, "M290 500H424"
        bars = bar(580, 250, 92) + bar(730, 130, 92, 0.8)
        if dots:
            bars = bar(590, 104, 104) + bar(742, 104, 104)
    else:
        letter = "M600 300C574 262 536 252 504 260C460 270 440 308 440 362V752"
        stem, cross, start = 84, 84, "M322 500H440"
        bars = bar(560, 190, 64) + bar(664, 116, 64, 0.8) + bar(762, 64, 64, 0.55)
    dx = 0 if small else -25
    return (
        f'<g transform="translate({dx} 6)"><g fill="none" stroke="{color}" '
        f'stroke-linecap="round" stroke-linejoin="round">'
        f'<path d="{letter}" stroke-width="{stem}"/>'
        f'<path d="{start}" stroke-width="{cross}"/></g>'
        f'<g fill="{color}">{bars}</g></g>'
    )


def svg(body, view=1024):
    edge = (1024 - view) / 2
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" '
        f'viewBox="{edge} {edge} {view} {view}">{body}</svg>'
    )


def tile(small, radius, colors=VIOLET, dots=False, shadow=False):
    """The mark on a filled tile."""
    top, middle, bottom = colors
    shape = squircle(radius)
    scale = radius / 412
    return svg(
        f'<defs><linearGradient id="g" x1=".15" y1="0" x2=".85" y2="1">'
        f'<stop offset="0" stop-color="{top}"/><stop offset=".5" stop-color="{middle}"/>'
        f'<stop offset="1" stop-color="{bottom}"/></linearGradient>'
        f'<radialGradient id="h" cx=".3" cy="0" r=".9">'
        f'<stop offset="0" stop-color="#fff" stop-opacity=".28"/>'
        f'<stop offset="1" stop-color="#fff" stop-opacity="0"/></radialGradient>'
        f'<filter id="s" x="-20%" y="-20%" width="140%" height="140%">'
        f'<feGaussianBlur stdDeviation="14"/></filter></defs>'
        + (
            f'<path d="{shape}" transform="translate(0 12)" fill="#000" '
            f'fill-opacity=".3" filter="url(#s)"/>'
            if shadow
            else ""
        )
        + f'<path d="{shape}" fill="url(#g)"/><path d="{shape}" fill="url(#h)"/>'
        f'<g transform="translate(512 512) scale({scale:.3f}) translate(-512 -512)">'
        f'{mark("#fff", small, dots)}</g>'
    )


def render(source, size, target):
    subprocess.run(
        ["rsvg-convert", "-w", str(size), "-h", str(size), "-o", str(target)],
        input=source.encode(),
        check=True,
    )


def app_icon(size, target, mac=False):
    # macOS icons keep a margin around the tile; elsewhere it fills the canvas.
    radius = 412 if mac else 488
    render(tile(size <= 48, radius, shadow=mac and size > 48), size, target)


def tray_icons():
    for suffix, color in (("", "#ffffff"), ("_dark", "#1d1d1f")):
        render(svg(mark(color, True), 750), 64, TRAY / f"tray_idle{suffix}.png")
        render(
            svg(mark(color, True, dots=True), 750),
            64,
            TRAY / f"tray_transcribing{suffix}.png",
        )
        # Recording: a filled tile with the mark cut out, so it differs in
        # shape and not only in colour (macOS tints these icons).
        cut_out = (
            '<mask id="m"><rect width="1024" height="1024" fill="#fff"/>'
            f'<g transform="translate(512 512) scale(.95) translate(-512 -512)">{mark("#000", True)}</g></mask>'
            f'<path d="{squircle(440)}" fill="{color}" mask="url(#m)"/>'
        )
        render(svg(cut_out, 920), 64, TRAY / f"tray_recording{suffix}.png")
    for name, colors, dots in (
        ("fisilti", VIOLET, False),
        ("recording", RED, False),
        ("transcribing", AMBER, True),
    ):
        render(tile(True, 470, colors, dots), 64, TRAY / f"{name}.png")


def ico(target, tmp):
    layers = []
    for size in (16, 24, 32, 48, 64, 256):
        app_icon(size, tmp / f"ico{size}.png")
        layers.append(str(tmp / f"ico{size}.png"))
    subprocess.run(["magick", *layers, str(target)], check=True)


def icns(target, tmp, host):
    folder = tmp / "icon.iconset"
    folder.mkdir()
    for size in (16, 32, 128, 256, 512):
        app_icon(size, folder / f"icon_{size}x{size}.png", mac=True)
        app_icon(size * 2, folder / f"icon_{size}x{size}@2x.png", mac=True)
    if platform.system() == "Darwin":
        subprocess.run(
            ["iconutil", "-c", "icns", str(folder), "-o", str(target)], check=True
        )
    elif host:
        remote = "/tmp/fisilti-icon.iconset"
        subprocess.run(["scp", "-qr", str(folder), f"{host}:{remote}"], check=True)
        done = subprocess.run(
            [
                "ssh",
                host,
                f"iconutil -c icns {remote} -o {remote}.icns && cat {remote}.icns; "
                f"rm -r {remote} {remote}.icns",
            ],
            check=True,
            stdout=subprocess.PIPE,
        )
        if not done.stdout.startswith(b"icns"):
            sys.exit("iconutil made no icon")
        target.write_bytes(done.stdout)
    else:
        print("icon.icns left as it is: no iconutil here")


def main():
    host = sys.argv[1] if len(sys.argv) > 1 else None
    (ICONS / "source-icon.svg").write_text(tile(False, 488) + "\n")
    app_icon(1024, ICONS / "source-icon-1024.png")
    shutil.copy(ICONS / "source-icon-1024.png", ICONS / "logo.png")
    # Every other size keeps its file name and dimensions.
    for path in ICONS.glob("*.png"):
        if path.name in ("source-icon-1024.png", "logo.png"):
            continue
        size = subprocess.run(
            ["magick", "identify", "-format", "%w", str(path)],
            check=True,
            capture_output=True,
            text=True,
        ).stdout
        app_icon(int(size), path)
    size = subprocess.run(
        ["magick", "identify", "-format", "%w", str(ROOT / "docs/icon.png")],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    app_icon(int(size), ROOT / "docs/icon.png")
    tray_icons()
    with tempfile.TemporaryDirectory() as tmp:
        ico(ICONS / "icon.ico", Path(tmp))
        icns(ICONS / "icon.icns", Path(tmp), host)


if __name__ == "__main__":
    main()
