use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib::subclass::prelude::*;
use gtk::{gdk, gio, glib, graphene};
use jsonlens_core::tree::{
    child_count, child_index, format_child_path_index, format_child_path_key, is_expandable,
    raw_value_json, resolve_value, value_kind, value_preview, PathSegment, ValueKind,
};
use jsonlens_core::{JsonError, JsonValue, TreeMatch, TreeSearchOptions, DEFAULT_MAX_TREE_MATCHES};

const MAX_EXPAND_NODES: usize = 1500;
const TREE_SEARCH_DEBOUNCE: Duration = Duration::from_millis(150);
const TYPE_CSS_CLASSES: &[&str] = &[
    "json-object",
    "json-array",
    "json-string",
    "json-number",
    "json-bool",
    "json-null",
];

struct NodeData {
    doc: Option<Arc<JsonValue>>,
    segments: Vec<PathSegment>,
    key_display: String,
    raw_key: Option<String>,
    is_index: bool,
    is_error: bool,
    value_preview: String,
    value_kind: ValueKind,
    child_count: usize,
    json_path: String,
}

mod node_imp {
    use super::*;

    #[derive(Default)]
    pub struct JsonNodeObject {
        pub(super) data: RefCell<Option<NodeData>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for JsonNodeObject {
        const NAME: &'static str = "JsonNodeObject";
        type Type = super::JsonNodeObject;
        type ParentType = glib::Object;
    }

    impl ObjectImpl for JsonNodeObject {}
}

glib::wrapper! {
    /// Lightweight GObject representing a single JSON node backed by a shared `Arc<JsonValue>`.
    pub struct JsonNodeObject(ObjectSubclass<node_imp::JsonNodeObject>);
}

impl JsonNodeObject {
    fn from_data(data: NodeData) -> Self {
        let obj: Self = glib::Object::new();
        obj.imp().data.replace(Some(data));
        obj
    }

    pub fn new_root(doc: Arc<JsonValue>) -> Self {
        let value_preview = value_preview(&doc);
        let value_kind = value_kind(&doc);
        let child_count = child_count(&doc);
        Self::from_data(NodeData {
            doc: Some(doc),
            segments: Vec::new(),
            key_display: "$".to_string(),
            raw_key: None,
            is_index: true,
            is_error: false,
            value_preview,
            value_kind,
            child_count,
            json_path: "$".to_string(),
        })
    }

    pub fn new_jsonl_record(line_number: usize, doc: Arc<JsonValue>) -> Self {
        let value_preview = value_preview(&doc);
        let value_kind = value_kind(&doc);
        let child_count = child_count(&doc);
        Self::from_data(NodeData {
            doc: Some(doc),
            segments: Vec::new(),
            key_display: format!("Line {line_number}:"),
            raw_key: Some(format!("Line {line_number}")),
            is_index: true,
            is_error: false,
            value_preview,
            value_kind,
            child_count,
            json_path: format!("$[line {line_number}]"),
        })
    }

    pub fn new_jsonl_error(line_number: usize, err: &JsonError) -> Self {
        Self::from_data(NodeData {
            doc: None,
            segments: Vec::new(),
            key_display: format!("Line {line_number}:"),
            raw_key: Some(format!("Line {line_number}")),
            is_index: true,
            is_error: true,
            value_preview: format!("⚠ {}", err.message),
            value_kind: ValueKind::Null,
            child_count: 0,
            json_path: format!("$[line {line_number}]"),
        })
    }

    pub fn key_display(&self) -> String {
        self.imp()
            .data
            .borrow()
            .as_ref()
            .map(|d| d.key_display.clone())
            .unwrap_or_default()
    }

    pub fn breadcrumb_label(&self) -> String {
        self.imp()
            .data
            .borrow()
            .as_ref()
            .map(|d| d.raw_key.clone().unwrap_or_else(|| d.key_display.clone()))
            .unwrap_or_else(|| "$".to_string())
    }

    pub fn copy_key_text(&self) -> String {
        self.breadcrumb_label()
    }

    pub fn is_index(&self) -> bool {
        self.imp()
            .data
            .borrow()
            .as_ref()
            .is_some_and(|d| d.is_index)
    }

    pub fn is_error(&self) -> bool {
        self.imp()
            .data
            .borrow()
            .as_ref()
            .is_some_and(|d| d.is_error)
    }

    pub fn value_preview(&self) -> String {
        self.imp()
            .data
            .borrow()
            .as_ref()
            .map(|d| d.value_preview.clone())
            .unwrap_or_default()
    }

    pub fn value_kind(&self) -> ValueKind {
        self.imp()
            .data
            .borrow()
            .as_ref()
            .map(|d| d.value_kind)
            .unwrap_or(ValueKind::Null)
    }

    pub fn child_count(&self) -> usize {
        self.imp()
            .data
            .borrow()
            .as_ref()
            .map(|d| d.child_count)
            .unwrap_or(0)
    }

    pub fn is_expandable(&self) -> bool {
        self.child_count() > 0
    }

    pub fn json_path(&self) -> String {
        self.imp()
            .data
            .borrow()
            .as_ref()
            .map(|d| d.json_path.clone())
            .unwrap_or_else(|| "$".to_string())
    }

    pub fn path_segments(&self) -> Vec<PathSegment> {
        self.imp()
            .data
            .borrow()
            .as_ref()
            .map(|d| d.segments.clone())
            .unwrap_or_default()
    }

    pub fn raw_value_json(&self) -> Option<String> {
        let borrow = self.imp().data.borrow();
        let data = borrow.as_ref()?;
        let doc = data.doc.as_ref()?;
        let val = resolve_value(doc, &data.segments)?;
        Some(raw_value_json(val))
    }

