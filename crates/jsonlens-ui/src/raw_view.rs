use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, gio, glib};
use jsonlens_core::{DocumentStats, JsonError, JsonValue};
use sourceview5::prelude::*;

/// Above this document size, disable GtkSourceView syntax highlighting to prevent multi-second stalls.
pub const MAX_HIGHLIGHT_BYTES: usize = 1_048_576;

/// Above this single-line byte length, GtkSourceView 5 stalls for ~2s per buffer before aborting.
pub const MAX_HIGHLIGHT_LINE_BYTES: usize = 100_000;

/// Returns `false` for very large documents or minified single-line payloads where GtkSourceView 5
/// syntax highlighting freezes the main thread.
pub fn should_enable_highlighting(text: &str) -> bool {
    if text.len() > MAX_HIGHLIGHT_BYTES {
        return false;
    }
    text.split('\n')
        .all(|line| line.len() <= MAX_HIGHLIGHT_LINE_BYTES)
}

/// Returns `true` when a JSON document exceeds the safe inline-editor threshold
/// (> 1 MiB or any single line > 100,000 bytes) and must skip `GtkTextBuffer::set_text()`.
pub fn is_large_source(text: &str) -> bool {
    !should_enable_highlighting(text)
}

/// Scales validation debounce delay proportionally to document size so large edits stay responsive.
pub fn validation_debounce_for_len(char_len: usize) -> Duration {
    if char_len > 2_000_000 {
        Duration::from_millis(800)
    } else if char_len > 500_000 {
        Duration::from_millis(450)
    } else {
        Duration::from_millis(180)
    }
}

pub type ParsedCallback = Rc<dyn Fn(Option<Result<(Arc<JsonValue>, DocumentStats), JsonError>>)>;

/// Syntax-highlighted JSON viewer/editor with async validation banner and search bar.
pub struct RawView {
    container: gtk::Stack,
    too_large_page: adw::StatusPage,
    error_banner: adw::Banner,
    search_bar: gtk::SearchBar,
    search_entry: gtk::SearchEntry,
    match_label: gtk::Label,
    view: sourceview5::View,
    buffer: sourceview5::Buffer,
    json_language: Option<sourceview5::Language>,
    search_settings: sourceview5::SearchSettings,
    search_context: sourceview5::SearchContext,
    current_error: Rc<RefCell<Option<JsonError>>>,
    validation_gen: Rc<Cell<u64>>,
    pending_timeout: Rc<RefCell<Option<glib::SourceId>>>,
    on_parsed: Rc<RefCell<Option<ParsedCallback>>>,
    jsonl_mode: Rc<Cell<bool>>,
    too_large_mode: Cell<bool>,
    _dark_handler_id: Option<glib::SignalHandlerId>,
}

