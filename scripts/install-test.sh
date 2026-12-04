#!/usr/bin/env bash
# Test install.sh with small local files. The test uses the Linux files on each system.
set -euo pipefail
script=$PWD/$(dirname "$0")/install.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp"/{release,fake,app/bin,app/lib/Ringus,app/share/applications,part/markitdown}
echo app > "$tmp/app/bin/ringus"
echo Exec=ringus > "$tmp/app/share/applications/Ringus.desktop"
touch "$tmp/part/markitdown/markitdown"
printf '#!/bin/sh\necho Linux x86_64\n' > "$tmp/fake/uname"
chmod +x "$tmp/fake/uname"
tar -czf "$tmp/release/ringus-linux-x64.tar.gz" -C "$tmp/app" .
tar -czf "$tmp/release/markitdown-linux-x64.tar.gz" -C "$tmp/part" markitdown
(cd "$tmp/release" && shasum -a 256 -- *.tar.gz > SHA256SUMS)
run() { HOME="$tmp/my home" PATH="$tmp/fake:$PATH" sh "$script" --from "$tmp/release" "$@" > /dev/null; }
program="$tmp/my home/.local/lib/Ringus/markitdown/markitdown"

run
test -f "$program"
grep -qF "Exec=\"$tmp/my home/.local/bin/ringus\"" "$tmp/my home/.local/share/applications/Ringus.desktop"
run --without markitdown
test ! -e "$program"
if run --without other; then exit 1; fi
echo changed >> "$tmp/release/markitdown-linux-x64.tar.gz"
if run --all 2> /dev/null; then exit 1; fi
test ! -e "$program"

# If the last move fails, the old app comes back.
echo old > "$tmp/my home/.local/lib/Ringus/old"
printf '#!/bin/sh\ncase "$*" in *app/bin/ringus*) exit 1 ;; esac\nexec /bin/mv "$@"\n' > "$tmp/fake/mv"
chmod +x "$tmp/fake/mv"
if run --without markitdown; then exit 1; fi
test -f "$tmp/my home/.local/lib/Ringus/old"
test -f "$tmp/my home/.local/bin/ringus"
# The same after the new program is in its place.
echo "old program" > "$tmp/my home/.local/bin/ringus"
printf '#!/bin/sh\ncase "$*" in *replaced*) exit 1 ;; esac\nexec /bin/mv "$@"\n' > "$tmp/fake/mv"
if run --without markitdown; then exit 1; fi
test -f "$tmp/my home/.local/lib/Ringus/old"
grep -qx "old program" "$tmp/my home/.local/bin/ringus"
rm "$tmp/fake/mv"
run --without markitdown
test ! -e "$tmp/my home/.local/lib/Ringus/old"
test -z "$(find "$tmp/my home" -name '.ringus.*')"
echo "install.sh: correct"
