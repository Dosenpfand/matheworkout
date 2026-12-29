# /// script
# requires-python = ">=3.11"
# dependencies = ["pyyaml"]
# ///
"""Lists the formulas in all of `content/` that KaTeX cannot show. Needs no PDFs.

uv run tools/extract/check_formulas.py
"""

import json
import re
import subprocess
import sys
from pathlib import Path

import yaml

MATH = re.compile(r"\$([^$]+)\$")
ROOT = Path(__file__).resolve().parents[2]
Loader = getattr(yaml, "CSafeLoader", yaml.SafeLoader)


def strings(node):
    if isinstance(node, str):
        yield node
    elif isinstance(node, list | dict):
        for child in node.values() if isinstance(node, dict) else node:
            yield from strings(child)


def main() -> None:
    files = sorted((ROOT / "content").glob("*/*/[0-9]*.yaml"))
    formulas = [
        (str(path.relative_to(ROOT)), formula)
        for path in files
        for text in strings(yaml.load(path.read_text(), Loader))
        for formula in MATH.findall(text)
    ]
    problems = subprocess.run(
        ["node", str(Path(__file__).with_name("katex_check.js"))],
        input=json.dumps(formulas), capture_output=True, text=True, check=True,
    ).stdout  # fmt: skip
    print(f"{len(files)} tasks, {len(formulas)} formulas")
    if problems or not formulas:
        sys.exit(problems or "no formulas found")


if __name__ == "__main__":
    main()
