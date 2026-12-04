#!/usr/bin/env bash
# Scan for secrets with gitleaks. The first run downloads it into .tools/.
# To update gitleaks, change the version and the SHA-256 values together (gitleaks_<version>_checksums.txt of the release).
set -euo pipefail
version=8.30.1
case "$(uname -sm)" in
  "Darwin arm64") file=darwin_arm64.tar.gz sha=b40ab0ae55c505963e365f271a8d3846efbc170aa17f2607f13df610a9aeb6a5 ;;
  "Linux x86_64") file=linux_x64.tar.gz sha=551f6fc83ea457d62a0d98237cbad105af8d557003051f41f3e7ca7b3f2470eb ;;
  MINGW*x86_64) file=windows_x64.zip sha=d29144deff3a68aa93ced33dddf84b7fdc26070add4aa0f4513094c8332afc4e ;;
  *) echo "gitleaks.sh does not know this system." >&2; exit 1 ;;
esac
folder=$(dirname "$0")/../.tools/gitleaks-$version
if [ ! -x "$folder/gitleaks" ]; then
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  curl -fsSL --proto '=https' -o "$tmp/$file" "https://github.com/gitleaks/gitleaks/releases/download/v$version/gitleaks_${version}_$file"
  if command -v sha256sum > /dev/null; then sha256sum -c - <<< "$sha  $tmp/$file"; else shasum -a 256 -c - <<< "$sha  $tmp/$file"; fi
  mkdir -p "$folder"
  if [[ $file == *.zip ]]; then unzip -q "$tmp/$file" -d "$folder"; else tar -xzf "$tmp/$file" -C "$folder"; fi
fi
"$folder/gitleaks" "$@"
