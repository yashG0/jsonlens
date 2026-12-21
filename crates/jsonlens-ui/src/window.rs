use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, gio, glib};

use crate::raw_view::RawView;
use crate::tree_view::JsonTreeView;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/me/yashgaurkar/JsonLens/window.ui")]
    pub struct JsonlensWindow {
        #[template_child]
        pub toast_overlay: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub toolbar_view: TemplateChild<adw::ToolbarView>,
        #[template_child]
        pub title_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub window_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub content_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub view_stack: TemplateChild<adw::ViewStack>,
        #[template_child]
        pub tree_container: TemplateChild<gtk::Box>,
        #[template_child]
        pub raw_container: TemplateChild<gtk::Box>,

        pub raw_view: RefCell<Option<RawView>>,
        pub tree_view: RefCell<Option<JsonTreeView>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for JsonlensWindow {
        const NAME: &'static str = "JsonlensWindow";
        type Type = super::JsonlensWindow;
        type ParentType = adw::ApplicationWindow;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for JsonlensWindow {
        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            let raw_view = RawView::new();
            self.raw_container.append(raw_view.widget());

            let on_toast = {
                let obj_weak = obj.downgrade();
                Rc::new(move |msg: &str| {
                    if let Some(window) = obj_weak.upgrade() {
                        window.show_toast(msg);
                    }
                })
            };

            let on_switch_raw = {
                let obj_weak = obj.downgrade();
                Rc::new(move || {
                    if let Some(window) = obj_weak.upgrade() {
                        window.show_view("raw");
                    }
                })
            };

            let tree_view = JsonTreeView::new(on_toast, on_switch_raw);
            self.tree_container.append(tree_view.widget());

            // Single off-thread parse inside RawView drives both the error banner and Tree View.
            {
                let obj_weak = obj.downgrade();
                raw_view.set_on_parsed(Rc::new(move |parsed| {
                    let Some(window) = obj_weak.upgrade() else {
                        return;
                    };
                    let tree_ref = window.imp().tree_view.borrow();
                    let Some(tv) = tree_ref.as_ref() else {
                        return;
                    };
                    match parsed {
                        None => tv.clear(),
                        Some(Ok(doc)) => tv.set_document(doc),
                        Some(Err(err)) => tv.set_invalid(&err),
                    }
                }));
            }

            {
                let obj_weak = obj.downgrade();
                raw_view.buffer().connect_changed(move |_| {
                    if let Some(window) = obj_weak.upgrade() {
                        window.update_document_actions();
                    }
                });
            }

            // Keep win.search stateful action synced when user closes search bar via Escape/close button.
            {
                let obj_weak = obj.downgrade();
                raw_view
                    .search_bar()
                    .connect_search_mode_enabled_notify(move |bar| {
                        if let Some(window) = obj_weak.upgrade() {
                            if let Some(action) = window
                                .lookup_action("search")
                                .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
                            {
                                let enabled = bar.is_search_mode();
                                if action.state().and_then(|s| s.get::<bool>()) != Some(enabled) {
                                    action.set_state(&enabled.to_variant());
                                }
                            }
                        }
                    });
            }

            self.raw_view.replace(Some(raw_view));
            self.tree_view.replace(Some(tree_view));

            obj.setup_actions();
            obj.setup_drop_target();
            obj.setup_paste_shortcut();
            obj.update_document_actions();
        }
    }

    impl WidgetImpl for JsonlensWindow {}
    impl WindowImpl for JsonlensWindow {}
    impl ApplicationWindowImpl for JsonlensWindow {}
    impl AdwApplicationWindowImpl for JsonlensWindow {}
}

