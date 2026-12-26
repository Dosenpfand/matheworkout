# /// script
# dependencies = ["python-docx"]
# ///
"""Writes assets/word/reference.docx, the styles of the Word export, from
Pandoc's own template: `uv run tools/word/reference.py`"""
import io
import subprocess
from pathlib import Path

from docx import Document
from docx.enum.style import WD_STYLE_TYPE
from docx.oxml import OxmlElement
from docx.oxml.ns import qn
from docx.shared import Cm, Pt, RGBColor

FONT = "Calibri"
DARK = RGBColor(0x23, 0x4B, 0x3A)
GREY = RGBColor(0x59, 0x59, 0x59)

default = subprocess.run(
    ["pandoc", "--print-default-data-file", "reference.docx"], check=True, capture_output=True
).stdout
doc = Document(io.BytesIO(default))
styles = doc.styles

for section in doc.sections:
    section.page_width, section.page_height = Cm(21), Cm(29.7)
    section.left_margin = section.right_margin = Cm(2.2)
    section.top_margin = section.bottom_margin = Cm(2)


def font(style, size=None, color=None, bold=None):
    style.font.name = FONT
    fonts = style.element.get_or_add_rPr().get_or_add_rFonts()
    for key in list(fonts.attrib):
        if "Theme" in key:
            del fonts.attrib[key]
    for key in ("w:ascii", "w:hAnsi", "w:cs", "w:eastAsia"):
        fonts.set(qn(key), FONT)
    if size:
        style.font.size = Pt(size)
    if color is not None:
        style.font.color.rgb = color
    if bold is not None:
        style.font.bold = bold
    style.font.italic = False


def spacing(style, before, after):
    style.paragraph_format.space_before = Pt(before)
    style.paragraph_format.space_after = Pt(after)


font(styles["Normal"], 11)
for name in ("Body Text", "First Paragraph"):
    spacing(styles[name], 3, 5)
spacing(styles["Compact"], 1, 1)
for name, size, before in (("Title", 20, 0), ("Heading 1", 15, 20), ("Heading 2", 12, 10)):
    font(styles[name], size, DARK, True)
    spacing(styles[name], before, 4)
    styles[name].paragraph_format.keep_with_next = True
styles["Title"].paragraph_format.alignment = 0

source = styles.add_style("Quelle", WD_STYLE_TYPE.PARAGRAPH)
source.base_style = styles["Normal"]
font(source, 9, GREY)
spacing(source, 0, 6)
source.paragraph_format.keep_with_next = True

solution = styles.add_style("Loesung", WD_STYLE_TYPE.PARAGRAPH)
solution.base_style = styles["Normal"]
font(solution, 11)
spacing(solution, 3, 5)
solution.paragraph_format.left_indent = Cm(0.4)
borders = OxmlElement("w:pBdr")
left = OxmlElement("w:left")
for key, value in (("val", "single"), ("sz", "18"), ("space", "8"), ("color", "45A07A")):
    left.set(qn(f"w:{key}"), value)
borders.append(left)
# The schema wants the border before spacing and indent.
pPr = solution.element.get_or_add_pPr()
pPr.insert(0, borders)


title = styles.add_style("Loesung Titel", WD_STYLE_TYPE.PARAGRAPH)
title.base_style = solution
font(title, 11, DARK, True)
title.paragraph_format.keep_with_next = True

# Stays on one page with the answers.
question = styles.add_style("Frage", WD_STYLE_TYPE.PARAGRAPH)
question.base_style = styles["Body Text"]
question.paragraph_format.keep_with_next = True


def grid(style, color):
    """Table lines; none without a colour."""
    tblPr = style.element.find(qn("w:tblPr"))
    if tblPr is None:
        tblPr = OxmlElement("w:tblPr")
        style.element.append(tblPr)
    for old in tblPr.findall(qn("w:tblBorders")):
        tblPr.remove(old)
    if color:
        lines = OxmlElement("w:tblBorders")
        for side in ("top", "left", "bottom", "right", "insideH", "insideV"):
            line = OxmlElement(f"w:{side}")
            for key, value in (("val", "single"), ("sz", "4"), ("space", "0"), ("color", color)):
                line.set(qn(f"w:{key}"), value)
            lines.append(line)
        margins = tblPr.find(qn("w:tblCellMar"))
        if margins is None:
            tblPr.append(lines)
        else:
            margins.addprevious(lines)


# Tables of the questions have lines, those that only arrange the answers do not.
grid(styles["Table"], "808080")
layout = styles.add_style("Antworten", WD_STYLE_TYPE.TABLE)
layout.base_style = styles["Normal Table"] if "Normal Table" in [s.name for s in styles] else None
grid(layout, None)

out = Path(__file__).resolve().parents[2] / "assets/word/reference.docx"
doc.save(out)
print(out)
