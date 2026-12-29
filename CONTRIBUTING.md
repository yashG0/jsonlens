# Contributing to JsonLens

Thank you for your interest in contributing to **JsonLens**!

## Development Setup

### Prerequisites

- Rust & Cargo (edition 2021)
- Meson & Ninja
- GTK `>= 4.16`, Libadwaita `>= 1.6`, GtkSourceView `>= 5.12`

### Build, Run & Test

```bash
# Configure and build (local user install)
meson setup build --prefix="$HOME/.local" --buildtype=release
meson compile -C build
meson install -C build

# Run metadata validation tests
meson test -C build --print-errorlogs

# Check core library formatting, lints, and tests
cargo fmt --check -p jsonlens-core
cargo clippy -p jsonlens-core --all-targets -- -D warnings
cargo test -p jsonlens-core
```

## Architecture Guidelines

- Keep all pure JSON logic (parsing, formatting, tree indexing, JSONPath queries) inside `crates/jsonlens-core` with **zero GTK dependencies**.
- Keep all GTK4 / Libadwaita calls on the main thread; run parsing, formatting, and queries on `gio::spawn_blocking`.
- Follow the [GNOME Human Interface Guidelines](https://developer.gnome.org/hig/) and verify changes in both Light and Dark Adwaita themes.

## Commit Convention

Commits follow **emoji + Conventional Commits**:

| Prefix | Usage |
| :--- | :--- |
| `✨ feat:` | New feature |
| `🐛 fix:` | Bug fix |
| `🎨 style:` | UI/UX polish or formatting |
| `♻️ refactor:` | Code restructuring without behavior change |
| `⚡ perf:` | Performance improvement |
| `✅ test:` | Tests or benchmarks |
| `📝 docs:` | Documentation |
| `👷 ci:` | CI/CD workflow changes |
| `🧹 chore:` | Maintenance, build, or repo hygiene |
| `📦 build:` | Packaging, Flatpak, or release metadata |

## Pull Request Checklist

- [ ] `cargo fmt --check -p jsonlens-core` passes
- [ ] `cargo clippy -p jsonlens-core --all-targets -- -D warnings` passes
- [ ] `cargo test -p jsonlens-core` passes
- [ ] `meson compile -C build` builds with zero new warnings
- [ ] `meson test -C build` passes
