---
name: extract-exam
description: Transcribe an Austrian Matura exam from its PDFs into content/ (text, LaTeX, figures, answers). Use when asked to extract, transcribe or add an exam, or to fix flagged tasks.
---

# Transcribing an exam

An exam is a pair of PDFs in the zip archives in the repo root: tasks (AU) and
solutions (LO). The result is `content/<ahs|bhs>/<name>/`, one YAML file per
task, plus SVG figures in `assets/static/figures/`.

## Steps

1. `uv run tools/extract/prepare.py` lists the booklets; with a key
   (`ahs-2026-pt1`) it renders one to `.work/<key>/`.
2. Read **all** images in `.work/<key>/sheets/`, AU and LO. Never transcribe
   formulas or answers from the text layer: fractions, roots and vectors are
   scrambled there and ticks are missing.
3. Write `exam.yaml` (`date: 2026-05-11`) and `01.yaml`, `02.yaml` …
4. `uv run tools/extract/figures.py <key>`, then look at the figures
   (`rsvg-convert`). It reports boxes that cut something off. `trim: false` next
   to `box` keeps the pale edges of a photo, `hide: [[x0, y0, x1, y1]]` paints over
   text that reaches into the box.
5. `uv run tools/extract/check.py <key>` and `cargo loco task content_check`.
   Explain or fix every line of the first; the second must be clean.
6. Second look by a fresh agent ([`agents.md`](agents.md) has the brief) that compares `/review` (or the YAML) with the
   PDF pages and derives the answers itself.
7. One commit per exam. The user approves tasks at `/review`; notes land in
   `content/<school>/<name>/review.yaml`. Never write approvals yourself.

## Format

```yaml
title: Golf
text: |                      # shared by all items; optional
  Markdown with $LaTeX$.
  ![Beschreibung](fig:flugbahn)
figures:                     # box in ruler pixels of the sheet, generous
  flugbahn: {page: 27, box: [100, 200, 400, 380]}
  loesung: {from: LO, page: 28, box: [100, 200, 400, 380]}
items:
  - id: a1                   # only when the task has several items
    text: |                  # what precedes this item; optional
    prompt: Berechnen Sie …
    points: 2                # only when the exam gives more than 1
    type: number
    sentence: $x =$ __1__ m
    correct: [209..209.2]
    solution: |              # required for self_assessed
    topic: FA 4.3            # code from content/topics.yaml; quote BHS codes ("3.10")
    suggested: [topic, range]
```

| `type` | Fields |
|---|---|
| `choice` | `options`, `correct: [2, 5]` (from 1), `pick: 2`; no `pick` when any number may be correct ("x aus 5") |
| `gaps` | `sentence` with `__1__`, `__2__`; `options`: one list per gap; `correct: [2, 1]` |
| `match` | `rows`, `options`, `correct: [E, B, F, D]` |
| `number` | `sentence` with `__1__` …; `correct: [8]` or `[1.66..1.67]`, decimal point; a second accepted value: `[0.38..0.39 or 0.41..0.42]`; any number but one: `[not -6]` |
| `self_assessed` | drawings, reasons, formulas, equations; only `solution` |

## Rules

- Copy the wording exactly. Leave out headings ("Aufgabenstellung"), point
  markers, "[2 aus 5]" and scoring sentences; keep tolerances and accepted
  alternatives in `solution`. "nebenstehend" becomes "nachstehend".
- Emphasis that matters stays: an underlined or bold "nicht" becomes `**nicht**`.
- A line break in the file is a line break on the page; paragraphs go on one line.
- All variables and formulas in `$…$`, with `\cdot`, `\dfrac`, `\colon` for
  functions (`$f\colon \mathbb{R} \to \mathbb{R}$`) and `\,` between thousands.
  Decimal commas are written plainly: `$0,5$`. Lists need a space: `$a, b$`.
- YAML: quote a line that contains `: ` or starts with `!`, `[` or `*`. In
  double quotes, backslashes are doubled; prefer `|` blocks.
- `suggested: [topic]` unless the LO names the Grundkompetenz;
  `suggested: [range]` unless the LO gives a tolerance or the value is exact.
  A suggested range covers the official value from sensible rounding down to
  sensible rounding up.
- Simple tables become Markdown tables, not figures. A graph as answer option
  is a figure of its own; keep its box inside the table borders, the crop never leaves it.
- Every figure gets a German description a blind student could work with. In a
  question it states what can be seen (points, values), not what has to be found
  out (period, half-life, where it is steeper). Read the values off the figure.
- Empty answer boxes for formulas become a line `$b(v) =$ ?` in the prompt of
  a `self_assessed` item.
- Answer boxes inside a figure or matrix become a `number` item whose sentence
  names each box ("linkes Kästchen: __1__"). A missing <, = or > is a `gaps` item.
- A probability is asked as plain `__1__` with a range like `[0.24..0.245]`; then
  `0,24`, `24 %` and fractions all count. Write `%` behind the field only when
  the PDF prints it there.
- Nothing in a question may hold the answer, not even invisibly: empty boxes are
  always `\boxed{\phantom{mm}}`. Descriptions say where grey areas are, not what they mean.
