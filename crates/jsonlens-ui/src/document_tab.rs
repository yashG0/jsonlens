use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, gio, glib};
use jsonlens_core::tree::PathSegment;
use jsonlens_core::{line_col_to_byte_offset, DocumentStats, JsonError, JsonValue, SpanIndex};

use crate::close_guard::should_mark_clean_after_save;
use crate::query_history::QueryHistoryStore;
use crate::raw_view::{is_large_source, RawView};
use crate::tree_view::JsonTreeView;

/// Chooses the authoritative document text: the retained `Arc<str>` source for
/// large/read-only files whose editor buffer was intentionally left empty, or
/// the live editor buffer otherwise.
#[cfg(test)]
pub fn resolve_document_source<'a>(
    source_text: Option<&'a Arc<str>>,
    editor_text: &'a str,
) -> &'a str {
    source_text.map(|s| s.as_ref()).unwrap_or(editor_text)
}

const QUERY_DEBOUNCE: Duration = Duration::from_millis(150);

type SpanCache = Rc<RefCell<Option<(u64, Arc<String>, Arc<SpanIndex>)>>>;

/// State reported to the parent window whenever a tab's parsed status or metrics change.
#[derive(Debug, Clone)]
pub enum DocState {
    Empty,
    Valid(DocumentStats),
    Invalid(JsonError),
    JsonLines {
        valid_count: usize,
        error_count: usize,
        stats: DocumentStats,
    },
}

pub struct TabCallbacks {
    pub on_toast: Rc<dyn Fn(&str)>,
    pub on_state_changed: Rc<dyn Fn()>,
    pub on_open_query_result: Rc<dyn Fn(String, String)>,
}

/// Self-contained document tab holding empty state, Tree/Raw views, and a live JSONPath drawer.
pub struct DocumentTab {
    container: gtk::Box,
    content_stack: gtk::Stack,
    loading_label: gtk::Label,
    view_stack: adw::ViewStack,
    raw_view: RawView,
    tree_view: JsonTreeView,
    query_revealer: gtk::Revealer,
    query_entry: gtk::Entry,
    query_history_store: QueryHistoryStore,
    query_history_list: gtk::Box,
    query_history_popover: gtk::Popover,
    query_status_label: gtk::Label,
    query_tree_view: JsonTreeView,
    current_doc: Rc<RefCell<Option<Arc<JsonValue>>>>,
    last_parsed_revision: Cell<Option<u64>>,
    cached_spans: SpanCache,
    last_query_result_json: Rc<RefCell<Option<String>>>,
    doc_state: Rc<RefCell<DocState>>,
    query_gen: Rc<Cell<u64>>,
    pending_query_timeout: Rc<RefCell<Option<glib::SourceId>>>,
    title: RefCell<String>,
    file_path: RefCell<Option<String>>,
    source_text: RefCell<Option<Arc<str>>>,
    is_large_source: Cell<bool>,
    is_jsonl: Cell<bool>,
    is_modified: Cell<bool>,
    edit_revision: Cell<u64>,
    suppress_modified: Cell<bool>,
    on_state_changed: Rc<dyn Fn()>,
    on_toast: Rc<dyn Fn(&str)>,
}