    /// Lazily materializes immediate children when a user expands this node.
    pub fn build_children_model(&self) -> Option<gio::ListModel> {
        let borrow = self.imp().data.borrow();
        let data = borrow.as_ref()?;
        let doc = data.doc.as_ref()?;
        let value = resolve_value(doc, &data.segments)?;
        if !is_expandable(value) {
            return None;
        }

        let store = gio::ListStore::new::<JsonNodeObject>();
        match value {
            JsonValue::Object(map) => {
                for (key, child_val) in map {
                    let mut segments = Vec::with_capacity(data.segments.len() + 1);
                    segments.extend(data.segments.iter().cloned());
                    segments.push(PathSegment::Key(key.clone()));

                    let node = Self::from_data(NodeData {
                        doc: Some(Arc::clone(doc)),
                        segments,
                        key_display: format!("{key}:"),
                        raw_key: Some(key.clone()),
                        is_index: false,
                        is_error: false,
                        value_preview: value_preview(child_val),
                        value_kind: value_kind(child_val),
                        child_count: child_count(child_val),
                        json_path: format_child_path_key(&data.json_path, key),
                    });
                    store.append(&node);
                }
            }
            JsonValue::Array(items) => {
                for (idx, child_val) in items.iter().enumerate() {
                    let mut segments = Vec::with_capacity(data.segments.len() + 1);
                    segments.extend(data.segments.iter().cloned());
                    segments.push(PathSegment::Index(idx));

                    let node = Self::from_data(NodeData {
                        doc: Some(Arc::clone(doc)),
                        segments,
                        key_display: format!("[{idx}]"),
                        raw_key: None,
                        is_index: true,
                        is_error: false,
                        value_preview: value_preview(child_val),
                        value_kind: value_kind(child_val),
                        child_count: child_count(child_val),
                        json_path: format_child_path_index(&data.json_path, idx),
                    });
                    store.append(&node);
                }
            }
            _ => return None,
        }

        Some(store.upcast())
    }
}

type ToastCallback = Rc<dyn Fn(&str)>;
type ShowInRawCallback = Rc<dyn Fn(Vec<PathSegment>)>;
type ShowInRawSlot = Rc<RefCell<Option<ShowInRawCallback>>>;

struct TreeSearchState {
    search_bar: gtk::SearchBar,
    search_entry: gtk::SearchEntry,
    match_label: gtk::Label,
    keys_toggle: gtk::ToggleButton,
    values_toggle: gtk::ToggleButton,
    case_toggle: gtk::ToggleButton,
    regex_toggle: gtk::ToggleButton,
    matches: Rc<RefCell<Vec<TreeMatch>>>,
    current_idx: Rc<Cell<Option<usize>>>,
    truncated: Rc<Cell<bool>>,
    search_gen: Rc<Cell<u64>>,
    cancel_flag: Rc<RefCell<Arc<AtomicBool>>>,
    pending_timeout: Rc<RefCell<Option<glib::SourceId>>>,
    current_doc: Rc<RefCell<Option<Arc<JsonValue>>>>,
    jsonl_valid_rows: Rc<RefCell<Option<Vec<u32>>>>,
    tree_model: gtk::TreeListModel,
    selection: gtk::SingleSelection,
    list_view: gtk::ListView,
}

impl TreeSearchState {
    fn cancel_in_flight(&self) {
        if let Some(id) = self.pending_timeout.borrow_mut().take() {
            id.remove();
        }
        self.cancel_flag.borrow().store(true, Ordering::Relaxed);
        self.search_gen.set(self.search_gen.get().wrapping_add(1));
    }

    fn schedule_search(&self) {
        self.cancel_in_flight();

        let query = self.search_entry.text().to_string();
        if query.is_empty() {
            self.matches.borrow_mut().clear();
            self.current_idx.set(None);
            self.truncated.set(false);
            self.match_label.set_text("");
            self.search_entry.remove_css_class("error");
            return;
        }

        let Some(doc) = self.current_doc.borrow().clone() else {
            self.matches.borrow_mut().clear();
            self.current_idx.set(None);
            self.truncated.set(false);
            self.match_label.set_text("");
            return;
        };

        let expected_gen = self.search_gen.get();
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_flag.replace(Arc::clone(&cancel));

        let opts = TreeSearchOptions {
            query,
            case_sensitive: self.case_toggle.is_active(),
            regex: self.regex_toggle.is_active(),
            match_keys: self.keys_toggle.is_active(),
            match_values: self.values_toggle.is_active(),
        };

        let matches_ref = Rc::clone(&self.matches);
        let current_idx = Rc::clone(&self.current_idx);
        let truncated_ref = Rc::clone(&self.truncated);
        let search_gen = Rc::clone(&self.search_gen);
        let pending_timeout = Rc::clone(&self.pending_timeout);
        let label_weak = self.match_label.downgrade();
        let entry_weak = self.search_entry.downgrade();
        let tree_model = self.tree_model.clone();
        let selection = self.selection.clone();
        let list_view_weak = self.list_view.downgrade();
        let doc_for_reveal = Arc::clone(&doc);
        let jsonl_valid_rows = Rc::clone(&self.jsonl_valid_rows);

        let source_id = glib::timeout_add_local_once(TREE_SEARCH_DEBOUNCE, move || {
            pending_timeout.borrow_mut().take();
            let doc_worker = Arc::clone(&doc);
            let cancel_worker = Arc::clone(&cancel);

            glib::spawn_future_local(async move {
                let result = gio::spawn_blocking(move || {
                    jsonlens_core::search_tree(
                        &doc_worker,
                        &opts,
                        &cancel_worker,
                        DEFAULT_MAX_TREE_MATCHES,
                    )
                })
                .await;

                if search_gen.get() != expected_gen {
                    return;
                }
                let Ok(outcome) = result else {
                    return;
                };

                match outcome {
                    Ok(res) if res.cancelled => {}
                    Ok(res) => {
                        let total = res.matches.len();
                        truncated_ref.set(res.truncated);
                        matches_ref.replace(res.matches);

                        if total == 0 {
                            current_idx.set(None);
                            if let Some(lv) = list_view_weak.upgrade() {
                                apply_match_highlight_classes(&lv, false, false);
                            }
                            if let Some(lbl) = label_weak.upgrade() {
                                lbl.set_text(&gettext("No matches"));
                            }
                            if let Some(entry) = entry_weak.upgrade() {
                                entry.add_css_class("error");
                            }
                        } else {
                            if let Some(entry) = entry_weak.upgrade() {
                                entry.remove_css_class("error");
                            }
                            current_idx.set(Some(0));
                            if let Some(m) = matches_ref.borrow().first() {
                                if let Some(lv) = list_view_weak.upgrade() {
                                    apply_match_highlight_classes(
                                        &lv,
                                        m.matched_key,
                                        m.matched_value,
                                    );
                                    reveal_and_select(
                                        &tree_model,
                                        &selection,
                                        &lv,
                                        &doc_for_reveal,
                                        &m.path,
                                        jsonl_valid_rows.borrow().as_deref(),
                                    );
                                }
                            }
                            if let Some(lbl) = label_weak.upgrade() {
                                update_tree_match_label(&lbl, 0, total, res.truncated);
                            }
                        }
                    }
                    Err(_) => {
                        matches_ref.borrow_mut().clear();
                        current_idx.set(None);
                        truncated_ref.set(false);
                        if let Some(lbl) = label_weak.upgrade() {
                            lbl.set_text(&gettext("Invalid regex"));
                        }
                        if let Some(entry) = entry_weak.upgrade() {
                            entry.add_css_class("error");
                        }
                    }
                }
            });
        });

        self.pending_timeout.borrow_mut().replace(source_id);
    }

