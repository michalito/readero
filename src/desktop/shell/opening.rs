//! Opening a document, and replacing the one that is being read.
//!
//! Callers say completely what they want. What is being prepared, and whom its
//! callbacks belong to, never leaves this module. The document on screen stays
//! until the next one can be shown.
use super::navigation::Visit;
use super::*;

#[derive(Default)]
pub(super) struct State {
    generation: Cell<u64>,
    ready: Cell<bool>,
    serial: Cell<u64>,
    candidate: RefCell<Option<Candidate>>,
}

struct Request {
    path: PathBuf,
    location: Option<Visit>,
    history: History<Visit>,
    href: Option<String>,
    reload: bool,
}

impl Request {
    fn file(path: PathBuf) -> Self {
        Self {
            path,
            location: None,
            history: History::default(),
            href: None,
            reload: false,
        }
    }
}

struct Candidate {
    request: Request,
    reader: Option<(DocumentRecord, Reflow)>,
    loading: Option<pdf::Loading>,
    password: Option<adw::AlertDialog>,
    startup_timer: Option<glib::SourceId>,
    /// Shown once the document is displayed, so a failed open stays quiet.
    notice: Option<&'static str>,
}

struct Committed {
    generation: u64,
    href: Option<String>,
}

impl Shell {
    pub fn open(self: &Rc<Self>, path: PathBuf) {
        self.open_document(Request::file(path));
    }

    /// The file that is being read has other content now.
    pub(super) fn open_changed(self: &Rc<Self>, path: PathBuf) {
        self.open_document(Request {
            reload: true,
            ..Request::file(path)
        });
    }

    /// Back or Forward leads to another document.
    pub(super) fn open_visit(self: &Rc<Self>, visit: Visit, history: History<Visit>) {
        self.open_document(Request {
            location: Some(visit.clone()),
            history,
            ..Request::file(visit.path)
        });
    }

    /// A link leads to a heading in another document, or to its start.
    pub(super) fn open_related(
        self: &Rc<Self>,
        path: PathBuf,
        href: Option<String>,
        history: History<Visit>,
    ) {
        self.open_document(Request {
            href,
            history,
            ..Request::file(path)
        });
    }