glib::wrapper! {
    pub struct JsonlensWindow(ObjectSubclass<imp::JsonlensWindow>)
        @extends gtk::Widget, gtk::Window, gtk::ApplicationWindow, adw::ApplicationWindow,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable,
                    gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

impl JsonlensWindow {
    pub fn new<P: IsA<gtk::Application>>(application: &P) -> Self {
        glib::Object::builder()
            .property("application", application)
            .build()
    }

    fn setup_actions(&self) {
        let open_action = gio::ActionEntry::builder("open")
            .activate(move |window: &Self, _, _| window.prompt_open_file())
            .build();
        let paste_action = gio::ActionEntry::builder("paste")
            .activate(move |window: &Self, _, _| window.paste_from_clipboard())
            .build();
        let format_action = gio::ActionEntry::builder("format")
            .activate(move |window: &Self, _, _| window.format_document(true))
            .build();
        let minify_action = gio::ActionEntry::builder("minify")
            .activate(move |window: &Self, _, _| window.format_document(false))
            .build();
        let view_tree_action = gio::ActionEntry::builder("view-tree")
            .activate(move |window: &Self, _, _| window.show_view("tree"))
            .build();
        let view_raw_action = gio::ActionEntry::builder("view-raw")
            .activate(move |window: &Self, _, _| window.show_view("raw"))
            .build();

        self.add_action_entries([
            open_action,
            paste_action,
            format_action,
            minify_action,
            view_tree_action,
            view_raw_action,
        ]);

        let search_action = gio::SimpleAction::new_stateful("search", None, &false.to_variant());
        let obj_weak = self.downgrade();
        search_action.connect_change_state(move |action, value| {
            let Some(window) = obj_weak.upgrade() else {
                return;
            };
            let active = value.and_then(|v| v.get::<bool>()).unwrap_or(false);
            if active && window.imp().view_stack.visible_child_name().as_deref() != Some("raw") {
                window.imp().view_stack.set_visible_child_name("raw");
            }
            action.set_state(&active.to_variant());
            if let Some(raw_view) = window.imp().raw_view.borrow().as_ref() {
                raw_view.set_search_active(active);
            };
        });
        self.add_action(&search_action);
    }

    fn setup_drop_target(&self) {
        let drop_target = gtk::DropTarget::new(gio::File::static_type(), gdk::DragAction::COPY);
        let imp = self.imp();

        let toolbar_weak = imp.toolbar_view.downgrade();
        drop_target.connect_enter(move |_, _, _| {
            if let Some(toolbar) = toolbar_weak.upgrade() {
                toolbar.add_css_class("drop-active");
            }
            gdk::DragAction::COPY
        });

        let toolbar_weak = imp.toolbar_view.downgrade();
        drop_target.connect_leave(move |_| {
            if let Some(toolbar) = toolbar_weak.upgrade() {
                toolbar.remove_css_class("drop-active");
            }
        });

        let obj_weak = self.downgrade();
        drop_target.connect_drop(move |_, value, _, _| {
            let Some(window) = obj_weak.upgrade() else {
                return false;
            };
            window.imp().toolbar_view.remove_css_class("drop-active");

            if let Ok(file) = value.get::<gio::File>() {
                window.open_file(&file);
                return true;
            }
            false
        });

        imp.toolbar_view.add_controller(drop_target);
    }

    /// Handles Ctrl+V as "Load from clipboard" only when focus is not inside an editable input.
    fn setup_paste_shortcut(&self) {
        let key_controller = gtk::EventControllerKey::new();
        let obj_weak = self.downgrade();

        key_controller.connect_key_pressed(move |_, key, _, modifier| {
            let ctrl_only = modifier.contains(gdk::ModifierType::CONTROL_MASK)
                && !modifier.contains(gdk::ModifierType::SHIFT_MASK)
                && !modifier.contains(gdk::ModifierType::ALT_MASK)
                && !modifier.contains(gdk::ModifierType::SUPER_MASK);

            if !ctrl_only || !matches!(key, gdk::Key::v | gdk::Key::V) {
                return glib::Propagation::Proceed;
            }

            let Some(window) = obj_weak.upgrade() else {
                return glib::Propagation::Proceed;
            };

            if window.is_focus_in_editable() {
                return glib::Propagation::Proceed;
            }

            window.paste_from_clipboard();
            glib::Propagation::Stop
        });

        self.add_controller(key_controller);
    }

    fn is_focus_in_editable(&self) -> bool {
        let Some(focus) = gtk::prelude::RootExt::focus(self) else {
            return false;
        };

        let mut widget = Some(focus);
        while let Some(w) = widget {
            if w.is::<gtk::Editable>() || w.is::<gtk::TextView>() {
                return true;
            }
            widget = w.parent();
        }
        false
    }

    fn show_view(&self, name: &str) {
        let imp = self.imp();
        if imp.content_stack.visible_child_name().as_deref() == Some("viewer") {
            imp.view_stack.set_visible_child_name(name);
            if name == "tree" {
                if let Some(tv) = imp.tree_view.borrow().as_ref() {
                    tv.list_view().grab_focus();
                }
            }
        }
    }

    fn update_document_actions(&self) {
        let has_content = self
            .imp()
            .raw_view
            .borrow()
            .as_ref()
            .is_some_and(|rv| !rv.is_empty());

        let is_viewing = self
            .imp()
            .content_stack
            .visible_child_name()
            .as_deref()
            == Some("viewer");

        for name in ["format", "minify"] {
            if let Some(action) = self
                .lookup_action(name)
                .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
            {
                action.set_enabled(has_content);
            }
        }

        for name in ["search", "view-tree", "view-raw"] {
            if let Some(action) = self
                .lookup_action(name)
                .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
            {
                action.set_enabled(is_viewing);
            }
        }
    }

    fn show_toast(&self, message: &str) {
        let toast = adw::Toast::builder().title(message).timeout(4).build();
        self.imp().toast_overlay.add_toast(toast);
    }

    fn prompt_open_file(&self) {
        let json_filter = gtk::FileFilter::new();
        json_filter.set_name(Some(&gettext("JSON Files")));
        json_filter.add_mime_type("application/json");
        json_filter.add_mime_type("application/ld+json");
        json_filter.add_mime_type("text/json");
        json_filter.add_pattern("*.json");
        json_filter.add_pattern("*.geojson");
        json_filter.add_pattern("*.jsonl");

        let all_filter = gtk::FileFilter::new();
        all_filter.set_name(Some(&gettext("All Files")));
        all_filter.add_pattern("*");

        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&json_filter);
        filters.append(&all_filter);

        let dialog = gtk::FileDialog::builder()
            .title(gettext("Open JSON File"))
            .filters(&filters)
            .default_filter(&json_filter)
            .modal(true)
            .build();

        let obj_weak = self.downgrade();
        dialog.open(Some(self), gio::Cancellable::NONE, move |result| {
            let Some(window) = obj_weak.upgrade() else {
                return;
            };
            match result {
                Ok(file) => window.open_file(&file),
                Err(err) if err.matches(gtk::DialogError::Dismissed) => {}
                Err(err) => {
                    window.show_toast(&format!("{}: {}", gettext("Failed to open file"), err));
                }
            }
        });
    }

    pub fn paste_from_clipboard(&self) {
        let clipboard = self.clipboard();
        let obj_weak = self.downgrade();

        clipboard.read_text_async(gio::Cancellable::NONE, move |result| {
            let Some(window) = obj_weak.upgrade() else {
                return;
            };

            match result {
                Ok(Some(text)) if !text.trim().is_empty() => {
                    window.load_text(&text, Some(&gettext("Clipboard")));
                }
                Ok(_) => {
                    window.show_toast(&gettext("Clipboard does not contain text"));
                }
                Err(err) => {
                    window.show_toast(&format!(
                        "{}: {}",
                        gettext("Failed to read clipboard"),
                        err
                    ));
                }
            }
        });
    }

    pub fn open_file(&self, file: &gio::File) {
        let file_name = file
            .basename()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| gettext("Untitled"));

        let obj_weak = self.downgrade();
        file.load_contents_async(gio::Cancellable::NONE, move |result| {
            let Some(window) = obj_weak.upgrade() else {
                return;
            };

            match result {
                Ok((bytes, _)) => match std::str::from_utf8(&bytes) {
                    Ok(content) => {
                        window.load_text(content, Some(&file_name));
                    }
                    Err(err) => {
                        window.show_toast(&format!(
                            "{}: {}",
                            gettext("File is not valid UTF-8"),
                            err
                        ));
                    }
                },
                Err(err) => {
                    window.show_toast(&format!("{}: {}", gettext("Failed to read file"), err));
                }
            }
        });
    }

    pub fn load_text(&self, text: &str, subtitle: Option<&str>) {
        let imp = self.imp();
        if let Some(raw_view) = imp.raw_view.borrow().as_ref() {
            raw_view.set_text(text);
            raw_view.parse_now();
        }
        let title = match subtitle {
            Some(name) if !name.is_empty() => {
                imp.window_title.set_subtitle(name);
                format!("{name} — JsonLens")
            }
            _ => {
                imp.window_title.set_subtitle("");
                "JsonLens".to_string()
            }
        };
        self.set_title(Some(&title));
        imp.title_stack.set_visible_child_name("switcher");
        imp.content_stack.set_visible_child_name("viewer");
        self.update_document_actions();
    }

    fn format_document(&self, pretty: bool) {
        let text = {
            let raw_view_ref = self.imp().raw_view.borrow();
            let Some(raw_view) = raw_view_ref.as_ref() else {
                return;
            };
            raw_view.text()
        };

        if text.trim().is_empty() {
            return;
        }

        let obj_weak = self.downgrade();
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || {
                if pretty {
                    jsonlens_core::format_pretty(&text)
                } else {
                    jsonlens_core::format_minified(&text)
                }
            })
            .await;

            let Some(window) = obj_weak.upgrade() else {
                return;
            };
            let Ok(formatted) = result else {
                return;
            };

            match formatted {
                Ok(output) => {
                    if let Some(raw_view) = window.imp().raw_view.borrow().as_ref() {
                        raw_view.set_text(&output);
                        raw_view.parse_now();
                    }
                }
                Err(err) => {
                    let message = format!("{}: {}", gettext("Invalid JSON"), err);
                    if let Some(raw_view) = window.imp().raw_view.borrow().as_ref() {
                        raw_view.show_error(err.clone());
                    }
                    if let Some(tree_view) = window.imp().tree_view.borrow().as_ref() {
                        tree_view.set_invalid(&err);
                    }
                    window.show_toast(&message);
                }
            }
        });
    }
}
