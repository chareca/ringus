<p align="center">
  <img src="public/icon.svg" width="144" alt="Ringus icon">
</p>

<h1 align="center">Ringus by RONUS</h1>

<p align="center">PDF tools with a ring of fire. The files stay on your computer.</p>

<p align="center">
  <img src="https://img.shields.io/badge/macOS%20%7C%20Windows%20%7C%20Linux-7E1F18" alt="macOS, Windows and Linux">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-FFC65C" alt="License: GPL-3.0"></a>
  <a href="https://github.com/chareca/ringus/actions/workflows/ci.yml"><img src="https://github.com/chareca/ringus/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
</p>

## What it does

Drop files on Ringus. It detects them and shows the tools that fit:

- **Organize**: merge, split, remove, extract, arrange and rotate pages
- **Optimize**: compress, repair
- **Convert**: images to PDF, PDF to images, PDF and Office files to Markdown
- **Security**: protect, unlock

Ringus lives in the menu bar. Click the icon to open a small window, and drop files on it. Click the icon again to close the window. Right-click the icon to open the app.

The other tools come in the next versions: edit, sign, redact, OCR, Office to PDF and AI.

## Install

There is no release yet. After the first release, these commands install Ringus without administrator permissions.

macOS (Apple silicon) and Linux (x64):

```
curl -fsSL https://github.com/chareca/ringus/releases/latest/download/install.sh | sh
```

Windows (PowerShell):

```
irm https://github.com/chareca/ringus/releases/latest/download/install.ps1 | iex
```

The script asks if you want markitdown, which converts files to Markdown (139 MB). To select without a question, add an option:

```
curl -fsSL https://github.com/chareca/ringus/releases/latest/download/install.sh | sh -s -- --without markitdown
& ([scriptblock]::Create((irm https://github.com/chareca/ringus/releases/latest/download/install.ps1))) -Without markitdown
```

`--all` (Windows: `-All`) installs all the components.

The app has no Apple or Windows signature yet. If the system blocks it the first time:

- **macOS**: after the message, open System Settings > Privacy & Security and click **Open Anyway** ([Apple help](https://support.apple.com/en-us/102445)).
- **Windows**: in the message "Windows protected your PC", click **More info**, then **Run anyway** ([Microsoft help](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation)).

## Command line

Each tool is also a command:

```
ringus merge a.pdf b.pdf
ringus compress report.pdf --level high
ringus to_markdown contract.docx
ringus --help
```

## Development

You need Rust (`rust-toolchain.toml`), Node.js (`.nvmrc`), pnpm and the [requirements of Tauri](https://v2.tauri.app/start/prerequisites/). The first build of MuPDF is slow.

```
pnpm install --frozen-lockfile
scripts/tessdata.sh
pnpm dev
cd src-tauri && cargo run
```

`scripts/package.sh` makes the files of a release.

## License

GPL-3.0. Ringus uses [MuPDF](https://mupdf.com) (AGPL-3.0) and [markitdown](https://github.com/microsoft/markitdown) (MIT). See [THIRD-PARTY.md](THIRD-PARTY.md).
