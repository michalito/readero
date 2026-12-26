//! Reading home: the document to continue with, and the others read lately.
use super::*;

pub(super) enum Event {
    /// Open this document, or find it again if it has moved.
    Open(DocumentRecord),
    Remove(DocumentRecord),
}

pub(super) struct Home {
    page: gtk::ScrolledWindow,
    /// Everything that depends on what was read.
    greeting: adw::Bin,
    /// What was read could not be told when Home was last shown.
    outdated: Cell<bool>,
    on_event: Rc<dyn Fn(Event)>,
}

impl Home {
    pub(super) fn new(on_event: impl Fn(Event) + 'static) -> Self {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let icon = gtk::Image::from_icon_name("accessories-dictionary-symbolic");
        icon.set_pixel_size(42);
        icon.set_halign(gtk::Align::Start);
        icon.add_css_class("reading-mark");
        icon.set_margin_bottom(25);
        column.append(&icon);
        let space = text("YOUR READING SPACE", "home-eyebrow");
        space.set_margin_bottom(12);
        column.append(&space);
        let greeting = adw::Bin::new();
        column.append(&greeting);
        let clamp = adw::Clamp::builder()
            .maximum_size(690)
            .tightening_threshold(580)
            .margin_start(40)
            .margin_end(40)
            .margin_top(60)
            .margin_bottom(40)
            .child(&column)
            .build();
        Self {
            page: gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .css_classes(["home"])
                .child(&clamp)
                .build(),
            greeting,
            outdated: Cell::new(false),
            on_event: Rc::new(on_event),
        }
    }

    pub(super) fn page(&self) -> &gtk::ScrolledWindow {
        &self.page
    }

    /// Greets nobody until it is known what was read. Someone who comes back is
    /// not to be welcomed as if for the first time.
    pub(super) fn clear(&self) {
        self.greeting.set_child(gtk::Widget::NONE);
    }

    pub(super) fn is_outdated(&self) -> bool {
        self.outdated.get()
    }

    pub(super) fn set_recents(&self, recents: &[DocumentRecord]) {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let (title, description) = if recents.is_empty() {
            (
                "A little room to read.",
                "Open a document. Settle in. Pick up where you left off.",
            )
        } else {
            (
                "Welcome back.",
                "Your next page is right where you left it.",
            )
        };
        for (line, class, below) in [
            (title, "home-title", 12),
            (description, "home-description", 30),
        ] {
            let line = text(line, class);
            line.set_margin_bottom(below);
            column.append(&line);
        }
        match recents.split_first() {
            Some((latest, others)) => {
                column.append(&self.latest(latest));
                if !others.is_empty() {
                    column.append(&others_heading());
                    column.append(&self.others(others));
                }
            }
            None => invite(&column),
        }
        self.greeting.set_child(Some(&column));
    }

    fn latest(&self, record: &DocumentRecord) -> gtk::Box {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
        card.add_css_class("continue-card");
        card.set_margin_bottom(28);
        let format = record.format.label().to_uppercase();
        card.append(&text(
            &format!("CONTINUE READING  ·  {format}"),
            "format-tag",
        ));
        let title = text(&record.title, "continue-title");
        title.set_wrap(true);
        card.append(&title);
        card.append(&text(&place(record, "Ready when you are"), "dim-label"));
        let open = gtk::Button::builder()
            .label(if record.path.is_file() {
                "Continue reading"
            } else {
                "Locate document"
            })
            .css_classes(["suggested-action", "home-open"])
            .build();
        self.on_click(&open, record, Event::Open);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        actions.set_margin_top(8);
        actions.append(&open);
        actions.append(&self.remove_button(record));
        card.append(&actions);
        card
    }

