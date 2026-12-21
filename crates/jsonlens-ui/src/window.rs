use std::cell::RefCell;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, gio, glib};

use crate::raw_view::RawView;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/me/yashgaurkar/JsonLens/window.ui")]
    pub struct JsonlensWindow {
        #[template_child]
        pub toast_overlay: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub toolbar_view: TemplateChild<adw::ToolbarView>,
        #[template_child]
        pub window_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub content_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub viewer_container: TemplateChild<gtk::Box>,

        pub raw_view: RefCell<Option<RawView>>,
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
            self.viewer_container.append(raw_view.widget());

            let obj_weak = obj.downgrade();
            raw_view.buffer().connect_changed(move |_| {
                if let Some(window) = obj_weak.upgrade() {
                    window.update_format_actions();
                }
            });

            self.raw_view.replace(Some(raw_view));

            obj.setup_actions();
            obj.setup_drop_target();
            obj.update_format_actions();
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
        let format_action = gio::ActionEntry::builder("format")
            .activate(move |window: &Self, _, _| window.format_document(true))
            .build();
        let minify_action = gio::ActionEntry::builder("minify")
            .activate(move |window: &Self, _, _| window.format_document(false))
            .build();

        self.add_action_entries([open_action, format_action, minify_action]);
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

    fn update_format_actions(&self) {
        let has_content = self
            .imp()
            .raw_view
            .borrow()
            .as_ref()
            .is_some_and(|rv| !rv.is_empty());

        for name in ["format", "minify"] {
            if let Some(action) = self
                .lookup_action(name)
                .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
            {
                action.set_enabled(has_content);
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

    fn load_text(&self, text: &str, subtitle: Option<&str>) {
        let imp = self.imp();
        if let Some(raw_view) = imp.raw_view.borrow().as_ref() {
            raw_view.set_text(text);
        }
        imp.window_title.set_subtitle(subtitle.unwrap_or(""));
        imp.content_stack.set_visible_child_name("viewer");
        self.update_format_actions();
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

        let result = if pretty {
            jsonlens_core::format_pretty(&text)
        } else {
            jsonlens_core::format_minified(&text)
        };

        match result {
            Ok(formatted) => {
                if let Some(raw_view) = self.imp().raw_view.borrow().as_ref() {
                    raw_view.set_text(&formatted);
                }
            }
            Err(err) => {
                self.show_toast(&format!("{}: {}", gettext("Invalid JSON"), err));
            }
        }
    }
}
