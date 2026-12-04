#!/usr/bin/env bash
# Make requirements.txt again, with packages that are 7 days old or more.
# The list is here and not in a .in file: with a .in file, Dependabot adds the real magika again (magika.py).
set -euo pipefail
cd "$(dirname "$0")"
# lxml 6.2.0 removes the XML namespaces, and then Word files fail.
printf '%s\n' 'markitdown[pdf,docx,pptx,xlsx,xls,outlook]==0.1.9' 'lxml!=6.2.0' |
  uv pip compile - --excludes <(echo magika) --universal --python-version 3.13 --only-binary :all: \
    --generate-hashes --exclude-newer "7 days" --custom-compile-command scripts/markitdown/lock.sh -o requirements.txt -q