    fn step_match(&self, forward: bool) {
        let total = self.matches.borrow().len();
        if total == 0 {
            return;
        }
        let next_idx = match self.current_idx.get() {
            Some(cur) if forward => (cur + 1) % total,
            Some(cur) => (cur + total - 1) % total,
            None => 0,
        };
        self.current_idx.set(Some(next_idx));

        let match_opt = self.matches.borrow().get(next_idx).cloned();
        let doc_opt = self.current_doc.borrow().clone();
        if let (Some(m), Some(doc)) = (match_opt, doc_opt) {
            apply_match_highlight_classes(&self.list_view, m.matched_key, m.matched_value);
            reveal_and_select(
                &self.tree_model,
                &self.selection,
                &self.list_view,
                &doc,
                &m.path,
                self.jsonl_valid_rows.borrow().as_deref(),
            );
        }
        update_tree_match_label(&self.match_label, next_idx, total, self.truncated.get());
    }
}

/// Lazy, collapsible JSON tree view backed by `GtkTreeListModel` + `GtkListView` with breadcrumbs.
pub struct JsonTreeView {
    stack: gtk::Stack,
    root_store: gio::ListStore,
    tree_model: gtk::TreeListModel,
    selection: gtk::SingleSelection,
    list_view: gtk::ListView,
    breadcrumb_bar: Option<gtk::ScrolledWindow>,
    breadcrumb_box: Option<gtk::Box>,
    search_state: Option<Rc<TreeSearchState>>,
    show_in_raw_cb: ShowInRawSlot,
    action_group: gio::SimpleActionGroup,
    current_doc: Rc<RefCell<Option<Arc<JsonValue>>>>,
    invalid_page: adw::StatusPage,
    popover: gtk::PopoverMenu,
}

impl JsonTreeView {
    pub fn new(on_toast: ToastCallback, on_switch_raw: Rc<dyn Fn()>) -> Self {
        Self::new_with_options(on_toast, on_switch_raw, true)
    }

    pub fn new_compact(on_toast: ToastCallback) -> Self {
        Self::new_with_options(on_toast, Rc::new(|| {}), false)
    }

