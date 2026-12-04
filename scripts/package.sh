#!/usr/bin/env bash
# Make the files of a release for the system of this computer, in out/:
# the installer with all the components, and the parts that install.sh and install.ps1 download.
set -euo pipefail
cd "$(dirname "$0")/.."
export PYTHONUTF8=1 COPYFILE_DISABLE=1 # macOS: no "._" files in the archives.
# A local build does not change the app in src-tauri/target, which a person can have open.
[ -n "${GITHUB_ACTIONS-}" ] || export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/.tools/target}"
target=${CARGO_TARGET_DIR:-src-tauri/target}/release
tauri() { node node_modules/@tauri-apps/cli/tauri.js "$@"; }
# Git Bash must not change the paths in the JSON text.
bundle() { MSYS_NO_PATHCONV=1 tauri bundle --ci --bundles "$1" --config "{\"bundle\":{\"resources\":{$2}}}"; }
part='"../.tools/resources/licenses.txt":"licenses.txt"'
all='"../.tools/resources/":""'

scripts/markitdown/build.sh
python3 scripts/third-party.py
node node_modules/vite/bin/vite.js build
tauri build --no-bundle -- --locked
# The bundle folder can contain the files of an earlier version.
rm -rf out "$target/bundle"
mkdir out

case "$(uname -s)" in
  Darwin)
    system=macos-arm64
    bundle app "$part"
    tar -czf "out/ringus-$system.tar.gz" -C "$target/bundle/macos" Ringus.app
    # The DMG tool opens windows of the Finder, so it runs only in GitHub Actions.
    if [ -n "${GITHUB_ACTIONS-}" ]; then
      bundle dmg "$all"
      cp "$target"/bundle/dmg/*.dmg out/
    else
      bundle app "$all"
    fi
    ;;
  Linux)
    system=linux-x64
    bundle deb "$part"
    dpkg-deb -x "$target"/bundle/deb/*.deb out/deb
    tar -czf "out/ringus-$system.tar.gz" -C out/deb/usr .
    rm -r out/deb
    bundle deb,rpm "$all"
    cp "$target"/bundle/{deb/*.deb,rpm/*.rpm} scripts/install.{sh,ps1} out/
    ;;
  *)
    system=windows-x64
    cp .tools/resources/licenses.txt "$target/"
    tar -czf "out/ringus-$system.tar.gz" -C "$target" ringus.exe ringus-cli.exe licenses.txt
    bundle nsis "$all"
    cp "$target"/bundle/nsis/*.exe out/
    ;;
esac
tar -czf "out/markitdown-$system.tar.gz" -C .tools/resources markitdown
cd out
# On Windows, shasum can write " *" before the name.
shasum -a 256 -- *.* | sed 's/ \*/  /' > SHA256SUMS
ls -lh
