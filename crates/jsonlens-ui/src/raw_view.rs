use adw::prelude::*;
use gtk::glib;
use sourceview5::prelude::*;

/// Syntax-highlighted JSON viewer/editor backed by GtkSourceView 5.
#[derive(Debug)]
pub struct RawView {
    scrolled_window: gtk::ScrolledWindow,
    buffer: sourceview5::Buffer,
    _dark_handler_id: Option<glib::SignalHandlerId>,
}

impl RawView {
    pub fn new() -> Self {
        let buffer = sourceview5::Buffer::new(None);
        if let Some(lang) = sourceview5::LanguageManager::default().language("json") {
            buffer.set_language(Some(&lang));
            buffer.set_highlight_syntax(true);
        }

        let style_manager = adw::StyleManager::default();
        Self::apply_style_scheme(&buffer, style_manager.is_dark());

        let buffer_weak = buffer.downgrade();
        let handler_id = style_manager.connect_dark_notify(move |manager| {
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

        Self {
            scrolled_window,
            buffer,
            _dark_handler_id: Some(handler_id),
        }
    }

    fn apply_style_scheme(buffer: &sourceview5::Buffer, is_dark: bool) {
        let scheme_name = if is_dark { "Adwaita-dark" } else { "Adwaita" };
        let scheme_manager = sourceview5::StyleSchemeManager::default();
        if let Some(scheme) = scheme_manager.scheme(scheme_name) {
            buffer.set_style_scheme(Some(&scheme));
        }
    }

    pub fn widget(&self) -> &gtk::ScrolledWindow {
        &self.scrolled_window
    }

    pub fn buffer(&self) -> &sourceview5::Buffer {
        &self.buffer
    }

    pub fn text(&self) -> String {
        let start = self.buffer.start_iter();
        let end = self.buffer.end_iter();
        self.buffer.text(&start, &end, false).to_string()
    }

    pub fn set_text(&self, text: &str) {
        self.buffer.begin_user_action();
        self.buffer.set_text(text);
        self.buffer.end_user_action();

        let start = self.buffer.start_iter();
        self.buffer.place_cursor(&start);
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.char_count() == 0
    }
}

impl Default for RawView {
    fn default() -> Self {
        Self::new()
    }
}
