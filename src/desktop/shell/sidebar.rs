//! The sidebar: the contents and the bookmarks of a document, and its matches.
//!
//! It keeps all three lists, so that what arrives for one the reader has turned
//! away from is there on return. What to do with a choice is up to the shell.
use super::*;

/// The lists on offer, in the order of the menu in `window.ui`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum List {
    Contents,
    Bookmarks,
    Search,
}

pub(super) enum Event {
    /// An entry of the contents or a bookmark was chosen.
    Go(Target),
    /// A match was chosen, or stepped to.
    Match(Target),
    /// The words to look for have changed. None end the search.
    Search(String),
    RemoveBookmark(String),
    /// The matches there were are not for the words in the entry any more.
    SearchChanged,
    /// Escape was pressed in the search entry.
    Escape,
}

/// The matches of the words in the entry, once there is an answer.
struct Found {
    items: Vec<Entry>,
    summary: String,
}

pub(super) struct Sidebar {
    revealer: gtk::Revealer,
    menu: gtk::DropDown,
    entry: gtk::SearchEntry,
    steps: gtk::Widget,
    status: gtk::Label,
    rows: gtk::ListBox,
    contents: RefCell<Vec<Entry>>,
    /// Nothing until they were read.
    bookmarks: RefCell<Option<Vec<Bookmark>>>,
    found: RefCell<Option<Found>>,
    /// The match the reader went to last.
    current: Cell<Option<usize>>,
    /// Enter was pressed before there was a match to go to.
    awaited: Cell<bool>,
    on_event: Rc<dyn Fn(Event)>,
}

impl Sidebar {
    pub(super) fn new(ui: &gtk::Builder, on_event: impl Fn(Event) + 'static) -> Rc<Self> {
        fn find<T: IsA<glib::Object>>(ui: &gtk::Builder, id: &str) -> T {
            ui.object(id)
                .unwrap_or_else(|| panic!("window.ui defines {id}"))
        }
        let sidebar = Rc::new(Self {
            revealer: find(ui, "sidebar_revealer"),
            menu: find(ui, "sidebar_kind"),
            entry: find(ui, "search_entry"),
            steps: find(ui, "search_navigation"),
            status: find(ui, "sidebar_status"),
            rows: find(ui, "sidebar_list"),
            contents: RefCell::default(),
            bookmarks: RefCell::default(),
            found: RefCell::default(),
            current: Cell::new(None),
            awaited: Cell::new(false),
            on_event: Rc::new(on_event),
        });
        let weak = Rc::downgrade(&sidebar);
        sidebar.menu.connect_selected_notify(move |_| {
            if let Some(sidebar) = weak.upgrade() {
                sidebar.render();
            }
        });
        let weak = Rc::downgrade(&sidebar);
        sidebar.rows.connect_row_activated(move |_, row| {
            if let Some(sidebar) = weak.upgrade() {
                sidebar.choose(row.index() as usize);
            }
        });
        // The entry waits for a pause in typing before it asks for a search.
        // The matches of the words before are not those of the words in it.
        let weak = Rc::downgrade(&sidebar);
        sidebar.entry.connect_changed(move |_| {
            if let Some(sidebar) = weak.upgrade() {
                sidebar.forget_matches();
                (sidebar.on_event)(Event::SearchChanged);
            }
        });
        let weak = Rc::downgrade(&sidebar);
        sidebar.entry.connect_search_changed(move |entry| {
            if let Some(sidebar) = weak.upgrade() {
                (sidebar.on_event)(Event::Search(entry.text().into()));
            }
        });
        let weak = Rc::downgrade(&sidebar);
        sidebar.entry.connect_activate(move |_| {
            if let Some(sidebar) = weak.upgrade() {
                sidebar.awaited.set(!sidebar.has_matches());
                sidebar.step(true);
            }
        });
        let weak = Rc::downgrade(&sidebar);
        sidebar.entry.connect_stop_search(move |_| {
            if let Some(sidebar) = weak.upgrade() {
                (sidebar.on_event)(Event::Escape);
            }
        });
        sidebar.render();
        sidebar
    }

    pub(super) fn is_open(&self) -> bool {
        self.revealer.reveals_child()
    }

    pub(super) fn set_open(&self, open: bool) {
        self.revealer.set_reveal_child(open);
    }

    pub(super) fn has_focus(&self) -> bool {
        self.revealer
            .root()
            .and_then(|root| root.focus())
            .is_some_and(|focus| focus.is_ancestor(&self.revealer))
    }

    pub(super) fn list(&self) -> List {
        match self.menu.selected() {
            0 => List::Contents,
            1 => List::Bookmarks,
            _ => List::Search,
        }
    }

    pub(super) fn show(&self, list: List) {
        self.menu.set_selected(list as u32);
    }