impl DocumentTab {
    pub fn new(callbacks: TabCallbacks) -> Self {
        let on_toast = Rc::clone(&callbacks.on_toast);
        let on_state_changed = Rc::clone(&callbacks.on_state_changed);

        let raw_view = RawView::new();

        let view_stack = adw::ViewStack::builder()
            .hexpand(true)
            .vexpand(true)
            .build();

        let tree_view = {
            let view_stack_weak = view_stack.downgrade();
            let on_switch_raw = Rc::new(move || {
                if let Some(vs) = view_stack_weak.upgrade() {
                    vs.set_visible_child_name("raw");
                }
            });
            JsonTreeView::new(Rc::clone(&on_toast), on_switch_raw)
        };

        let tree_page = view_stack.add_titled(tree_view.widget(), Some("tree"), &gettext("Tree"));
        tree_page.set_icon_name(Some("view-list-symbolic"));

        let raw_page = view_stack.add_titled(raw_view.widget(), Some("raw"), &gettext("Raw"));
        raw_page.set_icon_name(Some("text-x-generic-symbolic"));

        // Empty state page.
        let open_btn = gtk::Button::builder()
            .label(gettext("Open File…"))
            .action_name("win.open")
            .css_classes(["suggested-action", "pill"])
            .build();
        let paste_btn = gtk::Button::builder()
            .label(gettext("Paste JSON"))
            .action_name("win.paste")
            .css_classes(["pill"])
            .build();
        let btn_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .halign(gtk::Align::Center)
            .spacing(12)
            .build();
        btn_box.append(&open_btn);
        btn_box.append(&paste_btn);

        let status_page = adw::StatusPage::builder()
            .icon_name("me.yashgaurkar.JsonLens")
            .title(gettext("Open a JSON File"))
            .description(gettext(
                "Drop a .json file here, paste, or open one from disk.",
            ))
            .css_classes(["empty-status"])
            .child(&btn_box)
            .build();

        let loading_spinner = adw::Spinner::builder()
            .width_request(36)
            .height_request(36)
            .build();
        let loading_label = gtk::Label::builder()
            .label(gettext("Loading JSON…"))
            .css_classes(["title-4", "dim-label"])
            .build();
        let loading_page = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .vexpand(true)
            .build();
        loading_page.append(&loading_spinner);
        loading_page.append(&loading_label);

        let content_stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .hexpand(true)
            .vexpand(true)
            .build();
        content_stack.add_named(&status_page, Some("empty"));
        content_stack.add_named(&loading_page, Some("loading"));
        content_stack.add_named(&view_stack, Some("viewer"));
        content_stack.set_visible_child_name("empty");

        // Collapsible bottom JSONPath query drawer.
        let query_entry = gtk::Entry::builder()
            .placeholder_text(gettext(
                "JSONPath filter, e.g. $.items[?@.active == true].id",
            ))
            .hexpand(true)
            .css_classes(["query-entry"])
            .build();
        query_entry.set_icon_from_icon_name(
            gtk::EntryIconPosition::Primary,
            Some("find-location-symbolic"),
        );

        let query_history_store = QueryHistoryStore::new();
        let query_history_list = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .build();
        let history_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .max_content_height(260)
            .propagate_natural_height(true)
            .width_request(300)
            .child(&query_history_list)
            .build();

        let history_switch = gtk::Switch::builder()
            .active(query_history_store.is_enabled())
            .valign(gtk::Align::Center)
            .build();
        let switch_label = gtk::Label::builder()
            .label(gettext("Save Query History"))
            .xalign(0.0)
            .hexpand(true)
            .build();
        let switch_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .build();
        switch_row.append(&switch_label);
        switch_row.append(&history_switch);

        let privacy_note = gtk::Label::builder()
            .label(gettext(
                "Only queries are saved; filter values may be sensitive.",
            ))
            .wrap(true)
            .xalign(0.0)
            .max_width_chars(38)
            .css_classes(["dim-label", "caption"])
            .build();

        let clear_history_btn = gtk::Button::builder()
            .label(gettext("Clear History"))
            .css_classes(["flat"])
            .halign(gtk::Align::Start)
            .build();

        let popover_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .margin_top(8)
            .margin_bottom(8)
            .margin_start(8)
            .margin_end(8)
            .build();
        popover_box.append(&history_scroll);
        popover_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        popover_box.append(&switch_row);
        popover_box.append(&privacy_note);
        popover_box.append(&clear_history_btn);

        let query_history_popover = gtk::Popover::builder().child(&popover_box).build();
        let query_history_btn = gtk::MenuButton::builder()
            .icon_name("document-open-recent-symbolic")
            .tooltip_text(gettext("Recent Queries"))
            .popover(&query_history_popover)
            .css_classes(["flat"])
            .build();

        let query_status_label = gtk::Label::builder()
            .xalign(1.0)
            .css_classes(["dim-label", "caption"])
            .build();

        let copy_result_btn = gtk::Button::builder()
            .icon_name("edit-copy-symbolic")
            .tooltip_text(gettext("Copy Filtered Result"))
            .sensitive(false)
            .css_classes(["flat"])
            .build();

        let open_result_btn = gtk::Button::builder()
            .icon_name("tab-new-symbolic")
            .tooltip_text(gettext("Open Filtered Result in New Tab"))
            .sensitive(false)
            .css_classes(["flat"])
            .build();

        let close_query_btn = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text(gettext("Close Query Bar (Escape)"))
            .css_classes(["flat", "circular"])
            .build();

        let query_bar = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(6)
            .css_classes(["query-bar"])
            .build();
        query_bar.append(&query_entry);
        query_bar.append(&query_history_btn);
        query_bar.append(&query_status_label);
        query_bar.append(&copy_result_btn);
        query_bar.append(&open_result_btn);
        query_bar.append(&close_query_btn);

        let query_tree_view = JsonTreeView::new_compact(Rc::clone(&on_toast));
        query_tree_view.widget().set_vexpand(false);

        let drawer_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .vexpand(false)
            .css_classes(["query-drawer"])
            .build();
        drawer_box.append(&query_bar);
        drawer_box.append(query_tree_view.widget());

        let query_revealer = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideUp)
            .reveal_child(false)
            .vexpand(false)
            .child(&drawer_box)
            .build();

        let container = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .vexpand(true)
            .build();
        container.append(&content_stack);
        container.append(&query_revealer);