impl RawView {
    pub fn new() -> Self {
        let buffer = sourceview5::Buffer::new(None);
        let json_language = sourceview5::LanguageManager::default().language("json");
        if let Some(ref lang) = json_language {
            buffer.set_language(Some(lang));
            buffer.set_highlight_syntax(true);
        }

        let style_manager = adw::StyleManager::default();
        Self::apply_style_scheme(&buffer, style_manager.is_dark());

        let buffer_weak = buffer.downgrade();
        let dark_handler_id = style_manager.connect_dark_notify(move |manager| {
            if let Some(buffer) = buffer_weak.upgrade() {
                Self::apply_style_scheme(&buffer, manager.is_dark());
            }
        });

        let view = sourceview5::View::with_buffer(&buffer);
        view.set_show_line_numbers(true);
        view.set_monospace(true);
        view.set_tab_width(2);
        view.set_indent_width(2);
        view.set_insert_spaces_instead_of_tabs(true);
        view.set_auto_indent(true);
        view.set_highlight_current_line(true);
        view.set_show_right_margin(true);
        view.set_right_margin_position(100);
        view.set_wrap_mode(gtk::WrapMode::None);
        view.set_top_margin(8);
        view.set_bottom_margin(8);
        view.set_left_margin(8);
        view.set_right_margin(8);
        view.add_css_class("json-editor");

        let scrolled_window = gtk::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .child(&view)
            .build();

        // Error banner with "Jump to error" action.
        let error_banner = adw::Banner::builder()
            .button_label(gettext("Jump to error"))
            .revealed(false)
            .build();

        // Search bar backed by GtkSourceView SearchContext.
        let search_settings = sourceview5::SearchSettings::builder()
            .wrap_around(true)
            .case_sensitive(false)
            .regex_enabled(false)
            .build();
        let search_context = sourceview5::SearchContext::new(&buffer, Some(&search_settings));
        search_context.set_highlight(true);

        let search_entry = gtk::SearchEntry::builder()
            .placeholder_text(gettext("Find in JSON…"))
            .hexpand(true)
            .width_chars(24)
            .build();

        let match_label = gtk::Label::builder()
            .css_classes(["dim-label", "numeric", "search-match-count"])
            .xalign(0.5)
            .build();

        let prev_button = gtk::Button::builder()
            .icon_name("go-up-symbolic")
            .tooltip_text(gettext("Previous Match (Shift+Enter)"))
            .build();
        let next_button = gtk::Button::builder()
            .icon_name("go-down-symbolic")
            .tooltip_text(gettext("Next Match (Enter)"))
            .build();

        let nav_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .css_classes(["linked"])
            .build();
        nav_box.append(&prev_button);
        nav_box.append(&next_button);

        let case_toggle = gtk::ToggleButton::builder()
            .label("Aa")
            .tooltip_text(gettext("Match Case"))
            .css_classes(["search-toggle-btn"])
            .build();
        let regex_toggle = gtk::ToggleButton::builder()
            .label(".*")
            .tooltip_text(gettext("Regular Expression"))
            .css_classes(["search-toggle-btn"])
            .build();

        let toggles_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .css_classes(["linked"])
            .build();
        toggles_box.append(&case_toggle);
        toggles_box.append(&regex_toggle);

        let close_button = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text(gettext("Close Search (Escape)"))
            .css_classes(["flat", "circular"])
            .build();

        let search_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(6)
            .halign(gtk::Align::Center)
            .build();
        search_row.append(&search_entry);
        search_row.append(&match_label);
        search_row.append(&nav_box);
        search_row.append(&toggles_box);
        search_row.append(&close_button);

        let search_bar = gtk::SearchBar::builder()
            .child(&search_row)
            .show_close_button(false)
            .build();
        search_bar.connect_entry(&search_entry);

        let editor_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .vexpand(true)
            .build();
        editor_box.append(&error_banner);
        editor_box.append(&search_bar);
        editor_box.append(&scrolled_window);

        let copy_btn = gtk::Button::builder()
            .label(gettext("Copy"))
            .action_name("win.copy-document")
            .css_classes(["pill"])
            .build();
        let save_as_btn = gtk::Button::builder()
            .label(gettext("Save As…"))
            .action_name("win.save-as")
            .css_classes(["suggested-action", "pill"])
            .build();
        let too_large_actions = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .halign(gtk::Align::Center)
            .build();
        too_large_actions.append(&copy_btn);
        too_large_actions.append(&save_as_btn);

        let too_large_page = adw::StatusPage::builder()
            .icon_name("dialog-information-symbolic")
            .title(gettext("File too large to edit"))
            .description(gettext(
                "Explore this file in Tree View. Raw editing, Format, and Minify are disabled to keep JsonLens responsive.",
            ))
            .child(&too_large_actions)
            .build();

        let container = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .hexpand(true)
            .vexpand(true)
            .build();
        container.add_named(&editor_box, Some("editor"));
        container.add_named(&too_large_page, Some("too_large"));
        container.set_visible_child_name("editor");

        let current_error: Rc<RefCell<Option<JsonError>>> = Rc::new(RefCell::new(None));
        let validation_gen = Rc::new(Cell::new(0u64));
        let pending_timeout: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
        let on_parsed: Rc<RefCell<Option<ParsedCallback>>> = Rc::new(RefCell::new(None));
        let jsonl_mode = Rc::new(Cell::new(false));

        let raw_view = Self {
            container,
            too_large_page,
            error_banner,
            search_bar,
            search_entry,
            match_label,
            view,
            buffer,
            json_language,
            search_settings,
            search_context,
            current_error,
            validation_gen,
            pending_timeout,
            on_parsed,
            jsonl_mode,
            too_large_mode: Cell::new(false),
            _dark_handler_id: Some(dark_handler_id),
        };

        raw_view.wire_signals(
            &prev_button,
            &next_button,
            &case_toggle,
            &regex_toggle,
            &close_button,
        );
        raw_view
    }