    fn new_with_options(
        on_toast: ToastCallback,
        on_switch_raw: Rc<dyn Fn()>,
        show_breadcrumb: bool,
    ) -> Self {
        let root_store = gio::ListStore::new::<JsonNodeObject>();
        let tree_model = gtk::TreeListModel::new(root_store.clone(), false, false, |item| {
            item.downcast_ref::<JsonNodeObject>()
                .and_then(JsonNodeObject::build_children_model)
        });
        // Disable autoselect so the root row doesn't render with a heavy accent selection tint on load.
        let selection = gtk::SingleSelection::builder()
            .model(&tree_model)
            .autoselect(false)
            .can_unselect(true)
            .build();

        let context_row: Rc<RefCell<Option<gtk::TreeListRow>>> = Rc::new(RefCell::new(None));

        let popover_menu = Self::build_context_menu();
        let popover = gtk::PopoverMenu::from_model(Some(&popover_menu));
        popover.set_has_arrow(false);

        let factory = gtk::SignalListItemFactory::new();

        let list_view = gtk::ListView::builder()
            .model(&selection)
            .factory(&factory)
            .single_click_activate(false)
            .vexpand(show_breadcrumb)
            .hexpand(true)
            .css_classes(["json-tree-list"])
            .build();

        popover.set_parent(&list_view);

        let show_in_raw_cb: ShowInRawSlot = Rc::new(RefCell::new(None));
        let current_doc: Rc<RefCell<Option<Arc<JsonValue>>>> = Rc::new(RefCell::new(None));

        let action_group = gio::SimpleActionGroup::new();
        Self::setup_context_actions(
            &action_group,
            &list_view,
            &context_row,
            &on_toast,
            &show_in_raw_cb,
        );
        list_view.insert_action_group("tree", Some(&action_group));

        // Double-click or Enter toggles expand/collapse.
        {
            let selection_clone = selection.clone();
            list_view.connect_activate(move |_, pos| {
                if let Some(row) = selection_clone
                    .item(pos)
                    .and_then(|item| item.downcast::<gtk::TreeListRow>().ok())
                {
                    if row.is_expandable() {
                        row.set_expanded(!row.is_expanded());
                    }
                }
            });
        }

        // Row setup.
        {
            let list_view_weak = list_view.downgrade();
            let selection_clone = selection.clone();
            let popover_weak = popover.downgrade();
            let context_row_clone = Rc::clone(&context_row);
            let action_group_clone = action_group.clone();

            factory.connect_setup(move |_, obj| {
                let Some(list_item) = obj.downcast_ref::<gtk::ListItem>() else {
                    return;
                };

                let key_label = gtk::Label::builder()
                    .xalign(0.0)
                    .valign(gtk::Align::Center)
                    .css_classes(["json-key"])
                    .build();

                let value_label = gtk::Label::builder()
                    .xalign(0.0)
                    .valign(gtk::Align::Center)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .hexpand(true)
                    .css_classes(["json-value"])
                    .build();

                let row_box = gtk::Box::builder()
                    .orientation(gtk::Orientation::Horizontal)
                    .spacing(6)
                    .hexpand(true)
                    .build();
                row_box.append(&key_label);
                row_box.append(&value_label);

                let expander = gtk::TreeExpander::builder()
                    .child(&row_box)
                    .indent_for_depth(true)
                    .indent_for_icon(true)
                    .build();

                // Right-click context popover.
                let right_click = gtk::GestureClick::builder()
                    .button(gdk::BUTTON_SECONDARY)
                    .build();
                let list_item_weak = list_item.downgrade();
                let list_view_weak = list_view_weak.clone();
                let selection_clone = selection_clone.clone();
                let popover_weak = popover_weak.clone();
                let context_row = Rc::clone(&context_row_clone);
                let action_group = action_group_clone.clone();
                let row_box_weak = row_box.downgrade();

                right_click.connect_pressed(move |_, _, x, y| {
                    let (Some(list_item), Some(list_view), Some(popover), Some(row_box)) = (
                        list_item_weak.upgrade(),
                        list_view_weak.upgrade(),
                        popover_weak.upgrade(),
                        row_box_weak.upgrade(),
                    ) else {
                        return;
                    };

                    let pos = list_item.position();
                    selection_clone.set_selected(pos);

                    let Some(row) = list_item
                        .item()
                        .and_then(|i| i.downcast::<gtk::TreeListRow>().ok())
                    else {
                        return;
                    };

                    let expandable = row.is_expandable();
                    let expanded = row.is_expanded();
                    for (name, enabled) in [
                        ("expand-subtree", expandable),
                        ("collapse-subtree", expandable && expanded),
                    ] {
                        if let Some(action) = action_group
                            .lookup_action(name)
                            .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
                        {
                            action.set_enabled(enabled);
                        }
                    }

                    context_row.borrow_mut().replace(row);

                    let point = graphene::Point::new(x as f32, y as f32);
                    if let Some(target) = row_box.compute_point(&list_view, &point) {
                        popover.set_pointing_to(Some(&gdk::Rectangle::new(
                            target.x() as i32,
                            target.y() as i32,
                            1,
                            1,
                        )));
                        popover.popup();
                    }
                });
                row_box.add_controller(right_click);

                list_item.set_child(Some(&expander));
            });
        }

        // Row bind.
        factory.connect_bind(|_, obj| {
            let Some(list_item) = obj.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let Some(expander) = list_item
                .child()
                .and_then(|w| w.downcast::<gtk::TreeExpander>().ok())
            else {
                return;
            };
            let Some(tree_row) = list_item
                .item()
                .and_then(|i| i.downcast::<gtk::TreeListRow>().ok())
            else {
                return;
            };
            let Some(node) = tree_row
                .item()
                .and_then(|i| i.downcast::<JsonNodeObject>().ok())
            else {
                return;
            };

            expander.set_list_row(Some(&tree_row));
            expander.set_hide_expander(!node.is_expandable());

            let Some(row_box) = expander.child().and_then(|w| w.downcast::<gtk::Box>().ok()) else {
                return;
            };
            let Some(key_label) = row_box
                .first_child()
                .and_then(|w| w.downcast::<gtk::Label>().ok())
            else {
                return;
            };
            let Some(value_label) = key_label
                .next_sibling()
                .and_then(|w| w.downcast::<gtk::Label>().ok())
            else {
                return;
            };

            key_label.set_text(&node.key_display());
            if node.is_index() {
                key_label.remove_css_class("json-key");
                key_label.add_css_class("json-key-index");
            } else {
                key_label.remove_css_class("json-key-index");
                key_label.add_css_class("json-key");
            }

            for class in TYPE_CSS_CLASSES {
                value_label.remove_css_class(class);
            }
            value_label.remove_css_class("status-invalid");
            if node.is_error() {
                value_label.add_css_class("status-invalid");
            } else {
                value_label.add_css_class(node.value_kind().css_class());
            }
            value_label.set_text(&node.value_preview());
        });

        // Row unbind.
        factory.connect_unbind(|_, obj| {
            let Some(list_item) = obj.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            if let Some(expander) = list_item
                .child()
                .and_then(|w| w.downcast::<gtk::TreeExpander>().ok())
            {
                expander.set_list_row(None);
            }
        });

        let scrolled_window = gtk::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(show_breadcrumb)
            .child(&list_view)
            .build();
        if !show_breadcrumb {
            scrolled_window.set_min_content_height(96);
            scrolled_window.set_max_content_height(190);
            scrolled_window.set_propagate_natural_height(true);
        }

        let tree_container = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .vexpand(show_breadcrumb)
            .build();

        let search_state = if show_breadcrumb {
            let search_entry = gtk::SearchEntry::builder()
                .placeholder_text(gettext("Find keys or values…"))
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

            let keys_toggle = gtk::ToggleButton::builder()
                .label(gettext("Keys"))
                .active(true)
                .tooltip_text(gettext("Search Object Keys"))
                .css_classes(["search-toggle-btn"])
                .build();
            let values_toggle = gtk::ToggleButton::builder()
                .label(gettext("Values"))
                .active(true)
                .tooltip_text(gettext("Search Scalar Values"))
                .css_classes(["search-toggle-btn"])
                .build();
            let scope_box = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .css_classes(["linked"])
                .build();
            scope_box.append(&keys_toggle);
            scope_box.append(&values_toggle);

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
            search_row.append(&scope_box);
            search_row.append(&toggles_box);
            search_row.append(&close_button);

            let search_bar = gtk::SearchBar::builder()
                .child(&search_row)
                .show_close_button(false)
                .build();
            search_bar.connect_entry(&search_entry);

            tree_container.append(&search_bar);

            let state = Rc::new(TreeSearchState {
                search_bar,
                search_entry,
                match_label,
                keys_toggle,
                values_toggle,
                case_toggle,
                regex_toggle,
                matches: Rc::new(RefCell::new(Vec::new())),
                current_idx: Rc::new(Cell::new(None)),
                truncated: Rc::new(Cell::new(false)),
                search_gen: Rc::new(Cell::new(0)),
                cancel_flag: Rc::new(RefCell::new(Arc::new(AtomicBool::new(false)))),
                pending_timeout: Rc::new(RefCell::new(None)),
                current_doc: Rc::new(RefCell::new(None)),
                jsonl_valid_rows: Rc::new(RefCell::new(None)),
                tree_model: tree_model.clone(),
                selection: selection.clone(),
                list_view: list_view.clone(),
            });

            {
                let st = Rc::clone(&state);
                state
                    .search_entry
                    .connect_search_changed(move |_| st.schedule_search());
            }
            {
                let st = Rc::clone(&state);
                state
                    .keys_toggle
                    .connect_toggled(move |_| st.schedule_search());
            }
            {
                let st = Rc::clone(&state);
                state
                    .values_toggle
                    .connect_toggled(move |_| st.schedule_search());
            }
            {
                let st = Rc::clone(&state);
                state
                    .case_toggle
                    .connect_toggled(move |_| st.schedule_search());
            }
            {
                let st = Rc::clone(&state);
                state
                    .regex_toggle
                    .connect_toggled(move |_| st.schedule_search());
            }
            {
                let st = Rc::clone(&state);
                state
                    .search_entry
                    .connect_activate(move |_| st.step_match(true));
            }
            {
                let st = Rc::clone(&state);
                prev_button.connect_clicked(move |_| st.step_match(false));
            }
            {
                let st = Rc::clone(&state);
                next_button.connect_clicked(move |_| st.step_match(true));
            }
            {
                let st = Rc::clone(&state);
                let lv_weak = list_view.downgrade();
                close_button.connect_clicked(move |_| {
                    st.cancel_in_flight();
                    st.search_bar.set_search_mode(false);
                    if let Some(lv) = lv_weak.upgrade() {
                        lv.grab_focus();
                    }
                });
            }
            {
                let key_controller = gtk::EventControllerKey::new();
                let st = Rc::clone(&state);
                let lv_weak = list_view.downgrade();
                key_controller.connect_key_pressed(move |_, key, _, modifier| {
                    let shift = modifier.contains(gdk::ModifierType::SHIFT_MASK);
                    match key {
                        gdk::Key::Escape => {
                            st.cancel_in_flight();
                            st.search_bar.set_search_mode(false);
                            if let Some(lv) = lv_weak.upgrade() {
                                lv.grab_focus();
                            }
                            glib::Propagation::Stop
                        }
                        gdk::Key::Return | gdk::Key::KP_Enter if shift => {
                            st.step_match(false);
                            glib::Propagation::Stop
                        }
                        gdk::Key::Up => {
                            st.step_match(false);
                            glib::Propagation::Stop
                        }
                        gdk::Key::Down => {
                            st.step_match(true);
                            glib::Propagation::Stop
                        }
                        _ => glib::Propagation::Proceed,
                    }
                });
                state.search_entry.add_controller(key_controller);
            }

            Some(state)
        } else {
            None
        };

        let (breadcrumb_bar, breadcrumb_box) = if show_breadcrumb {
            let bc_box = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(2)
                .valign(gtk::Align::Center)
                .build();

            let bc_scroll = gtk::ScrolledWindow::builder()
                .vscrollbar_policy(gtk::PolicyType::Never)
                .hscrollbar_policy(gtk::PolicyType::Automatic)
                .hexpand(true)
                .visible(false)
                .css_classes(["breadcrumb-strip"])
                .child(&bc_box)
                .build();

            tree_container.append(&bc_scroll);

            let bc_bar_weak = bc_scroll.downgrade();
            let bc_weak = bc_box.downgrade();
            let list_view_weak = list_view.downgrade();
            let selection_clone = selection.clone();
            selection.connect_selected_item_notify(move |sel| {
                let (Some(bar), Some(bc), Some(lv)) = (
                    bc_bar_weak.upgrade(),
                    bc_weak.upgrade(),
                    list_view_weak.upgrade(),
                ) else {
                    return;
                };
                let row = sel
                    .selected_item()
                    .and_then(|item| item.downcast::<gtk::TreeListRow>().ok());
                Self::rebuild_breadcrumbs(&bar, &bc, row.as_ref(), &selection_clone, &lv);
            });

            (Some(bc_scroll), Some(bc_box))
        } else {
            (None, None)
        };

        tree_container.append(&scrolled_window);

        let switch_button = gtk::Button::builder()
            .label(gettext("Open Raw View"))
            .halign(gtk::Align::Center)
            .css_classes(["suggested-action", "pill"])
            .build();
        switch_button.connect_clicked(move |_| on_switch_raw());

        let invalid_page = adw::StatusPage::builder()
            .icon_name("dialog-warning-symbolic")
            .title(gettext("Invalid JSON"))
            .description(gettext(
                "Fix syntax errors in Raw View to explore the tree.",
            ))
            .child(&switch_button)
            .build();

        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .hexpand(true)
            .vexpand(show_breadcrumb)
            .build();
        stack.add_named(&tree_container, Some("tree"));
        stack.add_named(&invalid_page, Some("invalid"));
        stack.set_visible_child_name("tree");

        Self {
            stack,
            root_store,
            tree_model,
            selection,
            list_view,
            breadcrumb_bar,
            breadcrumb_box,
            search_state,
            show_in_raw_cb,
            action_group,
            current_doc,
            invalid_page,
            popover,
        }
    }

