# JsonLens

A fast, native GNOME JSON viewer, formatter, and inspector built with **Rust**, **GTK4**, **Libadwaita**, and **GtkSourceView 5**.

- **App ID:** `me.yashgaurkar.JsonLens`
- **Version:** `1.0.0`
- **License:** GPL-3.0-or-later

## Features

- **Lazy Tree View:** Smoothly explores large and deeply nested JSON documents using `GtkTreeListModel` + `GtkListView`, materializing children only on expand.
- **Syntax-Highlighted Raw View:** Powered by GtkSourceView 5 with line numbers, auto-indent, and automatic `Adwaita` / `Adwaita-dark` theme syncing.
- **Off-Thread Validation & Jump to Error:** Parses off the main thread (`gio::spawn_blocking`) and reveals an `AdwBanner` with exact `line:column` error jumping.
- **Search & Live JSONPath Filtering:** Regex/case-sensitive search (`Ctrl+F`) plus a collapsible bottom JSONPath query bar (`Ctrl+L`) supporting dot/bracket access, negative indices, slices, wildcards, recursive descent (`..`), and filter predicates (`[?@.price < 30 && @.active == true]`).
- **Multi-Tab Workflow:** `AdwTabView` with auto-hiding `AdwTabBar` (`Ctrl+T`, `Ctrl+W`) and a subtle bottom status bar reporting validity, file size, node/key counts, and parse duration.
- **Zero-Friction Input:** Open file dialog, drag-and-drop, smart clipboard paste (`Ctrl+V`), CLI file arguments, and stdin piping (`curl ... | jsonlens`).
- **Context Menu Copy Actions:** Right-click any tree node to copy Key, Value (raw JSON), or JSONPath, or expand/collapse subtrees.

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl+O` | Open JSON file |
| `Ctrl+T` | New tab |
| `Ctrl+W` | Close current tab |
| `Ctrl+V` | Paste JSON from clipboard (when not typing) |
| `Ctrl+1` / `Ctrl+2` | Switch to Tree / Raw view |
| `Ctrl+F` | Toggle search bar |
| `Ctrl+L` | Toggle JSONPath query bar |
| `Ctrl+Shift+F` | Format / pretty-print JSON |
| `Ctrl+Shift+M` | Minify JSON |
| `Ctrl+?` | Show Keyboard Shortcuts dialog |
| `Ctrl+Q` | Quit application |

## Build & Test

### Meson + Cargo

```bash
meson setup build --buildtype=release
meson compile -C build
meson test -C build
```

### Core Library Tests & Benchmarks

```bash
cargo test -p jsonlens-core --release -- --nocapture
```

### Flatpak

```bash
flatpak-builder --user --install --force-clean build-dir build-aux/me.yashgaurkar.JsonLens.json
flatpak run me.yashgaurkar.JsonLens
```
