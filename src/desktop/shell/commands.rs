//! What the reader can ask of the window, and with which keys.
//!
//! Every command is an action of the window. Its button, its keys, its tooltip
//! and its line in the shortcut help all come from one entry here, and all of
//! them rest while the command could not do anything.
use super::*;

/// What a command needs to do anything.
#[derive(Clone, Copy)]
enum Needs {
    Nothing,
    Document,
    /// PDF alone has numbered pages.
    NumberedPages,
    Back,
    Forward,
    Matches,
}

struct Command {
    name: &'static str,
    title: &'static str,
    keys: &'static [&'static str],
    /// Other places of the same keys, which the help does not mention.
    also: &'static [&'static str],
    needs: Needs,
    /// Its button in `window.ui`.
    button: Option<&'static str>,
    run: fn(&Rc<Shell>),
}

impl Command {
    const fn new(
        name: &'static str,
        title: &'static str,
        keys: &'static [&'static str],
        needs: Needs,
        run: fn(&Rc<Shell>),
    ) -> Self {
        Self {
            name,
            title,
            keys,
            also: &[],
            needs,
            button: None,
            run,
        }
    }

    const fn also(mut self, keys: &'static [&'static str]) -> Self {
        self.also = keys;
        self
    }

    const fn on(mut self, button: &'static str) -> Self {
        self.button = Some(button);
        self
    }

    fn action(&self) -> String {
        format!("win.{}", self.name)
    }

    fn tooltip(&self) -> String {
        let key = self.keys.first().copied();
        match key.and_then(gtk::accelerator_parse) {
            Some((key, modifiers)) => format!(
                "{} ({})",
                self.title,
                gtk::accelerator_get_label(key, modifiers)
            ),
            None => self.title.into(),
        }
    }
}

/// In the order of the shortcut help, which leaves out those without a key.
const COMMANDS: &[(&str, &[Command])] = &[
    (
        "Reading",
        &[
            Command::new(
                "open",
                "Open a document",
                &["<Control>o"],
                Needs::Nothing,
                |s| s.choose_document(None),
            )
            .on("open_button"),
            Command::new("home", "Reading home", &[], Needs::Nothing, |s| s.home())
                .on("home_button"),
            Command::new("focus", "Focus on reading", &["F9"], Needs::Document, |s| {
                s.toggle_focus()
            })
            .on("focus_button"),
            Command::new("fullscreen", "Fullscreen", &["F11"], Needs::Nothing, |s| {
                s.window.set_fullscreened(!s.window.is_fullscreen())
            }),
            Command::new(
                "zoom-in",
                "Larger page or text",
                &["<Control>plus"],
                Needs::Document,
                |s| s.zoom(Zoom::In),
            )
            .also(&["<Control>equal", "<Control>KP_Add"])
            .on("zoom_in_button"),
            Command::new(
                "zoom-out",
                "Smaller page or text",
                &["<Control>minus"],
                Needs::Document,
                |s| s.zoom(Zoom::Out),
            )
            .also(&["<Control>KP_Subtract"])
            .on("zoom_out_button"),
            Command::new(
                "zoom-reset",
                "Usual size",
                &["<Control>0"],
                Needs::Document,
                |s| s.zoom(Zoom::Reset),
            )
            .also(&["<Control>KP_0"]),
            Command::new(
                "rotate",
                "Rotate the page",
                &[],
                Needs::NumberedPages,
                |s| s.change_settings(|settings| settings.rotation += 90),
            )
            .on("rotate_button"),
        ],
    ),
    (
        "Finding a passage",
        &[
            Command::new(
                "sidebar",
                "Contents and bookmarks",
                &["F8"],
                Needs::Document,
                |s| s.show_sidebar(!s.sidebar.is_open()),
            )
            .on("sidebar_button"),
            Command::new(
                "find",
                "Search this document",
                &["<Control>f"],
                Needs::Document,
                |s| s.sidebar.find(),
            )
            .on("search_button"),
            Command::new(
                "next-match",
                "Next match",
                &["<Control>g"],
                Needs::Matches,
                |s| s.sidebar.step(true),
            )
            .on("search_next"),
            Command::new(
                "previous-match",
                "Previous match",
                &["<Control><Shift>g"],
                Needs::Matches,
                |s| s.sidebar.step(false),
            )
            .on("search_previous"),
            Command::new(
                "go-to-page",
                "Go to page",
                &["<Control>l"],
                Needs::NumberedPages,
                |s| s.object::<gtk::MenuButton>("page_button").popup(),
            )
            .on("page_button"),
            Command::new(
                "back",
                "Back to previous passage",
                &["<Alt>Left"],
                Needs::Back,
                |s| s.step_history(false),
            )
            .on("back_button"),
            Command::new("forward", "Forward", &["<Alt>Right"], Needs::Forward, |s| {
                s.step_history(true)
            })
            .on("forward_button"),
            Command::new(
                "previous-page",
                "Previous page",
                &[],
                Needs::Document,
                |s| s.turn(false),
            )
            .on("previous_button"),
            Command::new("next-page", "Next page", &[], Needs::Document, |s| {
                s.turn(true)
            })
            .on("next_button"),
        ],
    ),
    (
        "Keeping a passage",
        &[
            Command::new(
                "bookmark",
                "Bookmark this passage",
                &["<Control>d"],
                Needs::Document,
                |s| s.bookmark(),
            )
            .on("bookmark_button"),
            Command::new(
                "notebook",
                "Notebook",
                &["<Control><Shift>n"],
                Needs::Document,
                |s| s.toggle_notebook(),
            )
            .on("notebook_button"),
            Command::new(
                "save-passage",
                "Save selected passage",
                &["<Control><Shift>s"],
                Needs::Document,
                |s| s.save_selected_passage(),
            ),
            Command::new(
                "select-by-keyboard",
                "Select text with the keyboard",
                &["F7"],
                Needs::Document,
                |s| s.toggle_caret(),
            ),
        ],
    ),
    (
        "Window",
        &[
            Command::new(
                "shortcuts",
                "Keyboard shortcuts",
                &["<Control>question"],
                Needs::Nothing,
                |s| s.show_shortcuts(),
            ),
            Command::new("about", "About Readero", &[], Needs::Nothing, |s| {
                s.show_about()
            }),
            Command::new(
                "close",
                "Close",
                &["<Control>w", "<Control>q"],
                Needs::Nothing,
                |s| s.window.close(),
            ),
        ],
    ),
];