    fn rebuild_breadcrumbs(
        bar: &gtk::ScrolledWindow,
        container: &gtk::Box,
        selected_row: Option<&gtk::TreeListRow>,
        selection: &gtk::SingleSelection,
        list_view: &gtk::ListView,
    ) {
        while let Some(child) = container.first_child() {
            container.remove(&child);
        }

        let Some(row) = selected_row else {
            bar.set_visible(false);
            return;
        };

        let mut chain = Vec::new();
        let mut cursor = Some(row.clone());
        while let Some(current) = cursor {
            if let Some(node) = current
                .item()
                .and_then(|item| item.downcast::<JsonNodeObject>().ok())
            {
                chain.push((node.breadcrumb_label(), current.position()));
            }
            cursor = current.parent();
        }
        chain.reverse();

        // Hide the breadcrumb strip when only the root "$" node is selected.
        if chain.len() <= 1 {
            bar.set_visible(false);
            return;
        }

        bar.set_visible(true);

        let last_idx = chain.len().saturating_sub(1);
        for (idx, (label, pos)) in chain.into_iter().enumerate() {
            if idx > 0 {
                let sep = gtk::Label::builder()
                    .label("›")
                    .css_classes(["breadcrumb-sep"])
                    .build();
                container.append(&sep);
            }

            let btn = gtk::Button::builder()
                .label(&label)
                .css_classes(["flat", "breadcrumb-btn"])
                .build();
            if idx == last_idx {
                btn.add_css_class("heading");
            }

            let selection_clone = selection.clone();
            let list_view_weak = list_view.downgrade();
            btn.connect_clicked(move |_| {
                selection_clone.set_selected(pos);
                if let Some(lv) = list_view_weak.upgrade() {
                    lv.scroll_to(pos, gtk::ListScrollFlags::FOCUS, None);
                }
            });
            container.append(&btn);
        }
    }

