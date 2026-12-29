use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib::subclass::prelude::*;
use gtk::{gdk, gio, glib, graphene};
use jsonlens_core::tree::{
    child_count, format_child_path_index, format_child_path_key, is_expandable, raw_value_json,
    resolve_value, value_kind, value_preview, PathSegment, ValueKind,
};
use jsonlens_core::{JsonError, JsonValue};

const MAX_EXPAND_NODES: usize = 1500;
const TYPE_CSS_CLASSES: &[&str] = &[
    "json-object",
    "json-array",
    "json-string",
    "json-number",
    "json-bool",
    "json-null",
];

struct NodeData {
    doc: Arc<JsonValue>,
    segments: Vec<PathSegment>,
    key_display: String,
    raw_key: Option<String>,
    is_index: bool,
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
            doc,
            segments: Vec::new(),
            key_display: "$".to_string(),
            raw_key: None,
            is_index: true,
            value_preview,
            value_kind,
            child_count,
            json_path: "$".to_string(),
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

    pub fn raw_value_json(&self) -> Option<String> {
        let borrow = self.imp().data.borrow();
        let data = borrow.as_ref()?;
        let val = resolve_value(&data.doc, &data.segments)?;
        Some(raw_value_json(val))
    }

    /// Lazily materializes immediate children when a user expands this node.
    pub fn build_children_model(&self) -> Option<gio::ListModel> {
        let borrow = self.imp().data.borrow();
        let data = borrow.as_ref()?;
        let value = resolve_value(&data.doc, &data.segments)?;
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
                        doc: Arc::clone(&data.doc),
                        segments,
                        key_display: format!("{key}:"),
                        raw_key: Some(key.clone()),
                        is_index: false,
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
                        doc: Arc::clone(&data.doc),
                        segments,
                        key_display: format!("[{idx}]"),
                        raw_key: None,
                        is_index: true,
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

/// Lazy, collapsible JSON tree view backed by `GtkTreeListModel` + `GtkListView` with breadcrumbs.
pub struct JsonTreeView {
    stack: gtk::Stack,
    root_store: gio::ListStore,
    tree_model: gtk::TreeListModel,
    selection: gtk::SingleSelection,
    list_view: gtk::ListView,
    breadcrumb_bar: Option<gtk::ScrolledWindow>,
    breadcrumb_box: Option<gtk::Box>,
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

        let action_group = gio::SimpleActionGroup::new();
        Self::setup_context_actions(&action_group, &list_view, &context_row, &on_toast);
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

            let Some(row_box) = expander
                .child()
                .and_then(|w| w.downcast::<gtk::Box>().ok())
            else {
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
            value_label.add_css_class(node.value_kind().css_class());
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
                let (Some(bar), Some(bc), Some(lv)) =
                    (bc_bar_weak.upgrade(), bc_weak.upgrade(), list_view_weak.upgrade())
                else {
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
            .description(gettext("Fix syntax errors in Raw View to explore the tree."))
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

        let copy_section = gio::Menu::new();
        copy_section.append(Some(&gettext("Copy Key")), Some("tree.copy-key"));
        copy_section.append(Some(&gettext("Copy Value")), Some("tree.copy-value"));
        copy_section.append(Some(&gettext("Copy Path")), Some("tree.copy-path"));
        menu.append_section(None, &copy_section);

        let tree_section = gio::Menu::new();
        tree_section.append(Some(&gettext("Expand Subtree")), Some("tree.expand-subtree"));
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
    ) {
        let copy_key = gio::SimpleAction::new("copy-key", None);
        {
            let context_row = Rc::clone(context_row);
            let list_view_weak = list_view.downgrade();
            let on_toast = Rc::clone(on_toast);
            copy_key.connect_activate(move |_, _| {
                if let (Some(node), Some(lv)) = (current_node(&context_row), list_view_weak.upgrade())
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
                if let (Some(node), Some(lv)) = (current_node(&context_row), list_view_weak.upgrade())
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
                if let (Some(node), Some(lv)) = (current_node(&context_row), list_view_weak.upgrade())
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

    /// Replaces the tree document lazily, expanding only the root level with no heavy tint.
    pub fn set_document(&self, doc: Arc<JsonValue>) {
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

    pub fn clear(&self) {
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
