# JsonLens — Native GNOME JSON Viewer & Inspector
**Roadmap & Architecture Specification (`v0.1.0` → `v1.0.0`)**

- **Application Name:** `JsonLens`
- **App ID:** `me.yashgaurkar.JsonLens`
- **Binary Name:** `jsonlens`
- **Target Platform:** Linux / GNOME Desktop (Fedora / Arch / Ubuntu / Flatpak)
- **Tech Stack:** Rust, GTK4, Libadwaita, GtkSourceView 5, Meson, Cargo
- **Design Language:** Modern GNOME Human Interface Guidelines (HIG)

---

## 1. Vision & Design Principles

`JsonLens` is a fast, native GNOME application for viewing, validating, formatting, and exploring JSON documents. It prioritizes:
- **Zero-lag responsiveness:** Off-thread parsing and lazy tree materialization so multi-megabyte JSON files never freeze the UI.
- **Native GNOME aesthetics:** Built with Libadwaita (`adw`) components, automatic light/dark theme switching, semantic colors, keyboard-first shortcuts, and clean empty states.
- **Strict separation of concerns:** Pure Rust parsing, indexing, formatting, and querying live in `jsonlens-core` with zero GTK dependencies.
- **Developer ergonomics:** Instant `Ctrl+F` search, exact `line:column` error jumping, stdin piping (`curl ... | jsonlens`), drag-and-drop, and one-click JSONPath copying.

---

## 2. Technology Stack & Crate Dependencies

Keep `gtk-rs` bindings strictly version-synced inside the workspace `Cargo.toml`.

| Crate | Purpose | Notes |
| :--- | :--- | :--- |
| `gtk4` (`0.11.x`) | Core UI toolkit | Use `ListView` + `TreeListModel` (avoid deprecated `TreeView`). |
| `libadwaita` (`0.9.x`, aliased as `adw`) | Modern GNOME widgets | `ApplicationWindow`, `HeaderBar`, `ViewSwitcher`, `Banner`, `StatusPage`, `AboutDialog`, `TabView`. |
| `sourceview5` (`0.11.x`) | Raw/formatted JSON editor | Built-in JSON syntax highlighting, line numbers, regex search via `SearchContext`. |
| `serde_json` | Parsing, formatting, minifying | Enable `preserve_order` feature (uses `indexmap` to preserve original key order). |
| `serde_json_path` (or `jaq` / `jmespath`) | Query / filtering engine | Powers the JSONPath query bar in `v0.4.0`. |
| `anyhow` / `thiserror` | Structured error handling | Typed parse errors with exact `line` and `column` spans. |
| `gio` (via `gtk4::gio`) | Async & background work | `gio::spawn_blocking` for off-thread JSON parsing. |

---

## 3. Workspace & Repository Layout

```text
jsonlens/
├── Cargo.toml                  # Workspace manifest
├── meson.build                 # GNOME / Flatpak Meson build entry
├── data/
│   ├── me.yashgaurkar.JsonLens.desktop.in
│   ├── me.yashgaurkar.JsonLens.metainfo.xml.in
│   └── icons/
│       └── hicolor/scalable/apps/me.yashgaurkar.JsonLens.svg
├── crates/
│   ├── jsonlens-core/          # Pure Rust library (no GTK deps)
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── parser.rs       # Parse, validate, error line:col extraction
│   │       ├── format.rs       # Pretty-print & minify (preserve_order)
│   │       ├── tree.rs         # Lazy tree node indexing & JSONPath builder
│   │       └── query.rs        # JSONPath / filter evaluation
│   └── jsonlens-ui/            # GTK4 + Libadwaita binary crate
│       ├── Cargo.toml
│       └── src/
│           ├── main.rs         # CLI args, stdin detection, adw::Application
│           ├── app.rs          # Actions, shortcuts, theme tracking
│           ├── window.rs       # adw::ApplicationWindow & layout orchestration
│           ├── raw_view.rs     # sourceview5::View, SearchBar, error banner
│           ├── tree_view.rs    # gtk::ListView + TreeListModel + JsonNodeObject
│           └── style.css       # Subtle semantic colors for JSON types
└── build-aux/
    └── me.yashgaurkar.JsonLens.json  # Flatpak manifest
```