    fn wire_signals(
        &self,
        prev_button: &gtk::Button,
        next_button: &gtk::Button,
        case_toggle: &gtk::ToggleButton,
        regex_toggle: &gtk::ToggleButton,
        close_button: &gtk::Button,
    ) {
        // Banner "Jump to error".
        {
            let view_weak = self.view.downgrade();
            let buffer_weak = self.buffer.downgrade();
            let current_error = Rc::clone(&self.current_error);
            self.error_banner.connect_button_clicked(move |_| {
                if let (Some(view), Some(buffer)) = (view_weak.upgrade(), buffer_weak.upgrade()) {
                    if let Some(err) = current_error.borrow().clone() {
                        Self::scroll_to_error(&view, &buffer, &err);
                    }
                }
            });
        }

        // Debounced off-thread validation whenever the buffer changes.
        {
            let buffer_weak = self.buffer.downgrade();
            let banner_weak = self.error_banner.downgrade();
            let current_error = Rc::clone(&self.current_error);
            let validation_gen = Rc::clone(&self.validation_gen);
            let pending_timeout = Rc::clone(&self.pending_timeout);
            let on_parsed = Rc::clone(&self.on_parsed);
            let jsonl_mode = Rc::clone(&self.jsonl_mode);

            self.buffer.connect_changed(move |_| {
                if jsonl_mode.get() {
                    return;
                }
                Self::schedule_validation(
                    &buffer_weak,
                    &banner_weak,
                    &current_error,
                    &validation_gen,
                    &pending_timeout,
                    &on_parsed,
                );
            });
        }

        // Search text changes.
        {
            let settings = self.search_settings.clone();
            let context = self.search_context.clone();
            let view_weak = self.view.downgrade();
            let buffer_weak = self.buffer.downgrade();
            let match_label_weak = self.match_label.downgrade();
            let entry_weak = self.search_entry.downgrade();

            self.search_entry.connect_search_changed(move |entry| {
                let query = entry.text();
                let query_opt = if query.is_empty() {
                    None
                } else {
                    Some(query.as_str())
                };
                settings.set_search_text(query_opt);

                if let (Some(view), Some(buffer), Some(match_label)) = (
                    view_weak.upgrade(),
                    buffer_weak.upgrade(),
                    match_label_weak.upgrade(),
                ) {
                    if query.is_empty() {
                        match_label.set_text("");
                        if let Some(e) = entry_weak.upgrade() {
                            e.remove_css_class("error");
                        }
                    } else {
                        let start = buffer.start_iter();
                        Self::step_match(&view, &buffer, &context, &match_label, true, Some(start));
                        if let Some(e) = entry_weak.upgrade() {
                            Self::update_entry_error_state(&e, &context);
                        }
                    }
                }
            });
        }

        // Occurrence count updates asynchronously from GtkSourceView.
        {
            let match_label_weak = self.match_label.downgrade();
            let buffer_weak = self.buffer.downgrade();
            let entry_weak = self.search_entry.downgrade();
            self.search_context
                .connect_occurrences_count_notify(move |context| {
                    if let (Some(label), Some(buffer), Some(entry)) = (
                        match_label_weak.upgrade(),
                        buffer_weak.upgrade(),
                        entry_weak.upgrade(),
                    ) {
                        if entry.text().is_empty() {
                            label.set_text("");
                            entry.remove_css_class("error");
                        } else {
                            Self::update_match_label(&label, &buffer, context);
                            Self::update_entry_error_state(&entry, context);
                        }
                    }
                });
        }

        // Regex error highlight.
        {
            let entry_weak = self.search_entry.downgrade();
            self.search_context
                .connect_regex_error_notify(move |context| {
                    if let Some(entry) = entry_weak.upgrade() {
                        Self::update_entry_error_state(&entry, context);
                    }
                });
        }

        // Enter in search entry -> next match.
        {
            let view_weak = self.view.downgrade();
            let buffer_weak = self.buffer.downgrade();
            let context = self.search_context.clone();
            let match_label_weak = self.match_label.downgrade();
            self.search_entry.connect_activate(move |_| {
                if let (Some(view), Some(buffer), Some(label)) = (
                    view_weak.upgrade(),
                    buffer_weak.upgrade(),
                    match_label_weak.upgrade(),
                ) {
                    Self::step_match(&view, &buffer, &context, &label, true, None);
                }
            });
        }

        // Key bindings inside search entry: Shift+Enter / Up = prev, Down = next, Escape = close.
        {
            let key_controller = gtk::EventControllerKey::new();
            let view_weak = self.view.downgrade();
            let buffer_weak = self.buffer.downgrade();
            let context = self.search_context.clone();
            let match_label_weak = self.match_label.downgrade();
            let search_bar_weak = self.search_bar.downgrade();

            key_controller.connect_key_pressed(move |_, key, _, modifier| {
                let shift = modifier.contains(gdk::ModifierType::SHIFT_MASK);
                match key {
                    gdk::Key::Escape => {
                        if let Some(bar) = search_bar_weak.upgrade() {
                            bar.set_search_mode(false);
                        }
                        if let Some(view) = view_weak.upgrade() {
                            view.grab_focus();
                        }
                        glib::Propagation::Stop
                    }
                    gdk::Key::Return | gdk::Key::KP_Enter if shift => {
                        if let (Some(view), Some(buffer), Some(label)) = (
                            view_weak.upgrade(),
                            buffer_weak.upgrade(),
                            match_label_weak.upgrade(),
                        ) {
                            Self::step_match(&view, &buffer, &context, &label, false, None);
                        }
                        glib::Propagation::Stop
                    }
                    gdk::Key::Up => {
                        if let (Some(view), Some(buffer), Some(label)) = (
                            view_weak.upgrade(),
                            buffer_weak.upgrade(),
                            match_label_weak.upgrade(),
                        ) {
                            Self::step_match(&view, &buffer, &context, &label, false, None);
                        }
                        glib::Propagation::Stop
                    }
                    gdk::Key::Down => {
                        if let (Some(view), Some(buffer), Some(label)) = (
                            view_weak.upgrade(),
                            buffer_weak.upgrade(),
                            match_label_weak.upgrade(),
                        ) {
                            Self::step_match(&view, &buffer, &context, &label, true, None);
                        }
                        glib::Propagation::Stop
                    }
                    _ => glib::Propagation::Proceed,
                }
            });
            self.search_entry.add_controller(key_controller);
        }

        // Previous / Next buttons.
        {
            let view_weak = self.view.downgrade();
            let buffer_weak = self.buffer.downgrade();
            let context = self.search_context.clone();
            let match_label_weak = self.match_label.downgrade();
            prev_button.connect_clicked(move |_| {
                if let (Some(view), Some(buffer), Some(label)) = (
                    view_weak.upgrade(),
                    buffer_weak.upgrade(),
                    match_label_weak.upgrade(),
                ) {
                    Self::step_match(&view, &buffer, &context, &label, false, None);
                }
            });
        }
        {
            let view_weak = self.view.downgrade();
            let buffer_weak = self.buffer.downgrade();
            let context = self.search_context.clone();
            let match_label_weak = self.match_label.downgrade();
            next_button.connect_clicked(move |_| {
                if let (Some(view), Some(buffer), Some(label)) = (
                    view_weak.upgrade(),
                    buffer_weak.upgrade(),
                    match_label_weak.upgrade(),
                ) {
                    Self::step_match(&view, &buffer, &context, &label, true, None);
                }
            });
        }

        // Case-sensitive and regex toggles.
        {
            let settings = self.search_settings.clone();
            case_toggle.connect_toggled(move |btn| {
                settings.set_case_sensitive(btn.is_active());
            });
        }
        {
            let settings = self.search_settings.clone();
            regex_toggle.connect_toggled(move |btn| {
                settings.set_regex_enabled(btn.is_active());
            });
        }

        // Close button.
        {
            let search_bar_weak = self.search_bar.downgrade();
            let view_weak = self.view.downgrade();
            close_button.connect_clicked(move |_| {
                if let Some(bar) = search_bar_weak.upgrade() {
                    bar.set_search_mode(false);
                }
                if let Some(view) = view_weak.upgrade() {
                    view.grab_focus();
                }
            });
        }
    }

