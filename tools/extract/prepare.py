# /// script
# requires-python = ">=3.11"
# dependencies = ["pillow"]
# ///
"""Unpacks the exam archives and renders pages for transcription.

    uv run tools/extract/prepare.py                 # list the booklets
    uv run tools/extract/prepare.py ahs-2026-pt1    # render one or more

Writes to .work/<booklet>/: `sheets/` holds page images with a pixel ruler for
figure boxes (AU and LO), `text/` the text layer of each page, `pages/` and `pages.json` what the review
page of the app shows next to a task.
"""

import json
import sys
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from common import (
    ARCHIVES,
    VIEW_DPI,
    WORK,
    Booklet,
    booklets,
    page_texts,
    run,
    task_pages,
)
from PIL import Image, ImageChops, ImageDraw

PER_SHEET = 4
REVIEW_DPI = 110
RULER = 22
FOOTER = 825  # page numbers are below


def unpack() -> None:
    for school, archive in ARCHIVES.items():
        target = WORK / "pdf" / school
        if target.exists():
            continue
        if not archive.exists():
            raise SystemExit(f"missing {archive.name}")
        target.mkdir(parents=True)
        with zipfile.ZipFile(archive) as z:
            for info in z.infolist():
                name = Path(info.filename).name  # never trust paths in an archive
                if name.endswith(".pdf"):
                    (target / name).write_bytes(z.read(info))


def framed(path: Path, label: str) -> Image.Image:
    """The page without its empty bottom, with a ruler in page pixels."""
    page = Image.open(path).convert("RGB")
    ink = ImageChops.invert(page.convert("L")).point(lambda v: 255 if v > 30 else 0)
    ink = ink.crop((0, 0, page.width, FOOTER))
    box = ink.getbbox() or (0, 0, page.width, 40)
    height = min(page.height, box[3] + 12)
    out = Image.new("RGB", (page.width + RULER, height + RULER), "white")
    out.paste(page.crop((0, 0, page.width, height)), (RULER, RULER))
    draw = ImageDraw.Draw(out)
    for x in range(0, page.width, 50):
        draw.line([(RULER + x, RULER - 5), (RULER + x, RULER)], fill="red")
        if x % 100 == 0:
            draw.text((RULER + x + 2, 2), str(x), fill="red")
    for y in range(0, height, 50):
        draw.line([(RULER - 5, RULER + y), (RULER, RULER + y)], fill="red")
        if y % 100 == 0:
            draw.text((0, RULER + y + 1), str(y), fill="red")
    draw.text((RULER + 110, 2), label, fill="blue")
    return out


def sheet(images: list[Image.Image], out: Path) -> None:
    rows = [images[i : i + 2] for i in range(0, len(images), 2)]
    width = max(sum(i.width for i in row) for row in rows)
    canvas = Image.new(
        "RGB", (width, sum(max(i.height for i in r) for r in rows)), "white"
    )
    y = 0
    for row in rows:
        x = 0
        for image in row:
            canvas.paste(image, (x, y))
            x += image.width
        y += max(i.height for i in row)
    canvas.save(out)


def render(booklet: Booklet) -> str:
    sheets, texts, pages = (booklet.work / name for name in ("sheets", "text", "pages"))
    for folder in (sheets, texts, pages):
        folder.mkdir(parents=True, exist_ok=True)
        for old in folder.iterdir():
            old.unlink()
    report = [booklet.key]
    shown = {}
    for source in ("AU", "LO"):
        pdf = booklet.pdf(source)
        for number, text in enumerate(page_texts(pdf), 1):
            (texts / f"{source}-{number:02}.txt").write_text(text)
        run("pdftoppm", "-r", VIEW_DPI, "-png", pdf, texts / f"{source}-page")
        images = sorted(texts.glob(f"{source}-page-*.png"))
        run("pdftoppm", "-r", REVIEW_DPI, "-gray", "-png", pdf, pages / source)
        tasks = task_pages(pdf)
        names = sorted(p.name for p in pages.glob(f"{source}-*.png"))
        for task, numbers in tasks.items():
            shown.setdefault(task, []).extend(names[n - 1] for n in numbers)
        wanted = sorted({p for pages in tasks.values() for p in pages})
        for i in range(0, len(wanted), PER_SHEET):
            group = wanted[i : i + PER_SHEET]
            sheet(
                [framed(images[p - 1], f"{source} page {p}") for p in group],
                sheets / f"{source}-{group[0]:02}-{group[-1]:02}.png",
            )
        report.append(f"  {source}: {len(tasks)} tasks on {len(wanted)} pages")
    (booklet.work / "pages.json").write_text(json.dumps(shown, indent=1))
    return "\n".join(report)


def main() -> None:
    unpack()
    known = booklets()
    if len(sys.argv) == 1:
        print("\n".join(known))
        return
    unknown = [k for k in sys.argv[1:] if k not in known]
    if unknown:
        raise SystemExit(f"unknown booklet: {', '.join(unknown)}")
    with ThreadPoolExecutor(4) as pool:
        for line in pool.map(render, [known[k] for k in sys.argv[1:]]):
            print(line)


if __name__ == "__main__":
    main()
