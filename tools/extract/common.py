"""Shared by the extraction tools: where things are and what files are called."""

import re
import subprocess
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WORK = ROOT / ".work"
CONTENT = ROOT / "content"
FIGURES = ROOT / "assets/static/figures"
ARCHIVES = {
    "ahs": ROOT / "AHS-Matura.zip",
    "bhs": ROOT / "BHS-Matura-Cluster-BAfEP-BASOP-BRP.zip",
}
VIEW_DPI = 75  # page images and figure boxes use this resolution

NAME = re.compile(r"KL(\d\d)_PT(\d)_([A-Z]+)_[A-Z]+_(T1|T2|\w\w)_\w\w_(AU|LO)")


@dataclass(frozen=True)
class Booklet:
    """One pair of PDFs: tasks (AU) and solutions (LO)."""

    school: str  # ahs or bhs
    exam: str  # 2026-pt1
    part: str  # "", or "t1"/"t2" when the exam came as two booklets
    tasks: Path
    solutions: Path

    @property
    def key(self) -> str:
        return f"{self.school}-{self.exam}" + (f"-{self.part}" if self.part else "")

    @property
    def work(self) -> Path:
        return WORK / self.key

    @property
    def content(self) -> Path:
        return CONTENT / self.key.replace("-", "/", 1)

    def pdf(self, source: str) -> Path:
        return {"AU": self.tasks, "LO": self.solutions}[source]


def booklets() -> dict[str, Booklet]:
    found: dict[tuple, dict[str, Path]] = {}
    for school in ARCHIVES:
        for path in sorted((WORK / "pdf" / school).glob("KL*.pdf")):
            m = NAME.match(path.name)
            if not m:
                raise SystemExit(f"unexpected file name: {path.name}")
            year, term, _, part, kind = m.groups()
            part = part.lower() if part in ("T1", "T2") else ""
            found.setdefault((school, f"20{year}-pt{term}", part), {})[kind] = path
    result = {}
    for (school, exam, part), pair in found.items():
        b = Booklet(school, exam, part, pair["AU"], pair["LO"])
        result[b.key] = b
    return result


def run(*args) -> str:
    """Runs a poppler tool; its font warnings are noise."""
    done = subprocess.run([str(a) for a in args], capture_output=True, text=True)
    if done.returncode:
        raise SystemExit(f"{args[0]} failed: {done.stderr[-500:]}")
    return done.stdout


def page_texts(pdf: Path) -> list[str]:
    return run("pdftotext", "-layout", pdf, "-").split("\f")[:-1]


def task_pages(pdf: Path) -> dict[int, list[int]]:
    """Task number -> its pages (1-based). Text before the first task is skipped."""
    pages: dict[int, list[int]] = {}
    current = None
    for number, text in enumerate(page_texts(pdf), 1):
        heads = [int(n) for n in re.findall(r"^\s*Aufgabe (\d+)\b", text, re.MULTILINE)]
        if not heads and current is None:
            continue
        # A page can end one task and start the next.
        body = re.sub(
            r"öffentliches Dokument|^.*\bS\. ?\d+/\d+.*$", "", text, flags=re.MULTILINE
        )
        first = re.search(r"^\s*Aufgabe \d+\b", body, re.MULTILINE)
        lead = body[: first.start()] if first else body
        if current is not None and len(re.sub(r"\W|\d", "", lead)) > 10:
            pages[current].append(number)
        for n in heads:
            pages.setdefault(n, [])
            if number not in pages[n]:
                pages[n].append(number)
            current = n
    return pages