    fn schedule_validation(
        buffer_weak: &glib::WeakRef<sourceview5::Buffer>,
        banner_weak: &glib::WeakRef<adw::Banner>,
        current_error: &Rc<RefCell<Option<JsonError>>>,
        validation_gen: &Rc<Cell<u64>>,
        pending_timeout: &Rc<RefCell<Option<glib::SourceId>>>,
        on_parsed: &Rc<RefCell<Option<ParsedCallback>>>,
    ) {
        if let Some(source_id) = pending_timeout.borrow_mut().take() {
            source_id.remove();
        }

        let next_gen = validation_gen.get().wrapping_add(1);
        validation_gen.set(next_gen);

        let buffer_weak = buffer_weak.clone();
        let banner_weak = banner_weak.clone();
        let current_error = Rc::clone(current_error);
        let validation_gen = Rc::clone(validation_gen);
        let pending_timeout_ref = Rc::clone(pending_timeout);
        let on_parsed = Rc::clone(on_parsed);

        let debounce = buffer_weak
            .upgrade()
            .map(|b| validation_debounce_for_len(b.char_count() as usize))
            .unwrap_or_else(|| Duration::from_millis(180));

        let source_id = glib::timeout_add_local_once(debounce, move || {
            pending_timeout_ref.borrow_mut().take();
            Self::run_validation_now(
                &buffer_weak,
                &banner_weak,
                &current_error,
                &validation_gen,
                next_gen,
                &on_parsed,
            );
        });

        pending_timeout.borrow_mut().replace(source_id);
    }

