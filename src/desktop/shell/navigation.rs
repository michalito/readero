use super::*;

/// The lists the sidebar offers, in the order of its menu.
pub(super) const CONTENTS: u32 = 0;
pub(super) const BOOKMARKS: u32 = 1;
pub(super) const SEARCH: u32 = 2;

impl Shell {
    pub(super) fn sidebar_kind(&self) -> u32 {
        self.object::<gtk::DropDown>("sidebar_kind").selected()
    }

    pub(super) fn turn(self: &Rc<Self>, next: bool) {
        if !self.prepare_navigation() {
            return;
        }
        if let Some(surface) = self.surface.borrow().as_ref() {
            surface.turn(next);
        }
    }

    pub(super) fn goto(self: &Rc<Self>, target: Target, remember: bool) {
        if !self.prepare_navigation() {
            return;
        }
        if remember && let Some(locator) = self.record_for_save().and_then(|r| r.locator) {
            self.push_history(locator);
        }
        if let Some(surface) = self.surface.borrow().as_ref() {
            surface.goto(&target);
        }
        self.sync_controls();
    }

    pub(super) fn show_search(&self) {
        if !self.can_interact() {
            return;
        }
        self.sidebar().set_reveal_child(true);
        self.object::<gtk::DropDown>("sidebar_kind")
            .set_selected(SEARCH);
        self.entry().set_visible(true);
        self.object::<gtk::Box>("search_navigation")
            .set_visible(true);
        self.entry().grab_focus();
    }