---

## 4. Architecture Overview

### UI Composition
- **Window:** `adw::ApplicationWindow`
- **Header Bar:** `adw::HeaderBar` containing:
  - Left: Open File button (`Ctrl+O`), Paste button (or dropdown)
  - Center: `adw::ViewSwitcher` toggling between **Tree** and **Raw** modes (`adw::ViewStack`)
  - Right: Format (`Ctrl+Shift+F`), Minify, Search toggle (`Ctrl+F`), Primary Menu (`adw::AboutDialog`, Shortcuts, Preferences)
- **Empty State:** `adw::StatusPage` with icon, brief description, **Open File**, and **Paste from Clipboard** buttons (plus drag-and-drop overlay).
- **Error Banner:** `adw::Banner` revealed when JSON is invalid, showing exact `line:column` error and a **"Jump to error"** action that moves the cursor in `sourceview5::Buffer`.
- **Status Pill / Footer (v0.4.0):** Shows file size, total key/node count, and empirical parse duration (ms).

### Theme Syncing
Bind `sourceview5::StyleSchemeManager` to `adw::StyleManager::default().connect_dark_notify(...)`:
- Dark mode → `Adwaita-dark`
- Light mode → `Adwaita`

### Lazy Tree View Strategy
To handle multi-megabyte JSON files smoothly:
1. Wrap nodes in a custom GObject subclass `JsonNodeObject` storing: `key`, `value_preview`, `value_type` (`Object`, `Array`, `String`, `Number`, `Bool`, `Null`), `child_count`, and `json_path`.
2. Pass a `gio::ListStore` root into `gtk::TreeListModel::new(..., false, false, create_func)` (`autoexpand = false`).
3. Materialize child `gio::ListStore` instances **only when a user expands a node**.
4. Render rows using `gtk::TreeExpander` + monospace labels styled with Adwaita classes (`.dim-label` for counts/brackets, custom CSS classes for strings/numbers/booleans/null).

---

## 5. Phased Development Roadmap (`v0.1.0` → `v1.0.0`)

### Phase 1 — `v0.1.0`: Foundation & Raw Viewer
**Goal:** A clean, working native GNOME window that opens and displays formatted JSON.
- [x] Initialize Cargo workspace (`jsonlens-core` + `jsonlens-ui`) and Meson build scaffold.
- [x] Implement `adw::Application` and `adw::ApplicationWindow` with `adw::HeaderBar`.
- [x] Implement `adw::StatusPage` empty state with **Open File** (`gtk::FileDialog`) and Drag-and-Drop support.
- [x] Embed `sourceview5::View` + `sourceview5::Buffer` with JSON syntax highlighting, line numbers, and monospace font.
- [x] Hook up automatic `Adwaita` / `Adwaita-dark` style scheme switching.
- [x] Implement `format_pretty()` and `format_minified()` in `jsonlens-core` using `serde_json` (`preserve_order`).
- [x] Wire **Format** and **Minify** header bar/menu actions.

**Definition of Done:** Can open a `.json` file, view it syntax-highlighted, switch system dark/light theme seamlessly, and format/minify it.

---

### Phase 2 — `v0.2.0`: Validation, Search & Developer Input
**Goal:** Non-blocking parsing, instant search, and zero-friction data input.
- [x] Move JSON parsing off the main thread using `gio::spawn_blocking`.
- [x] Build structured error reporting in `jsonlens-core` returning exact `line:column` and message.
- [x] Add `adw::Banner` with **"Jump to error"** button that focuses and scrolls `sourceview5::Buffer` to the error span.
- [x] Add `adw::SearchBar` (`Ctrl+F`) backed by `sourceview5::SearchContext` with case-sensitive and regex toggles.
- [x] Support **Paste from Clipboard** (`Ctrl+V` when not focused in an editable field).
- [x] Support **Stdin piping** (`jsonlens -` or `cat data.json | jsonlens`) and CLI file path arguments.