    fn run_validation_now(
        buffer_weak: &glib::WeakRef<sourceview5::Buffer>,
        banner_weak: &glib::WeakRef<adw::Banner>,
        current_error: &Rc<RefCell<Option<JsonError>>>,
        validation_gen: &Rc<Cell<u64>>,
        expected_gen: u64,
        on_parsed: &Rc<RefCell<Option<ParsedCallback>>>,
    ) {
        let Some(buffer) = buffer_weak.upgrade() else {
            return;
        };
        let start = buffer.start_iter();
        let end = buffer.end_iter();
        let text = buffer.text(&start, &end, false).to_string();

        if text.trim().is_empty() {
            current_error.borrow_mut().take();
            if let Some(banner) = banner_weak.upgrade() {
                banner.set_revealed(false);
            }
            if let Some(cb) = on_parsed.borrow().as_ref() {
                cb(None);
            }
            return;
        }

        let banner_weak = banner_weak.clone();
        let current_error = Rc::clone(current_error);
        let validation_gen = Rc::clone(validation_gen);
        let on_parsed = Rc::clone(on_parsed);

        glib::spawn_future_local(async move {
            let result =
                gio::spawn_blocking(move || jsonlens_core::parse_json_with_stats(&text)).await;

            // Discard stale results from earlier edits.
            if validation_gen.get() != expected_gen {
                return;
            }

            let Ok(parsed) = result else {
                return;
            };

            match parsed {
                Ok((value, stats)) => {
                    current_error.borrow_mut().take();
                    if let Some(banner) = banner_weak.upgrade() {
                        banner.set_revealed(false);
                    }
                    if let Some(cb) = on_parsed.borrow().as_ref() {
                        cb(Some(Ok((Arc::new(value), stats))));
                    }
                }
                Err(err) => {
                    let title = err.to_string();
                    current_error.borrow_mut().replace(err.clone());
                    if let Some(banner) = banner_weak.upgrade() {
                        banner.set_title(&title);
                        banner.set_revealed(true);
                    }
                    if let Some(cb) = on_parsed.borrow().as_ref() {
                        cb(Some(Err(err)));
                    }
                }
            }
        });
    }

    fn scroll_to_error(view: &sourceview5::View, buffer: &sourceview5::Buffer, err: &JsonError) {
        let line_count = buffer.line_count().max(1);
        let line_idx = (err.line.saturating_sub(1) as i32).clamp(0, line_count - 1);

        let Some(mut iter) = buffer.iter_at_line(line_idx) else {
            return;
        };

        let chars_in_line = iter.chars_in_line();
        let max_offset = if iter.ends_line() {
            0
        } else {
            (chars_in_line - 1).max(0)
        };
        let col_offset = (err.column.saturating_sub(1) as i32).clamp(0, max_offset);
        iter.set_line_offset(col_offset);

        buffer.place_cursor(&iter);
        view.grab_focus();
        view.scroll_to_iter(&mut iter, 0.25, true, 0.0, 0.5);
    }