/// Keys that are handled where the focus is, for the shortcut help.
const OTHER_KEYS: &[(&str, &[(&str, &str)])] = &[
    (
        "In the document",
        &[
            ("Next page or screen", "Page_Down"),
            ("Previous page or screen", "Page_Up"),
            ("Turn the page, in Pages", "Left Right"),
            ("Extend the selection", "<Shift>Left <Shift>Right"),
            ("Close the search or sidebar, then leave Focus", "Escape"),
        ],
    ),
    (
        "In the notebook",
        &[("Undo", "<Control>z"), ("Redo", "<Control><Shift>z")],
    ),
    (
        "Menus",
        &[
            ("Menu of the window", "F10"),
            ("Menu of the notebook", "<Shift>F10 Menu"),
        ],
    ),
];

/// A setting with a few values. The buttons for it, in `window.ui`, show which
/// one is in use.
struct Choice {
    name: &'static str,
    get: fn(&Settings) -> &str,
    set: fn(&mut Settings, String),
}

const CHOICES: [Choice; 4] = [
    Choice {
        name: "mode",
        get: |settings| match settings.mode {
            Mode::Scroll => "scroll",
            Mode::Pages => "pages",
        },
        set: |settings, value| {
            settings.mode = match value.as_str() {
                "pages" => Mode::Pages,
                _ => Mode::Scroll,
            }
        },
    },
    Choice {
        name: "palette",
        get: |settings| match settings.palette {
            Palette::Light => "light",
            Palette::Warm => "warm",
            Palette::Dark => "dark",
        },
        set: |settings, value| {
            settings.palette = match value.as_str() {
                "warm" => Palette::Warm,
                "dark" => Palette::Dark,
                _ => Palette::Light,
            }
        },
    },
    Choice {
        name: "font",
        get: |settings| &settings.font,
        set: |settings, value| settings.font = value,
    },
    Choice {
        name: "fit",
        get: |settings| &settings.pdf_sizing,
        set: |settings, value| settings.pdf_sizing = value,
    },
];

/// A setting with a range of values, and its scale in `window.ui`.
struct Measure {
    scale: &'static str,
    range: (f64, f64),
    get: fn(&Settings) -> f64,
    set: fn(&mut Settings, f64),
}

const MEASURES: [Measure; 3] = [
    Measure {
        scale: "font_size",
        range: Settings::FONT_SIZE,
        get: |settings| settings.font_size,
        set: |settings, value| settings.font_size = value,
    },
    Measure {
        scale: "line_height",
        range: Settings::LINE_HEIGHT,
        get: |settings| settings.line_height,
        set: |settings, value| settings.line_height = value,
    },
    Measure {
        scale: "text_width",
        range: (Settings::WIDTH.0 as f64, Settings::WIDTH.1 as f64),
        get: |settings| f64::from(settings.width),
        set: |settings, value| settings.width = value as u32,
    },
];

pub(super) enum Zoom {
    In,
    Out,
    Reset,
}

fn commands() -> impl Iterator<Item = &'static Command> {
    COMMANDS.iter().flat_map(|(_, commands)| *commands)
}