    pub(super) fn clear_navigation(&self) {
        let list = self.list();
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }
    }

    pub(super) fn refresh_sidebar(self: &Rc<Self>) {
        self.clear_navigation();
        let kind = self.sidebar_kind();
        self.entry().set_visible(kind == SEARCH);
        self.object::<gtk::Box>("search_navigation")
            .set_visible(kind == SEARCH);
        self.label("search_status").set_text("");
        match kind {
            CONTENTS => {
                let toc = self.toc.borrow().clone();
                if toc.is_empty() {
                    self.label("search_status")
                        .set_text("No table of contents in this document.");
                }
                for item in toc {
                    self.navigation_row(&item.label, item.target, item.depth);
                }
            }
            BOOKMARKS => self.show_bookmarks(),
            _ => self.search(&self.entry().text()),
        }
    }

    pub(super) fn navigation_row(self: &Rc<Self>, title: &str, target: Target, depth: u32) {
        let label = gtk::Label::builder()
            .label(title)
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .max_width_chars(29)
            .margin_start((depth.min(3) * 12) as i32)
            .build();
        let button = gtk::Button::builder()
            .child(&label)
            .css_classes(["flat"])
            .build();
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |button| {
            if let Some(s) = weak.upgrade() {
                // The next match is the one after this.
                let row = button.parent().and_downcast::<gtk::ListBoxRow>();
                s.search_index.set(row.map_or(-1, |row| row.index()));
                s.goto(target.clone(), true);
            }
        });
        self.list().append(&button);
    }

    /// Empties the list for the matches of another query.
    pub(super) fn announce_search(&self, query: &str) {
        self.search_index.set(-1);
        self.clear_navigation();
        self.label("search_status").set_text(if query.is_empty() {
            "Search the whole document."
        } else {
            "Searching…"
        });
    }

    pub(super) fn search(self: &Rc<Self>, query: &str) {
        if !self.can_interact() {
            return;
        }
        self.announce_search(query);
        if let Some(surface) = self.surface.borrow().as_ref() {
            surface.search(query);
        }
    }

    pub(super) fn next_search_result(&self, next: bool) {
        if !self.can_interact() {
            return;
        }
        if self.sidebar_kind() != SEARCH {
            return;
        }
        let list = self.list();
        let mut count = 0;
        while list.row_at_index(count).is_some() {
            count += 1;
        }
        if count == 0 {
            return;
        }
        let index = if self.search_index.get() < 0 {
            if next { 0 } else { count - 1 }
        } else {
            (self.search_index.get() + if next { 1 } else { -1 }).rem_euclid(count)
        };
        if let Some(button) = list
            .row_at_index(index)
            .and_then(|row| row.child())
            .and_downcast::<gtk::Button>()
        {
            button.emit_clicked();
            button.grab_focus();
        }
    }

    /// Contents can arrive after the reader has turned to another list.
    pub(super) fn show_contents(self: &Rc<Self>, contents: Vec<Entry>) {
        self.toc.replace(contents);
        if self.sidebar_kind() == CONTENTS {
            self.refresh_sidebar();
        }
    }

    /// Matches can arrive after the reader has asked for something else.
    pub(super) fn show_matches(self: &Rc<Self>, matches: Matches) {
        if self.sidebar_kind() != SEARCH
            || matches.query.is_empty()
            || self.entry().text() != matches.query
        {
            return;
        }
        self.clear_navigation();
        let listed = matches.items.len();
        let count = |count: usize| match count {
            1 => "1 match".to_owned(),
            count => format!("{count} matches"),
        };
        self.label("search_status").set_text(&match matches.total {
            _ if !matches.complete => format!("{} · searching…", count(listed)),
            Some(0) if self.is_pdf() => {
                "No matches. Scanned pages may not contain searchable text.".into()
            }
            Some(0) => "No matches.".into(),
            Some(total) if total > listed => {
                format!("{}; the first {listed} are listed.", count(total))
            }
            Some(total) => count(total),
            None => format!("The first {} are listed.", count(listed)),
        });
        for item in matches.items {
            self.navigation_row(&item.label, item.target, 0);
        }
    }

    pub(super) fn bookmark(self: &Rc<Self>) {
        if !self.can_interact() {
            return;
        }
        let Some(record) = self.record_for_save() else {
            return;
        };
        let Some(locator) = record.locator.clone() else {
            return;
        };
        let bookmark = Bookmark {
            id: uuid::Uuid::new_v4().to_string(),
            document_id: record.id.clone(),
            label: locator.label(),
            locator,
        };
        let pending = self.reading_state.bookmark(record, bookmark);
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let result = pending.await;
            if let Some(s) = weak.upgrade() {
                s.refresh_storage();
                match result {
                    Ok(()) => {
                        s.toast("Passage bookmarked");
                        if s.sidebar_kind() == BOOKMARKS {
                            s.show_bookmarks();
                        }
                    }
                    Err(error) => s.action_error("Couldn’t bookmark this passage.", &error),
                }
            }
        });
    }

    pub(super) fn show_bookmarks(self: &Rc<Self>) {
        let Some(id) = self.current.borrow().as_ref().map(|r| r.id.clone()) else {
            return;
        };
        let weak = Rc::downgrade(self);
        let generation = self.generation();
        let pending = self.reading_state.bookmarks(id);
        glib::MainContext::default().spawn_local(async move {
            let result = pending.await;
            let Some(s) = weak.upgrade() else {
                return;
            };
            if !s.is_current(generation) || s.sidebar_kind() != BOOKMARKS {
                return;
            }
            s.clear_navigation();
            match result {
                Ok(bookmarks) => {
                    if bookmarks.is_empty() {
                        s.label("search_status")
                            .set_text("Save a passage with Ctrl+D.");
                    }
                    for bookmark in bookmarks {
                        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
                        let open = gtk::Button::builder()
                            .label(&bookmark.label)
                            .hexpand(true)
                            .css_classes(["flat"])
                            .build();
                        let remove = icon_button("edit-delete-symbolic", "Remove bookmark");
                        let weak = Rc::downgrade(&s);
                        let locator = bookmark.locator;
                        open.connect_clicked(move |_| {
                            if let Some(s) = weak.upgrade() {
                                s.goto(Target::Place(locator.clone()), true);
                            }
                        });
                        let reading_state = s.reading_state.clone();
                        let weak = Rc::downgrade(&s);
                        let id = bookmark.id;
                        remove.connect_clicked(move |_| {
                            let reading_state = reading_state.clone();
                            let weak = std::rc::Weak::clone(&weak);
                            let id = id.clone();
                            glib::MainContext::default().spawn_local(async move {
                                let result = reading_state.remove_bookmark(id).await;
                                if let Some(s) = weak.upgrade() {
                                    if let Err(error) = result {
                                        s.storage_error(&error.to_string());
                                    }
                                    s.show_bookmarks();
                                }
                            });
                        });
                        row.append(&open);
                        row.append(&remove);
                        s.list().append(&row);
                    }
                }
                Err(error) => s.storage_error(&error.to_string()),
            }
        });
    }

    pub(super) fn external(&self, href: &str) {
        if url::Url::parse(href)
            .is_ok_and(|url| matches!(url.scheme(), "https" | "http" | "mailto"))
        {
            gtk::UriLauncher::new(href).launch(Some(&self.window), gio::Cancellable::NONE, |_| {});
        }
    }
}
