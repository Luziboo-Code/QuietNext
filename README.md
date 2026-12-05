<h1 align="center">QuietNext</h1>

<p align="center">
  <b>Local-first, native notes, structured data and visual thinking.</b><br>
  A Rust + GPUI workspace where rich-text documents, Markdown, data tables, whiteboards, calendars and reminders all live on your own computer.
</p>

<p align="center">
  English · <a href="README.zh-CN.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a>
</p>

<p align="center">
  <a href="https://github.com/Luziboo-Code/QuietNext/releases/latest"><img src="https://img.shields.io/github/v/release/Luziboo-Code/QuietNext?label=release&color=2f6feb" alt="Latest release"></a>
  <a href="https://github.com/Luziboo-Code/QuietNext/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Luziboo-Code/QuietNext/ci.yml?branch=main&label=CI" alt="CI"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey" alt="Platforms">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="Rust and GPUI">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Luziboo-Code/QuietNext?color=green" alt="MIT license"></a>
</p>

<p align="center">
  <a href="https://github.com/Luziboo-Code/QuietNext/releases/latest"><b>Download</b></a> ·
  <a href="#features">Features</a> ·
  <a href="#getting-started">Getting started</a> ·
  <a href="#development">Development</a> ·
  <a href="docs/ARCHITECTURE.md">Architecture</a>
</p>

---

## Overview

QuietNext is a local-first note app drawn natively with **Rust + GPUI**. Rich-text documents, Markdown, data tables, whiteboards, a calendar and reminders share one workspace, and everything is stored on your own computer.

There is no account, no network access by default, and no Electron or WebView. Every folder in the sidebar is a real folder on disk, and every document is a file you can back up and sync. Stop using QuietNext and your data stays exactly as it was.

## Features

### Writing and documents

- Rich-text and Markdown documents side by side: headings, lists, to-dos, quotes, callouts, columns, tables, code blocks, LaTeX equations, images, attachments and covers.
- Markdown shortcuts and a `/` insert menu.
- Text colors, background colors, automatic heading numbering with a configurable start.
- Comments: select text, add a comment, then edit, manage or bulk-delete them in the right-hand panel.
- AI assistant: the AI button at the top right opens a chat panel for drafting, polishing and rewriting. It can quote the open document and the selected text, load `SKILL.md` skills, and insert an answer at the caret. The endpoint, model and key are set in Settings › AI configuration (with a one-click connection test); the key stays on this computer.
- Daily: the **Daily** button on the home toolbar shows a single screen of content. The daily sentence is drawn from the lines kept in Settings › Daily (or, when none are kept, from the documents checked under Random); the daily note opens one of those documents and shows its longest paragraph. Both the kind and the sentences are set in Settings › Daily.
- Find and replace in a document, full-text search, split view, templates, version history and a trash.
- Double-click a file card to open it in the system's default app; paste a file path to choose between plain text and an imported file.
- Paste a URL to choose between plain text and a bookmark; bookmark cards fetch the page title and description.

### Data tables

- Table, board, gallery and timeline views.
- Custom properties and field types, with filtering, grouping, sorting, stats and row colors.
- Boards group rows by a select or person field; galleries and timelines open a record's detail.
- Data lives in a separate `.sqlite` file and imports and exports CSV.

### Whiteboards

- A built-in Excalidraw-based board: shapes, arrows, freehand drawing, text, sticky notes, frames and images.
- Use it as a block inside a page, or keep it as a standalone `.excalidraw` file.
- Zoom, drag and large scenes are supported.

### Organizing and syncing

- Real folders with nesting; pin, favorite, move and batch-manage documents.
- Sync over WebDAV or S3-compatible object storage: upload, download and two-way sync on demand.
- Optional automatic two-way sync every five minutes. Conflicts can keep both copies, prefer this computer, prefer the cloud, or let the newer one win; the local file is backed up before it is replaced.
- **Overwrite cloud** uploads this whole library over the cloud's copy, and **Overwrite this computer** pulls the cloud's copy down over this one. Both ask first.
- Duplicate detection: Settings › Documents › Duplicate documents finds documents with the same title and text, keeps the oldest of each group and moves the rest to the Trash.
- Document and folder encryption: right-click › Encrypt in My documents, enter a password and the content is sealed with AES-256-GCM; enter it again to expand or open, and it can be restored to its place afterwards. A shared password can be set in Settings › General and used by default, with a separate one per item when needed.
- Random document: pick documents or folders in Settings, then open one at random with `Ctrl+Alt+R`.
- Calendar events and date reminders; reminders appear as a popup at the top right of the window.
- A multilingual interface, bundled themes and custom themes.

## Download

Latest release and installers:

**https://github.com/Luziboo-Code/QuietNext/releases/latest**

| Platform | Package | Requirements |
|---|---|---|
| Windows x64 | `QuietNext-<version>-windows-x64-setup.exe` | Windows 10 1809 or later |
| macOS | Build from source | macOS 13 or later |
| Linux | Build from source | A modern x86_64 desktop |

### Installing on Windows

Run the installer; no administrator rights are needed. It installs into your user folder and adds a Start menu shortcut, and uninstalling never deletes your library.

If SmartScreen appears on first launch, choose **More info → Run anyway**.

## Data and privacy

- The library lives in `Documents/QuietNext` by default and can be changed on first launch.
- Metadata, version history and sync settings live in the library's `.quiet/` folder.
- The app has no telemetry and never uploads your documents.
- Network access happens only when you use sync, remote images, bookmark fetching or update checks.
- WebDAV and S3 credentials are stored in local configuration only.

## Getting started

### Use a release build

Download the Windows installer from [Releases](https://github.com/Luziboo-Code/QuietNext/releases/latest) and run it. The first launch asks for the language, the library location and your shortcuts.

### Run from source

You need a stable Rust toolchain; on Windows also Visual Studio Build Tools and the Windows SDK.

```sh
git clone https://github.com/Luziboo-Code/QuietNext.git
cd QuietNext
cargo build --release --bin QuietNext
```

To build the Windows installer:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/package-windows.ps1
```

The output goes to `dist/`.

## Development

```sh
scripts/check.sh
cargo test --bin QuietNext
cargo clippy --all-targets -- -D warnings
```

Project layout:

```text
crates/core/   Document engine (model, DocxXML, editing core, Markdown, library, data tables)
src/           GPUI interface, editor, data tables, whiteboards, calendar, sync and settings
packaging/     Windows, macOS and Linux packaging scripts
docs/          Architecture, format, theme and design documents
```

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and [CONTRIBUTING.md](CONTRIBUTING.md) for more.

## License

The code is released under the [MIT](LICENSE) license. Third-party code, fonts and icons are listed in [THIRD_PARTY.md](THIRD_PARTY.md).

Some icons and brand assets are outside the MIT license. If you redistribute the app or build on it, read [THIRD_PARTY.md](THIRD_PARTY.md) and replace the restricted icons and the brand name.

---

<p align="center">
  <sub>QuietNext · local-first notes, structured data and visual thinking.</sub>
</p>
