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

finish() { # If the installation is not complete, restore the old app and its programs.
  if [ -e "$tmp/old" ]; then
    { rm -rf "$target" && mv "$tmp/old" "$target"; } || return
    for file in "$tmp/programs/"*; do [ ! -e "$file" ] || mv -f "$file" "$bin/" || return; done
  fi
  rm -rf "$tmp"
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
    "Darwin arm64") system=macos-arm64 target=$HOME/Applications/Ringus.app ;;
    "Linux x86_64") system=linux-x64 target=$HOME/.local/lib/Ringus ;;
    *) echo "There is no Ringus for this system." >&2; exit 1 ;;
  esac
  # stdin can be this script, so read the answer from the terminal.
  if [ $markitdown = ask ] && [ -t 1 ]; then
    printf 'Install markitdown (PDF, Word, Excel and PowerPoint to Markdown, 139 MB)? [Y/n] '
    read -r answer < /dev/tty || answer=
    case "$answer" in [nN]*) markitdown=no ;; esac
  fi

  bin=$HOME/.local/bin
  mkdir -p "$bin" "${target%/*}"
  # On the same disk as the app, so that the last step is only a move.
  tmp=$(mktemp -d "${target%/*}/.ringus.XXXXXX")
  trap finish EXIT
  trap 'exit 1' HUP INT TERM
  get SHA256SUMS
  unpack "ringus-$system.tar.gz" "$tmp/app"
  if [ $system = macos-arm64 ]; then new=$tmp/app/Ringus.app resources=$new/Contents/Resources; else new=$tmp/app/lib/Ringus resources=$new; fi
  [ $markitdown = no ] || unpack "markitdown-$system.tar.gz" "$resources"

  if [ $system = macos-arm64 ]; then
    # The signature contains a list of the files.
    codesign --force --sign - "$new"
    # Not a symbolic link: the app finds markitdown from its own path.
    mkdir "$tmp/app/bin"
    printf '#!/bin/sh\nexec "%s/Contents/MacOS/ringus" "$@"\n' "$target" > "$tmp/app/bin/ringus"
    chmod 755 "$tmp/app/bin/ringus"
  else
    sed -i.old "s|^Exec=ringus|Exec=\"$bin/ringus\"|" "$tmp/app/share/applications/Ringus.desktop"
    rm "$tmp/app/share/applications/Ringus.desktop.old"
    cp -R "$tmp/app/share" "$HOME/.local/"
  fi
  mkdir "$tmp/programs"
  for file in "$tmp/app/bin/"*; do
    if [ -e "$bin/${file##*/}" ]; then cp -p "$bin/${file##*/}" "$tmp/programs/"; fi
  done
  if [ -e "$target" ]; then mv "$target" "$tmp/old"; fi
  mv "$new" "$target"
  mv -f "$tmp/app/bin/"* "$bin/"
  if [ -e "$tmp/old" ]; then mv "$tmp/old" "$tmp/replaced"; fi
  if [ $system = linux-x64 ] && ldd "$bin/ringus" 2> /dev/null | grep "not found"; then
    echo "Install the missing libraries. Example for Debian and Ubuntu: sudo apt install libwebkit2gtk-4.1-0"
  fi
  echo "Ringus is installed. Command: $bin/ringus"
  case ":$PATH:" in *":$bin:"*) ;; *) echo "To use the command \"ringus\", add $bin to your PATH." ;; esac
}

main "$@"
