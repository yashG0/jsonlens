# JsonLens `v1.1.0` — Native GNOME UI/UX Polish Plan

* **Application Name:** `JsonLens`
* **App ID:** `me.yashgaurkar.JsonLens`
* **Target Stack:** Rust, GTK4 (`0.11`), Libadwaita (`0.9`), GtkSourceView 5 (`0.11`)
* **Design Target:** Native GNOME 47+ / Libadwaita Human Interface Guidelines (HIG)

---

## 1. Visual Audit of `v1.0.0` (What to Fix)

Based on the current `v1.0.0` screenshots:

* **Tab strip (`yashG0.json` / `Untitled`):** Tabs currently render as floating text/pill buttons inside the content area rather than a flush, native `adw::TabBar` attached directly under the header bar. Inactive tabs lack clear visual boundaries and vertical alignment.
* **Header bar controls:** `Format` / `Minify` are well-grouped, while the left icons (`Open`, `Paste`, `New`) and right icons (`Search`, middle action, `Menu`) feel slightly cramped. The `ViewSwitcher` (`Tree` / `Raw`) is always visible—even on the empty state.
* **Tree View surface:** The root `$ { 33 keys }` bar carries a heavy purple tint, indentation guides are subtle, and there is a large dark empty band below the document rows.
* **Status / footer bar:** `Valid JSON` and `1.3 KB · 34 nodes · 33 keys · 0.04 ms` sit inside a heavy bordered box at the bottom. Libadwaita apps favor a flatter, low-contrast strip paired with an `adw::Banner` when errors occur.
* **Empty state:** The icon and `adw::StatusPage` layout already feel native; minor button hierarchy and drag-and-drop visual feedback will complete it.

---

## 2. Core Layout & Navigation Refactor

### 2.1 `adw::ToolbarView` Hierarchy
Use a single `adw::ToolbarView` as the window's content root so top bars merge seamlessly with Libadwaita's backdrop/shadow handling:

```
adw::ApplicationWindow
└── adw::ToolbarView
    ├── [top] adw::HeaderBar
    ├── [top] adw::TabBar (bound to adw::TabView)
    ├── [content] adw::TabView
    │   └── (per tab) adw::ToolbarView
    │       ├── [top] adw::Banner (error banner, hidden when valid)
    │       ├── [top] adw::SearchBar (Ctrl+F, toggled)
    │       ├── [content] adw::ViewStack (Empty | Tree | Raw)
    │       └── [bottom] Breadcrumb / Status Strip (flat hairline)
    └── [bottom] (optional) adw::ToastOverlay (copy confirmations)
```

### 2.2 Header Bar Polish (`adw::HeaderBar`)
* **Start:**
  * `Open` (`document-open-symbolic`, tooltip `Open File (Ctrl+O)`)
  * `New Tab` (`tab-new-symbolic`, tooltip `New Tab (Ctrl+T)`)
  * `Paste` (`edit-paste-symbolic`, tooltip `Paste JSON from Clipboard (Ctrl+V)`)
* **Center:**
  * `adw::ViewSwitcher` (`Tree` / `Raw`) **hidden** when the active tab is on the Empty State, shown immediately once a document is loaded.
* **End:**
  * Linked box (`.linked`) with `Format` and `Minify`
  * `Search` toggle (`edit-find-symbolic`, `Ctrl+F`)
  * `Primary Menu` (`open-menu-symbolic`) housing secondary actions: Save As, Copy Full Document, Reload from Disk, Keyboard Shortcuts (`Ctrl+?`), and About `JsonLens`.

### 2.3 Native Tabs (`adw::TabView` + `adw::TabBar`)
* Place `adw::TabBar` directly beneath `adw::HeaderBar` inside the top toolbar stack.
* Configure `tab_bar.set_autohide(false)` when you want a permanent `+` tab bar, or `true` for ultra-minimal single-file viewing.
* Enable `expand_tabs = false` or native Adwaita defaults so inactive tabs stay crisp, evenly padded, and properly truncated.
* Support drag-and-drop tab reordering and show a subtle modified dot on edited raw tabs.

---

## 3. Tree View Craft (Native Inspector Feel)

### 3.1 Root Row & Typography
* Replace the heavy purple root banner with a clean, neutral row using Adwaita classes (`.heading`, `.monospace`, `.dim-label` for counts).
* Ensure the `gtk::ScrolledWindow` wraps the `gtk::ListView` with `vexpand = true` so rows fill the viewport cleanly without an unused dark band beneath them.

### 3.2 Theme-Aware Semantic CSS (`style.css`)
Use a single scoped CSS provider that adapts cleanly to both **Adwaita** (light) and **Adwaita-dark**:

* **Keys:** Standard foreground (`@window_fg_color`), medium weight
* **Strings:** Muted teal/green (`#2ec27e` dark / `#1b8553` light)
* **Numbers:** Soft violet/blue (`#9141ac` dark / `#613583` light)
* **Booleans:** Soft amber (`#e5a50a` dark / `#9a6a00` light)
* **Null / Empty Counts:** `.dim-label` (italic for `null`)
* **Row Hover:** Subtle `alpha(@window_fg_color, 0.05)` highlight with rounded corners (`border-radius: 6px`).

### 3.3 Row Interaction & Breadcrumbs
* Add a compact **Breadcrumb Strip** above or below the tree (`$` → `user` → `repos` → `[0]`) using flat buttons so users never lose context in deeply nested JSON/XML/YAML.
* Add right-click `gtk::PopoverMenu` on each row:
  * **Copy Key**
  * **Copy Value** (formatted or raw)
  * **Copy Path** (e.g. `$.avatar_url`)
  * **Expand Subtree / Collapse Subtree**
* Show a lightweight `adw::Toast` ("Copied JSONPath") via `adw::ToastOverlay` on copy actions.

---

## 4. Raw Editor & Validation Feedback

* **Theme Sync:** Bind `sourceview5::StyleSchemeManager` to `adw::StyleManager::default().connect_dark_notify(...)` (`Adwaita` ↔ `Adwaita-dark`).
* **Editor Craft:**
  * `show-line-numbers = true`
  * `highlight-current-line = true`
  * `monospace = true`
  * `tab-width = 2`, `insert-spaces-instead-of-tabs = true`
  * Subtle right margin guide at column `100`
* **Validation UX:**
  * Use `adw::Banner` at the top of the active tab *only* when parsing fails, showing the exact `line:column` error and a **"Jump to Error"** button.
  * Keep the bottom status strip flat and borderless with a single `1px` top hairline (`border-top: 1px solid alpha(@borders, 0.5)`), using `font-variant-numeric: tabular-nums` for `1.3 KB · 34 nodes · 33 keys · 0.04 ms`.

---

## 5. Empty State & Adaptive Layout

### 5.1 `adw::StatusPage`
* Keep the `JsonLens` icon and concise subtitle.
* Button hierarchy:
  * **Open File…** → `.suggested-action.pill`
  * **Paste from Clipboard** → `.pill`
* Add a subtle dashed border overlay during active file drag-and-drop hover (`gtk::DropTarget`).

### 5.2 Responsive Breakpoints (`adw::Breakpoint`)
Add at least one breakpoint at `max-width: 640sp`:
* Collapse `Format` / `Minify` text buttons into the primary menu or icon-only buttons so the header bar never overflows on tiled/half-screen windows.
* Switch `adw::ViewSwitcher` to `adw::ViewSwitcherPolicy::Narrow` (or move to bottom `adw::ViewSwitcherBar`).

---

## 6. Phased Implementation Checklist (`v1.1.0`)

### Milestone `v1.1.0-alpha1` — Window Chrome & Tabs
* [x] Migrate window layout to `adw::ToolbarView` with flush `adw::HeaderBar` + `adw::TabBar`.
* [x] Hide `adw::ViewSwitcher` on empty tabs; show it automatically when JSON is loaded.
* [x] Refine header bar button grouping and tooltips (move secondary actions into `Gio::Menu`).
* [x] Verify `Open File…` / `Paste from Clipboard` `.pill` button styling on `adw::StatusPage`.

### Milestone `v1.1.0-alpha2` — Tree, Raw & Feedback Polish
* [x] Remove heavy purple root banner tint in Tree View and fix `vexpand` fill behavior.
* [x] Apply theme-aware `style.css` tokens for both Light and Dark Adwaita modes.
* [x] Add `adw::ToastOverlay` for copy confirmations and flat hairline status strip with `tabular-nums`.
* [x] Add row context menu (`Copy Key`, `Copy Value`, `Copy Path`, `Expand/Collapse Subtree`).
* [x] Wire `adw::Banner` with **"Jump to Error"** to `sourceview5::Buffer` cursor positioning.

### Milestone `v1.1.0-rc1` — Adaptive Layout & Final QA
* [x] Add `adw::Breakpoint` for narrow/half-screen tiled windows (`max-width: 640sp`).
* [x] Verify all symbolic icon names against the standard Adwaita icon set.
* [ ] Test full app in both **Light** and **Dark** GNOME themes.
* [ ] Capture updated screenshots and tag `v1.1.0`.