#!/usr/bin/env bash
# Download the OCR language models (Apache-2.0) and make sure that their SHA-256 is correct.
set -euo pipefail
cd "$(dirname "$0")/.."
commit=87416418657359cb625c412a48b6e1d6d41c29bd
mkdir -p .tools/tessdata
for lang in eng spa; do
  curl -fsSL -o ".tools/tessdata/$lang.traineddata" \
    "https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/$commit/$lang.traineddata"
done
cd .tools/tessdata
if command -v sha256sum > /dev/null; then sha256sum -c ../../scripts/tessdata.sha256; else shasum -a 256 -c ../../scripts/tessdata.sha256; fi
