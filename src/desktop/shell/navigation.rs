//! Going to places in the document, coming back, and keeping some of them.
use super::*;

/// A place the reader left, with the appearance it had.
#[derive(Clone, PartialEq)]
pub(super) struct Visit {
    pub(super) path: PathBuf,
    pub(super) locator: Locator,
    pub(super) settings: Settings,
}

impl Shell {
    pub(super) fn sidebar_event(self: &Rc<Self>, event: sidebar::Event) {
        match event {
            sidebar::Event::Go(target) => self.goto(target, true),
            sidebar::Event::Match(target) => self.goto_match(&target),
            sidebar::Event::Search(query) => {
                if let Some(surface) = self.surface.borrow().as_ref() {
                    surface.search(&query);
                }
                self.update_controls();
            }
            sidebar::Event::RemoveBookmark(id) => self.remove_bookmark(id),
            sidebar::Event::SearchChanged => {
                self.match_places.take();
                self.update_controls();
            }
            sidebar::Event::Escape => self.escape(),
        }
    }

    pub(super) fn turn(self: &Rc<Self>, next: bool) {
        if !self.prepare_navigation() {
            return;
        }
        if let Some(surface) = self.surface.borrow().as_ref() {
            surface.turn(next);
        }
    }

    /// Goes to a place. Back returns from it if it is to be remembered.
    pub(super) fn goto(self: &Rc<Self>, target: Target, remember: bool) {
        if !self.prepare_navigation() {
            return;
        }
        if remember {
            self.remember_place();
        }
        if let Some(surface) = self.surface.borrow().as_ref() {
            surface.goto(&target);
        }
    }

    /// Going through the matches is one journey, and Back returns to where it
    /// began. It begins anew wherever the reader has read on.
    fn goto_match(self: &Rc<Self>, target: &Target) {
        let mut journey = self.match_places.take();
        if !self.prepare_navigation() {
            return;
        }
        let here = self.record_for_save().and_then(|record| record.locator);
        if !here.is_some_and(|here| journey.contains(&here)) {
            self.remember_place();
            journey.clear();
        }
        if let Some(surface) = self.surface.borrow().as_ref() {
            surface.goto(target);
        }
        // A PDF is there at once. A web page may still be on its way.
        let shown = match target {
            Target::Place(locator) => Some(locator.clone()),
            _ => self.record_for_save().and_then(|record| record.locator),
        };
        if let Some(shown) = shown
            && !journey.contains(&shown)
        {
            journey.push(shown);
        }
        self.match_places.replace(journey);
    }

    /// The place on screen, if there is one.
    fn visit(&self) -> Option<Visit> {
        let record = self.record_for_save()?;
        Some(Visit {
            path: record.path,
            locator: record.locator?,
            settings: record.settings,
        })
    }

    pub(super) fn remember_place(&self) {
        if let Some(here) = self.visit() {
            self.leave(here);
        }
    }

    /// The reader has left this place, which Back now returns to.
    pub(super) fn leave(&self, here: Visit) {
        self.history.borrow_mut().leave(here);
        self.update_controls();
    }

    pub(super) fn step_history(self: &Rc<Self>, forward: bool) {
        if !self.history.borrow().can_step(forward) || !self.prepare_navigation() {
            return;
        }
        let mut history = self.history.borrow().clone();
        let Some(target) = history.step(forward, self.visit()) else {
            return;
        };
        let same_document = self
            .current
            .borrow()
            .as_ref()
            .is_some_and(|record| record.path == target.path);
        if same_document {
            self.history.replace(history);
            self.change_settings(|settings| *settings = target.settings);
            self.goto(Target::Place(target.locator), false);
            self.update_controls();
        } else {
            self.open_visit(target, history);
        }
    }

    /// A link leads to another file beside this one.
    pub(super) fn related(self: &Rc<Self>, href: &str) {
        if !self.can_interact() {
            return;
        }
        let root = self
            .current
            .borrow()
            .as_ref()
            .and_then(|record| record.path.parent().map(Path::to_path_buf));
        let (file, heading) = match href.split_once('#') {
            Some((file, heading)) => (file, Some(readero::markdown::heading_href(heading))),
            None => (href, None),
        };
        let path = root
            .zip(readero::resource::resource_path(file).ok())
            .map(|(root, relative)| (root.join(relative), root))
            .filter(|(path, root)| path.canonicalize().is_ok_and(|path| path.starts_with(root)));
        let Some((path, _)) = path else {
            self.toast("The document this link leads to could not be found.");
            return;
        };
        let mut history = self.history.borrow().clone();
        if let Some(here) = self.visit() {
            history.leave(here);
        }
        self.open_related(path, heading, history);
    }

    pub(super) fn external(&self, href: &str) {
        if url::Url::parse(href)
            .is_ok_and(|url| matches!(url.scheme(), "https" | "http" | "mailto"))
        {
            gtk::UriLauncher::new(href).launch(Some(&self.window), gio::Cancellable::NONE, |_| {});
        }
    }

    pub(super) fn bookmark(self: &Rc<Self>) {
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
                        s.load_bookmarks();
                    }
                    Err(error) => s.action_error("Couldn’t bookmark this passage.", error),
                }
            }
        });
    }

    fn remove_bookmark(self: &Rc<Self>, id: String) {
        let pending = self.reading_state.remove_bookmark(id);
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let result = pending.await;
            if let Some(s) = weak.upgrade() {
                if let Err(error) = result {
                    s.action_error("Couldn’t remove this bookmark.", error);
                }
                s.load_bookmarks();
            }
        });
    }

    /// Puts what is stored into the sidebar. To be called when that may differ
    /// from what the sidebar has.
    pub(super) fn load_bookmarks(self: &Rc<Self>) {
        let Some(id) = self.current.borrow().as_ref().map(|r| r.id.clone()) else {
            return;
        };
        let generation = self.generation();
        let pending = self.reading_state.bookmarks(id);
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let result = pending.await;
            let Some(s) = weak.upgrade().filter(|s| s.generation() == generation) else {
                return;
            };
            match result {
                Ok(bookmarks) => s.sidebar.set_bookmarks(bookmarks),
                Err(error) => s.storage_error(&error.to_string()),
            }
        });
    }
}