        let current_doc: Rc<RefCell<Option<Arc<JsonValue>>>> = Rc::new(RefCell::new(None));
        let cached_spans: SpanCache = Rc::new(RefCell::new(None));
        let last_query_result_json: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let doc_state = Rc::new(RefCell::new(DocState::Empty));
        let query_gen = Rc::new(Cell::new(0u64));
        let pending_query_timeout: Rc<RefCell<Option<glib::SourceId>>> =
            Rc::new(RefCell::new(None));

        let tab = Self {
            container,
            content_stack,
            loading_label,
            view_stack,
            raw_view,
            tree_view,
            query_revealer,
            query_entry,
            query_history_store,
            query_history_list,
            query_history_popover,
            query_status_label,
            query_tree_view,
            current_doc,
            last_parsed_revision: Cell::new(None),
            cached_spans,
            last_query_result_json,
            doc_state,
            query_gen,
            pending_query_timeout,
            title: RefCell::new(gettext("Untitled")),
            file_path: RefCell::new(None),
            source_text: RefCell::new(None),
            is_large_source: Cell::new(false),
            is_jsonl: Cell::new(false),
            is_modified: Cell::new(false),
            edit_revision: Cell::new(0),
            suppress_modified: Cell::new(false),
            on_state_changed,
            on_toast,
        };

