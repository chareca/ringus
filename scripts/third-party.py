#!/usr/bin/env python3
"""Write the licenses of the code in the app: THIRD-PARTY.md (list) and .tools/resources/licenses.txt (full texts, for the installers).
Run pnpm install and scripts/markitdown/build.sh first."""

import json
import re
import subprocess
from email import message_from_string
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SYSTEMS = ["aarch64-apple-darwin", "x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"]
FONTS = [("Pixelify Sans", "pixelify-sans"), ("Silkscreen", "silkscreen")]
HEADER = """# Third-party components

`scripts/third-party.py` writes this file. All the licenses permit the distribution with GPL-3.0 and AGPL-3.0.
The app contains the full license texts in `licenses.txt`. The markitdown folder contains the texts of its packages.

The JPEG code is based in part on the work of the Independent JPEG Group.

## Security releases

The scanners do not see MuPDF (a Git commit) and Python (an archive). The maintainer of this repository must follow their security releases:

- MuPDF: <https://mupdf.com/releases> and <https://github.com/messense/mupdf-rs>. Change `rev` in `src-tauri/Cargo.toml`.
- Python: <https://github.com/astral-sh/python-build-standalone/releases>. Change `scripts/markitdown/build.sh`.
"""
# MuPDF contains these parts. The list changes only with the version and the features of the mupdf crate.
MUPDF = {
    "extract": "AGPL-3.0",
    "FreeType": "FTL",
    "gumbo-parser": "Apache-2.0",
    "HarfBuzz": "MIT-Modern-Variant",
    "jbig2dec": "AGPL-3.0",
    "Leptonica": "BSD-2-Clause",
    "libjpeg": "IJG",
    "Little CMS": "MIT",
    "MuPDF": "AGPL-3.0",
    "OpenJPEG": "BSD-2-Clause",
    "Tesseract": "Apache-2.0",
    "URW fonts": "OFL-1.1",
    "zlib": "Zlib",
}
texts = {}  # License text -> names


def table(title, rows):
    lines = "".join(f"| {name} | {license} |\n" for name, license in sorted(set(rows), key=lambda row: row[0].lower()))
    return f"\n## {title}\n\n| Component | License |\n|---|---|\n{lines}"


def keep(name, folder):
    for file in sorted(folder.rglob("*")):
        is_license = re.search(r"licen[cs]e|^copying|^notice|^copyright|^ftl", file.name, re.I) or file.match("libjpeg/README")
        if is_license and file.is_file() and file.suffix not in (".rs", ".py", ".c", ".h", ".html"):
            texts.setdefault(file.read_text(errors="replace").strip(), set()).add(name)


def rust():
    found = {}
    for system in SYSTEMS:
        command = ["cargo", "metadata", "--locked", "--format-version=1", "--filter-platform", system]
        data = json.loads(subprocess.check_output(command, cwd=ROOT / "src-tauri"))
        packages = {package["id"]: package for package in data["packages"]}
        nodes = {node["id"]: node for node in data["resolve"]["nodes"]}
        todo, seen = [data["resolve"]["root"]], set()
        while todo:
            if (item := todo.pop()) in seen:
                continue
            seen.add(item)
            # The build dependencies are not in the app.
            todo += [dep["pkg"] for dep in nodes[item]["deps"] if any(kind["kind"] is None for kind in dep["dep_kinds"])]
        found |= {item: packages[item] for item in seen - {data["resolve"]["root"]}}
    for package in found.values():
        name = f"{package['name']} {package['version']}"
        keep(name, Path(package["manifest_path"]).parent)
        yield name, package["license"] or package["license_file"]


def npm():
    for name in json.loads((ROOT / "package.json").read_text())["dependencies"]:
        folder = ROOT / "node_modules" / name
        package = json.loads((folder / "package.json").read_text())
        keep(name, folder)
        yield f"{name} {package['version']}", package["license"]


def python():
    for file in (ROOT / ".tools/resources/markitdown").rglob("*.dist-info/METADATA"):
        data = message_from_string(file.read_text())
        classifiers = [text.split(" :: ")[-1] for text in data.get_all("Classifier", []) if text.startswith("License")]
        # The full texts are in the markitdown folder.
        yield f"{data['Name']} {data['Version']}", data["License-Expression"] or ", ".join(classifiers) or data["License"]


for name, file in FONTS:
    texts[(ROOT / f"src/fonts/{file}-OFL.txt").read_text().strip()] = {name}
sections = {
    "Rust": rust(),
    "MuPDF (C and C++)": MUPDF.items(),
    "JavaScript": npm(),
    "Fonts": [(name, "OFL-1.1") for name, _ in FONTS],
    "Python and markitdown": [("Python 3.13", "PSF-2.0"), *python()],
}
(ROOT / "THIRD-PARTY.md").write_text(HEADER + "".join(table(title, rows) for title, rows in sections.items()))
notices = ROOT / ".tools/resources/licenses.txt"
notices.write_text("\n\n".join(f"{'=' * 80}\n{', '.join(sorted(names))}\n{'=' * 80}\n{text}" for text, names in texts.items()))