    fn step_match(
        view: &sourceview5::View,
        buffer: &sourceview5::Buffer,
        context: &sourceview5::SearchContext,
        match_label: &gtk::Label,
        forward: bool,
        start_from: Option<gtk::TextIter>,
    ) {
        let anchor = start_from.unwrap_or_else(|| {
            if let Some((sel_start, sel_end)) = buffer.selection_bounds() {
                if forward {
                    sel_end
                } else {
                    sel_start
                }
            } else {
                buffer.iter_at_mark(&buffer.get_insert())
            }
        });

        let found = if forward {
            context.forward(&anchor)
        } else {
            context.backward(&anchor)
        };

        if let Some((mut match_start, match_end, _wrapped)) = found {
            buffer.select_range(&match_start, &match_end);
            view.scroll_to_iter(&mut match_start, 0.2, false, 0.0, 0.5);
        }

        Self::update_match_label(match_label, buffer, context);
    }

    fn update_match_label(
        label: &gtk::Label,
        buffer: &sourceview5::Buffer,
        context: &sourceview5::SearchContext,
    ) {
        if context.regex_error().is_some() {
            label.set_text(&gettext("Invalid regex"));
            return;
        }

        let total = context.occurrences_count();
        if total < 0 {
            label.set_text("");
            return;
        }
        if total == 0 {
            label.set_text(&gettext("No matches"));
            return;
        }

        if let Some((sel_start, sel_end)) = buffer.selection_bounds() {
            let pos = context.occurrence_position(&sel_start, &sel_end);
            if pos > 0 {
                label.set_text(&format!("{pos} / {total}"));
                return;
            }
        }

        label.set_text(&format!("{total}"));
    }

    fn update_entry_error_state(entry: &gtk::SearchEntry, context: &sourceview5::SearchContext) {
        let has_error = context.regex_error().is_some() || context.occurrences_count() == 0;
        if has_error {
            entry.add_css_class("error");
        } else {
            entry.remove_css_class("error");
        }
    }

    fn apply_style_scheme(buffer: &sourceview5::Buffer, is_dark: bool) {
        let scheme_name = if is_dark { "Adwaita-dark" } else { "Adwaita" };
        let scheme_manager = sourceview5::StyleSchemeManager::default();
        if let Some(scheme) = scheme_manager.scheme(scheme_name) {
            buffer.set_style_scheme(Some(&scheme));
        }
    }

    pub fn widget(&self) -> &gtk::Stack {
        &self.container
    }

    pub fn show_too_large_page(&self, byte_len: usize) {
        self.too_large_mode.set(true);
        self.cancel_pending_validation();
        self.buffer.set_highlight_syntax(false);
        self.buffer.set_language(None);
        if self.buffer.char_count() > 0 {
            self.buffer.set_text("");
        }
        self.view.set_editable(false);
        self.too_large_page.set_description(Some(&format!(
            "{} · {}",
            jsonlens_core::format_bytes(byte_len),
            gettext(
                "Explore this file in Tree View. Raw editing, Format, and Minify are disabled to keep JsonLens responsive."
            ),
        )));
        self.container.set_visible_child_name("too_large");
    }

    pub fn show_editor_page(&self) {
        self.too_large_mode.set(false);
        self.view.set_editable(!self.jsonl_mode.get());
        self.container.set_visible_child_name("editor");
    }

    pub fn is_too_large_mode(&self) -> bool {
        self.too_large_mode.get()
    }

    pub fn buffer(&self) -> &sourceview5::Buffer {
        &self.buffer
    }

    pub fn search_bar(&self) -> &gtk::SearchBar {
        &self.search_bar
    }

    pub fn text(&self) -> String {
        let start = self.buffer.start_iter();
        let end = self.buffer.end_iter();
        self.buffer.text(&start, &end, false).to_string()
    }

    /// Sets buffer text and automatically pauses syntax highlighting for huge or minified
    /// single-line payloads to prevent GtkSourceView main-thread freezes.
    /// Returns `true` if syntax highlighting is enabled for the new text.
    pub fn set_text(&self, text: &str) -> bool {
        let highlight = should_enable_highlighting(text);
        if highlight {
            self.buffer.set_language(self.json_language.as_ref());
            self.buffer.set_highlight_syntax(true);
        } else {
            // Detach language completely so GtkSourceContextEngine stops scanning long lines.
            self.buffer.set_highlight_syntax(false);
            self.buffer.set_language(None);
        }

        // sourceview5::Buffer::set_text is already an irreversible action; don't wrap in user_action.
        self.buffer.set_text(text);

        let start = self.buffer.start_iter();
        self.buffer.place_cursor(&start);
        highlight
    }