    fn build_context_menu() -> gio::Menu {
        let menu = gio::Menu::new();

        let nav_section = gio::Menu::new();
        nav_section.append(Some(&gettext("Show in Raw")), Some("tree.show-in-raw"));
        menu.append_section(None, &nav_section);

        let copy_section = gio::Menu::new();
        copy_section.append(Some(&gettext("Copy Key")), Some("tree.copy-key"));
        copy_section.append(Some(&gettext("Copy Value")), Some("tree.copy-value"));
        copy_section.append(Some(&gettext("Copy Path")), Some("tree.copy-path"));
        menu.append_section(None, &copy_section);

        let tree_section = gio::Menu::new();
        tree_section.append(
            Some(&gettext("Expand Subtree")),
            Some("tree.expand-subtree"),
        );
        tree_section.append(
            Some(&gettext("Collapse Subtree")),
            Some("tree.collapse-subtree"),
        );
        menu.append_section(None, &tree_section);

        menu
    }

    fn setup_context_actions(
        group: &gio::SimpleActionGroup,
        list_view: &gtk::ListView,
        context_row: &Rc<RefCell<Option<gtk::TreeListRow>>>,
        on_toast: &ToastCallback,
        show_in_raw_cb: &ShowInRawSlot,
    ) {
        let show_in_raw = gio::SimpleAction::new("show-in-raw", None);
        show_in_raw.set_enabled(false);
        {
            let context_row = Rc::clone(context_row);
            let show_in_raw_cb = Rc::clone(show_in_raw_cb);
            show_in_raw.connect_activate(move |_, _| {
                if let Some(node) = current_node(&context_row) {
                    if let Some(cb) = show_in_raw_cb.borrow().as_ref() {
                        cb(node.path_segments());
                    }
                }
            });
        }

        let copy_key = gio::SimpleAction::new("copy-key", None);
        {
            let context_row = Rc::clone(context_row);
            let list_view_weak = list_view.downgrade();
            let on_toast = Rc::clone(on_toast);
            copy_key.connect_activate(move |_, _| {
                if let (Some(node), Some(lv)) =
                    (current_node(&context_row), list_view_weak.upgrade())
                {
                    let key = node.copy_key_text();
                    lv.clipboard().set_text(&key);
                    on_toast(&format!("{}: {key}", gettext("Copied key")));
                }
            });
        }

        let copy_value = gio::SimpleAction::new("copy-value", None);
        {
            let context_row = Rc::clone(context_row);
            let list_view_weak = list_view.downgrade();
            let on_toast = Rc::clone(on_toast);
            copy_value.connect_activate(move |_, _| {
                if let (Some(node), Some(lv)) =
                    (current_node(&context_row), list_view_weak.upgrade())
                {
                    if let Some(json) = node.raw_value_json() {
                        lv.clipboard().set_text(&json);
                        on_toast(&gettext("Copied value"));
                    }
                }
            });
        }

        let copy_path = gio::SimpleAction::new("copy-path", None);
        {
            let context_row = Rc::clone(context_row);
            let list_view_weak = list_view.downgrade();
            let on_toast = Rc::clone(on_toast);
            copy_path.connect_activate(move |_, _| {
                if let (Some(node), Some(lv)) =
                    (current_node(&context_row), list_view_weak.upgrade())
                {
                    let path = node.json_path();
                    lv.clipboard().set_text(&path);
                    on_toast(&format!("{}: {path}", gettext("Copied JSONPath")));
                }
            });
        }

        let expand_subtree = gio::SimpleAction::new("expand-subtree", None);
        {
            let context_row = Rc::clone(context_row);
            let on_toast = Rc::clone(on_toast);
            expand_subtree.connect_activate(move |_, _| {
                if let Some(row) = context_row.borrow().clone() {
                    let expanded = expand_subtree_limited(&row, MAX_EXPAND_NODES);
                    if expanded >= MAX_EXPAND_NODES {
                        on_toast(&format!(
                            "{} ({MAX_EXPAND_NODES})",
                            gettext("Expansion capped to keep UI responsive")
                        ));
                    }
                }
            });
        }

        let collapse_subtree = gio::SimpleAction::new("collapse-subtree", None);
        {
            let context_row = Rc::clone(context_row);
            collapse_subtree.connect_activate(move |_, _| {
                if let Some(row) = context_row.borrow().clone() {
                    collapse_subtree_recursive(&row);
                }
            });
        }

        group.add_action(&show_in_raw);
        group.add_action(&copy_key);
        group.add_action(&copy_value);
        group.add_action(&copy_path);
        group.add_action(&expand_subtree);
        group.add_action(&collapse_subtree);
    }

