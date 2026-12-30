<div align="center">

<img src="data/icons/hicolor/scalable/apps/me.yashgaurkar.JsonLens.svg" width="112" height="112" alt="JsonLens Logo" />

# JsonLens

**A JSON viewer, formatter, and inspector for Linux.**

Built with **Rust**, **GTK4**, **Libadwaita**, and **GtkSourceView 5**.

[![CI](https://github.com/yashG0/jsonlens/actions/workflows/ci.yml/badge.svg)](https://github.com/yashG0/jsonlens/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/tag/yashG0/jsonlens?label=version&color=3584e4)](https://github.com/yashG0/jsonlens/tags)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](COPYING)
[![Rust](https://img.shields.io/badge/Rust-2021-orange.svg?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![GTK4 / Libadwaita](https://img.shields.io/badge/GTK4-Libadwaita-1f5fb0.svg)](https://libadwaita.org/)

<p>
  <a href="https://jsonlens.yashgaurkar.me/">Website</a> ·
  <a href="https://github.com/yashG0/jsonlens/releases/tag/v1.3.0">Download</a> ·
  <a href="#screenshots">Screenshots</a> ·
  <a href="#features">Features</a> ·
  <a href="#cli--piping">CLI &amp; Piping</a> ·
  <a href="#keyboard-shortcuts">Shortcuts</a> ·
  <a href="#build--install">Build &amp; Install</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#license">License</a>
</p>

</div>

---

## Overview

**JsonLens** (`me.yashgaurkar.JsonLens`) is a lightweight desktop app designed for the GNOME Human Interface Guidelines. It keeps UI chrome quiet until you load a document, parses multi-megabyte JSON off the main thread, and lets you switch effortlessly between a lazy collapsible **Tree View** and a syntax-highlighted **Raw View**.

## Screenshots

| Empty State | Tree View |
| :---: | :---: |
| ![Empty state](data/screenshots/empty.png) | ![Tree View](data/screenshots/tree.png) |

| Raw View | Lazy Tree Search |
| :---: | :---: |
| ![Raw View](data/screenshots/raw.png) | ![Tree View Search](data/screenshots/tree-search.png) |

| JSON Lines (Read-Only) | Large-File Mode (46 MB) |
| :---: | :---: |
| ![JSON Lines read-only mode](data/screenshots/jsonl.png) | ![Large-file read-only fallback](data/screenshots/large-file.png) |

<div align="center">
  <img src="data/screenshots/query.png" width="80%" alt="JSONPath Query Drawer" />
  <br />
  <sub>Live JSONPath Query Drawer with query history popover and filtered tree results</sub>
</div>

## Features

- **Lazy Tree Inspector** — Explores large and deeply nested documents using `GtkTreeListModel` + `GtkListView`, materializing child rows only on expand. Includes an interactive **Breadcrumb Strip** (`$` › `user` › `repos` › `[0]`) and theme-aware semantic colors.
- **Syntax-Highlighted Raw Editor** — Powered by GtkSourceView 5 with line numbers, auto-indent, a subtle right-margin guide at column 100, and automatic `Adwaita` / `Adwaita-dark` scheme syncing.
- **Off-Thread Validation & Error Jumping** — Debounced parsing runs on `gio::spawn_blocking` with no UI freezes. Invalid JSON displays an `AdwBanner` with exact `line:column` coordinates and a one-click **Jump to error** button.
- **Search & Live JSONPath Filtering** — Context-aware search (`Ctrl+F`) works in both **Raw View** (GtkSourceView regex/case-sensitive) and **Tree View** (cancellable off-thread search with **Keys / Values** toggles, regex/case-sensitive, and a documented **10,000-match cap** that lazily expands only matched ancestors), plus a collapsible bottom **JSONPath Query Drawer** (`Ctrl+L`) with **Query History** (last 20 successful queries in GSettings, opt-out switch, Clear action, privacy note — document contents and results are never stored) supporting:
  - Dot and bracket notation (`$.store.books`, `$["special-key"]`)
  - Array indices, negative indices, and slices (`$[0]`, `$[-1]`, `$[0:3]`, `$[::2]`)
  - Wildcards (`$.items[*].name`) and recursive descent (`$..id`)
  - Filter predicates (`$.items[?@.price < 30 && @.active == true]`, existence `[?@.email]`)
  - One-click **Copy Result** or **Open Filtered Result in New Tab**
- **Native Multi-Tab & Adaptive Layout** — `AdwTabView` with an auto-hiding `AdwTabBar`, contextual header bar and status strip (hidden on the empty state), modified-tab dot indicator, and responsive narrow-window breakpoint (`max-width: 640sp`).
- **Context Menu Actions** — Right-click any tree row to **Copy Key**, **Copy Value**, **Copy Path** (JSONPath), or **Expand / Collapse Subtree**.
- **Large-File Mode (`> 1 MiB` or line `> 100 KB`)** — Skips `GtkTextBuffer::set_text()` on open, retains the exact source bytes as `Arc<str>`, shows a loading spinner while parsing off-thread, and opens straight into **Tree View**. Raw View presents a `"File too large to edit"` page with **Copy** and **Save As…** so huge minified files never freeze the window (`Format`, `Minify`, and `Jump` are disabled).
- **Jump Between Views (`Ctrl+G`)** — Right-click any Tree node and choose **Show in Raw** to highlight its exact UTF-8 source span in Raw View, or press `Ctrl+G` in Raw View to reveal the enclosing node in Tree View. Built on a lazy, iterative `SpanIndex` handling UTF-8 BOM, escapes, Unicode, and duplicate keys; automatically disabled while JSON is invalid, stale, or over `1 MiB`.
- **JSON Lines (`.jsonl`, `.ndjson`)** — Parses one record per physical line, keeping exact line numbers and isolating bad lines so valid records stay browsable. Opens in **read-only safe mode** (Format, Minify, and Save As disabled) so files are never silently converted into a JSON array.
- **Developer Ergonomics** — Format / pretty-print (`Ctrl+Shift+F`) and minify (`Ctrl+Shift+M`) while preserving object key order, Save As, Reload from Disk, drag-and-drop, smart clipboard paste (`Ctrl+V`), CLI file arguments, and stdin piping.

## CLI & Piping

```bash
# Open one or more files in tabs
jsonlens config.json
jsonlens first.json second.json

# Pipe JSON directly from stdout
curl -s https://api.github.com/repos/yashG0/jsonlens | jsonlens
cat payload.json | jsonlens -
```

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Open JSON file |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>S</kbd> | Save As… |
| <kbd>Ctrl</kbd>+<kbd>R</kbd> | Reload active file from disk |
| <kbd>Ctrl</kbd>+<kbd>T</kbd> | New tab |
| <kbd>Ctrl</kbd>+<kbd>W</kbd> | Close current tab |
| <kbd>Ctrl</kbd>+<kbd>V</kbd> | Paste JSON from clipboard (when not typing) |
| <kbd>Ctrl</kbd>+<kbd>1</kbd> / <kbd>Ctrl</kbd>+<kbd>2</kbd> | Switch to Tree / Raw view |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | Jump between Tree and Raw view |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> | Toggle search bar (Tree or Raw View) |
| <kbd>Ctrl</kbd>+<kbd>L</kbd> | Toggle JSONPath query drawer |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F</kbd> | Format / pretty-print JSON |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>M</kbd> | Minify JSON |
| <kbd>Ctrl</kbd>+<kbd>?</kbd> | Show Keyboard Shortcuts dialog |
| <kbd>Ctrl</kbd>+<kbd>Q</kbd> | Quit application |

## Build & Install

### Prerequisites

- Rust & Cargo (edition 2021)
- Meson & Ninja
- GTK `>= 4.16`
- Libadwaita `>= 1.6`
- GtkSourceView `>= 5.12`

### Meson + Cargo (Local User Install)

```bash
meson setup build --prefix="$HOME/.local" --buildtype=release
meson compile -C build
meson install -C build
jsonlens
```

> Desktop integration registers MIME types `application/json`, `application/ld+json`, `text/json`, `application/x-ndjson`, and `application/jsonl` so **JsonLens** appears in your launcher and Nautilus **Open With…** menu.

### Flatpak

```bash
flatpak-builder --user --install --force-clean build-dir build-aux/me.yashgaurkar.JsonLens.json
flatpak run me.yashgaurkar.JsonLens
```

### Tests & Benchmarks

```bash
# Meson metadata validation (desktop, GSettings schema, AppStream)
meson test -C build --print-errorlogs

# Core library unit tests & large-fixture benchmarks (release)
cargo test -p jsonlens-core --release -- --nocapture
```

> On a real **10 MB** single-line minified Amazon JSON fixture (454,210 nodes, 432,580 keys), skipping `GtkTextBuffer::set_text()` dropped the longest UI stall from **`3,432.8 ms` → `19.4 ms` (177× faster)**. A **46.42 MB** file (2.1M nodes, 2.0M keys, 100k root items) parses off-thread in **~509 ms** and opens smoothly into Tree View with exact byte-for-byte **Save As…** retention.

## Architecture

Pure Rust JSON logic is isolated from GTK so it stays fast, portable, and independently testable:

```text
jsonlens/
├── Cargo.toml                         # Workspace manifest (v1.3.0)
├── meson.build                        # GNOME / Flatpak Meson entry point
├── build-aux/
│   └── me.yashgaurkar.JsonLens.json   # Flatpak manifest (GNOME Runtime 51)
├── data/
│   ├── icons/                         # Full-color SVG & symbolic icons
│   ├── me.yashgaurkar.JsonLens.desktop.in
│   ├── me.yashgaurkar.JsonLens.gschema.xml
│   ├── me.yashgaurkar.JsonLens.metainfo.xml.in
│   └── me.yashgaurkar.JsonLens.service.in
└── crates/
    ├── jsonlens-core/                 # Pure Rust (zero GTK dependencies)
    │   ├── src/
    │   │   ├── parser.rs              # Key-order-preserving parser, line:col errors & stats
    │   │   ├── format.rs              # Pretty-print & minify
    │   │   ├── tree.rs                # Lazy path resolution, previews & JSONPath builder
    │   │   ├── query.rs               # Zero-dependency JSONPath query engine
    │   │   ├── search.rs              # Cancellable lazy Tree View search engine
    │   │   ├── spans.rs               # Iterative flat-arena UTF-8 source span index
    │   │   └── jsonl.rs               # Per-line JSON Lines (.jsonl/.ndjson) parser
    │   └── tests/performance.rs       # Large & deeply nested fixture benchmarks
    └── jsonlens-ui/                   # GTK4 + Libadwaita + GtkSourceView 5 app
        └── src/
            ├── main.rs                # CLI args, stdin detection & GResource init
            ├── app.rs                 # Actions, shortcuts, CSS & About dialog
            ├── close_guard.rs         # Pure multi-tab unsaved-changes decision logic
            ├── query_history.rs       # GSettings-backed JSONPath history store (last 20)
            ├── window.rs / window.ui  # Contextual HeaderBar, TabBar, breakpoint & status strip
            ├── document_tab.rs        # Per-tab Empty / Tree / Raw stack & JSONPath drawer
            ├── tree_view.rs           # JsonNodeObject, lazy ListView, breadcrumbs & context menu
            ├── raw_view.rs            # GtkSourceView 5 editor, error banner & search bar
            └── style.css              # Light / Dark Adwaita semantic theme tokens
```

## Contributing

Bug reports, feature ideas, and pull requests are welcome! See [CONTRIBUTING.md](CONTRIBUTING.md) for setup, commit conventions, and PR guidelines, and [CHANGELOG.md](CHANGELOG.md) for release history.

Design roadmaps are archived under [`docs/plans/`](docs/plans/).

## License

JsonLens is licensed under the **GNU General Public License v3.0 or later** (`GPL-3.0-or-later`). See [COPYING](COPYING) for details.
