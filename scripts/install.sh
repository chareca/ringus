#!/bin/sh
# Install Ringus for this user on macOS or Linux, without sudo:
#   curl -fsSL https://github.com/chareca/ringus/releases/latest/download/install.sh | sh
set -eu

help() {
  echo "Options:
  --all                  Install all the components. Do not ask.
  --without markitdown   Do not install the conversion to Markdown.
  --from FOLDER          Use the files of a folder. Do not download."
}

get() { # Copy or download $1 to the temporary folder.
  if [ -n "$from" ]; then cp "$from/$1" "$tmp/"; else
    curl -fL --proto '=https' --progress-bar -o "$tmp/$1" "https://github.com/chareca/ringus/releases/latest/download/$1"
  fi
}

unpack() { # Make sure that the SHA-256 of $1 is correct. Then extract it to $2.
  get "$1"
  sum=$(if command -v sha256sum > /dev/null; then sha256sum "$tmp/$1"; else shasum -a 256 "$tmp/$1"; fi | cut -d ' ' -f 1)
  if ! grep -qxF "$sum  $1" "$tmp/SHA256SUMS"; then
    echo "The SHA-256 of $1 is not correct." >&2
    exit 1
  fi
  mkdir -p "$2"
  tar -xzf "$tmp/$1" -C "$2"
}

main() {
  markitdown=ask from=
  while [ $# -gt 0 ]; do
    case "$1 ${2-}" in
      "--all "*) markitdown=yes ;;
      "--without markitdown") markitdown=no; shift ;;
      "--from "?*) from=$2; shift ;;
      *) help; exit 2 ;;
    esac
    shift
  done
  case "$(uname -sm)" in
    "Darwin arm64") system=macos-arm64 ;;
    "Linux x86_64") system=linux-x64 ;;
    *) echo "There is no Ringus for this system." >&2; exit 1 ;;
  esac
  # stdin can be this script, so read the answer from the terminal.
  if [ $markitdown = ask ] && [ -t 1 ]; then
    printf 'Install markitdown (PDF, Word, Excel and PowerPoint to Markdown, 139 MB)? [Y/n] '
    read -r answer < /dev/tty || answer=
    case "$answer" in [nN]*) markitdown=no ;; esac
  fi

  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  get SHA256SUMS
  unpack "ringus-$system.tar.gz" "$tmp/app"
  if [ $system = macos-arm64 ]; then resources=$tmp/app/Ringus.app/Contents/Resources; else resources=$tmp/app/lib/Ringus; fi
  [ $markitdown = no ] || unpack "markitdown-$system.tar.gz" "$resources"

  bin=$HOME/.local/bin
  mkdir -p "$bin"
  rm -f "$bin/ringus"
  if [ $system = macos-arm64 ]; then
    app=$HOME/Applications/Ringus.app
    # The signature contains a list of the files.
    codesign --force --sign - "$tmp/app/Ringus.app"
    mkdir -p "$HOME/Applications"
    rm -rf "$app"
    mv "$tmp/app/Ringus.app" "$app"
    # Not a symbolic link: the app finds markitdown from its own path.
    printf '#!/bin/sh\nexec "%s/Contents/MacOS/ringus" "$@"\n' "$app" > "$bin/ringus"
    chmod 755 "$bin/ringus"
  else
    rm -rf "$HOME/.local/lib/Ringus"
    cp -R "$tmp/app/." "$HOME/.local/"
    sed -i.old "s|^Exec=ringus|Exec=\"$bin/ringus\"|" "$HOME/.local/share/applications/Ringus.desktop"
    rm "$HOME/.local/share/applications/Ringus.desktop.old"
    if ldd "$bin/ringus" 2> /dev/null | grep "not found"; then
      echo "Install the missing libraries. Example for Debian and Ubuntu: sudo apt install libwebkit2gtk-4.1-0"
    fi
  fi
  echo "Ringus is installed. Command: $bin/ringus"
  case ":$PATH:" in *":$bin:"*) ;; *) echo "To use the command \"ringus\", add $bin to your PATH." ;; esac
}

main "$@"
