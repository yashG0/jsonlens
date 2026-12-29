# Changelog

All notable changes to **JsonLens** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.3.0] - 2026-12-29

### Added
- **Large-File Read-Only Mode (`> 1 MiB` or line `> 100 KB`)**: Skips `GtkTextBuffer::set_text()` completely, retains the original bytes as `Arc<str>`, shows an `AdwSpinner` while parsing off-thread, and opens straight into **Tree View**. Raw View shows `"File too large to edit"` with **Copy** and **Save As…** buttons; **Format**, **Minify**, and **Jump** are disabled while **Save As…**, **Copy**, **Query**, **Search**, and **Reload** operate on the retained source text (`10 MB` single-line stall: `3,432.8 ms` → `19.4 ms`, `46 MB` opens cleanly with zero buffer copy)
- **Tree Search** (`Ctrl+F`): Keys / Values scope toggle buttons, result-limit tooltip (`10,000` matches cap), and edge-case tests for empty, deep, duplicate-key, and Unicode inputs
- **Jump Between Views** (`Ctrl+G`): **Show in Raw** (Tree context menu & menu) and **Show in Tree** backed by a lazy, iterative flat-arena `SpanIndex` (`jsonlens-core::spans`) with UTF-8 BOM, escape, surrogate-pair, Unicode, and duplicate-key last-write-wins accuracy; disabled while invalid or stale
- **JSON Lines (`.jsonl`, `.ndjson`)**: `jsonlens-core::jsonl` per-line parser keeping exact physical line numbers and isolating bad lines without hiding valid records; opens in **read-only safe mode** (Format, Minify, and Save As disabled so lines are never silently rewritten as a JSON array); MIME types `application/x-ndjson` and `application/jsonl` added to `.desktop`
- **JSONPath Query History**: GSettings-backed popover (`enable-query-history`, `query-history`) storing the last 20 successful query strings only (never document contents or results), with an explicit privacy note, opt-out switch, and **Clear History** button
- **About Dialog**: Added **What's New** release notes section, developer/designer credits, links (Source Code, Changelog, Documentation), and **Built With** acknowledgements

### Fixed
- Eliminated the `~2,001 ms` `GtkSourceView 5` main-thread stall on huge/minified JSON lines by detaching the syntax language (`set_language(None)`) when highlighting is paused (`1 MB` stall: `2,001.0 ms` → `< 2 ms`)
- Removed redundant `begin_user_action()` / `end_user_action()` wrapper around `sourceview5::Buffer::set_text` to silence `Gtk-WARNING`
- Formatting or minifying a valid document now marks the tab modified while keeping `last_parsed_revision` in sync

## [1.2.0] - 2026-12-29

### Added
- Updated app and symbolic SVG icons
- Unsaved-changes confirmation dialogs (`Cancel` / `Discard` / `Save`) for tab close, window close, `Ctrl+Q`, and Reload
- Revision tracking so edits made during an async save remain marked modified
- Pure, unit-tested `close_guard` decision logic module
- Cancellable lazy Tree View search (`Ctrl+F` stays inside Tree View, supports keys/values, case-sensitive, regex, match cap, and expands only the matched path's ancestors)
- `format_pretty_with_value()` / `format_minified_with_value()` to avoid duplicate re-parsing after formatting
- Automatic syntax-highlighting pause for files `> 1 MB` or lines `> 100 KB`, dynamic validation debounce, and off-thread UTF-8 decoding

### Changed
- Contextual header bar on the empty state (hides Paste, Search, Query, Format/Minify, and Tree/Raw switcher until a document is loaded)
- Auto-hiding `AdwTabBar` on fresh single-tab launch; slides in when opening a second tab or loading a document
- Hidden bottom status bar on empty tabs
- Refined empty-state `AdwStatusPage` with `96px` icon, concise subtitle, and **Open File…** / **Paste JSON** `.pill` buttons
- Breadcrumb bar now hides when nothing or only the root `$` node is selected
- Modernized `README.md` with logo, badges, CLI usage, and architecture overview
- Full workspace formatting (`cargo fmt`) and zero-warning `clippy` compliance

### Fixed
- Collapsed query `GtkRevealer` no longer inherits `vexpand` from its child drawer
- Ignore leading UTF-8 BOM (`\u{FEFF}`) when parsing, validating, and formatting JSON files
- `AdwBreakpoint` no longer conflicts with contextual `Format | Minify` visibility
- Single main category (`Development;`) in `.desktop` entry to avoid duplicate menu items

## [1.1.0] - 2026-12-21

### Added
- Interactive breadcrumb strip above the Tree View
- **Save As…** (`Ctrl+Shift+S`), **Reload from Disk** (`Ctrl+R`), and **Copy Full Document** actions
- Modified-tab dot indicator (`• `) for unsaved edits
- Responsive `AdwBreakpoint` for narrow/half-screen tiled windows (`max-width: 640sp`)
- Right-margin guide at column `100` in Raw View

### Changed
- Flush `AdwTabBar` under `AdwHeaderBar` and refined header bar grouping
- Theme-aware Light/Dark Adwaita semantic JSON color tokens and neutral Tree View root row (`autoselect = false`)
- Flat hairline status strip with `tabular-nums`
- Replaced non-standard `funnel-symbolic` icon with standard Adwaita `find-location-symbolic`

## [1.0.0] - 2026-12-21

### Added
- Custom full-color SVG and symbolic app icons
- Complete `.desktop` MIME type registration (`application/json`, `application/ld+json`, `text/json`)
- AppStream metainfo with branding colors and release notes
- Enriched `AdwAboutDialog` and `AdwShortcutsDialog`
- Finalized Flatpak manifest (`build-aux/me.yashgaurkar.JsonLens.json`) targeting GNOME Runtime `51`

## [0.4.0] - 2026-12-21

### Added
- Zero-dependency JSONPath query engine (`jsonlens-core::query`)
- Collapsible bottom JSONPath query drawer (`Ctrl+L`) with live evaluation, copy result, and open-in-new-tab
- Multi-tab support with `AdwTabView` and `AdwTabBar` (`Ctrl+T`, `Ctrl+W`)
- Bottom status bar showing validity, file size, node/key counts, and parse duration
- Large (1.92 MB) and deeply nested (100-level) fixture performance tests

## [0.3.0] - 2026-12-21

### Added
- Lazy `GtkTreeListModel` + `GtkListView` tree explorer with `JsonNodeObject`
- `AdwViewSwitcher` toggling between **Tree** (`Ctrl+1`) and **Raw** (`Ctrl+2`) views
- Right-click row context menu (Copy Key, Copy Value, Copy Path, Expand/Collapse Subtree)
- Single off-thread parse synced between Raw and Tree views

## [0.2.0] - 2026-12-21

### Added
- Off-thread JSON validation via `gio::spawn_blocking`
- `AdwBanner` displaying exact `line:column` errors with **Jump to error**
- Case-sensitive and regex search bar (`Ctrl+F`) backed by `sourceview5::SearchContext`
- Smart clipboard paste (`Ctrl+V`), CLI file arguments, and stdin piping

## [0.1.0] - 2026-12-21

### Added
- Cargo workspace split into `jsonlens-core` and `jsonlens-ui` with Meson build integration
- `AdwStatusPage` empty state with file dialog and drag-and-drop
- Syntax-highlighted GtkSourceView 5 raw JSON editor with automatic `Adwaita` / `Adwaita-dark` theme syncing
- Key-order-preserving pretty-print and minify formatting