    pub fn widget(&self) -> &gtk::Stack {
        &self.stack
    }

    pub fn list_view(&self) -> &gtk::ListView {
        &self.list_view
    }

    pub fn search_bar(&self) -> Option<&gtk::SearchBar> {
        self.search_state.as_ref().map(|s| &s.search_bar)
    }

    pub fn is_search_active(&self) -> bool {
        self.search_state
            .as_ref()
            .is_some_and(|s| s.search_bar.is_search_mode())
    }

    pub fn set_search_active(&self, active: bool) {
        if let Some(ref st) = self.search_state {
            st.search_bar.set_search_mode(active);
            if active {
                st.search_entry.grab_focus();
                st.search_entry.select_region(0, -1);
            } else {
                st.cancel_in_flight();
                self.list_view.grab_focus();
            }
        }
    }

    pub fn set_on_show_in_raw(&self, callback: Rc<dyn Fn(Vec<PathSegment>)>) {
        self.show_in_raw_cb.replace(Some(callback));
    }

    pub fn set_show_in_raw_enabled(&self, enabled: bool) {
        if let Some(action) = self
            .action_group
            .lookup_action("show-in-raw")
            .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
        {
            action.set_enabled(enabled);
        }
    }

    pub fn selected_path(&self) -> Option<Vec<PathSegment>> {
        self.selection
            .selected_item()
            .and_then(|item| item.downcast::<gtk::TreeListRow>().ok())
            .and_then(|row| row.item())
            .and_then(|item| item.downcast::<JsonNodeObject>().ok())
            .map(|node| node.path_segments())
    }

    pub fn reveal_path(&self, path: &[PathSegment]) {
        if let Some(doc) = self.current_doc.borrow().clone() {
            reveal_and_select(
                &self.tree_model,
                &self.selection,
                &self.list_view,
                &doc,
                path,
                None,
            );
        }
    }

    /// Replaces the tree document lazily, expanding only the root level with no heavy tint.
    pub fn set_document(&self, doc: Arc<JsonValue>) {
        self.current_doc.replace(Some(Arc::clone(&doc)));
        if let Some(ref st) = self.search_state {
            st.cancel_in_flight();
            st.current_doc.replace(Some(Arc::clone(&doc)));
            st.jsonl_valid_rows.borrow_mut().take();
            if st.search_bar.is_search_mode() && !st.search_entry.text().is_empty() {
                st.schedule_search();
            }
        }

        let root_node = JsonNodeObject::new_root(doc);
        let existing = self.root_store.n_items();
        self.root_store.splice(0, existing, &[root_node]);

        if let Some(root_row) = self.tree_model.child_row(0) {
            if root_row.is_expandable() {
                root_row.set_expanded(true);
            }
        }

        self.selection.set_selected(gtk::INVALID_LIST_POSITION);
        if let (Some(ref bar), Some(ref bc)) = (&self.breadcrumb_bar, &self.breadcrumb_box) {
            Self::rebuild_breadcrumbs(bar, bc, None, &self.selection, &self.list_view);
        }
        self.stack.set_visible_child_name("tree");
    }

    /// Populates the tree with JSON Lines records, keeping exact physical line numbers and
    /// displaying invalid lines inline without hiding valid records.
    pub fn set_jsonl_records(&self, doc: &jsonlens_core::JsonlDocument) {
        let search_doc = Arc::new(doc.valid_values_array());
        self.current_doc.replace(Some(Arc::clone(&search_doc)));

        let mut nodes = Vec::with_capacity(doc.records.len());
        let mut valid_rows = Vec::with_capacity(doc.valid_count);
        for (pos, record) in doc.records.iter().enumerate() {
            match &record.result {
                Ok(value) => {
                    valid_rows.push(pos as u32);
                    nodes.push(JsonNodeObject::new_jsonl_record(
                        record.line_number,
                        Arc::new(value.clone()),
                    ));
                }
                Err(err) => {
                    nodes.push(JsonNodeObject::new_jsonl_error(record.line_number, err));
                }
            }
        }

        if let Some(ref st) = self.search_state {
            st.cancel_in_flight();
            st.current_doc.replace(Some(search_doc));
            st.jsonl_valid_rows.replace(Some(valid_rows));
            if st.search_bar.is_search_mode() && !st.search_entry.text().is_empty() {
                st.schedule_search();
            }
        }

        let existing = self.root_store.n_items();
        self.root_store.splice(0, existing, &nodes);

        self.selection.set_selected(gtk::INVALID_LIST_POSITION);
        if let (Some(ref bar), Some(ref bc)) = (&self.breadcrumb_bar, &self.breadcrumb_box) {
            Self::rebuild_breadcrumbs(bar, bc, None, &self.selection, &self.list_view);
        }
        self.stack.set_visible_child_name("tree");
    }

