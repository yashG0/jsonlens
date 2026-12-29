use std::cell::RefCell;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, gio, glib};

use crate::config::VERSION;
use crate::JsonlensWindow;

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct JsonlensApplication {
        pub stdin_content: RefCell<Option<String>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for JsonlensApplication {
        const NAME: &'static str = "JsonlensApplication";
        type Type = super::JsonlensApplication;
        type ParentType = adw::Application;
    }

    impl ObjectImpl for JsonlensApplication {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.setup_gactions();
            obj.setup_accels();
        }
    }

    impl ApplicationImpl for JsonlensApplication {
        fn startup(&self) {
            self.parent_startup();
            self.obj().load_css();
        }

        fn activate(&self) {
            let application = self.obj();
            let window = application.ensure_window();

            if let Some(content) = self.stdin_content.borrow_mut().take() {
                window.load_text(&content, Some(&gettext("stdin")));
            }

            window.present();
        }

        fn open(&self, files: &[gio::File], _hint: &str) {
            let application = self.obj();
            let window = application.ensure_window();

            for file in files {
                window.open_file(file);
            }

            window.present();
        }
    }

    impl GtkApplicationImpl for JsonlensApplication {}
    impl AdwApplicationImpl for JsonlensApplication {}
}

glib::wrapper! {
    pub struct JsonlensApplication(ObjectSubclass<imp::JsonlensApplication>)
        @extends gio::Application, gtk::Application, adw::Application,
        @implements gio::ActionGroup, gio::ActionMap;
}

impl JsonlensApplication {
    pub fn new(
        application_id: &str,
        flags: &gio::ApplicationFlags,
        stdin_content: Option<String>,
    ) -> Self {
        let app: Self = glib::Object::builder()
            .property("application-id", application_id)
            .property("flags", flags)
            .property("resource-base-path", "/me/yashgaurkar/JsonLens")
            .build();
        app.imp().stdin_content.replace(stdin_content);
        app
    }

    fn ensure_window(&self) -> JsonlensWindow {
        if let Some(window) = self
            .active_window()
            .and_then(|w| w.downcast::<JsonlensWindow>().ok())
        {
            window
        } else {
            JsonlensWindow::new(self)
        }
    }

    fn setup_gactions(&self) {
        let quit_action = gio::ActionEntry::builder("quit")
            .activate(move |app: &Self, _, _| app.request_quit())
            .build();
        let shortcuts_action = gio::ActionEntry::builder("shortcuts")
            .activate(move |app: &Self, _, _| app.show_shortcuts())
            .build();
        let about_action = gio::ActionEntry::builder("about")
            .activate(move |app: &Self, _, _| app.show_about())
            .build();
        self.add_action_entries([quit_action, shortcuts_action, about_action]);
    }

    fn request_quit(&self) {
        let windows: Vec<JsonlensWindow> = self
            .windows()
            .into_iter()
            .filter_map(|w| w.downcast::<JsonlensWindow>().ok())
            .collect();

        if windows.is_empty() {
            self.quit();
            return;
        }

        let app_weak = self.downgrade();
        glib::spawn_future_local(async move {
            for window in &windows {
                if !window.confirm_close_all_tabs().await {
                    return;
                }
            }
            if let Some(app) = app_weak.upgrade() {
                for window in &windows {
                    window.allow_close_without_prompt();
                }
                app.quit();
            }
        });
    }

    fn setup_accels(&self) {
        self.set_accels_for_action("app.quit", &["<Control>q"]);
        self.set_accels_for_action("app.shortcuts", &["<Control>question"]);
        self.set_accels_for_action("win.new-tab", &["<Control>t"]);
        self.set_accels_for_action("win.close-tab", &["<Control>w"]);
        self.set_accels_for_action("win.open", &["<Control>o"]);
        self.set_accels_for_action("win.save-as", &["<Control><Shift>s"]);
        self.set_accels_for_action("win.reload", &["<Control>r"]);
        self.set_accels_for_action("win.search", &["<Control>f"]);
        self.set_accels_for_action("win.query", &["<Control>l"]);
        self.set_accels_for_action("win.format", &["<Control><Shift>f"]);
        self.set_accels_for_action("win.minify", &["<Control><Shift>m"]);
        self.set_accels_for_action("win.view-tree", &["<Control>1"]);
        self.set_accels_for_action("win.view-raw", &["<Control>2"]);
        self.set_accels_for_action("win.jump-view", &["<Control>g"]);
    }

    fn load_css(&self) {
        let provider = gtk::CssProvider::new();
        provider.load_from_resource("/me/yashgaurkar/JsonLens/style.css");

        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    }

    fn show_shortcuts(&self) {
        let builder = gtk::Builder::from_resource("/me/yashgaurkar/JsonLens/shortcuts-dialog.ui");
        if let Some(dialog) = builder.object::<adw::Dialog>("shortcuts_dialog") {
            if let Some(window) = self.active_window() {
                dialog.present(Some(&window));
            }
        }
    }

    fn show_about(&self) {
        let window = self.active_window();
        let about = adw::AboutDialog::builder()
            .application_name("JsonLens")
            .application_icon("me.yashgaurkar.JsonLens")
            .developer_name("Yash Gaurkar")
            .version(VERSION)
            .release_notes_version(VERSION)
            .release_notes(
                "<p>Find and navigate data faster in large JSON and JSON Lines files.</p>\
                 <ul>\
                 <li>Large-file mode (&gt; 1 MiB or &gt; 100 KB line): skips raw editor load, keeps exact Arc&lt;str&gt; source, shows spinner, and opens directly into Tree View</li>\
                 <li>Keys and Values scope toggles and 10,000-match cap indicator in Tree View search</li>\
                 <li>Jump between views with Show in Raw and Show in Tree (Ctrl+G)</li>\
                 <li>Source-span index supporting UTF-8 BOM, escapes, Unicode, and duplicate keys</li>\
                 <li>Read-only safe mode for JSON Lines (.jsonl, .ndjson) with per-line error isolation</li>\
                 <li>Opt-in JSONPath query history (last 20 successful queries) with privacy notice and Clear action</li>\
                 <li>Eliminated ~2 second GtkSourceView stall on huge minified lines by detaching language when paused</li>\
                 </ul>",
            )
            .comments(gettext(
                "Fast native GNOME JSON viewer, formatter, and inspector built with Rust, GTK4, Libadwaita, and GtkSourceView 5.",
            ))
            .website("https://github.com/yashG0/jsonlens")
            .issue_url("https://github.com/yashG0/jsonlens/issues")
            .support_url("https://github.com/yashG0/jsonlens/issues")
            .developers(vec!["Yash Gaurkar"])
            .designers(vec!["Yash Gaurkar"])
            .translator_credits(gettext("translator-credits"))
            .copyright("© 2026 Yash Gaurkar")
            .license_type(gtk::License::Gpl30)
            .build();

        about.add_link(
            &gettext("Source Code"),
            "https://github.com/yashG0/jsonlens",
        );
        about.add_link(
            &gettext("Changelog"),
            "https://github.com/yashG0/jsonlens/blob/main/CHANGELOG.md",
        );
        about.add_link(
            &gettext("Documentation"),
            "https://github.com/yashG0/jsonlens#readme",
        );
        about.add_acknowledgement_section(
            Some(&gettext("Built With")),
            &[
                "Rust",
                "GTK4",
                "Libadwaita",
                "GtkSourceView 5",
                "serde_json",
                "regex",
            ],
        );

        about.present(window.as_ref());
    }
}