        tab.wire_signals(
            &copy_result_btn,
            &open_result_btn,
            &close_query_btn,
            &history_switch,
            &clear_history_btn,
            callbacks.on_open_query_result,
        );
        tab
    }

    fn wire_signals(
        &self,
        copy_result_btn: &gtk::Button,
        open_result_btn: &gtk::Button,
        close_query_btn: &gtk::Button,
        history_switch: &gtk::Switch,
        clear_history_btn: &gtk::Button,
        on_open_query_result: Rc<dyn Fn(String, String)>,
    ) {
        // Toggle saving query history.
        {
            let store = self.query_history_store.clone();
            history_switch.connect_state_set(move |_, active| {
                store.set_enabled(active);
                glib::Propagation::Proceed
            });
        }

        // Clear all stored queries.
        {
            let store = self.query_history_store.clone();
            let list_weak = self.query_history_list.downgrade();
            let popover_weak = self.query_history_popover.downgrade();
            let entry_weak = self.query_entry.downgrade();
            let on_toast = Rc::clone(&self.on_toast);
            clear_history_btn.connect_clicked(move |_| {
                store.clear();
                if let (Some(list), Some(popover), Some(entry)) = (
                    list_weak.upgrade(),
                    popover_weak.upgrade(),
                    entry_weak.upgrade(),
                ) {
                    rebuild_query_history_list(&list, &store, &entry, &popover);
                }
                on_toast(&gettext("Cleared query history"));
            });
        }

        // Escape in query entry closes drawer.
        {
            let revealer_weak = self.query_revealer.downgrade();
            let key_controller = gtk::EventControllerKey::new();
            key_controller.connect_key_pressed(move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    if let Some(rev) = revealer_weak.upgrade() {
                        rev.set_reveal_child(false);
                    }
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            self.query_entry.add_controller(key_controller);
        }

        // Close drawer button.
        {
            let revealer_weak = self.query_revealer.downgrade();
            close_query_btn.connect_clicked(move |_| {
                if let Some(rev) = revealer_weak.upgrade() {
                    rev.set_reveal_child(false);
                }
            });
        }

        // Copy filtered result.
        {
            let last_json = Rc::clone(&self.last_query_result_json);
            let on_toast = Rc::clone(&self.on_toast);
            let btn_weak = copy_result_btn.downgrade();
            copy_result_btn.connect_clicked(move |_| {
                if let (Some(json), Some(btn)) = (last_json.borrow().clone(), btn_weak.upgrade()) {
                    btn.clipboard().set_text(&json);
                    on_toast(&gettext("Copied query result"));
                }
            });
        }

        // Open filtered result in new tab.
        {
            let last_json = Rc::clone(&self.last_query_result_json);
            let entry_weak = self.query_entry.downgrade();
            open_result_btn.connect_clicked(move |_| {
                if let Some(json) = last_json.borrow().clone() {
                    let expr = entry_weak
                        .upgrade()
                        .map(|e| e.text().to_string())
                        .unwrap_or_default();
                    let tab_title = if expr.is_empty() {
                        gettext("Query Result")
                    } else {
                        expr
                    };
                    on_open_query_result(tab_title, json);
                }
            });
        }
    }

    /// Connects callbacks that need an `Rc<DocumentTab>` handle (called once right after wrapping).
    pub fn bind_self(self_rc: &Rc<Self>) {
        let tab_weak = Rc::downgrade(self_rc);
        self_rc.tree_view.set_on_show_in_raw(Rc::new(move |path| {
            if let Some(tab) = tab_weak.upgrade() {
                tab.jump_to_raw(path);
            }
        }));

        let tab_weak = Rc::downgrade(self_rc);
        self_rc.raw_view.set_on_parsed(Rc::new(move |parsed| {
            let Some(tab) = tab_weak.upgrade() else {
                return;
            };
            match parsed {
                None => {
                    tab.current_doc.borrow_mut().take();
                    tab.last_parsed_revision.set(None);
                    tab.cached_spans.borrow_mut().take();
                    tab.doc_state.replace(DocState::Empty);
                    tab.tree_view.clear();
                    tab.tree_view.set_show_in_raw_enabled(false);
                    tab.schedule_query();
                }
                Some(Ok((doc, stats))) => {
                    let rev = tab.edit_revision.get();
                    tab.current_doc.borrow_mut().replace(Arc::clone(&doc));
                    tab.last_parsed_revision.set(Some(rev));
                    tab.cached_spans.borrow_mut().take();
                    tab.doc_state.replace(DocState::Valid(stats));
                    tab.tree_view.set_document(doc);
                    tab.tree_view.set_show_in_raw_enabled(true);
                    tab.schedule_query();
                }
                Some(Err(err)) => {
                    tab.current_doc.borrow_mut().take();
                    tab.last_parsed_revision.set(None);
                    tab.cached_spans.borrow_mut().take();
                    tab.doc_state.replace(DocState::Invalid(err.clone()));
                    tab.tree_view.set_invalid(&err);
                    tab.tree_view.set_show_in_raw_enabled(false);
                    tab.clear_query_result(&gettext("Fix JSON errors to run queries"));
                }
            }
            (tab.on_state_changed)();
        }));

        let tab_weak = Rc::downgrade(self_rc);
        self_rc.raw_view.buffer().connect_changed(move |_| {
            if let Some(tab) = tab_weak.upgrade() {
                if !tab.suppress_modified.get() && tab.is_viewing() {
                    tab.edit_revision
                        .set(tab.edit_revision.get().wrapping_add(1));
                    tab.is_modified.set(true);
                    tab.cached_spans.borrow_mut().take();
                    tab.tree_view.set_show_in_raw_enabled(false);
                }
                (tab.on_state_changed)();
            }
        });

        let tab_weak = Rc::downgrade(self_rc);
        self_rc.query_history_popover.connect_show(move |_| {
            if let Some(tab) = tab_weak.upgrade() {
                tab.refresh_history_popover();
            }
        });

        let tab_weak = Rc::downgrade(self_rc);
        self_rc.query_entry.connect_changed(move |_| {
            if let Some(tab) = tab_weak.upgrade() {
                tab.schedule_query();
            }
        });

        let tab_weak = Rc::downgrade(self_rc);
        self_rc.query_entry.connect_activate(move |_| {
            if let Some(tab) = tab_weak.upgrade() {
                tab.run_query_now();
            }
        });

        let tab_weak = Rc::downgrade(self_rc);
        self_rc
            .raw_view
            .search_bar()
            .connect_search_mode_enabled_notify(move |_| {
                if let Some(tab) = tab_weak.upgrade() {
                    (tab.on_state_changed)();
                }
            });

        if let Some(tree_search_bar) = self_rc.tree_view.search_bar() {
            let tab_weak = Rc::downgrade(self_rc);
            tree_search_bar.connect_search_mode_enabled_notify(move |_| {
                if let Some(tab) = tab_weak.upgrade() {
                    (tab.on_state_changed)();
                }
            });
        }

        let tab_weak = Rc::downgrade(self_rc);
        self_rc
            .view_stack
            .connect_visible_child_name_notify(move |_| {
                if let Some(tab) = tab_weak.upgrade() {
                    (tab.on_state_changed)();
                }
            });

        let tab_weak = Rc::downgrade(self_rc);
        self_rc
            .query_revealer
            .connect_reveal_child_notify(move |_| {
                if let Some(tab) = tab_weak.upgrade() {
                    (tab.on_state_changed)();
                }
            });
    }

    fn schedule_query(self: &Rc<Self>) {
        if let Some(id) = self.pending_query_timeout.borrow_mut().take() {
            id.remove();
        }
        let next_gen = self.query_gen.get().wrapping_add(1);
        self.query_gen.set(next_gen);

        let tab_weak = Rc::downgrade(self);
        let timeout_ref = Rc::clone(&self.pending_query_timeout);
        let source_id = glib::timeout_add_local_once(QUERY_DEBOUNCE, move || {
            timeout_ref.borrow_mut().take();
            if let Some(tab) = tab_weak.upgrade() {
                tab.execute_query(next_gen);
            }
        });
        self.pending_query_timeout.borrow_mut().replace(source_id);
    }

    fn run_query_now(self: &Rc<Self>) {
        if let Some(id) = self.pending_query_timeout.borrow_mut().take() {
            id.remove();
        }
        let next_gen = self.query_gen.get().wrapping_add(1);
        self.query_gen.set(next_gen);
        self.execute_query(next_gen);
    }

    fn clear_query_result(&self, status: &str) {
        self.query_tree_view.clear();
        self.last_query_result_json.borrow_mut().take();
        self.query_status_label.set_text(status);
        self.query_status_label.remove_css_class("query-error");
        self.set_query_action_buttons_sensitive(false);
    }

    fn set_query_action_buttons_sensitive(&self, sensitive: bool) {
        // Query bar layout: [entry, status_label, copy_btn, open_btn, close_btn]
        if let Some(copy_btn) = self
            .query_status_label
            .next_sibling()
            .and_then(|w| w.downcast::<gtk::Button>().ok())
        {
            copy_btn.set_sensitive(sensitive);
            if let Some(open_btn) = copy_btn
                .next_sibling()
                .and_then(|w| w.downcast::<gtk::Button>().ok())
            {
                open_btn.set_sensitive(sensitive);
            }
        }
    }

    fn execute_query(self: &Rc<Self>, expected_gen: u64) {
        let expr = self.query_entry.text().to_string();
        if expr.trim().is_empty() {
            self.query_entry.remove_css_class("error");
            self.clear_query_result("");
            return;
        }

        let Some(doc) = self.current_doc.borrow().clone() else {
            self.query_entry.remove_css_class("error");
            self.clear_query_result(&gettext("No valid JSON document"));
            return;
        };

        let tab_weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let expr_clone = expr.clone();
            let result = gio::spawn_blocking(move || {
                let res = jsonlens_core::evaluate_query(&doc, &expr_clone)?;
                let pretty = serde_json_pretty(&res.value);
                Ok::<_, jsonlens_core::QueryError>((res, pretty))
            })
            .await;

            let Some(tab) = tab_weak.upgrade() else {
                return;
            };
            if tab.query_gen.get() != expected_gen {
                return;
            }
            let Ok(outcome) = result else {
                return;
            };

            match outcome {
                Ok((res, pretty)) => {
                    tab.query_entry.remove_css_class("error");
                    tab.query_status_label.remove_css_class("query-error");
                    let label = match res.match_count {
                        0 => gettext("No matches"),
                        1 => gettext("1 match"),
                        n => format!("{n} {}", gettext("matches")),
                    };
                    tab.query_status_label.set_text(&label);
                    tab.last_query_result_json.borrow_mut().replace(pretty);
                    tab.query_tree_view.set_document(Arc::new(res.value));
                    tab.set_query_action_buttons_sensitive(true);
                    tab.query_history_store.record_success(&expr);
                }
                Err(err) => {
                    tab.query_entry.add_css_class("error");
                    tab.query_status_label.add_css_class("query-error");
                    tab.query_status_label.set_text(&err.message);
                    tab.query_tree_view.clear();
                    tab.last_query_result_json.borrow_mut().take();
                    tab.set_query_action_buttons_sensitive(false);
                }
            }
        });
    }

    fn refresh_history_popover(&self) {
        rebuild_query_history_list(
            &self.query_history_list,
            &self.query_history_store,
            &self.query_entry,
            &self.query_history_popover,
        );
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.container
    }

    pub fn view_stack(&self) -> &adw::ViewStack {
        &self.view_stack
    }

    pub fn raw_view(&self) -> &RawView {
        &self.raw_view
    }

    pub fn tree_view(&self) -> &JsonTreeView {
        &self.tree_view
    }

    pub fn doc_state(&self) -> DocState {
        self.doc_state.borrow().clone()
    }

    pub fn title(&self) -> String {
        self.title.borrow().clone()
    }

    pub fn file_path(&self) -> Option<String> {
        self.file_path.borrow().clone()
    }

    pub fn is_jsonl(&self) -> bool {
        self.is_jsonl.get()
    }

    pub fn is_large_source(&self) -> bool {
        self.is_large_source.get()
    }

    pub fn is_modified(&self) -> bool {
        self.is_modified.get()
    }

    pub fn edit_revision(&self) -> u64 {
        self.edit_revision.get()
    }

    /// Returns the authoritative document text as `Arc<str>` (never the empty editor
    /// buffer when a large file is backed by retained `source_text`).
    pub fn raw_text_arc(&self) -> Arc<str> {
        if let Some(src) = self.source_text.borrow().as_ref() {
            return Arc::clone(src);
        }
        Arc::from(self.raw_view.text())
    }

    pub fn raw_text(&self) -> String {
        if let Some(src) = self.source_text.borrow().as_ref() {
            return src.to_string();
        }
        self.raw_view.text()
    }

    /// Updates saved metadata and clears the modified flag only if no edits
    /// happened after `saved_revision` was captured.
    /// Returns `true` if the tab is clean after the save.
    pub fn mark_saved_if_revision(
        &self,
        saved_revision: u64,
        title: Option<&str>,
        file_path: Option<String>,
    ) -> bool {
        if let Some(name) = title.filter(|t| !t.is_empty()) {
            self.title.replace(name.to_owned());
        }
        if file_path.is_some() {
            self.file_path.replace(file_path);
        }
        let clean = should_mark_clean_after_save(saved_revision, self.edit_revision.get());
        if clean {
            self.is_modified.set(false);
        }
        (self.on_state_changed)();
        clean
    }

    pub fn is_empty(&self) -> bool {
        self.content_stack.visible_child_name().as_deref() == Some("empty")
    }

    pub fn is_viewing(&self) -> bool {
        self.content_stack.visible_child_name().as_deref() == Some("viewer")
    }

    pub fn has_raw_content(&self) -> bool {
        if let Some(src) = self.source_text.borrow().as_ref() {
            return !src.is_empty();
        }
        !self.raw_view.is_empty()
    }

    pub fn is_search_active(&self) -> bool {
        if self.view_stack.visible_child_name().as_deref() == Some("tree") {
            self.tree_view.is_search_active()
        } else {
            self.raw_view.search_bar().is_search_mode()
        }
    }

    pub fn is_query_active(&self) -> bool {
        self.query_revealer.reveals_child()
    }

    pub fn set_search_active(&self, active: bool) {
        if self.is_large_source.get()
            && self.view_stack.visible_child_name().as_deref() != Some("tree")
        {
            self.view_stack.set_visible_child_name("tree");
            self.tree_view.set_search_active(active);
            return;
        }
        if self.view_stack.visible_child_name().as_deref() == Some("tree") {
            self.tree_view.set_search_active(active);
        } else {
            self.raw_view.set_search_active(active);
        }
    }

    pub fn set_query_active(&self, active: bool) {
        self.query_revealer.set_reveal_child(active);
        if active {
            self.query_entry.grab_focus();
            self.query_entry.select_region(0, -1);
        }
    }

    pub fn show_view(&self, name: &str) {
        if self.is_viewing() {
            self.view_stack.set_visible_child_name(name);
            if name == "tree" {
                self.tree_view.list_view().grab_focus();
            }
        }
    }

    pub fn load_text(self: &Rc<Self>, text: &str, title: Option<&str>, file_path: Option<String>) {
        self.load_arc_text(Arc::from(text), title, file_path);
    }

    /// Loads an `Arc<str>` document without copying. Files over 1 MiB or containing a line
    /// longer than 100,000 bytes skip `GtkTextBuffer::set_text()` completely, parse off-thread,
    /// show a spinner, and open straight into Tree View with a read-only Raw fallback page.
    pub fn load_arc_text(
        self: &Rc<Self>,
        text: Arc<str>,
        title: Option<&str>,
        file_path: Option<String>,
    ) {
        let jsonl = file_path
            .as_deref()
            .is_some_and(jsonlens_core::is_jsonl_path)
            || title.is_some_and(jsonlens_core::is_jsonl_path);
        let large = is_large_source(&text);

        self.is_jsonl.set(jsonl);
        self.is_large_source.set(large);
        self.raw_view.set_jsonl_mode(jsonl);
        self.edit_revision
            .set(self.edit_revision.get().wrapping_add(1));
        self.is_modified.set(false);
        self.cached_spans.borrow_mut().take();
        self.last_parsed_revision.set(None);

        let display_title = title
            .filter(|t| !t.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| gettext("Untitled"));
        self.title.replace(display_title);
        self.file_path.replace(file_path);

        if large && !jsonl {
            let byte_len = text.len();
            self.source_text.replace(Some(Arc::clone(&text)));
            self.suppress_modified.set(true);
            self.raw_view.show_too_large_page(byte_len);
            self.suppress_modified.set(false);
            self.tree_view.set_show_in_raw_enabled(false);
            self.loading_label.set_label(&format!(
                "{} ({})",
                gettext("Loading JSON…"),
                jsonlens_core::format_bytes(byte_len)
            ));
            self.content_stack.set_visible_child_name("loading");
            (self.on_state_changed)();

            let rev = self.edit_revision.get();
            let tab_weak = Rc::downgrade(self);
            let worker_text = Arc::clone(&text);
            glib::spawn_future_local(async move {
                let parsed =
                    gio::spawn_blocking(move || jsonlens_core::parse_json_with_stats(&worker_text))
                        .await;
                let Some(tab) = tab_weak.upgrade() else {
                    return;
                };
                if tab.edit_revision.get() != rev {
                    return;
                }
                let Ok(outcome) = parsed else {
                    return;
                };
                match outcome {
                    Ok((value, stats)) => {
                        let doc = Arc::new(value);
                        tab.current_doc.borrow_mut().replace(Arc::clone(&doc));
                        tab.last_parsed_revision.set(Some(rev));
                        tab.doc_state.replace(DocState::Valid(stats));
                        tab.tree_view.set_document(doc);
                        tab.tree_view.set_show_in_raw_enabled(false);
                        tab.content_stack.set_visible_child_name("viewer");
                        tab.view_stack.set_visible_child_name("tree");
                        tab.schedule_query();
                    }
                    Err(err) => {
                        tab.current_doc.borrow_mut().take();
                        tab.last_parsed_revision.set(None);
                        tab.doc_state.replace(DocState::Invalid(err.clone()));
                        tab.tree_view.set_invalid(&err);
                        tab.content_stack.set_visible_child_name("viewer");
                        tab.view_stack.set_visible_child_name("tree");
                        tab.clear_query_result(&gettext("Fix JSON errors to run queries"));
                    }
                }
                (tab.on_state_changed)();
            });
            return;
        }

        if jsonl {
            self.raw_view.clear_error_banner();
            self.tree_view.set_show_in_raw_enabled(false);
            if large {
                self.source_text.replace(Some(Arc::clone(&text)));
                self.suppress_modified.set(true);
                self.raw_view.show_too_large_page(text.len());
                self.suppress_modified.set(false);
                self.loading_label.set_label(&format!(
                    "{} ({})",
                    gettext("Loading JSON Lines…"),
                    jsonlens_core::format_bytes(text.len())
                ));
                self.content_stack.set_visible_child_name("loading");
            } else {
                self.source_text.borrow_mut().take();
                self.raw_view.show_editor_page();
                self.suppress_modified.set(true);
                let _ = self.raw_view.set_text(&text);
                self.suppress_modified.set(false);
                self.content_stack.set_visible_child_name("viewer");
            }
            let rev = self.edit_revision.get();
            let tab_weak = Rc::downgrade(self);
            let worker_text = Arc::clone(&text);
            glib::spawn_future_local(async move {
                let parsed =
                    gio::spawn_blocking(move || jsonlens_core::parse_jsonl(&worker_text)).await;
                let Some(tab) = tab_weak.upgrade() else {
                    return;
                };
                if !tab.is_jsonl.get() || tab.edit_revision.get() != rev {
                    return;
                }
                let Ok(doc) = parsed else {
                    return;
                };
                let stats = doc.stats();
                let search_doc = Arc::new(doc.valid_values_array());
                tab.current_doc.borrow_mut().replace(search_doc);
                tab.tree_view.set_jsonl_records(&doc);
                if let Some(first_err) = doc.first_error.clone() {
                    if !large {
                        tab.raw_view.show_error(first_err);
                    }
                } else {
                    tab.raw_view.clear_error_banner();
                }
                tab.doc_state.replace(DocState::JsonLines {
                    valid_count: doc.valid_count,
                    error_count: doc.error_count,
                    stats,
                });
                tab.content_stack.set_visible_child_name("viewer");
                if large {
                    tab.view_stack.set_visible_child_name("tree");
                }
                tab.schedule_query();
                (tab.on_state_changed)();
            });
            (self.on_toast)(&gettext("Opened JSON Lines in read-only safe mode"));
            (self.on_state_changed)();
            return;
        }

        self.source_text.borrow_mut().take();
        self.raw_view.show_editor_page();
        self.suppress_modified.set(true);
        let highlighted = self.raw_view.set_text(&text);
        self.suppress_modified.set(false);
        self.content_stack.set_visible_child_name("viewer");
        self.raw_view.parse_now();

        if !highlighted {
            (self.on_toast)(&gettext(
                "Syntax highlighting paused for large or long-line JSON",
            ));
        }
        (self.on_state_changed)();
    }

    pub fn is_jump_available(&self) -> bool {
        !self.is_jsonl.get()
            && !self.is_large_source.get()
            && self.is_viewing()
            && matches!(self.doc_state.borrow().clone(), DocState::Valid(_))
            && self.last_parsed_revision.get() == Some(self.edit_revision.get())
    }

    pub fn is_tree_active(&self) -> bool {
        self.view_stack.visible_child_name().as_deref() == Some("tree")
    }

    async fn ensure_span_index(self: &Rc<Self>) -> Option<(Arc<String>, Arc<SpanIndex>)> {
        if !self.is_jump_available() {
            return None;
        }
        let rev = self.edit_revision.get();
        if let Some((cached_rev, text, index)) = self.cached_spans.borrow().as_ref() {
            if *cached_rev == rev {
                return Some((Arc::clone(text), Arc::clone(index)));
            }
        }

        let text = Arc::new(self.raw_view.text());
        let text_worker = Arc::clone(&text);
        let built = gio::spawn_blocking(move || SpanIndex::build(&text_worker)).await;
        if self.edit_revision.get() != rev {
            return None;
        }
        match built {
            Ok(Ok(idx)) => {
                let idx = Arc::new(idx);
                self.cached_spans
                    .borrow_mut()
                    .replace((rev, Arc::clone(&text), Arc::clone(&idx)));
                Some((text, idx))
            }
            _ => None,
        }
    }

    /// Jumps from the selected Tree node to its exact source span in Raw View.
    pub fn jump_to_raw(self: &Rc<Self>, path: Vec<PathSegment>) {
        if !self.is_jump_available() {
            (self.on_toast)(&gettext("Fix JSON errors before jumping to Raw View"));
            return;
        }
        let tab_weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(tab) = tab_weak.upgrade() else {
                return;
            };
            let Some((text, index)) = tab.ensure_span_index().await else {
                return;
            };
            if let Some(span) = index.span_for_path(&text, &path) {
                tab.view_stack.set_visible_child_name("raw");
                tab.raw_view.select_byte_span(
                    &text,
                    span.value_start as usize,
                    span.value_end as usize,
                );
            } else {
                (tab.on_toast)(&gettext("Could not locate node in source"));
            }
        });
    }

    /// Jumps from the current Raw View cursor to the enclosing node in Tree View.
    pub fn jump_to_tree(self: &Rc<Self>) {
        if !self.is_jump_available() {
            (self.on_toast)(&gettext("Fix JSON errors before jumping to Tree View"));
            return;
        }
        let (line, col) = self.raw_view.cursor_line_col();
        let tab_weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(tab) = tab_weak.upgrade() else {
                return;
            };
            let Some((text, index)) = tab.ensure_span_index().await else {
                return;
            };
            let byte_offset = line_col_to_byte_offset(&text, line, col);
            if let Some(path) = index.path_at_byte(&text, byte_offset) {
                tab.view_stack.set_visible_child_name("tree");
                tab.tree_view.reveal_path(&path);
                tab.tree_view.list_view().grab_focus();
            }
        });
    }

    /// Jumps between Tree and Raw view depending on which view is currently visible.
    pub fn jump_across_views(self: &Rc<Self>) {
        if self.is_tree_active() {
            if let Some(path) = self.tree_view.selected_path() {
                self.jump_to_raw(path);
            }
        } else {
            self.jump_to_tree();
        }
    }

    /// Replaces the raw text with an already-parsed formatted/minified result to avoid re-parsing.
    pub fn apply_formatted(&self, text: &str, doc: Arc<JsonValue>, stats: DocumentStats) {
        self.suppress_modified.set(true);
        let highlighted = self.raw_view.set_text(text);
        self.suppress_modified.set(false);
        self.edit_revision
            .set(self.edit_revision.get().wrapping_add(1));
        self.is_modified.set(true);
        self.raw_view.cancel_pending_validation();
        self.current_doc.borrow_mut().replace(Arc::clone(&doc));
        self.last_parsed_revision
            .set(Some(self.edit_revision.get()));
        self.cached_spans.borrow_mut().take();
        self.doc_state.replace(DocState::Valid(stats));
        self.tree_view.set_document(doc);
        self.tree_view.set_show_in_raw_enabled(true);
        if !highlighted {
            (self.on_toast)(&gettext(
                "Syntax highlighting paused for large or long-line JSON",
            ));
        }
        (self.on_state_changed)();
    }

    pub fn set_error(&self, err: JsonError) {
        self.raw_view.show_error(err.clone());
        self.tree_view.set_invalid(&err);
        self.doc_state.replace(DocState::Invalid(err));
        (self.on_state_changed)();
    }
}

