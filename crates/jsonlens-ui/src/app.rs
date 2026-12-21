use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, gio, glib};

use crate::config::VERSION;
use crate::JsonlensWindow;

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct JsonlensApplication {}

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
            let window = application.active_window().unwrap_or_else(|| {
                let window = JsonlensWindow::new(&*application);
                window.upcast()
            });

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
    pub fn new(application_id: &str, flags: &gio::ApplicationFlags) -> Self {
        glib::Object::builder()
            .property("application-id", application_id)
            .property("flags", flags)
            .property("resource-base-path", "/me/yashgaurkar/JsonLens")
            .build()
    }

    fn setup_gactions(&self) {
        let quit_action = gio::ActionEntry::builder("quit")
            .activate(move |app: &Self, _, _| app.quit())
            .build();
        let shortcuts_action = gio::ActionEntry::builder("shortcuts")
            .activate(move |app: &Self, _, _| app.show_shortcuts())
            .build();
        let about_action = gio::ActionEntry::builder("about")
            .activate(move |app: &Self, _, _| app.show_about())
            .build();
        self.add_action_entries([quit_action, shortcuts_action, about_action]);
    }

    fn setup_accels(&self) {
        self.set_accels_for_action("app.quit", &["<Control>q"]);
        self.set_accels_for_action("app.shortcuts", &["<Control>question"]);
        self.set_accels_for_action("win.open", &["<Control>o"]);
        self.set_accels_for_action("win.format", &["<Control><Shift>f"]);
        self.set_accels_for_action("win.minify", &["<Control><Shift>m"]);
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
            .developers(vec!["Yash Gaurkar"])
            .translator_credits(&gettext("translator-credits"))
            .copyright("© 2026 Yash Gaurkar")
            .license_type(gtk::License::Gpl30)
            .build();

        about.present(window.as_ref());
    }
}