    pub fn clear(&self) {
        self.current_doc.borrow_mut().take();
        if let Some(ref st) = self.search_state {
            st.cancel_in_flight();
            st.current_doc.borrow_mut().take();
            st.jsonl_valid_rows.borrow_mut().take();
            st.matches.borrow_mut().clear();
            st.current_idx.set(None);
            st.match_label.set_text("");
            apply_match_highlight_classes(&self.list_view, false, false);
        }
        self.root_store.remove_all();
        self.selection.set_selected(gtk::INVALID_LIST_POSITION);
        if let (Some(ref bar), Some(ref bc)) = (&self.breadcrumb_bar, &self.breadcrumb_box) {
            Self::rebuild_breadcrumbs(bar, bc, None, &self.selection, &self.list_view);
        }
        self.stack.set_visible_child_name("tree");
    }

    pub fn set_invalid(&self, err: &JsonError) {
        self.invalid_page.set_description(Some(&format!(
            "{}\n\n{}",
            gettext("Fix syntax errors in Raw View to explore the tree."),
            err
        )));
        self.stack.set_visible_child_name("invalid");
    }
}

impl Drop for JsonTreeView {
    fn drop(&mut self) {
        self.popover.unparent();
    }
}

fn apply_match_highlight_classes(list_view: &gtk::ListView, key: bool, value: bool) {
    if key {
        list_view.add_css_class("tree-match-key");
    } else {
        list_view.remove_css_class("tree-match-key");
    }
    if value {
        list_view.add_css_class("tree-match-value");
    } else {
        list_view.remove_css_class("tree-match-value");
    }
}

fn update_tree_match_label(label: &gtk::Label, idx: usize, total: usize, truncated: bool) {
    if truncated {
        label.set_text(&format!("{} / {total}+", idx + 1));
        label.set_tooltip_text(Some(&format!(
            "Showing first {DEFAULT_MAX_TREE_MATCHES} matches (limit reached)"
        )));
    } else {
        label.set_text(&format!("{} / {total}", idx + 1));
        label.set_tooltip_text(None);
    }
}

fn reveal_and_select(
    tree_model: &gtk::TreeListModel,
    selection: &gtk::SingleSelection,
    list_view: &gtk::ListView,
    root_doc: &JsonValue,
    path: &[PathSegment],
    jsonl_valid_rows: Option<&[u32]>,
) {
    let (mut current_row, mut current_val, segments) = if let Some(valid_rows) = jsonl_valid_rows {
        let Some(PathSegment::Index(valid_idx)) = path.first() else {
            return;
        };
        let Some(&root_pos) = valid_rows.get(*valid_idx) else {
            return;
        };
        let Some(row) = tree_model.child_row(root_pos) else {
            return;
        };
        let Some(val) = root_doc.get(*valid_idx) else {
            return;
        };
        (row, val, &path[1..])
    } else {
        let Some(row) = tree_model.child_row(0) else {
            return;
        };
        (row, root_doc, path)
    };

    for segment in segments {
        if !current_row.is_expandable() {
            return;
        }
        if !current_row.is_expanded() {
            current_row.set_expanded(true);
        }
        let Some(idx) = child_index(current_val, segment) else {
            return;
        };
        let Some(next_row) = current_row.child_row(idx as u32) else {
            return;
        };
        let Some(next_val) = (match segment {
            PathSegment::Key(key) => current_val.get(key.as_str()),
            PathSegment::Index(i) => current_val.get(*i),
        }) else {
            return;
        };
        current_row = next_row;
        current_val = next_val;
    }

    let pos = current_row.position();
    selection.set_selected(pos);
    list_view.scroll_to(
        pos,
        gtk::ListScrollFlags::FOCUS | gtk::ListScrollFlags::SELECT,
        None,
    );
}

fn current_node(context_row: &Rc<RefCell<Option<gtk::TreeListRow>>>) -> Option<JsonNodeObject> {
    context_row
        .borrow()
        .as_ref()
        .and_then(gtk::TreeListRow::item)
        .and_then(|item| item.downcast::<JsonNodeObject>().ok())
}

fn expand_subtree_limited(root: &gtk::TreeListRow, limit: usize) -> usize {
    let mut queue = VecDeque::new();
    queue.push_back(root.clone());
    let mut count = 0;

    while let Some(row) = queue.pop_front() {
        if count >= limit {
            break;
        }
        if !row.is_expandable() {
            continue;
        }
        row.set_expanded(true);
        count += 1;

        if let Some(children) = row.children() {
            let n = children.n_items();
            for i in 0..n {
                if count + queue.len() >= limit {
                    break;
                }
                if let Some(child_row) = row.child_row(i) {
                    if child_row.is_expandable() {
                        queue.push_back(child_row);
                    }
                }
            }
        }
    }

    count
}

fn collapse_subtree_recursive(row: &gtk::TreeListRow) {
    if !row.is_expanded() {
        return;
    }
    if let Some(children) = row.children() {
        let n = children.n_items();
        for i in 0..n {
            if let Some(child_row) = row.child_row(i) {
                if child_row.is_expanded() {
                    collapse_subtree_recursive(&child_row);
                }
            }
        }
    }
    row.set_expanded(false);
}