    /// Asks the reader for words to look for. Typing replaces the ones there.
    pub(super) fn find(&self) {
        self.set_open(true);
        self.show(List::Search);
        self.entry.grab_focus();
        self.entry.select_region(0, -1);
    }

    pub(super) fn is_searching(&self) -> bool {
        !self.entry.text().is_empty()
    }

    pub(super) fn end_search(&self) {
        self.entry.set_text("");
    }

    /// The same document is shown anew, perhaps with other words in it.
    pub(super) fn search_again(&self) {
        if self.is_searching() {
            self.forget_matches();
            (self.on_event)(Event::Search(self.entry.text().into()));
        }
    }

    fn forget_matches(&self) {
        self.found.take();
        self.current.set(None);
        self.awaited.set(false);
        self.render_if(List::Search);
    }

    /// Another document takes over. A search belongs to the one it was made in.
    pub(super) fn clear(&self) {
        self.contents.take();
        self.bookmarks.take();
        self.end_search();
        if self.list() == List::Search {
            self.show(List::Contents);
        }
        self.render();
    }

    pub(super) fn set_contents(&self, contents: Vec<Entry>) {
        self.contents.replace(contents);
        self.render_if(List::Contents);
    }

    pub(super) fn set_bookmarks(&self, bookmarks: Vec<Bookmark>) {
        self.bookmarks.replace(Some(bookmarks));
        self.render_if(List::Bookmarks);
    }

    pub(super) fn has_bookmarks(&self) -> bool {
        self.bookmarks.borrow().is_some()
    }

    /// Takes the answer to a search, unless the reader now asks for other
    /// words. `pictures` says that pages can show words which are not text.
    pub(super) fn set_matches(self: &Rc<Self>, matches: Matches, pictures: bool) {
        if matches.query.is_empty() || self.entry.text() != matches.query {
            return;
        }
        let summary = summary(&matches, pictures);
        self.found.replace(Some(Found {
            items: matches.items,
            summary,
        }));
        self.render_if(List::Search);
        if self.has_matches() && self.awaited.get() {
            // Not while the document is still telling about them.
            let weak = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                // The words may have been replaced by others since.
                if let Some(sidebar) = weak.upgrade()
                    && sidebar.has_matches()
                    && sidebar.awaited.take()
                    && sidebar.has_focus()
                {
                    sidebar.step(true);
                }
            });
        }
    }

    /// The reader goes somewhere else instead of to a match.
    pub(super) fn stop_waiting(&self) {
        self.awaited.set(false);
    }

    pub(super) fn has_matches(&self) -> bool {
        self.found
            .borrow()
            .as_ref()
            .is_some_and(|found| !found.items.is_empty())
    }

    /// Goes to the match after the one the reader went to last, or before it.
    /// The focus stays where it is.
    pub(super) fn step(&self, next: bool) {
        let count = self
            .found
            .borrow()
            .as_ref()
            .map_or(0, |found| found.items.len());
        if count == 0 {
            return;
        }
        self.choose_match(match (self.current.get(), next) {
            (Some(index), true) => (index + 1) % count,
            (Some(index), false) => (index + count - 1) % count,
            (None, true) => 0,
            (None, false) => count - 1,
        });
    }

    fn choose(&self, index: usize) {
        let target = match self.list() {
            List::Contents => self
                .contents
                .borrow()
                .get(index)
                .map(|entry| entry.target.clone()),
            List::Bookmarks => self
                .bookmarks
                .borrow()
                .as_ref()
                .and_then(|bookmarks| bookmarks.get(index))
                .map(|bookmark| Target::Place(bookmark.locator.clone())),
            List::Search => return self.choose_match(index),
        };
        if let Some(target) = target {
            (self.on_event)(Event::Go(target));
        }
    }

    fn choose_match(&self, index: usize) {
        let target = self
            .found
            .borrow()
            .as_ref()
            .and_then(|found| Some(found.items.get(index)?.target.clone()));
        let Some(target) = target else {
            return;
        };
        let last = self.current.replace(Some(index));
        if self.list() == List::Search {
            if let Some(row) = last.and_then(|last| self.rows.row_at_index(last as i32)) {
                mark(&row, false);
            }
            if let Some(row) = self.rows.row_at_index(index as i32) {
                mark(&row, true);
                if let (Some(bounds), Some(view)) =
                    (row.compute_bounds(&self.rows), self.rows.adjustment())
                {
                    let top = f64::from(bounds.y());
                    view.clamp_page(top, top + f64::from(bounds.height()));
                }
            }
        }
        (self.on_event)(Event::Match(target));
    }

    fn render_if(&self, list: List) {
        if self.list() == list {
            self.render();
        }
    }

    fn render(&self) {
        let list = self.list();
        let focused = self
            .rows
            .focus_child()
            .and_downcast::<gtk::ListBoxRow>()
            .map(|row| row.index());
        self.entry.set_visible(list == List::Search);
        self.steps.set_visible(list == List::Search);
        self.rows.remove_all();
        let status = match list {
            List::Contents => {
                let contents = self.contents.borrow();
                for entry in contents.iter() {
                    self.append(&line(&entry.label, entry.depth), &entry.label);
                }
                let empty = "No table of contents in this document.";
                if contents.is_empty() { empty } else { "" }.to_owned()
            }
            List::Bookmarks => match self.bookmarks.borrow().as_deref() {
                Some([]) => "Save a passage with Ctrl+D.".into(),
                Some(bookmarks) => {
                    for bookmark in bookmarks {
                        self.append(&self.bookmark_line(bookmark), &bookmark.label);
                    }
                    String::new()
                }
                None => "Loading bookmarks…".into(),
            },
            List::Search => match self.found.borrow().as_ref() {
                Some(found) => {
                    for entry in &found.items {
                        self.append(&line(&entry.label, 0), &entry.label);
                    }
                    let current = self.current.get();
                    if let Some(row) =
                        current.and_then(|index| self.rows.row_at_index(index as i32))
                    {
                        mark(&row, true);
                    }
                    found.summary.clone()
                }
                None if self.is_searching() => "Searching…".into(),
                None => "Search the whole document.".into(),
            },
        };
        self.status.set_text(&status);
        self.status.set_visible(!status.is_empty());
        if let Some(index) = focused {
            // The row that took the place of the focused one, or the last.
            let row = (0..=index)
                .rev()
                .find_map(|index| self.rows.row_at_index(index));
            if !row.is_some_and(|row| row.grab_focus()) {
                self.menu.grab_focus();
            }
        }
    }

    /// Assistive technology needs to be told the name of a row, and that it can
    /// be chosen.
    fn append(&self, content: &impl IsA<gtk::Widget>, name: &str) {
        let row = gtk::ListBoxRow::builder().child(content).build();
        row.update_property(&[gtk::accessible::Property::Label(name)]);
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
        self.rows.append(&row);
    }

    fn bookmark_line(&self, bookmark: &Bookmark) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let label = line(&bookmark.label, 0);
        label.set_hexpand(true);
        row.append(&label);
        let remove = icon_button("edit-delete-symbolic", "Remove bookmark");
        remove.set_valign(gtk::Align::Center);
        let on_event = Rc::clone(&self.on_event);
        let id = bookmark.id.clone();
        remove.connect_clicked(move |_| on_event(Event::RemoveBookmark(id.clone())));
        row.append(&remove);
        row
    }
}

