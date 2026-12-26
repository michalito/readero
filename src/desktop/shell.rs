use super::{
    pdf::{self, Pdf},
    reflow::Reflow,
    surface::{self, Entry, Event, Matches, Surface, Target},
};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use readero::{document::*, history::History, reading_state::ReadingState, resource::Publication};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[path = "probe.rs"]
#[cfg(feature = "smoke")]
mod probe;
#[path = "smoke.rs"]
#[cfg(feature = "smoke")]
mod smoke;

mod closing;
mod commands;
mod controls;
mod feedback;
mod home;
mod navigation;
mod notebook;
mod opening;
mod passages;
mod persistence;
mod reload;
mod sidebar;

/// The window, and what is read in it.
pub struct Shell {
    pub window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    ui: gtk::Builder,
    reading_state: ReadingState,
    opening: opening::State,
    watch: reload::Watch,
    closing: Cell<bool>,
    current: RefCell<Option<DocumentRecord>>,
    surface: RefCell<Option<Surface>>,
    home: home::Home,
    sidebar: Rc<sidebar::Sidebar>,
    history: RefCell<History<navigation::Visit>>,
    /// Where matches were shown since the reader last went anywhere else.
    match_places: RefCell<Vec<Locator>>,
    save_timer: RefCell<Option<glib::SourceId>>,
    dirty_since: Cell<Option<Instant>>,
    focus: Cell<bool>,
    sidebar_before_focus: Cell<bool>,
    /// `drop_focus` was called while a dialog had it.
    drop_focus_later: Cell<bool>,
    notebook: Rc<notebook::Pane>,
    questions: passages::Questions,
}

impl Shell {
    pub fn new(app: &adw::Application) -> Rc<Self> {
        let ui = gtk::Builder::from_string(include_str!("../../assets/window.ui"));
        let window: adw::ApplicationWindow = find(&ui, "window");
        window.set_application(Some(app));
        let data = std::env::var_os("READERO_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| glib::user_data_dir().join("readero"));
        let shell = Rc::new_cyclic(|weak: &Weak<Self>| {
            let on_home = Weak::clone(weak);
            let on_sidebar = Weak::clone(weak);
            let may_type = Weak::clone(weak);
            let on_notebook = Weak::clone(weak);
            Self {
                notebook: notebook::Pane::new(
                    &ui,
                    move || {
                        may_type
                            .upgrade()
                            .is_some_and(|s| s.can_type() && s.window.visible_dialog().is_none())
                    },
                    move |event| {
                        if let Some(s) = on_notebook.upgrade() {
                            s.notebook_event(event);
                        }
                    },
                ),
                questions: passages::Questions::default(),
                home: home::Home::new(move |event| {
                    if let Some(s) = on_home.upgrade() {
                        s.home_event(event);
                    }
                }),
                sidebar: sidebar::Sidebar::new(&ui, move |event| {
                    if let Some(s) = on_sidebar.upgrade() {
                        s.sidebar_event(event);
                    }
                }),
                window,
                toasts: find(&ui, "toasts"),
                ui,
                reading_state: ReadingState::start(data.join("reading.sqlite3")),
                opening: opening::State::default(),
                watch: reload::Watch::default(),
                closing: Cell::new(false),
                current: RefCell::default(),
                surface: RefCell::default(),
                history: RefCell::default(),
                match_places: RefCell::default(),
                save_timer: RefCell::default(),
                dirty_since: Cell::default(),
                focus: Cell::default(),
                sidebar_before_focus: Cell::default(),
                drop_focus_later: Cell::default(),
            }
        });
        shell.content().add_named(shell.home.page(), Some("home"));
        shell.wire_commands();
        shell.wire();
        shell.home();
        shell
    }

    fn object<T: IsA<glib::Object>>(&self, id: &str) -> T {
        find(&self.ui, id)
    }

    fn button(&self, id: &str) -> gtk::Button {
        self.object(id)
    }

    fn label(&self, id: &str) -> gtk::Label {
        self.object(id)
    }

    fn content(&self) -> gtk::Stack {
        self.object("content")
    }
}

fn find<T: IsA<glib::Object>>(ui: &gtk::Builder, id: &str) -> T {
    ui.object(id)
        .unwrap_or_else(|| panic!("window.ui defines {id}"))
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
fn text(value: &str, class: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(value)
        .xalign(0.0)
        .css_classes([class])
        .build()
}
/// Assistive technology needs to be told that a row can be chosen.
fn make_choosable(row: &gtk::ListBoxRow) {
    let choose = gio::SimpleAction::new("choose", None);
    let weak = row.downgrade();
    choose.connect_activate(move |_, _| {
        if let Some(row) = weak.upgrade() {
            row.activate();
        }
    });
    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&choose);
    row.insert_action_group("row", Some(&actions));
}
fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .css_classes(["flat"])
        .build()
}
