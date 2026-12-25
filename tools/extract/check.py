# /// script
# requires-python = ">=3.11"
# dependencies = ["pyyaml"]
# ///
"""Compares transcribed exams with their PDFs.

    uv run tools/extract/check.py ahs-2026-pt1

Lists every difference; not each one is a mistake (the text layer scrambles
formulas), but each one needs a look. The structure of the files (right number
of answers and so on) is checked by the app: `cargo loco task content_check`.
"""

import json
import re
import subprocess
import sys
import unicodedata
from collections import Counter
from pathlib import Path

import yaml
from common import VIEW_DPI, Booklet, booklets, page_texts, run, task_pages

MATH = re.compile(r"\$([^$]+)\$")
WORD = re.compile(r"[A-Za-zÄÖÜäöüß]{4,}")
NUMBER = re.compile(r"\d+(?:,\d+)?")
MARKER = re.compile(r"\[\s*0\s*/\s*(?:½\s*/\s*)?1\s*(?:P\.|Punkt)\s*\]")
# Printed around the tasks, or replaced by the layout of the site.
FURNITURE = {
    *[
        "Aufgabe",
        "Aufgabenstellung",
        "öffentliches",
        "Dokument",
        "Teil",
        "Best",
        "Wertung",
    ],
    *["Mathematik", "Angewandte", "Berufsreifeprüfung", "BAfEP", "BASOP"],
}


def strings(node, path=""):
    """Every text of a task with its place, without IDs and the like."""
    if isinstance(node, str):
        yield path, node
    elif isinstance(node, list):
        for i, child in enumerate(node, 1):
            yield from strings(child, f"{path}.{i}")
    elif isinstance(node, dict):
        for key, child in node.items():
            if key not in ("id", "type", "topic", "suggested", "correct", "figures"):
                yield from strings(child, f"{path}.{key}" if path else key)


def plain(pages: list[str]) -> str:
    """PDF text without headers and with hyphenated words joined."""
    lines = []
    for page in pages:
        for line in page.splitlines():
            if re.search(r"\bS\. ?\d+/\d+", line) or re.match(r"^\s*\d+\s*$", line):
                continue
            lines.append(line.strip())
    text = unicodedata.normalize("NFC", "\n".join(lines))
    text = text.replace("ﬁ", "fi").replace("ﬂ", "fl")
    text = re.sub(r"\bAufgabe \d+\b", " ", MARKER.sub(" ", text))
    text = re.sub(r"(\w)\u00ad\s*(\w)", r"\1\2", text)
    return re.sub(r"(\w)-\s*\n+\s*([a-zäöüß])", r"\1\2", text)


def in_figures(booklet: Booklet, task: dict) -> str:
    """The labels inside the cropped figures; they are not transcribed."""
    texts = []
    for spec in task.get("figures", {}).values():
        x0, y0, x1, y1 = (round(v * 72 / VIEW_DPI) for v in spec["box"])
        pdf, page = booklet.pdf(spec.get("from", "AU")), spec["page"]
        box = ("-x", x0, "-y", y0, "-W", x1 - x0, "-H", y1 - y0)
        texts.append(
            run("pdftotext", "-layout", "-f", page, "-l", page, *box, pdf, "-")
        )
    return "\n".join(texts)


def numbers(text: str) -> list[str]:
    text = re.sub(r"(?<=\d)(?:\\,|[\u00a0\u2009\u202f ])(?=\d{3}(?!\d))", "", text)
    found = NUMBER.findall(re.sub(r"(?<=\d)\.(?=\d{3}(?!\d))", "", text))
    # Single digits are everywhere: in fractions, exponents and indices.
    return [n for n in found if len(n) > 1]


def compare(ours: str, theirs: str, find) -> tuple[list[str], list[str]]:
    a, b = Counter(find(ours)), Counter(find(theirs))
    return sorted(set(a) - set(b)), sorted(set(b) - set(a) - FURNITURE)


def check(booklet: Booklet) -> list[str]:
    problems, formulas = [], []
    pages = {
        s: (task_pages(booklet.pdf(s)), page_texts(booklet.pdf(s)))
        for s in ("AU", "LO")
    }
    files = {int(p.stem): p for p in sorted(booklet.content.glob("[0-9]*.yaml"))}
    if set(files) != set(pages["AU"][0]):
        problems.append(
            f"tasks differ: files {sorted(files)}, PDF {sorted(pages['AU'][0])}"
        )
    items = 0
    for number, path in files.items():
        task = yaml.safe_load(path.read_text())
        items += len(task["items"])
        texts = list(strings(task))
        for place, text in texts:
            formulas += [
                (f"{booklet.key} {number} {place}", f) for f in MATH.findall(text)
            ]
            if text.count("$") % 2:
                problems.append(f"{number} {place}: odd number of $")
        pdf = {
            s: plain([content[p - 1] for p in index.get(number, [])])
            for s, (index, content) in pages.items()
        }
        printed = [(p, re.sub(r"!\[[^\]]*\]\([^)]*\)", " ", t)) for p, t in texts]
        question = "\n".join(t for p, t in printed if ".solution" not in p)
        every = "\n".join(t for _, t in printed)
        words = lambda t: WORD.findall(MATH.sub(" ", t))
        labels = in_figures(booklet, task)
        both = pdf["AU"] + "\n" + pdf["LO"]
        for label, find in (("words", words), ("numbers", numbers)):
            extra, _ = compare(every, both, find)
            _, missing = compare(question, pdf["AU"], find)
            missing = [m for m in missing if m not in find(labels)]
            if extra:
                problems.append(f"{number} {label} not in the PDF: {' '.join(extra)}")
            if missing:
                problems.append(
                    f"{number} {label} only in the PDF: {' '.join(missing)}"
                )
    markers = sum(len(MARKER.findall(t)) for t in pages["AU"][1])
    first = min(pages["AU"][0][min(pages["AU"][0])])
    explained = sum(len(MARKER.findall(t)) for t in pages["AU"][1][: first - 1])
    if markers and markers - explained != items:
        problems.append(
            f"{items} items, but {markers - explained} point markers in the PDF"
        )
    parsed = subprocess.run(
        ["node", str(Path(__file__).with_name("katex_check.js"))],
        input=json.dumps(formulas), capture_output=True, text=True, check=True,
    )  # fmt: skip
    problems += parsed.stdout.splitlines()
    print(f"{booklet.key}: {len(files)} tasks, {items} items, {len(formulas)} formulas")
    return problems


def main() -> None:
    known = booklets()
    for key in sys.argv[1:]:
        for problem in check(known[key]):
            print(f"  {problem}")


if __name__ == "__main__":
    main()
