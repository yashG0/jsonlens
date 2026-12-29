mod app;
mod close_guard;
mod config;
mod document_tab;
mod query_history;
mod raw_view;
mod tree_view;
mod window;

use std::io::{self, IsTerminal, Read};

use self::app::JsonlensApplication;
use self::window::JsonlensWindow;

use config::{GETTEXT_PACKAGE, LOCALEDIR, PKGDATADIR};
use gettextrs::{bind_textdomain_codeset, bindtextdomain, textdomain};
use gtk::prelude::*;
use gtk::{gio, glib};

fn read_stdin_if_piped(args: &[String]) -> (Option<String>, Vec<String>) {
    let skip_stdin = args.iter().skip(1).any(|a| {
        matches!(
            a.as_str(),
            "--gapplication-service"
                | "-h"
                | "--help"
                | "--help-all"
                | "--help-gapplication"
                | "--version"
        )
    });
    let explicit_stdin = args.iter().skip(1).any(|a| a == "-");
    let has_positional_file = args.iter().skip(1).any(|a| a != "-" && !a.starts_with('-'));

    let filtered_args: Vec<String> = args
        .iter()
        .enumerate()
        .filter(|(i, a)| *i == 0 || *a != "-")
        .map(|(_, a)| a.clone())
        .collect();

    if skip_stdin || (!explicit_stdin && (has_positional_file || io::stdin().is_terminal())) {
        return (None, filtered_args);
    }

    let mut buffer = String::new();
    match io::stdin().read_to_string(&mut buffer) {
        Ok(_) if !buffer.trim().is_empty() => (Some(buffer), filtered_args),
        Ok(_) => (None, filtered_args),
        Err(err) => {
            eprintln!("Failed to read stdin: {err}");
            (None, filtered_args)
        }
    }
}

fn main() -> glib::ExitCode {
    bindtextdomain(GETTEXT_PACKAGE, LOCALEDIR).expect("Unable to bind the text domain");
    bind_textdomain_codeset(GETTEXT_PACKAGE, "UTF-8")
        .expect("Unable to set the text domain encoding");
    textdomain(GETTEXT_PACKAGE).expect("Unable to switch to the text domain");

    let resources = gio::Resource::load(PKGDATADIR.to_owned() + "/jsonlens.gresource")
        .expect("Could not load resources");
    gio::resources_register(&resources);

    let raw_args: Vec<String> = std::env::args().collect();
    let (stdin_content, app_args) = read_stdin_if_piped(&raw_args);

    let mut flags = gio::ApplicationFlags::HANDLES_OPEN;
    if stdin_content.is_some() {
        flags |= gio::ApplicationFlags::NON_UNIQUE;
    }

    let app = JsonlensApplication::new("me.yashgaurkar.JsonLens", &flags, stdin_content);
    let arg_refs: Vec<&str> = app_args.iter().map(String::as_str).collect();
    app.run_with_args(&arg_refs)
}