**Definition of Done:** Invalid JSON clearly reports the error location and jumps right to it; large files do not freeze the UI; users can pipe `curl` output directly into `jsonlens`.

---

### Phase 3 — `v0.3.0`: Lazy Tree View
**Goal:** Fast, collapsible tree exploration for deeply nested and large JSON documents.
- [ ] Implement `JsonNodeObject` GObject subclass in `crates/jsonlens-ui/src/tree_view.rs`.
- [ ] Implement lazy `gtk::TreeListModel` + `gtk::ListView` row factory with `gtk::TreeExpander`.
- [ ] Add `adw::ViewSwitcher` in `adw::HeaderBar` to toggle between **Tree** and **Raw** views.
- [ ] Add subtle, theme-aware CSS classes (`style.css`) for JSON types (`String`, `Number`, `Bool`, `Null`, keys, dim child counts).
- [ ] Add right-click / popover context actions on tree rows:
  - Copy Key
  - Copy Value (raw JSON)
  - Copy JSONPath (e.g., `$.data.items[0].id`)
  - Expand / Collapse Subtree
- [ ] Synchronize edits/reformats between Raw View and Tree View cleanly.

**Definition of Done:** Can switch seamlessly between Raw and Tree views, expand/collapse nodes lazily with smooth scrolling, and copy JSONPaths in one click.

---

### Phase 4 — `v0.4.0`: Filtering, Multi-Tab & Performance
**Goal:** Power-user workflows and rock-solid performance metrics.
- [ ] Implement JSONPath query evaluation in `jsonlens-core::query`.
- [ ] Add a collapsible query bar / drawer (using `adw::OverlaySplitView` or bottom revealer) to filter the active JSON document live.
- [ ] Add multi-document support using `adw::TabView` + `adw::TabBar` (`Ctrl+T`, `Ctrl+W`).
- [ ] Add a subtle bottom status bar displaying:
  - File size (human-readable bytes/KB/MB)
  - Total node/key count
  - Parse duration (`std::time::Instant`)
- [ ] Write unit tests in `jsonlens-core` covering valid JSON, malformed JSON error spans, key-order preservation, and JSONPath queries.
- [ ] Add benchmarks/tests against large and deeply nested JSON fixtures.

**Definition of Done:** Users can open multiple JSON files in tabs, run live JSONPath queries, and inspect parse/size stats with full unit test coverage in `jsonlens-core`.

---

### Phase 5 — `v1.0.0`: Polish, Packaging & Release
**Goal:** Production-ready native GNOME release suitable for daily use and distribution.
- [ ] Complete `.desktop` entry registering MIME types: `application/json`, `application/ld+json`, `text/json`.
- [ ] Add `adw::AboutDialog` with version, credits, license, and issue tracker links.
- [ ] Add Keyboard Shortcuts window (`Ctrl+?`) documenting all shortcuts.
- [ ] Create AppStream metainfo XML (`me.yashgaurkar.JsonLens.metainfo.xml`) with screenshots and release notes.
- [ ] Design clean full-color SVG app icon and symbolic icon.
- [ ] Finalize Flatpak manifest (`build-aux/me.yashgaurkar.JsonLens.json`) and verify clean sandboxed build.
- [ ] Tag `v1.0.0` release and verify startup, theme switching, memory footprint, and Nautilus "Open With..." integration.

---

## 6. Keyboard Shortcuts Plan

| Shortcut | Action |
| :--- | :--- |
| `Ctrl+O` | Open JSON file |
| `Ctrl+T` | New tab |
| `Ctrl+W` | Close current tab |
| `Ctrl+V` | Paste JSON from clipboard (when not typing) |
| `Ctrl+F` | Toggle search bar |
| `Ctrl+Shift+F` | Format / Pretty-print JSON |
| `Ctrl+Shift+M` | Minify JSON |
| `Ctrl+1` / `Ctrl+2` | Switch to Tree / Raw view |
| `Ctrl+?` | Show Keyboard Shortcuts window |
| `Ctrl+Q` | Quit application |