    /// Asks for a file: any document, or the one with this id that has moved.
    pub(super) fn choose_document(self: &Rc<Self>, moved: Option<String>) {
        let documents = gtk::FileFilter::new();
        documents.set_name(Some("Reading documents"));
        for suffix in ["pdf", "epub", "md", "markdown"] {
            documents.add_suffix(suffix);
        }
        let all = gtk::FileFilter::new();
        all.set_name(Some("All files"));
        all.add_pattern("*");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.extend_from_slice(&[documents, all]);
        let dialog = gtk::FileDialog::builder()
            .title(if moved.is_some() {
                "Locate your document"
            } else {
                "Open a document"
            })
            .modal(true)
            .filters(&filters)
            .build();
        let weak = Rc::downgrade(self);
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |result| {
            if let (Some(s), Ok(file)) = (weak.upgrade(), result)
                && let Some(path) = file.path()
            {
                match moved {
                    Some(id) => s.locate(id, path),
                    None => s.open(path),
                }
            }
        });
    }

    fn locate(self: &Rc<Self>, id: String, path: PathBuf) {
        let pending = self.reading_state.locate(id, path);
        let stamp = self.view_stamp();
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let result = pending.await;
            let Some(s) = weak.upgrade() else {
                return;
            };
            s.refresh_storage();
            match result {
                // Unless the reader has opened something else meanwhile.
                Ok(record) if s.is_view(stamp) => s.open(record.path),
                Ok(_) => {}
                Err(error) => s.action_error("Couldn’t locate this document.", error),
            }
        });
    }

    fn open_document(self: &Rc<Self>, request: Request) {
        if self.is_closing() {
            return;
        }
        self.discard_candidate(true);
        let serial = self.opening.serial.get();
        let path = request.path.clone();
        let reload = request.reload;
        self.opening.candidate.replace(Some(Candidate {
            request,
            reader: None,
            loading: None,
            password: None,
            startup_timer: None,
            notice: None,
        }));
        if let Err(error) = Format::from_path(&path) {
            self.open_error(&error.to_string());
            return;
        }
        self.save();
        if self.surface.borrow().is_none() {
            self.show_loading();
        }
        let weak = Rc::downgrade(self);
        // Reload uses the active reading state, captured after parsing. It must
        // not replace it with an older persisted snapshot.
        let pending = (!reload).then(|| self.reading_state.document(path.clone()));
        glib::MainContext::default().spawn_local(async move {
            let loaded = if let Some(pending) = pending { Some(pending.await) } else { None };
            let Some(shell) = weak.upgrade() else { return; };
            if !shell.is_open(serial) { return; }
            let mut notice = None;
            let mut record = match loaded {
                Some(Ok(opened)) => {
                    if let Some(error) = opened.storage_error { shell.storage_error(&error); }
                    if let Some(repair) = &opened.repair {
                        glib::g_message!("readero", "Saved reading data was reset: {}", repair.detail());
                        notice = Some(repair.message());
                    }
                    opened.record
                }
                Some(Err(error)) => {
                    shell.open_error(&if path.is_file() { error.to_string() } else {
                        "This document could not be found. Return to reading home to locate its new location.".into()
                    });
                    return;
                }
                None => {
                    let Some(record) = shell.current.borrow().clone() else { return; };
                    record
                }
            };
            if let Some(candidate) = shell.opening.candidate.borrow_mut().as_mut() {
                if let Some(target) = &candidate.request.location {
                    record.locator = Some(target.locator.clone());
                    record.settings = target.settings.clone();
                } else {
                    candidate.notice = notice;
                }
            }
            if record.format == Format::Pdf {
                shell.load_pdf(record, serial);
                return;
            }
            let path = record.path.clone();
            let format = record.format;
            let result = gio::spawn_blocking(move || Publication::open(&path, format)).await;
            if !shell.is_open(serial) { return; }
            match result {
                Ok(Ok(publication)) => {
                    shell.capture_latest(&mut record);
                    shell.stage_reflow(publication, record, serial);
                }
                Ok(Err(error)) => shell.open_error(&error.to_string()),
                Err(_) => shell.open_error("The document worker stopped. Try opening the file again."),
            }
        });
    }

    fn capture_latest(&self, record: &mut DocumentRecord) {
        let explicit_location = self
            .opening
            .candidate
            .borrow()
            .as_ref()
            .is_some_and(|c| c.request.location.is_some());
        if !explicit_location
            && let Some(latest) = self.record_for_save()
            && latest.path == record.path
        {
            record.locator = latest.locator;
            record.settings = latest.settings;
        }
    }

    fn load_pdf(self: &Rc<Self>, record: DocumentRecord, serial: u64) {
        let weak = Rc::downgrade(self);
        let path = record.path.clone();
        let loading = pdf::Loading::start(&path, move |outcome| {
            let Some(s) = weak.upgrade() else {
                return;
            };
            if !s.is_open(serial) {
                return;
            }
            match outcome {
                pdf::Outcome::Opened(document) => s.show_pdf(&document, record.clone()),
                pdf::Outcome::Locked { refused } => s.password(serial, refused),
                pdf::Outcome::Failed(message) => s.open_error(&message),
            }
        });
        if let Some(candidate) = self.opening.candidate.borrow_mut().as_mut() {
            candidate.loading = Some(loading);
        }
    }

    fn show_pdf(self: &Rc<Self>, document: &pdf::Document, mut record: DocumentRecord) {
        self.capture_latest(&mut record);
        let generation = self.commit_open(record.clone()).generation;
        let weak = Rc::downgrade(self);
        let pdf = Pdf::new(
            document,
            &record.settings,
            record.locator.as_ref(),
            move |event| {
                if let Some(s) = weak.upgrade() {
                    s.surface_event(generation, event);
                }
            },
        );
        self.content().add_named(pdf.widget(), Some("reader"));
        self.content().set_visible_child_name("reader");
        self.surface.replace(Some(Surface::Pdf(pdf)));
        self.ready(generation, &document.title().unwrap_or(record.title));
        // A new document has a place from the start, and a saved one can have
        // been outside this file.
        if let Some(surface) = self.surface.borrow().as_ref() {
            surface.report();
        }
        self.arm_reload();
    }

    // Opening has its own serial: the current reader keeps accepting position
    // updates until the candidate has successfully initialized.
    fn is_open(&self, serial: u64) -> bool {
        self.opening.serial.get() == serial && self.is_opening() && !self.is_closing()
    }

    pub(super) fn generation(&self) -> u64 {
        self.opening.generation.get()
    }

    pub(super) fn is_ready(&self) -> bool {
        self.opening.ready.get()
    }

    pub(super) fn is_opening(&self) -> bool {
        self.opening.candidate.borrow().is_some()
    }

    pub(super) fn view_stamp(&self) -> (u64, u64) {
        (self.generation(), self.opening.serial.get())
    }

    pub(super) fn is_view(&self, stamp: (u64, u64)) -> bool {
        self.view_stamp() == stamp && !self.is_closing()
    }

    fn candidate_mapped(&self) -> bool {
        self.opening
            .candidate
            .borrow()
            .as_ref()
            .is_some_and(|c| c.reader.is_some())
    }

    pub(super) fn can_interact(&self) -> bool {
        !self.is_closing() && !self.candidate_mapped()
    }

    /// Whether what is typed is kept. Nobody is to lose a word because the file
    /// has changed: the notebook and the search stay while it is read again.
    pub(super) fn can_type(&self) -> bool {
        let candidate = self.opening.candidate.borrow();
        self.can_interact()
            || !self.is_closing() && candidate.as_ref().is_some_and(|c| c.request.reload)
    }

    pub(super) fn accepts_position(&self) -> bool {
        self.is_ready() && self.can_interact()
    }

    pub(super) fn prepare_navigation(self: &Rc<Self>) -> bool {
        if !self.can_interact() {
            return false;
        }
        if self.is_opening() {
            self.cancel_open();
        }
        self.match_places.take();
        self.sidebar.stop_waiting();
        self.cancel_passage_navigation();
        true
    }

    fn advance_document(&self) -> u64 {
        let generation = self.generation() + 1;
        self.opening.generation.set(generation);
        self.opening.ready.set(false);
        generation
    }

    pub(super) fn cancel_open(self: &Rc<Self>) {
        self.discard_candidate(true);
        self.arm_reload();
    }

    /// Goes back to the document that is being read, if there is one.
    pub(super) fn discard_candidate(&self, retry_reload: bool) {
        self.opening.serial.set(self.opening.serial.get() + 1);
        if let Some(candidate) = self.opening.candidate.take() {
            if let Some(timer) = candidate.startup_timer {
                timer.remove();
            }
            if retry_reload && candidate.request.reload {
                self.watch.try_again(candidate.request.path);
            }
            if let Some(dialog) = candidate.password {
                dialog.close();
            }
            if let Some((_, reader)) = candidate.reader {
                reader.close();
                self.content().remove(&reader.view);
                if self.surface.borrow().is_some() {
                    self.content().set_visible_child_name("reader");
                    self.offer_focus();
                }
            }
        }
        self.update_controls();
    }

    fn open_error(self: &Rc<Self>, message: &str) {
        let reload = self
            .opening
            .candidate
            .borrow()
            .as_ref()
            .is_some_and(|c| c.request.reload);
        self.discard_candidate(false);
        if self.surface.borrow().is_some() {
            let action = if reload { "update" } else { "open" };
            self.action_error(&format!("Couldn’t {action} this document."), message);
        } else {
            self.show_failure(message);
        }
        self.arm_reload();
    }

    fn commit_open(self: &Rc<Self>, record: DocumentRecord) -> Committed {
        let candidate = self
            .opening
            .candidate
            .take()
            .expect("only a ready candidate can commit");
        if let Some(timer) = candidate.startup_timer {
            timer.remove();
        }
        if let Some(notice) = candidate.notice {
            self.toast(notice);
        }
        let same_document = self
            .current
            .borrow()
            .as_ref()
            .is_some_and(|r| r.path == record.path);
        self.save();
        if !candidate.request.reload {
            self.drop_focus();
        }
        if same_document {
            // Keep edits observed during preparation, including an ordinary
            // reopen of the same document. The replacement may predate them.
            self.dispose_reader();
        } else {
            self.dispose_surface();
        }
        let generation = self.advance_document();
        self.current.replace(Some(record));
        self.activate_notebook(self.current.borrow().clone());
        if !candidate.request.reload {
            self.history.replace(candidate.request.history);
            self.focus.set(false);
            self.show_sidebar(false);
            self.sidebar.clear();
        }
        Committed {
            generation,
            href: candidate.request.href,
        }
    }

    fn stage_reflow(
        self: &Rc<Self>,
        publication: Publication,
        mut record: DocumentRecord,
        serial: u64,
    ) {
        let changed = !record.revision.is_empty() && record.revision != publication.revision;
        record.revision = publication.revision.clone();
        let committed = Cell::new(None);
        let notices = RefCell::new(Vec::<String>::new());
        let weak = Rc::downgrade(self);
        let reader = Reflow::new(publication, &record, changed, move |mut event| {
            let Some(s) = weak.upgrade() else {
                return;
            };
            if let Some(generation) = committed.get() {
                s.surface_event(generation, event);
                return;
            }
            if !s.is_open(serial) {
                return;
            }
            match &event {
                Event::Ready { .. } => {
                    let pending = s
                        .opening
                        .candidate
                        .borrow_mut()
                        .as_mut()
                        .and_then(|c| c.reader.take());
                    let Some((mut record, reader)) = pending else {
                        return;
                    };
                    let staged_locator = record.locator.clone();
                    s.capture_latest(&mut record);
                    let restore = (record.locator != staged_locator)
                        .then(|| record.locator.clone())
                        .flatten();
                    if let Some(latest) = &restore
                        && let Event::Ready { position, .. } = &mut event
                    {
                        // Ready describes the earlier staging snapshot. Keep
                        // the final active location until the renderer catches up.
                        let label = s.label("position_label").text().into();
                        *position = Some((latest.clone(), label));
                    }
                    let result = s.commit_open(record);
                    let generation = result.generation;
                    committed.set(Some(generation));
                    s.content().remove(&reader.view);
                    s.content().add_named(&reader.view, Some("reader"));
                    s.content().set_visible_child_name("reader");
                    reader.view.set_sensitive(true);
                    s.surface.replace(Some(Surface::Reflow(reader)));
                    s.surface_event(generation, event);
                    if let Some(locator) = restore {
                        s.goto(Target::Place(locator), false);
                    }
                    if let Some(href) = result.href {
                        s.goto(Target::Href(href), false);
                    }
                    s.arm_reload();
                    for message in notices.take() {
                        s.toast(&message);
                    }
                }
                Event::Failed { message } => s.open_error(message),
                Event::Notice { message } => notices.borrow_mut().push(message.clone()),
                _ => {}
            }
        });
        self.content().add_named(&reader.view, Some("candidate"));
        reader.view.set_sensitive(false);
        if let Some(candidate) = self.opening.candidate.borrow_mut().as_mut() {
            candidate.reader = Some((record, reader));
        }
        self.update_controls();
        // Map the candidate so WebKit can finish real layout before committing.
        self.content().set_visible_child_name("candidate");
        // WebKit can fail without delivering a bridge message. Bound that
        // wait while retaining the active document and its unsaved notebook.
        // Parsing and password entry happen before this renderer-only deadline.
        let weak = Rc::downgrade(self);
        let timer = glib::timeout_add_local_once(Duration::from_secs(30), move || {
            if let Some(s) = weak.upgrade()
                && s.is_open(serial)
            {
                if let Some(candidate) = s.opening.candidate.borrow_mut().as_mut() {
                    candidate.startup_timer.take();
                }
                s.open_error("The document took too long to open. Try opening it again.");
            }
        });
        if let Some(candidate) = self.opening.candidate.borrow_mut().as_mut() {
            candidate.startup_timer = Some(timer);
        }
    }

    fn ready(self: &Rc<Self>, generation: u64, title: &str) {
        if !self.is_current(generation) {
            return;
        }
        self.opening.ready.set(true);
        if let Some(record) = self.current.borrow_mut().as_mut() {
            record.title = title.to_owned();
            record.last_opened = now();
        }
        self.label("document_title").set_text(title);
        self.window.set_title(Some(&format!("{title} — Readero")));
        self.update_controls();
        self.show_notebook();
        self.notebook_location();
        self.load_bookmarks();
        self.sidebar.search_again();
        self.watch_markdown();
        self.offer_focus();
        self.save();
    }

    pub(super) fn surface_event(self: &Rc<Self>, generation: u64, event: Event) {
        if self.generation() != generation {
            return;
        }
        // The sidebar takes its lists at any time. Everything else is not for a
        // reader who is closing the window or waiting for another document.
        let event = match event {
            Event::Contents(contents) => return self.sidebar.set_contents(contents),
            Event::Matches(matches) => {
                self.sidebar.set_matches(matches, self.is_pdf());
                return self.update_controls();
            }
            event => event,
        };
        if self.is_closing() {
            return;
        }
        if self.candidate_mapped() {
            // A location posted before the active reader was hidden can arrive
            // while its replacement lays out. Keep it for commit_open's save.
            // Nothing else of the hidden reader is to change what is shown.
            if let Event::Location { locator, label } = event
                && self.is_ready()
                && locator.validate().is_ok()
            {
                self.label("position_label").set_text(&label);
                if let Some(record) = self.current.borrow_mut().as_mut() {
                    record.locator = Some(locator);
                }
                self.schedule_save();
            }
            return;
        }
        match event {
            Event::Ready {
                title,
                contents,
                position,
            } => {
                self.sidebar.set_contents(contents);
                self.ready(generation, &title);
                if let Some((locator, label)) = position {
                    self.position(locator, &label);
                }
            }
            Event::Location { locator, label } => self.position(locator, &label),
            Event::Moved => self.cancel_passage_navigation(),
            Event::Zoomed { scale } => {
                if let Some(record) = self.current.borrow_mut().as_mut() {
                    record.settings.pdf_sizing = "custom".into();
                    record.settings.pdf_scale = scale;
                    record.settings.normalize();
                }
                self.update_controls();
                self.schedule_save();
            }
            Event::Jump { from } => {
                if let Some(locator) = from
                    && self.prepare_navigation()
                    && let Some(record) = self.record_for_save()
                {
                    self.leave(Visit {
                        path: record.path,
                        locator,
                        settings: record.settings,
                    });
                }
            }
            Event::External { href } => self.external(&href),
            Event::Related { href } => self.related(&href),
            Event::Failed { message } | Event::Notice { message } => self.toast(&message),
            Event::Selection { available } => self.source_selection(available),
            Event::Capture => self.save_selected_passage(),
            // Taken above.
            Event::Contents(_) | Event::Matches(_) => {}
            Event::Escape => self.step_out(),
        }
    }

    pub(super) fn is_current(&self, generation: u64) -> bool {
        self.generation() == generation && !self.is_closing()
    }

    pub(super) fn dispose_surface(&self) {
        self.watch.stop();
        self.dispose_reader();
        self.advance_document();
    }

    fn dispose_reader(&self) {
        let surface = self.surface.borrow_mut().take();
        if let Some(surface) = &surface {
            surface.close();
        }
        if let Some(widget) = self.content().child_by_name("reader") {
            self.content().remove(&widget);
        }
        drop(surface);
    }

    fn password(self: &Rc<Self>, serial: u64, incorrect: bool) {
        let dialog = adw::AlertDialog::builder()
            .heading("Unlock this PDF")
            .body(if incorrect {
                "That password didn’t unlock the PDF. Try again."
            } else {
                "Enter the document password. It is used only for this session."
            })
            .build();
        let entry = gtk::PasswordEntry::builder()
            .show_peek_icon(true)
            .activates_default(true)
            .build();
        dialog.set_extra_child(Some(&entry));
        dialog.add_responses(&[("cancel", "Cancel"), ("unlock", "Unlock")]);
        dialog.set_default_response(Some("unlock"));
        dialog.set_close_response("cancel");
        dialog.set_response_appearance("unlock", adw::ResponseAppearance::Suggested);
        dialog.set_focus(Some(&entry));
        let weak = Rc::downgrade(self);
        dialog.connect_response(None, move |_, response| {
            if let Some(s) = weak.upgrade() {
                if !s.is_open(serial) {
                    return;
                }
                if response == "unlock" {
                    let password = entry.text().to_string();
                    entry.set_text("");
                    if let Some(candidate) = s.opening.candidate.borrow().as_ref()
                        && let Some(loading) = &candidate.loading
                    {
                        loading.unlock(&password);
                    }
                } else {
                    s.cancel_open();
                    if s.surface.borrow().is_none() {
                        s.home();
                    }
                }
            }
        });
        if let Some(candidate) = self.opening.candidate.borrow_mut().as_mut() {
            candidate.password = Some(dialog.clone());
        }
        dialog.present(Some(&self.window));
    }
}