fn serde_json_pretty(value: &JsonValue) -> String {
    jsonlens_core::tree::raw_value_json(value)
}

fn rebuild_query_history_list(
    list: &gtk::Box,
    store: &QueryHistoryStore,
    entry: &gtk::Entry,
    popover: &gtk::Popover,
) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }

    let entries = store.entries();
    if entries.is_empty() {
        let empty = gtk::Label::builder()
            .label(gettext("No recent queries yet"))
            .xalign(0.0)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(6)
            .margin_end(6)
            .css_classes(["dim-label", "caption"])
            .build();
        list.append(&empty);
        return;
    }

    for expr in entries {
        let label = gtk::Label::builder()
            .label(&expr)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["monospace"])
            .build();
        let btn = gtk::Button::builder()
            .child(&label)
            .tooltip_text(&expr)
            .css_classes(["flat"])
            .build();
        let entry_weak = entry.downgrade();
        let popover_weak = popover.downgrade();
        btn.connect_clicked(move |_| {
            if let Some(e) = entry_weak.upgrade() {
                e.set_text(&expr);
                e.grab_focus();
                e.set_position(-1);
                e.emit_activate();
            }
            if let Some(p) = popover_weak.upgrade() {
                p.popdown();
            }
        });
        list.append(&btn);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_source_text_takes_precedence_over_empty_editor_buffer() {
        let original: Arc<str> = Arc::from("[{\"id\":1,\"emoji\":\"🚀\"}]");
        assert_eq!(
            resolve_document_source(Some(&original), "").as_bytes(),
            original.as_bytes()
        );
        assert_eq!(
            resolve_document_source(None, "{\"ok\":true}"),
            "{\"ok\":true}"
        );
    }
}