    fn others(&self, records: &[DocumentRecord]) -> gtk::ListBox {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["recent-list", "boxed-list"])
            .build();
        for record in records {
            let labels = gtk::Box::new(gtk::Orientation::Vertical, 4);
            let title = text(&record.title, "recent-title");
            title.set_ellipsize(gtk::pango::EllipsizeMode::End);
            title.set_max_width_chars(44);
            labels.append(&title);
            let format = record.format.label();
            labels.append(&text(
                &format!("{format}  ·  {}", place(record, "Not started")),
                "caption",
            ));
            let open = gtk::Button::builder()
                .child(&labels)
                .hexpand(true)
                .css_classes(["flat"])
                .build();
            self.on_click(&open, record, Event::Open);
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            row.append(&open);
            row.append(&self.remove_button(record));
            list.append(&row);
        }
        list
    }

    fn remove_button(&self, record: &DocumentRecord) -> gtk::Button {
        let remove = icon_button("list-remove-symbolic", "Remove from recents");
        self.on_click(&remove, record, Event::Remove);
        remove
    }

    fn on_click(
        &self,
        button: &gtk::Button,
        record: &DocumentRecord,
        event: fn(DocumentRecord) -> Event,
    ) {
        let on_event = Rc::clone(&self.on_event);
        let record = record.clone();
        button.connect_clicked(move |_| on_event(event(record.clone())));
    }
}

fn place(record: &DocumentRecord, unread: &str) -> String {
    record
        .locator
        .as_ref()
        .map_or_else(|| unread.into(), Locator::label)
}

/// What Home says when nothing was read yet.
fn invite(column: &gtk::Box) {
    let open = gtk::Button::builder()
        .label("Open a document")
        .action_name("win.open")
        .halign(gtk::Align::Start)
        .css_classes(["suggested-action", "home-open"])
        .build();
    column.append(&open);
    for (line, above) in [
        ("PDF  ·  EPUB  ·  Markdown", 18),
        ("You can also drop a file anywhere in this window.", 70),
    ] {
        let line = text(line, "dim-label");
        line.add_css_class("caption");
        line.set_margin_top(above);
        column.append(&line);
    }
}

fn others_heading() -> gtk::Box {
    let heading = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    heading.set_margin_bottom(10);
    let title = text("RECENTLY OPENED", "home-eyebrow");
    title.set_hexpand(true);
    heading.append(&title);
    heading.append(
        &gtk::Button::builder()
            .label("Open another…")
            .action_name("win.open")
            .css_classes(["flat"])
            .build(),
    );
    heading
}

impl Shell {
    pub(super) fn home_event(self: &Rc<Self>, event: Event) {
        match event {
            Event::Open(record) if record.path.is_file() => self.open(record.path),
            Event::Open(record) => self.choose_document(Some(record.id)),
            Event::Remove(record) => {
                let pending = self.reading_state.remove_recent(record.id, record.path);
                let weak = Rc::downgrade(self);
                glib::MainContext::default().spawn_local(async move {
                    let result = pending.await;
                    if let Some(s) = weak.upgrade() {
                        s.refresh_storage();
                        match result {
                            Ok(()) => s.load_recents(),
                            Err(error) => {
                                s.action_error("Couldn’t remove this document from recents.", error)
                            }
                        }
                    }
                });
            }
        }
    }

    pub(super) fn home(self: &Rc<Self>) {
        if self.is_closing() {
            return;
        }
        self.discard_candidate(false);
        self.notebook.settle();
        self.save();
        self.drop_focus();
        self.dispose_surface();
        let left = self.current.take();
        self.change_notebook(left);
        // Back would lead to an old place in a document, instead of the last.
        self.history.take();
        self.focus.set(false);
        self.show_sidebar(false);
        self.sidebar.clear();
        self.window.set_title(Some("Readero"));
        self.home.clear();
        self.content().set_visible_child_name("home");
        self.update_controls();
        self.load_recents();
    }

    /// The answer may arrive when Home has been left again. It is not seen then.
    pub(super) fn load_recents(self: &Rc<Self>) {
        let pending = self.reading_state.recents();
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let result = pending.await;
            let Some(s) = weak.upgrade() else {
                return;
            };
            s.home.outdated.set(result.is_err());
            match result {
                Ok(recents) => s.home.set_recents(&recents),
                Err(error) => {
                    s.home.set_recents(&[]);
                    s.storage_error(&error.to_string());
                }
            }
            // Removing a document takes the button with it that had the focus.
            s.offer_focus();
        });
    }
}
