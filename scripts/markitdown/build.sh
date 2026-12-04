#!/usr/bin/env bash
# Make .tools/resources/markitdown: Microsoft markitdown with its own Python, for the system of this computer.
# The folder works at each path, also if it is read-only.
set -euo pipefail
cd "$(dirname "$0")/../.."

# To update Python, change the version and the SHA-256 values together. Use a release that is 7 days old or more.
python=3.13.18+20261124
case "$(uname -sm)" in
  "Darwin arm64") system=aarch64-apple-darwin sha=296f0903cccda15a5c9d3d8393cd2204718aeffd9b095a00f812d75c7b1c0967 ;;
  "Linux x86_64") system=x86_64-unknown-linux-gnu sha=b56ceb4fc1d8f0c49b7bd4dc91cd176bad7b86a88b9fc509bae6b10b3ee36692 ;;
  MINGW*x86_64) system=x86_64-pc-windows-msvc sha=a455077dd29dd8637b3ab6d745fc0a210d3504a0dd6bd31195ce1e11a81ec9ae ;;
  *) echo "This system is not supported." >&2; exit 1 ;;
esac

out=.tools/resources/markitdown
rm -rf "$out"
mkdir -p "$out"
curl -fsSL --proto '=https' -o "$out/python.tar.gz" \
  "https://github.com/astral-sh/python-build-standalone/releases/download/${python#*+}/cpython-$python-$system-install_only_stripped.tar.gz"
if command -v sha256sum > /dev/null; then sha256sum -c - <<< "$sha  $out/python.tar.gz"; else shasum -a 256 -c - <<< "$sha  $out/python.tar.gz"; fi
tar -xzf "$out/python.tar.gz" -C "$out"
rm "$out/python.tar.gz"

if [[ $system == *windows* ]]; then
  exe=$out/python/python.exe lib=$out/python/Lib
else
  exe=$out/python/bin/python3.13 lib=$out/python/lib/python3.13
fi
"$exe" -I -m pip install --isolated --no-cache-dir --no-compile --disable-pip-version-check --no-warn-script-location \
  --require-hashes --only-binary :all: --no-deps -r scripts/markitdown/requirements.txt
if [ -e "$lib/site-packages/magika" ]; then
  echo "requirements.txt must not contain magika. Run scripts/markitdown/lock.sh." >&2
  exit 1
fi
cp scripts/markitdown/magika.py "$lib/site-packages/"

# The worker starts the file "markitdown" of this folder.
if [[ $system == *windows* ]]; then
  # A small program of pip: it starts the Python of its own folder with the ZIP file at its end.
  "$exe" -I - "$lib/site-packages/pip/_vendor/distlib/t64.exe" "$out/markitdown.exe" << 'EOF'
import io, sys, zipfile
data = io.BytesIO()
with zipfile.ZipFile(data, "w") as file:
    file.writestr("__main__.py", "from markitdown.__main__ import main\nmain()\n")
with open(sys.argv[1], "rb") as start, open(sys.argv[2], "wb") as out:
    out.write(start.read() + b"#!<launcher_dir>\\python\\python.exe -I -B -X utf8\r\n" + data.getvalue())
EOF
else
  # shellcheck disable=SC2016
  printf '#!/bin/sh\nexec "${0%%/*}/python/bin/python3.13" -I -B -X utf8 -m markitdown "$@"\n' > "$out/markitdown"
  chmod 755 "$out/markitdown"
fi

# Remove the parts that markitdown does not use.
if [[ $system == *windows* ]]; then
  rm -rf "$out"/python/{include,libs,Scripts,tcl,pythonw.exe} "$out"/python/DLLs/{tcl,tk,_tkinter,_test}*
else
  find "$out"/python/{include,share} -delete
  find "$out/python/lib" "$out/python/bin" -mindepth 1 -maxdepth 1 ! -name python3.13 -exec rm -rf {} +
fi
rm -rf "$lib"/{ensurepip,idlelib,test,tkinter,turtledemo,pydoc_data,config-*} \
  "$lib"/site-packages/{pip,pip-*,pandas/tests,olefile/olefile2.py}
# numpy uses one of its tests.
find "$lib/site-packages/numpy" -path '*/tests/*' ! -name __init__.py ! -name _natype.py -delete
# Keep only compiled modules. A read-only folder cannot keep new ones, and then each start is slow.
"$exe" -I -B -m compileall -q -b -f -s "$out" "$lib"
find "$lib" -name __pycache__ -prune -exec rm -rf {} +
find "$lib" \( -name '*.py' -o -name '*.py[ix]' -o -name '*.pxd' -o -name '*.h' -o -name '*.a' \) -delete
du -sh "$out"

# A Word file uses the most packages.
test=$(mktemp -d)
"$exe" -I -B - "$test/test.docx" << 'EOF'
import sys, zipfile
relations = '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="a" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>'
text = '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hola</w:t></w:r></w:p></w:body></w:document>'
with zipfile.ZipFile(sys.argv[1], "w") as file:
    file.writestr("_rels/.rels", relations)
    file.writestr("word/document.xml", text)
    file.writestr("[Content_Types].xml", '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>')
EOF
"$PWD/$out/markitdown" "$test/test.docx" | grep Hola