fn line(label: &str, depth: u32) -> gtk::Label {
    gtk::Label::builder()
        .label(label)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .max_width_chars(29)
        .margin_start((depth.min(3) * 12) as i32)
        .build()
}

fn mark(row: &gtk::ListBoxRow, current: bool) {
    if current {
        row.add_css_class("current");
    } else {
        row.remove_css_class("current");
    }
    row.update_state(&[gtk::accessible::State::Selected(Some(current))]);
}

fn summary(matches: &Matches, pictures: bool) -> String {
    let listed = matches.items.len();
    let count = |count: usize| match count {
        1 => "1 match".to_owned(),
        count => format!("{count} matches"),
    };
    match matches.total {
        _ if !matches.complete => format!("{} · searching…", count(listed)),
        Some(0) if pictures => "No matches. Scanned pages may not contain searchable text.".into(),
        Some(0) => "No matches.".into(),
        Some(total) if total > listed => {
            format!("{}; the first {listed} are listed.", count(total))
        }
        Some(total) => count(total),
        None => format!("The first {} are listed.", count(listed)),
    }
}

/// What the native checks look at and do in place of the reader.
#[cfg(feature = "smoke")]
impl Sidebar {
    pub(super) fn entry(&self) -> &gtk::SearchEntry {
        &self.entry
    }

    pub(super) fn status(&self) -> String {
        self.status.text().into()
    }

    pub(super) fn contents(&self) -> Vec<Entry> {
        self.contents.borrow().clone()
    }

    pub(super) fn current(&self) -> Option<usize> {
        self.current.get()
    }

    pub(super) fn lines(&self) -> Vec<String> {
        (0..)
            .map_while(|index| self.rows.row_at_index(index))
            .filter_map(|row| row.child())
            .filter_map(|child| {
                let label = child.clone().downcast::<gtk::Label>().ok();
                label.or_else(|| child.first_child().and_downcast())
            })
            .map(|label| label.text().into())
            .collect()
    }

    pub(super) fn activate(&self, index: i32) {
        let row = self.rows.row_at_index(index).expect("row to choose");
        self.rows.emit_by_name::<()>("row-activated", &[&row]);
    }
}