/// The letter a key has without Shift. On a keyboard that is set to Greek or
/// Cyrillic, that is the letter it has in the Latin layout beside it.
pub(super) fn latin_letter(key: gdk::Key, keycode: u32) -> Option<gdk::Key> {
    let is_latin = |key: gdk::Key| key.to_unicode().is_some_and(|c| c.is_ascii_alphabetic());
    if key.to_unicode().is_some_and(|c| c.is_ascii()) {
        return is_latin(key).then(|| key.to_lower());
    }
    gdk::Display::default()?
        .map_keycode(keycode)?
        .into_iter()
        .find(|(place, key)| place.level() == 0 && is_latin(*key))
        .map(|(_, key)| key)
}

impl Shell {
    pub(super) fn wire_commands(self: &Rc<Self>) {
        let app = self
            .window
            .application()
            .expect("the window belongs to the application");
        for command in commands() {
            let action = gio::SimpleAction::new(command.name, None);
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(s) = weak.upgrade()
                    && s.allows(command.needs)
                {
                    (command.run)(&s);
                }
            });
            self.window.add_action(&action);
            let keys = [command.keys, command.also].concat();
            app.set_accels_for_action(&command.action(), &keys);
            if let Some(id) = command.button {
                let widget: gtk::Widget = self.object(id);
                widget.set_tooltip_text(Some(&command.tooltip()));
                // A menu button opens by itself.
                if let Some(button) = widget.downcast_ref::<gtk::Button>() {
                    button.set_action_name(Some(&command.action()));
                }
            }
        }
        for choice in &CHOICES {
            let action = gio::SimpleAction::new_stateful(
                choice.name,
                Some(glib::VariantTy::STRING),
                &"".to_variant(),
            );
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, value| {
                if let Some(s) = weak.upgrade()
                    && let Some(value) = value.and_then(glib::Variant::get::<String>)
                {
                    s.change_settings(|settings| (choice.set)(settings, value));
                }
            });
            self.window.add_action(&action);
        }
        for measure in &MEASURES {
            let scale: gtk::Scale = self.object(measure.scale);
            scale.set_range(measure.range.0, measure.range.1);
            let weak = Rc::downgrade(self);
            scale.connect_value_changed(move |scale| {
                if let Some(s) = weak.upgrade() {
                    s.change_settings(|settings| (measure.set)(settings, scale.value()));
                }
            });
        }
        // With another layout in use, GTK finds the key of `Ctrl+F` by its place
        // on the keyboard, but not that of `Ctrl+Shift+N`: it looks for the
        // small letter where Shift gives the capital.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, keycode, state| {
            let held = state & gtk::accelerator_get_default_mod_mask();
            if held.contains(gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::CONTROL_MASK)
                && key.to_unicode().is_some_and(|c| !c.is_ascii())
                && let Some(letter) = latin_letter(key, keycode)
                && let Some(command) = commands().find(|command| {
                    let mut keys = command.keys.iter().copied();
                    keys.any(|key| gtk::accelerator_parse(key) == Some((letter, held)))
                })
                && let Some(s) = weak.upgrade()
                && s.allows(command.needs)
            {
                (command.run)(&s);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.window.add_controller(keys);
        // Escape is for whatever has the focus first: an entry, a composition
        // of the input method, a page of WebKit. Keys of commands are not. A
        // passing notice takes it as well, but only after the content.
        let content = self.toasts.child().expect("content below the notices");
        for widget in [content, self.window.clone().upcast()] {
            let keys = gtk::EventControllerKey::new();
            let weak = Rc::downgrade(self);
            let whole_window = widget == self.window;
            keys.connect_key_pressed(move |_, key, _, _| {
                if key == gdk::Key::Escape
                    && let Some(s) = weak.upgrade()
                    && (!whole_window || gtk::prelude::RootExt::focus(&s.window).is_none())
                {
                    s.escape();
                }
                glib::Propagation::Proceed
            });
            widget.add_controller(keys);
        }
    }

    fn allows(&self, needs: Needs) -> bool {
        let document = self.is_ready() && self.can_interact();
        match needs {
            Needs::Nothing => true,
            Needs::Document => document,
            Needs::NumberedPages => document && self.is_pdf(),
            Needs::Back => document && self.history.borrow().can_step(false),
            Needs::Forward => document && self.history.borrow().can_step(true),
            Needs::Matches => document && self.sidebar.has_matches(),
        }
    }

    /// Shows what can be done now, and with which settings. To be called
    /// whenever something may have changed that `allows` asks about.
    pub(super) fn update_controls(&self) {
        let reading = self.is_ready();
        let focus = self.focus.get();
        let pdf = self.is_pdf();
        for (id, visible) in [
            ("header", !focus),
            ("footer", reading && !focus),
            ("modes", reading),
            ("document_controls", reading),
            ("page_button", reading && pdf),
            ("page_options", pdf),
            ("text_options", !pdf),
        ] {
            self.object::<gtk::Widget>(id).set_visible(visible);
        }
        let free = self.can_interact();
        for (id, usable) in [
            ("appearance_button", free),
            ("page_button", free),
            ("sidebar_revealer", self.can_type()),
        ] {
            self.object::<gtk::Widget>(id).set_sensitive(usable);
        }
        for command in commands() {
            self.action(command.name)
                .set_enabled(self.allows(command.needs));
        }
        // Not while it is borrowed: a scale answers when its value is set.
        let settings = self.current.borrow().as_ref().map(|r| r.settings.clone());
        for choice in &CHOICES {
            let action = self.action(choice.name);
            action.set_enabled(self.allows(Needs::Document));
            if let Some(settings) = &settings {
                action.set_state(&(choice.get)(settings).to_variant());
            }
        }
        if let Some(settings) = &settings {
            for measure in &MEASURES {
                self.object::<gtk::Scale>(measure.scale)
                    .set_value((measure.get)(settings));
            }
        }
    }

    fn action(&self, name: &str) -> gio::SimpleAction {
        self.window
            .lookup_action(name)
            .and_downcast()
            .unwrap_or_else(|| panic!("the window has the action {name}"))
    }

    /// Escape was pressed, and nothing that has the focus wanted it.
    pub(super) fn escape(self: &Rc<Self>) {
        if !self.can_interact() || self.cancel_pending_connection() {
            return;
        }
        let offered = self.is_ready()
            && self
                .surface
                .borrow()
                .as_ref()
                .is_some_and(|surface| surface.escape());
        if !offered {
            self.step_out();
        }
    }

    /// Closes one thing at a time: the search or the sidebar, then Focus.
    pub(super) fn step_out(self: &Rc<Self>) {
        if self.sidebar.is_open() || self.sidebar.is_searching() {
            self.sidebar.end_search();
            self.show_sidebar(false);
        } else if self.focus.get() {
            self.toggle_focus();
        }
    }

    fn show_shortcuts(&self) {
        let dialog = adw::ShortcutsDialog::new();
        let add = |title: &str, keys: &mut dyn Iterator<Item = (&str, String)>| {
            let section = adw::ShortcutsSection::new(Some(title));
            for (title, keys) in keys {
                section.add(adw::ShortcutsItem::new(title, &keys));
            }
            dialog.add(section);
        };
        for (title, commands) in COMMANDS {
            let mut keys = commands
                .iter()
                .filter(|command| !command.keys.is_empty())
                .map(|command| (command.title, command.keys.join(" ")));
            add(title, &mut keys);
        }
        for (title, keys) in OTHER_KEYS {
            let mut keys = keys.iter().map(|(title, keys)| (*title, (*keys).into()));
            add(title, &mut keys);
        }
        dialog.present(Some(&self.window));
    }

    fn show_about(&self) {
        adw::AboutDialog::builder()
            .application_name("Readero")
            .application_icon("io.github.readero.Readero")
            .version(env!("CARGO_PKG_VERSION"))
            .comments("A quiet place for your documents. Built for reading, one passage at a time.")
            .build()
            .present(Some(&self.window));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_keys_and_buttons_belong_to_one_command() {
        let mut names = std::collections::HashSet::new();
        let mut buttons = std::collections::HashSet::new();
        let mut keys = std::collections::HashSet::new();
        let window = include_str!("../../../assets/window.ui");
        for command in commands() {
            assert!(names.insert(command.name), "{}", command.name);
            for key in command.keys.iter().chain(command.also) {
                assert!(keys.insert(key), "{key}");
            }
            if let Some(button) = command.button {
                assert!(buttons.insert(button), "{button}");
                assert!(window.contains(&format!("id=\"{button}\"")), "{button}");
            }
        }
        for choice in &CHOICES {
            assert!(names.insert(choice.name), "{}", choice.name);
        }
        // What `window.ui` names has to exist here.
        for part in window.split("win.").skip(1) {
            let end = part.find('<').expect("end of the name");
            assert!(names.contains(&part[..end]), "{}", &part[..end]);
        }
    }

    #[test]
    fn choices_keep_the_value_they_are_given() {
        for (name, values) in [
            ("mode", &["scroll", "pages"][..]),
            ("palette", &["light", "warm", "dark"]),
            ("font", &["serif", "sans", "publisher"]),
            ("fit", &["width", "page"]),
        ] {
            let choice = CHOICES.iter().find(|choice| choice.name == name).unwrap();
            for value in values {
                let mut settings = Settings::default();
                (choice.set)(&mut settings, (*value).into());
                settings.normalize();
                assert_eq!((choice.get)(&settings), *value);
            }
        }
    }
}
