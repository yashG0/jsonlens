use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, gio, glib};
use jsonlens_core::{format_bytes, format_duration};

use crate::document_tab::{DocState, DocumentTab, TabCallbacks};

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/me/yashgaurkar/JsonLens/window.ui")]
    pub struct JsonlensWindow {
        #[template_child]
        pub narrow_breakpoint: TemplateChild<adw::Breakpoint>,
        #[template_child]
        pub toast_overlay: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub toolbar_view: TemplateChild<adw::ToolbarView>,
        #[template_child]
        pub paste_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub title_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub view_switcher: TemplateChild<adw::ViewSwitcher>,
        #[template_child]
        pub query_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub search_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub format_minify_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub tab_bar: TemplateChild<adw::TabBar>,
        #[template_child]
        pub tab_view: TemplateChild<adw::TabView>,
        #[template_child]
        pub status_bar: TemplateChild<gtk::Box>,
        #[template_child]
        pub status_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub stats_label: TemplateChild<gtk::Label>,

        pub tabs: RefCell<Vec<(adw::TabPage, Rc<DocumentTab>)>>,
        pub is_narrow: Cell<bool>,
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
            obj.setup_theme_class();
            obj.setup_breakpoint();
            obj.setup_actions();
            obj.setup_tabs();
            obj.setup_drop_target();
            obj.setup_paste_shortcut();

            // Start with a single empty tab.
            obj.add_new_tab();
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

    fn setup_theme_class(&self) {
        let style_manager = adw::StyleManager::default();
        self.apply_dark_class(style_manager.is_dark());

        let obj_weak = self.downgrade();
        style_manager.connect_dark_notify(move |manager| {
            if let Some(window) = obj_weak.upgrade() {
                window.apply_dark_class(manager.is_dark());
            }
        });
    }

    fn apply_dark_class(&self, is_dark: bool) {
        if is_dark {
            self.add_css_class("dark");
        } else {
            self.remove_css_class("dark");
        }
    }

    fn setup_breakpoint(&self) {
        let bp = &self.imp().narrow_breakpoint;

        let obj_weak = self.downgrade();
        bp.connect_apply(move |_| {
            if let Some(window) = obj_weak.upgrade() {
                window.imp().is_narrow.set(true);
                window.sync_window_to_active_tab();
            }
        });

        let obj_weak = self.downgrade();
        bp.connect_unapply(move |_| {
            if let Some(window) = obj_weak.upgrade() {
                window.imp().is_narrow.set(false);
                window.sync_window_to_active_tab();
            }
        });
    }

    fn setup_actions(&self) {
        let new_tab_action = gio::ActionEntry::builder("new-tab")
            .activate(move |window: &Self, _, _| {
                window.add_new_tab();
            })
            .build();
        let close_tab_action = gio::ActionEntry::builder("close-tab")
            .activate(move |window: &Self, _, _| window.close_active_tab())
            .build();
        let open_action = gio::ActionEntry::builder("open")
            .activate(move |window: &Self, _, _| window.prompt_open_file())
            .build();
        let save_as_action = gio::ActionEntry::builder("save-as")
            .activate(move |window: &Self, _, _| window.prompt_save_as())
            .build();
        let reload_action = gio::ActionEntry::builder("reload")
            .activate(move |window: &Self, _, _| window.reload_active_tab())
            .build();
        let copy_doc_action = gio::ActionEntry::builder("copy-document")
            .activate(move |window: &Self, _, _| window.copy_full_document())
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
            .activate(move |window: &Self, _, _| {
                if let Some(tab) = window.active_tab() {
                    tab.show_view("tree");
                }
            })
            .build();
        let view_raw_action = gio::ActionEntry::builder("view-raw")
            .activate(move |window: &Self, _, _| {
                if let Some(tab) = window.active_tab() {
                    tab.show_view("raw");
                }
            })
            .build();

        self.add_action_entries([
            new_tab_action,
            close_tab_action,
            open_action,
            save_as_action,
            reload_action,
            copy_doc_action,
            paste_action,
            format_action,
            minify_action,
            view_tree_action,
            view_raw_action,
        ]);

        let search_action = gio::SimpleAction::new_stateful("search", None, &false.to_variant());
        {
            let obj_weak = self.downgrade();
            search_action.connect_change_state(move |action, value| {
                let Some(window) = obj_weak.upgrade() else {
                    return;
                };
                let active = value.and_then(|v| v.get::<bool>()).unwrap_or(false);
                if let Some(tab) = window.active_tab() {
                    action.set_state(&active.to_variant());
                    tab.set_search_active(active);
                }
            });
        }
        self.add_action(&search_action);

        let query_action = gio::SimpleAction::new_stateful("query", None, &false.to_variant());
        {
            let obj_weak = self.downgrade();
            query_action.connect_change_state(move |action, value| {
                let Some(window) = obj_weak.upgrade() else {
                    return;
                };
                let active = value.and_then(|v| v.get::<bool>()).unwrap_or(false);
                if let Some(tab) = window.active_tab() {
                    action.set_state(&active.to_variant());
                    tab.set_query_active(active);
                }
            });
        }
        self.add_action(&query_action);
    }

    fn setup_tabs(&self) {
        let imp = self.imp();

        {
            let obj_weak = self.downgrade();
            imp.tab_view.connect_selected_page_notify(move |_| {
                if let Some(window) = obj_weak.upgrade() {
                    window.sync_window_to_active_tab();
                }
            });
        }

        {
            let obj_weak = self.downgrade();
            imp.tab_view.connect_n_pages_notify(move |_| {
                if let Some(window) = obj_weak.upgrade() {
                    window.sync_window_to_active_tab();
                }
            });
        }

        {
            let obj_weak = self.downgrade();
            imp.tab_view.connect_close_page(move |_, page| {
                if let Some(window) = obj_weak.upgrade() {
                    window.imp().tabs.borrow_mut().retain(|(p, _)| p != page);
                }
                glib::Propagation::Proceed
            });
        }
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

    fn add_new_tab(&self) -> (adw::TabPage, Rc<DocumentTab>) {
        let on_toast = {
            let obj_weak = self.downgrade();
            Rc::new(move |msg: &str| {
                if let Some(window) = obj_weak.upgrade() {
                    window.show_toast(msg);
                }
            })
        };

        let on_state_changed = {
            let obj_weak = self.downgrade();
            Rc::new(move || {
                if let Some(window) = obj_weak.upgrade() {
                    window.sync_window_to_active_tab();
                }
            })
        };

        let on_open_query_result = {
            let obj_weak = self.downgrade();
            Rc::new(move |title: String, json: String| {
                if let Some(window) = obj_weak.upgrade() {
                    let (_page, tab) = window.add_new_tab();
                    tab.load_text(&json, Some(&title), None);
                }
            })
        };

        let tab = Rc::new(DocumentTab::new(TabCallbacks {
            on_toast,
            on_state_changed,
            on_open_query_result,
        }));
        DocumentTab::bind_self(&tab);

        let imp = self.imp();
        let page = imp.tab_view.append(tab.widget());
        page.set_title(&tab.title());

        imp.tabs.borrow_mut().push((page.clone(), Rc::clone(&tab)));
        imp.tab_view.set_selected_page(&page);
        self.sync_window_to_active_tab();

        (page, tab)
    }

    fn active_tab_entry(&self) -> Option<(adw::TabPage, Rc<DocumentTab>)> {
        let selected = self.imp().tab_view.selected_page()?;
        self.imp()
            .tabs
            .borrow()
            .iter()
            .find(|(page, _)| page == &selected)
            .cloned()
    }

    fn active_tab(&self) -> Option<Rc<DocumentTab>> {
        self.active_tab_entry().map(|(_, tab)| tab)
    }

    fn target_tab_for_open(&self) -> Rc<DocumentTab> {
        if let Some(active) = self.active_tab() {
            if active.is_empty() {
                return active;
            }
        }
        self.add_new_tab().1
    }

    fn close_active_tab(&self) {
        let imp = self.imp();
        if imp.tab_view.n_pages() <= 1 {
            self.close();
            return;
        }
        if let Some(page) = imp.tab_view.selected_page() {
            imp.tab_view.close_page(&page);
        }
    }

    fn sync_window_to_active_tab(&self) {
        let imp = self.imp();
        let Some((page, tab)) = self.active_tab_entry() else {
            imp.view_switcher.set_stack(None::<&adw::ViewStack>);
            imp.title_stack.set_visible_child_name("title");
            imp.paste_button.set_visible(false);
            imp.query_button.set_visible(false);
            imp.search_button.set_visible(false);
            imp.format_minify_box.set_visible(false);
            imp.status_bar.set_visible(false);
            imp.tab_bar.set_autohide(true);
            self.set_title(Some("JsonLens"));
            self.update_status_bar(&DocState::Empty);
            self.update_action_states(false, false, false, false, false);
            return;
        };

        let raw_title = tab.title();
        let display_title = if tab.is_modified() {
            format!("• {raw_title}")
        } else {
            raw_title
        };
        page.set_title(&display_title);

        let has_file = tab.file_path().is_some();
        if let Some(path) = tab.file_path() {
            page.set_tooltip(&path);
        } else {
            page.set_tooltip("");
        }

        let is_viewing = tab.is_viewing();
        let is_narrow = imp.is_narrow.get();

        // Contextual chrome: keep the empty state calm and uncluttered.
        imp.paste_button.set_visible(is_viewing);
        imp.query_button.set_visible(is_viewing);
        imp.search_button.set_visible(is_viewing);
        imp.format_minify_box.set_visible(is_viewing && !is_narrow);
        imp.status_bar.set_visible(is_viewing);

        // Hide the tab bar on a single empty tab; slide it in for 2+ tabs or an active document.
        let show_tab_bar = imp.tab_view.n_pages() > 1 || is_viewing;
        imp.tab_bar.set_autohide(!show_tab_bar);

        if is_viewing {
            imp.view_switcher.set_stack(Some(tab.view_stack()));
            imp.title_stack.set_visible_child_name("switcher");
            self.set_title(Some(&format!("{display_title} — JsonLens")));
        } else {
            imp.view_switcher.set_stack(None::<&adw::ViewStack>);
            imp.title_stack.set_visible_child_name("title");
            self.set_title(Some("JsonLens"));
        }

        self.update_status_bar(&tab.doc_state());
        self.update_action_states(
            is_viewing,
            tab.has_raw_content(),
            has_file,
            tab.is_search_active(),
            tab.is_query_active(),
        );
    }

    fn update_status_bar(&self, state: &DocState) {
        let imp = self.imp();
        imp.status_label.remove_css_class("status-valid");
        imp.status_label.remove_css_class("status-invalid");
        imp.status_label.remove_css_class("dim-label");

        match state {
            DocState::Empty => {
                imp.status_label.set_text(&gettext("No document"));
                imp.status_label.add_css_class("dim-label");
                imp.stats_label.set_text("");
            }
            DocState::Valid(stats) => {
                imp.status_label.set_text(&gettext("Valid JSON"));
                imp.status_label.add_css_class("status-valid");
                imp.stats_label.set_text(&format!(
                    "{} · {} nodes · {} keys · {}",
                    format_bytes(stats.byte_len),
                    stats.node_count,
                    stats.key_count,
                    format_duration(stats.parse_duration),
                ));
            }
            DocState::Invalid(err) => {
                imp.status_label.set_text(&format!(
                    "{}: line {}, col {}",
                    gettext("Invalid JSON"),
                    err.line,
                    err.column
                ));
                imp.status_label.add_css_class("status-invalid");
                imp.stats_label.set_text("");
            }
        }
    }

    fn update_action_states(
        &self,
        is_viewing: bool,
        has_content: bool,
        has_file: bool,
        search_active: bool,
        query_active: bool,
    ) {
        for name in ["format", "minify", "save-as", "copy-document"] {
            if let Some(action) = self
                .lookup_action(name)
                .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
            {
                action.set_enabled(has_content);
            }
        }

        if let Some(action) = self
            .lookup_action("reload")
            .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
        {
            action.set_enabled(has_file);
        }

        for name in ["search", "query", "view-tree", "view-raw"] {
            if let Some(action) = self
                .lookup_action(name)
                .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
            {
                action.set_enabled(is_viewing);
            }
        }

        if let Some(action) = self
            .lookup_action("search")
            .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
        {
            if action.state().and_then(|s| s.get::<bool>()) != Some(search_active) {
                action.set_state(&search_active.to_variant());
            }
        }

        if let Some(action) = self
            .lookup_action("query")
            .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
        {
            if action.state().and_then(|s| s.get::<bool>()) != Some(query_active) {
                action.set_state(&query_active.to_variant());
            }
        }
    }

    fn show_toast(&self, message: &str) {
        let toast = adw::Toast::builder().title(message).timeout(4).build();
        self.imp().toast_overlay.add_toast(toast);
    }

    fn copy_full_document(&self) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let text = tab.raw_text();
        if text.is_empty() {
            return;
        }
        self.clipboard().set_text(&text);
        self.show_toast(&gettext("Copied full document"));
    }

    fn reload_active_tab(&self) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some(path) = tab.file_path() else {
            return;
        };
        let file = gio::File::for_path(&path);
        let file_name = file
            .basename()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| gettext("Untitled"));

        let obj_weak = self.downgrade();
        let tab_weak = Rc::downgrade(&tab);
        file.load_contents_async(gio::Cancellable::NONE, move |result| {
            let (Some(window), Some(tab)) = (obj_weak.upgrade(), tab_weak.upgrade()) else {
                return;
            };
            match result {
                Ok((bytes, _)) => match std::str::from_utf8(&bytes) {
                    Ok(content) => {
                        tab.load_text(content, Some(&file_name), Some(path));
                        window.show_toast(&gettext("Reloaded from disk"));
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
                    window.show_toast(&format!("{}: {}", gettext("Failed to reload file"), err));
                }
            }
        });
    }

    fn prompt_save_as(&self) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let initial_name = {
            let t = tab.title();
            if t.ends_with(".json") {
                t
            } else {
                format!("{t}.json")
            }
        };

        let dialog = gtk::FileDialog::builder()
            .title(gettext("Save JSON As"))
            .initial_name(&initial_name)
            .modal(true)
            .build();

        let obj_weak = self.downgrade();
        let tab_weak = Rc::downgrade(&tab);
        dialog.save(Some(self), gio::Cancellable::NONE, move |result| {
            let (Some(window), Some(tab)) = (obj_weak.upgrade(), tab_weak.upgrade()) else {
                return;
            };
            match result {
                Ok(file) => {
                    let content = tab.raw_text();
                    let bytes = glib::Bytes::from_owned(content.into_bytes());
                    let file_name = file
                        .basename()
                        .map(|p| p.to_string_lossy().into_owned());
                    let file_path = file
                        .path()
                        .map(|p| p.to_string_lossy().into_owned());

                    let obj_weak = window.downgrade();
                    let tab_weak = Rc::downgrade(&tab);
                    file.replace_contents_bytes_async(
                        &bytes,
                        None,
                        false,
                        gio::FileCreateFlags::NONE,
                        gio::Cancellable::NONE,
                        move |save_result| {
                            let (Some(window), Some(tab)) =
                                (obj_weak.upgrade(), tab_weak.upgrade())
                            else {
                                return;
                            };
                            match save_result {
                                Ok(_) => {
                                    tab.mark_saved(file_name.as_deref(), file_path);
                                    window.show_toast(&gettext("Saved file"));
                                }
                                Err(err) => {
                                    window.show_toast(&format!(
                                        "{}: {}",
                                        gettext("Failed to save file"),
                                        err
                                    ));
                                }
                            }
                        },
                    );
                }
                Err(err) if err.matches(gtk::DialogError::Dismissed) => {}
                Err(err) => {
                    window.show_toast(&format!("{}: {}", gettext("Failed to save file"), err));
                }
            }
        });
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
        let file_path = file.path().map(|p| p.to_string_lossy().into_owned());

        let obj_weak = self.downgrade();
        file.load_contents_async(gio::Cancellable::NONE, move |result| {
            let Some(window) = obj_weak.upgrade() else {
                return;
            };

            match result {
                Ok((bytes, _)) => match std::str::from_utf8(&bytes) {
                    Ok(content) => {
                        let tab = window.target_tab_for_open();
                        tab.load_text(content, Some(&file_name), file_path);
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
        let tab = self.target_tab_for_open();
        tab.load_text(text, subtitle, None);
    }

    fn format_document(&self, pretty: bool) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let text = tab.raw_view().text();
        if text.trim().is_empty() {
            return;
        }

        let obj_weak = self.downgrade();
        let tab_weak = Rc::downgrade(&tab);
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || {
                if pretty {
                    jsonlens_core::format_pretty(&text)
                } else {
                    jsonlens_core::format_minified(&text)
                }
            })
            .await;

            let (Some(window), Some(tab)) = (obj_weak.upgrade(), tab_weak.upgrade()) else {
                return;
            };
            let Ok(formatted) = result else {
                return;
            };

            match formatted {
                Ok(output) => {
                    tab.raw_view().set_text(&output);
                    tab.raw_view().parse_now();
                }
                Err(err) => {
                    let message = format!("{}: {}", gettext("Invalid JSON"), err);
                    tab.set_error(err);
                    window.show_toast(&message);
                }
            }
        });
    }
}
