# /// script
# requires-python = ">=3.11"
# dependencies = ["pillow", "pyyaml"]
# ///
"""Crops the figures named in the task files out of the PDFs as SVG.

    uv run tools/extract/figures.py ahs-2026-pt1

A figure is `name: {page: 8, box: [x0, y0, x1, y1]}`, in the pixels of the
ruler on the sheets; `from: LO` takes it from the solutions. The box may be
generous: it is trimmed to what is drawn. Ink crossing its edge is reported.
`trim: false` keeps the box as it is, for photos with pale edges.
`hide: [[x0, y0, x1, y1]]` paints over text that reaches into the box.
"""

import re
import sys
from concurrent.futures import ThreadPoolExecutor
from math import ceil, floor

import yaml
from common import FIGURES, VIEW_DPI, Booklet, booklets, run
from PIL import Image

PAD = 4  # pixels; the trimming is only as exact as the 75 dpi image
SCALE = 72 / VIEW_DPI


def trim(booklet: Booklet, source: str, page: int, box: list[int], hide: list):
    # poppler pads the number only as far as the document needs
    path = next(
        p
        for p in (booklet.work / "text").glob(f"{source}-page-*.png")
        if int(p.stem.rpartition("-")[2]) == page
    )
    image = Image.open(path).convert("L")
    for area in hide:
        image.paste(255, tuple(area))
    ink = image.crop(box).point(lambda v: 255 if v < 225 else 0)
    found = ink.getbbox()
    if not found:
        raise ValueError("nothing drawn in this box")
    x0, y0, x1, y1 = found
    cut = [
        side
        for side, touches in (
            ("left", x0 == 0),
            ("top", y0 == 0),
            ("right", x1 == ink.width),
            ("bottom", y1 == ink.height),
        )
        if touches
    ]
    return (box[0] + x0, box[1] + y0, box[0] + x1, box[1] + y1), cut


def close_seams(svg: str) -> str:
    """Drops clips that only shave a sliver off an image.

    PDFs store photos as tiles, and poppler rounds the clip of each tile to
    whole points, which leaves white lines between them.
    """
    number = r"(-?[\d.]+)"
    clips = {
        name: tuple(map(float, corners))
        for name, *corners in re.findall(
            rf'<clipPath id="([^"]+)">\s*<path [^>]*d="M {number} {number} L {number} {number}'
            rf' L {number} {number} L {number} {number} Z[^"]*"/>\s*</clipPath>',
            svg,
        )
    }
    sizes = {
        name: (float(w), float(h))
        for name, w, h in re.findall(
            r'<image id="([^"]+)" x="0" y="0" width="(\d+)" height="(\d+)"', svg
        )
    }

    def unclip(match: re.Match) -> str:
        clip, use, image, *matrix = match.groups()
        if clip not in clips or image not in sizes:
            return match[0]
        sx, sy, x, y = map(float, matrix)
        xs, ys = clips[clip][::2], clips[clip][1::2]
        w, h = sizes[image]
        cut = (min(xs) - x, min(ys) - y, x + sx * w - max(xs), y + sy * h - max(ys))
        return use if max(cut) < 1 else match[0]

    svg = re.sub(
        r'<g clip-path="url\(#([^)]+)\)">\s*(<use xlink:href="#([^"]+)" transform='
        rf'"matrix\({number}, 0, 0, {number}, {number}, {number}\)"/>)\s*</g>',
        unclip,
        svg,
    )
    return overlap_tiles(svg, sizes)


def overlap_tiles(svg: str, sizes: dict[str, tuple[float, float]]) -> str:
    """Stretches tiles of a photo a little under the next one: browsers blend
    the edges with the background, which shows as thin lines."""
    number = r"(-?[\d.]+)"
    use = (
        r'(<use xlink:href="#([^"]+)" transform="matrix\()'
        rf'{number}, 0, 0, {number}, {number}, {number}\)"/>'
    )
    # Only JPEGs: they are never transparent, so an overlap stays invisible.
    photos = set(re.findall(r'<image id="([^"]+)"[^>]*?href="data:image/jpeg', svg))
    tiles = [
        (x, y, x + sx * sizes[name][0], y + sy * sizes[name][1])
        for _, name, *matrix in re.findall(use, svg)
        if name in photos and name in sizes
        for sx, sy, x, y in [map(float, matrix)]
    ]

    def stretch(match: re.Match) -> str:
        start, name, *matrix = match.groups()
        if name not in photos or name not in sizes:
            return match[0]
        sx, sy, x, y = map(float, matrix)
        w, h = sizes[name]
        right, bottom = x + sx * w, y + sy * h
        if any(abs(t[0] - right) < 1 and t[1] < bottom and t[3] > y for t in tiles):
            sx += 0.5 / w
        if any(abs(t[1] - bottom) < 1 and t[0] < right and t[2] > x for t in tiles):
            sy += 0.5 / h
        return f'{start}{sx:.6f}, 0, 0, {sy:.6f}, {x}, {y})"/>'

    return re.sub(use, stretch, svg)


def crop(booklet: Booklet, task: str, name: str, spec: dict) -> str | None:
    source, page = spec.get("from", "AU"), spec["page"]
    label = f"{booklet.key} {task}-{name}"
    hide = spec.get("hide", [])
    try:
        if spec.get("trim", True):
            (x0, y0, x1, y1), cut = trim(booklet, source, page, spec["box"], hide)
        else:
            (x0, y0, x1, y1), cut = spec["box"], []
    except ValueError as e:
        return f"{label}: {e}"
    # Never beyond the box: a table border may be right behind it.
    bx0, by0, bx1, by1 = spec["box"]
    x0, y0 = max(x0 - PAD, bx0), max(y0 - PAD, by0)
    x1, y1 = min(x1 + PAD, bx1), min(y1 + PAD, by1)
    left, top = floor(x0 * SCALE), floor(y0 * SCALE)
    width, height = ceil(x1 * SCALE) - left, ceil(y1 * SCALE) - top
    out = FIGURES / booklet.school / booklet.content.name / f"{task}-{name}.svg"
    out.parent.mkdir(parents=True, exist_ok=True)
    run(
        "pdftocairo", "-svg", "-f", page, "-l", page,
        "-x", left, "-y", top, "-W", width, "-H", height,
        # Without this poppler centres the figure on the original page size.
        "-paperw", width, "-paperh", height,
        booklet.pdf(source), out,
    )  # fmt: skip
    white = "".join(
        f'<rect x="{hx0 * SCALE - left:g}" y="{hy0 * SCALE - top:g}"'
        f' width="{(hx1 - hx0) * SCALE:g}" height="{(hy1 - hy0) * SCALE:g}" fill="white"/>\n'
        for hx0, hy0, hx1, hy1 in hide
    )
    svg = close_seams(out.read_text())
    out.write_text(svg.replace("</svg>", f"{white}</svg>"))
    return f"{label}: cut off at the {', '.join(cut)}?" if cut else None


def main() -> None:
    known = booklets()
    jobs = []
    for key in sys.argv[1:]:
        booklet = known[key]
        folder = FIGURES / booklet.school / booklet.content.name
        for old in folder.glob("*.svg"):
            old.unlink()
        for path in sorted(booklet.content.glob("[0-9]*.yaml")):
            task = yaml.safe_load(path.read_text())
            for name, spec in task.get("figures", {}).items():
                jobs.append((booklet, path.stem, name, spec))
    with ThreadPoolExecutor(8) as pool:
        problems = [p for p in pool.map(lambda j: crop(*j), jobs) if p]
    print(f"{len(jobs)} figures")
    print("\n".join(problems))


if __name__ == "__main__":
    main()