    pub fn cancel_pending_validation(&self) {
        if let Some(source_id) = self.pending_timeout.borrow_mut().take() {
            source_id.remove();
        }
        self.validation_gen
            .set(self.validation_gen.get().wrapping_add(1));
        self.current_error.borrow_mut().take();
        self.error_banner.set_revealed(false);
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.char_count() == 0
    }

    pub fn set_on_parsed(&self, callback: ParsedCallback) {
        self.on_parsed.replace(Some(callback));
    }

    pub fn parse_now(&self) {
        if let Some(source_id) = self.pending_timeout.borrow_mut().take() {
            source_id.remove();
        }
        let next_gen = self.validation_gen.get().wrapping_add(1);
        self.validation_gen.set(next_gen);

        Self::run_validation_now(
            &self.buffer.downgrade(),
            &self.error_banner.downgrade(),
            &self.current_error,
            &self.validation_gen,
            next_gen,
            &self.on_parsed,
        );
    }

    pub fn set_jsonl_mode(&self, enabled: bool) {
        self.jsonl_mode.set(enabled);
        self.view.set_editable(!enabled);
        self.view.set_cursor_visible(true);
        if enabled {
            self.cancel_pending_validation();
        }
    }

    pub fn clear_error_banner(&self) {
        self.current_error.borrow_mut().take();
        self.error_banner.set_revealed(false);
    }

    pub fn show_error(&self, err: JsonError) {
        self.error_banner.set_title(&err.to_string());
        self.error_banner.set_revealed(true);
        self.current_error.borrow_mut().replace(err);
    }

    /// Returns the cursor's 0-based `(line, utf8_byte_index_in_line)`.
    pub fn cursor_line_col(&self) -> (i32, i32) {
        let iter = self.buffer.iter_at_mark(&self.buffer.get_insert());
        (iter.line(), iter.line_index())
    }

    /// Selects and scrolls to the exact UTF-8 `(start_byte, end_byte)` span in the buffer.
    pub fn select_byte_span(&self, text: &str, start_byte: usize, end_byte: usize) {
        let (sl, sc) = jsonlens_core::byte_offset_to_line_col(text, start_byte);
        let (el, ec) = jsonlens_core::byte_offset_to_line_col(text, end_byte);
        let (Some(mut start_iter), Some(end_iter)) = (
            self.buffer.iter_at_line_index(sl, sc),
            self.buffer.iter_at_line_index(el, ec),
        ) else {
            return;
        };
        self.buffer.select_range(&start_iter, &end_iter);
        self.view.grab_focus();
        self.view
            .scroll_to_iter(&mut start_iter, 0.25, true, 0.0, 0.5);
    }

    pub fn set_search_active(&self, active: bool) {
        self.search_bar.set_search_mode(active);
        if active {
            if let Some((sel_start, sel_end)) = self.buffer.selection_bounds() {
                let selected = self.buffer.text(&sel_start, &sel_end, false);
                if !selected.is_empty() && !selected.contains('\n') {
                    self.search_entry.set_text(&selected);
                }
            }
            self.search_entry.grab_focus();
            self.search_entry.select_region(0, -1);
        } else {
            self.view.grab_focus();
        }
    }
}

impl Default for RawView {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disables_highlighting_for_large_or_long_single_line_json() {
        assert!(should_enable_highlighting(r#"{"small": true}"#));
        assert!(!is_large_source(r#"{"small": true}"#));

        let long_line = "x".repeat(MAX_HIGHLIGHT_LINE_BYTES + 1);
        assert!(!should_enable_highlighting(&long_line));
        assert!(is_large_source(&long_line));

        let big_multiline = "a\n".repeat((MAX_HIGHLIGHT_BYTES / 2) + 10);
        assert!(!should_enable_highlighting(&big_multiline));
        assert!(is_large_source(&big_multiline));
    }

    #[test]
    fn scales_validation_debounce_by_size() {
        assert_eq!(
            validation_debounce_for_len(1_000),
            Duration::from_millis(180)
        );
        assert_eq!(
            validation_debounce_for_len(600_000),
            Duration::from_millis(450)
        );
        assert_eq!(
            validation_debounce_for_len(3_000_000),
            Duration::from_millis(800)
        );
    }
}
