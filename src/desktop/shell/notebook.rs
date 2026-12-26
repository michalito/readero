//! The notebook beside the document: the reader's own text, the passages saved
//! from the document, and which of the notes belong to which of them.
//!
//! It knows nothing about the document. What it wants from it is an `Event`, and
//! the shell tells it what the document has to offer.
use super::*;
use readero::{
    notebook::{Editor, Notebook, SavedPassage},
    passage::Capture,
    reading_state::{Reply, SaveStatus},
};
use std::cell::Ref;

mod connections;
mod layout;
mod list;
mod text;

use connections::Connections;
use layout::Layout;
use list::List;
use text::Text;

pub(super) enum Event {
    /// The notebook is there, and says whether the reader wants to see it.
    Loaded,
    /// There is something to be saved, if only where the reader is in it.
    Changed,
    /// Go to the passage with this id.
    Follow(String),
    /// Save the words that are selected in the document.
    SaveSelection,
    /// Save the place in the document.
    SaveLocation,
    /// The words that are being saved are not wanted for relinking any more.
    RelinkEnded,
    /// Load the notebook again, or save it.
    Retry,
    Hide,
    Notice(String),
}

/// What there is in the document to be saved.
#[derive(Default)]
pub(super) struct Source {
    pub(super) words: Words,
    /// The place of the reader, if it is known.
    pub(super) location: Option<String>,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Words {
    #[default]
    None,
    Selected,
    /// The page is turned, and no words can be selected on it.
    Turned,
    /// They are being saved.
    Saving,
}

/// What the reader has begun with a passage, and is to finish elsewhere.
#[derive(Clone, PartialEq)]
enum Task {
    /// Select the notes to connect it to.
    Connect(String),
    /// Select the words in the document that it is to be found by.
    Relink(String),
}

/// Says what was begun with a passage, for as long as that is not finished.
struct Strip {
    strip: gtk::Box,
    message: gtk::Label,
    finish: gtk::Button,
    cancel: gtk::Button,
}

/// What of the notebook is not saved yet.
#[derive(Clone, Copy, Default, PartialEq, PartialOrd)]
enum Unsaved {
    #[default]
    Nothing,
    /// Where the reader is in it, and how it is laid out.
    Context,
    Content,
}

pub(super) struct Pane {
    panel: gtk::Box,
    layout: Rc<Layout>,
    status: gtk::Label,
    /// What went wrong, and how to try again.
    trouble: gtk::Box,
    trouble_message: gtk::Label,
    body: gtk::Box,
    connect: gtk::Button,
    save_words: gtk::Button,
    save_location: gtk::Button,
    location: gtk::Label,
    strip: Strip,
    text: Rc<Text>,
    connections: Connections,
    list: Rc<List>,
    source: RefCell<Source>,
    task: RefCell<Option<Task>>,
    unsaved: Cell<Unsaved>,
    /// How often the notebook is being saved now, and whether that saves
    /// anything the reader wrote.
    saving: Cell<usize>,
    saving_content: Cell<bool>,
    /// What the reader did is kept in this session only.
    failed: Cell<bool>,
    /// Changes with the notebook, so that a late one is not shown.
    loading: Cell<u64>,
    /// Why the notebook could not be loaded.
    unreadable: RefCell<Option<String>>,
    /// Whether the reader wants to see it, while there is no notebook that says.
    wanted: Cell<Option<bool>>,
    refresh: RefCell<Option<glib::SourceId>>,
    /// A question about this notebook. It goes with the notebook.
    question: RefCell<glib::WeakRef<adw::AlertDialog>>,
    may_type: Rc<dyn Fn() -> bool>,
    on_event: Box<dyn Fn(Event)>,
    weak: Weak<Self>,
}

impl Pane {
    /// `may_type` tells whether what the reader writes now is kept.
    pub(super) fn new(
        ui: &gtk::Builder,
        may_type: impl Fn() -> bool + 'static,
        on_event: impl Fn(Event) + 'static,
    ) -> Rc<Self> {
        let may_type: Rc<dyn Fn() -> bool> = Rc::new(may_type);
        let pane = Rc::new_cyclic(|weak: &Weak<Self>| {
            let on_text = Weak::clone(weak);
            let may_write = Rc::clone(&may_type);
            let writing = Text::new(
                ui,
                move || may_write(),
                move |event| {
                    if let Some(pane) = on_text.upgrade() {
                        pane.text_event(event);
                    }
                },
            );
            let on_open = Weak::clone(weak);
            let connections = Connections::new(writing.view(), move |passages| {
                if let Some(pane) = on_open.upgrade() {
                    pane.open_passages(passages);
                }
            });
            let on_find = Weak::clone(weak);
            let on_list = Weak::clone(weak);
            let list = List::new(
                ui,
                move |id| on_find.upgrade()?.passage(id),
                move |event| {
                    if let Some(pane) = on_list.upgrade() {
                        pane.list_event(event);
                    }
                },
            );
            let on_wish = Weak::clone(weak);
            let on_resize = Weak::clone(weak);
            let layout = Layout::new(
                ui,
                move |stacked| on_wish.upgrade().map_or(0, |pane| pane.size(stacked)),
                move |stacked, size| {
                    if let Some(pane) = on_resize.upgrade() {
                        pane.resized(stacked, size);
                    }
                },
            );
            Self {
                panel: find(ui, "notebook"),
                layout,
                status: find(ui, "notebook_status"),
                trouble: find(ui, "notebook_trouble"),
                trouble_message: find(ui, "notebook_trouble_message"),
                body: find(ui, "notebook_body"),
                connect: find(ui, "notebook_connect"),
                save_words: find(ui, "notebook_save_words"),
                save_location: find(ui, "notebook_save_location"),
                location: find(ui, "notebook_location"),
                strip: Strip {
                    strip: find(ui, "notebook_task"),
                    message: find(ui, "notebook_task_message"),
                    finish: find(ui, "notebook_task_finish"),
                    cancel: find(ui, "notebook_task_cancel"),
                },
                text: writing,
                connections,
                list,
                source: RefCell::default(),
                task: RefCell::default(),
                unsaved: Cell::default(),
                saving: Cell::default(),
                saving_content: Cell::default(),
                failed: Cell::default(),
                loading: Cell::default(),
                unreadable: RefCell::default(),
                wanted: Cell::default(),
                refresh: RefCell::default(),
                question: RefCell::default(),
                may_type,
                on_event: Box::new(on_event),
                weak: Weak::clone(weak),
            }
        });
        pane.wire(ui);
        pane.clear();
        pane
    }

    fn wire(&self, ui: &gtk::Builder) {
        let on_click = |button: &gtk::Button, act: fn(&Self)| {
            let weak = Weak::clone(&self.weak);
            button.connect_clicked(move |_| {
                if let Some(pane) = weak.upgrade() {
                    act(&pane);
                }
            });
        };
        on_click(&find(ui, "notebook_close"), |pane| {
            (pane.on_event)(Event::Hide);
        });
        on_click(&find(ui, "notebook_retry"), |pane| {
            (pane.on_event)(Event::Retry);
        });
        on_click(&self.connect, Self::connect_selection);
        on_click(&self.strip.finish, |pane| match pane.task() {
            Some(Task::Connect(_)) => pane.connect_selection(),
            Some(Task::Relink(_)) => (pane.on_event)(Event::SaveSelection),
            None => {}
        });
        on_click(&self.strip.cancel, |pane| {
            pane.cancel_task();
        });
        on_click(&self.save_words, |pane| {
            (pane.on_event)(Event::SaveSelection);
        });
        let others: gtk::MenuButton = find(ui, "notebook_save_other");
        let weak = Weak::clone(&self.weak);
        self.save_location.connect_clicked(move |_| {
            others.popdown();
            if let Some(pane) = weak.upgrade() {
                (pane.on_event)(Event::SaveLocation);
            }
        });
        // Undo goes for the passages as well, but not for a name in an entry.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Weak::clone(&self.weak);
        keys.connect_key_pressed(move |keys, key, keycode, state| {
            let focus = keys.widget().and_then(|panel| panel.root()?.focus());
            if state.contains(gdk::ModifierType::CONTROL_MASK)
                && commands::latin_letter(key, keycode) == Some(gdk::Key::z)
                && !focus.is_some_and(|focus| focus.is::<gtk::Text>())
                && let Some(pane) = weak.upgrade()
            {
                let redo = state.contains(gdk::ModifierType::SHIFT_MASK);
                pane.text.step(redo);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.panel.add_controller(keys);
        // The place of the text changes with its height and with the view.
        for adjustment in [
            self.text.widget().vadjustment(),
            self.text.widget().hadjustment(),
        ] {
            let weak = Weak::clone(&self.weak);
            adjustment.connect_changed(move |_| {
                if let Some(pane) = weak.upgrade() {
                    pane.queue_refresh();
                }
            });
        }
        let weak = Weak::clone(&self.weak);
        self.text.view().connect_map(move |_| {
            if let Some(pane) = weak.upgrade() {
                pane.queue_refresh();
            }
        });
    }

    /// The notebook as it is now, once it is loaded.
    pub(super) fn draft(&self) -> Option<Ref<'_, Notebook>> {
        self.text.notebook()
    }

    pub(super) fn is_loaded(&self) -> bool {
        self.draft().is_some()
    }

    pub(super) fn passage(&self, id: &str) -> Option<SavedPassage> {
        self.draft()?.passage(id).cloned()
    }

    /// There is no notebook to show, or another one is to come.
    pub(super) fn clear(&self) {
        self.loading.set(self.loading.get() + 1);
        if let Some(question) = self.question.take().upgrade() {
            question.force_close();
        }
        self.set_task(None);
        self.wanted.set(None);
        self.unreadable.take();
        self.unsaved.set(Unsaved::Nothing);
        self.text.show(None);
        self.source_changed();
        self.show_source();
        self.queue_refresh();
    }

    /// Shows a notebook as soon as it is there.
    pub(super) fn load(&self, notebook: Reply<Notebook>) {
        let loading = self.loading.get() + 1;
        self.loading.set(loading);
        self.unreadable.take();
        self.show_status();
        let weak = Weak::clone(&self.weak);
        glib::MainContext::default().spawn_local(async move {
            let result = notebook.await;
            let Some(pane) = weak.upgrade() else {
                return;
            };
            if pane.loading.get() != loading {
                return;
            }
            match result {
                Ok(notebook) => pane.show(notebook),
                Err(error) => {
                    let message = format!("Notebook could not be loaded. {error}");
                    pane.unreadable.replace(Some(message));
                    pane.show_status();
                }
            }
        });
    }

    fn show(&self, mut notebook: Notebook) {
        let wanted = self.wanted.take();
        notebook.visible = wanted.unwrap_or(notebook.visible);
        self.text.show(Some(notebook));
        if self.is_open() {
            self.layout.share();
        }
        self.show_passages();
        self.show_status();
        self.show_source();
        self.queue_refresh();
        (self.on_event)(Event::Loaded);
        if wanted.is_some() {
            self.changed(Unsaved::Context);
        }
    }

    /// The document has other content than before, or there is another one.
    pub(super) fn source_changed(&self) {
        self.list.forget_lost();
        self.show_passages();
    }

    /// The document is about to be left, or the window to be closed. Whatever
    /// the reader is in the middle of counts.
    pub(super) fn settle(&self) {
        self.list.finish_naming();
    }

    /// The notebook, if there is anything new in it since this was called last.
    pub(super) fn take_unsaved(&self) -> Option<Notebook> {
        let unsaved = self.unsaved.take();
        if unsaved == Unsaved::Nothing {
            return None;
        }
        let notebook = self.text.snapshot()?;
        self.saving.set(self.saving.get() + 1);
        if unsaved == Unsaved::Content {
            self.saving_content.set(true);
            self.show_status();
        }
        Some(notebook)
    }

    /// Saving what `take_unsaved` gave has come to an end.
    pub(super) fn saved(&self) {
        self.saving.set(self.saving.get() - 1);
        if self.saving.get() == 0 {
            self.saving_content.set(false);
        }
    }

    pub(super) fn show_storage(&self, status: &SaveStatus) {
        self.failed.set(status.error.is_some());
        self.show_status();
    }

    fn show_status(&self) {
        let unreadable = self.unreadable.borrow();
        let (status, trouble) = if let Some(message) = unreadable.as_deref() {
            ("", message)
        } else if !self.is_loaded() {
            ("Loading…", "")
        } else if self.failed.get() {
            (
                "Not saved",
                "Changes not saved — draft kept in this session",
            )
        } else if self.unsaved.get() == Unsaved::Content {
            ("Unsaved", "")
        } else if self.saving_content.get() {
            ("Saving…", "")
        } else {
            ("Saved", "")
        };
        self.status.set_text(status);
        // Empty paper would look as if there were no notes.
        self.body.set_visible(unreadable.is_none());
        if !trouble.is_empty() && self.trouble_message.text() != trouble {
            self.announce(trouble);
        }
        self.say(&self.trouble, &self.trouble_message, trouble);
        self.connect.set_sensitive(self.is_loaded());
    }

    fn changed(&self, unsaved: Unsaved) {
        if !self.is_loaded() {
            return;
        }
        if unsaved > self.unsaved.get() {
            self.unsaved.set(unsaved);
            self.show_status();
        }
        (self.on_event)(Event::Changed);
    }

    /// Nothing can be changed while the window is about to close.
    pub(super) fn set_frozen(&self, frozen: bool) {
        self.panel.set_sensitive(!frozen);
    }

    pub(super) fn is_open(&self) -> bool {
        self.layout.is_open()
    }

    /// Whether the reader wants to see the notebook of this document.
    pub(super) fn is_wanted(&self) -> bool {
        let saved = || self.draft().is_some_and(|notebook| notebook.visible);
        self.wanted.get().unwrap_or_else(saved)
    }

    pub(super) fn set_wanted(&self, wanted: bool) {
        if self
            .text
            .tell(|session| session.set_visible(wanted))
            .is_none()
        {
            self.wanted.set(Some(wanted));
        }
        self.changed(Unsaved::Context);
    }

    pub(super) fn set_open(&self, open: bool) {
        if open {
            self.layout.open();
        } else {
            // Nobody is to replace a quotation without seeing that they would.
            self.set_task(None);
            self.text.while_hiding(|| self.layout.close());
        }
    }

    /// The size that the reader gave the notebook below the document, or beside.
    fn size(&self, stacked: bool) -> i32 {
        let draft = self.draft();
        match (draft.as_deref(), stacked) {
            (Some(notebook), true) => notebook.height,
            (Some(notebook), false) => notebook.width,
            (None, true) => Notebook::DEFAULT_HEIGHT,
            (None, false) => Notebook::DEFAULT_WIDTH,
        }
    }

    fn resized(&self, stacked: bool, size: i32) {
        self.text.tell(|session| {
            if stacked {
                session.set_height(size);
            } else {
                session.set_width(size);
            }
        });
        self.changed(Unsaved::Context);
    }

    pub(super) fn has_focus(&self) -> bool {
        self.panel
            .root()
            .and_then(|root| root.focus())
            .is_some_and(|focus| focus.is_ancestor(&self.panel))
    }

    /// Gives the focus to the notes, or to what stands in for them.
    pub(super) fn grab_focus(&self) {
        if self.body.is_visible() {
            self.text.view().grab_focus();
        } else {
            self.trouble.child_focus(gtk::DirectionType::TabForward);
        }
    }

    /// Says something in a strip, or hides it if there is nothing to be said. The
    /// focus does not go with it.
    fn say(&self, strip: &gtk::Box, label: &gtk::Label, message: &str) {
        if label.text() == message {
            return;
        }
        let focused = self.panel.root().and_then(|root| root.focus());
        if message.is_empty() && focused.is_some_and(|focus| focus.is_ancestor(strip)) {
            self.grab_focus();
        }
        label.set_text(message);
        strip.set_visible(!message.is_empty());
        self.layout.fit();
    }

    /// Says something that is shown to those who do not see it.
    fn announce(&self, message: &str) {
        let priority = gtk::AccessibleAnnouncementPriority::Medium;
        self.panel.announce(message, priority);
    }

    fn text_event(&self, event: text::Event) {
        match event {
            text::Event::Edited => {
                self.connections.set_outdated();
                self.changed(Unsaved::Content);
                self.queue_refresh();
            }
            text::Event::Moved => {
                self.changed(Unsaved::Context);
                self.queue_refresh();
            }
            text::Event::PassagesChanged => {
                self.check_task();
                self.show_passages();
            }
            text::Event::Connect => self.connect_selection(),
            text::Event::Open(at) => {
                let passages = self
                    .draft()
                    .and_then(|notebook| Some(notebook.section_at(at)?.passages.clone()));
                self.open_passages(passages.unwrap_or_default());
            }
            text::Event::Refused(message) => (self.on_event)(Event::Notice(message)),
        }
    }

    fn list_event(&self, event: list::Event) {
        match event {
            list::Event::Follow(id) => self.open_passages(vec![id]),
            list::Event::Rename(id, name) => {
                if self.passage(&id).is_some_and(|saved| saved.label != name) {
                    self.change(|editor| editor.rename(&id, &name));
                }
            }
            list::Event::Connect(id) => self.begin_connection(&id),
            list::Event::Disconnect(id) => {
                let caret = self.text.view().buffer().cursor_position();
                let section = self
                    .draft()
                    .and_then(|notebook| Some(notebook.section_at(caret)?.id.clone()));
                if let Some(section) = section {
                    self.change(|editor| {
                        editor.disconnect(&section, &id);
                        Ok(())
                    });
                }
            }
            list::Event::Delete(id) => self.delete(&id),
        }
    }

    /// Changes passages or connections, as a step that can be undone. What is
    /// refused is said to the reader.
    fn change<T>(&self, change: impl FnOnce(&mut Editor) -> Result<T>) -> Option<T> {
        let value = self.text.change(change)?;
        self.passages_changed();
        Some(value)
    }

    fn passages_changed(&self) {
        self.connections.set_outdated();
        self.check_task();
        self.show_passages();
        self.changed(Unsaved::Content);
        self.queue_refresh();
    }

    fn show_passages(&self) {
        let entries: Vec<_> = self
            .draft()
            .map(|notebook| {
                let passages = notebook.passages.iter();
                passages.map(|saved| self.list.entry(saved)).collect()
            })
            .unwrap_or_default();
        if self.list.show(&entries) {
            self.grab_focus();
        }
        self.show_task();
    }

    /// Saves words of the document, which it has found to be there. Returns the
    /// passage, and whether it is new.
    pub(super) fn save_words(&self, capture: Capture) -> Option<(String, bool)> {
        let saved = self.text.change(|editor| editor.save_quotation(capture))?;
        if saved.1 {
            self.passages_changed();
        }
        Some(saved)
    }

    pub(super) fn save_location(&self, locator: Locator) {
        if let Some(id) = self.change(|editor| editor.save_location(locator)) {
            self.list.reveal(&id);
        }
    }

    pub(super) fn reveal(&self, id: &str) {
        self.list.reveal(id);
    }

    /// Has a passage lead to other words. False if it is not what it was.
    pub(super) fn retarget(&self, saved: &SavedPassage, capture: Capture) -> bool {
        self.change(|editor| editor.retarget(&saved.id, saved, capture))
            .is_some()
    }

    /// Remembers whether the document has the words of this passage.
    pub(super) fn set_lost(&self, saved: &SavedPassage, lost: bool) {
        self.list.set_lost(saved, lost);
        self.show_passages();
    }

    fn open_passages(&self, ids: Vec<String>) {
        match ids.as_slice() {
            [] => {}
            [id] => (self.on_event)(Event::Follow(id.clone())),
            _ => self.choose("Open connected passage", ids, |pane, id| {
                pane.open_passages(vec![id]);
            }),
        }
    }

    fn connect_selection(&self) {
        if !self.is_loaded() || !(self.may_type)() {
            return;
        }
        let notice = |message: &str| (self.on_event)(Event::Notice(message.into()));
        let Some((start, end)) = self.text.notes_to_connect() else {
            return notice("Select some notebook text to connect.");
        };
        if let Some(Task::Connect(id)) = self.task() {
            if self.change(|e| e.connect(start, end, &id)).is_some() {
                self.set_task(None);
            }
            return;
        }
        let ids: Vec<_> = self
            .draft()
            .map(|notebook| notebook.passages.iter().map(|p| p.id.clone()).collect())
            .unwrap_or_default();
        if ids.is_empty() {
            return notice("Save a passage in the document first.");
        }
        self.choose("Connect a saved passage", ids, move |pane, id| {
            pane.change(|editor| editor.connect(start, end, &id));
        });
    }

    fn begin_connection(&self, id: &str) {
        if self.passage(id).is_some() {
            self.set_task(Some(Task::Connect(id.into())));
            self.grab_focus();
        }
    }

    /// The words that are saved next are to be those of this passage. False if
    /// the reader could not see that.
    pub(super) fn begin_relink(&self, id: &str) -> bool {
        let seen = self.is_open() && self.passage(id).is_some();
        if seen {
            self.set_task(Some(Task::Relink(id.into())));
        }
        seen
    }

    /// The passage that the words saved next are for, if they are for one.
    pub(super) fn relinking(&self) -> Option<SavedPassage> {
        match self.task()? {
            Task::Relink(id) => self.passage(&id),
            Task::Connect(_) => None,
        }
    }

    pub(super) fn end_relink(&self) {
        self.set_task(None);
    }

    /// Gives up what was begun. True if there was anything.
    pub(super) fn cancel_task(&self) -> bool {
        let any = self.task.borrow().is_some();
        self.set_task(None);
        any
    }

    fn task(&self) -> Option<Task> {
        self.task.borrow().clone()
    }

    fn set_task(&self, task: Option<Task>) {
        let before = self.task.replace(task.clone());
        if before == task {
            return;
        }
        self.show_task();
        if task.is_some() {
            self.announce(&self.strip.message.text());
        }
        if matches!(before, Some(Task::Relink(_))) {
            (self.on_event)(Event::RelinkEnded);
        }
    }

    fn show_task(&self) {
        let task = self.task();
        let words = self.source.borrow().words;
        // The strip has a button for the words that are selected now.
        let relinking = matches!(task, Some(Task::Relink(_)));
        let any = matches!(words, Words::Selected | Words::Turned);
        self.save_words
            .set_sensitive(self.is_loaded() && any && !relinking);
        let name = |id: &str| {
            let draft = self.draft();
            let saved = draft.as_deref().and_then(|notebook| notebook.passage(id));
            saved.map_or_else(String::new, |saved| saved.label.clone())
        };
        let (message, finish) = match &task {
            None => return self.say(&self.strip.strip, &self.strip.message, ""),
            Some(Task::Connect(id)) => {
                let message = format!("Select the notes to connect to “{}”.", name(id));
                (message, "Connect")
            }
            Some(Task::Relink(id)) => {
                let message = format!("Select the words for “{}” in the document.", name(id));
                let turned = words == Words::Turned;
                (
                    message,
                    if turned {
                        "Rotate upright"
                    } else {
                        "Relink…"
                    },
                )
            }
        };
        self.strip.finish.set_label(finish);
        self.strip.finish.set_sensitive(!relinking || any);
        self.say(&self.strip.strip, &self.strip.message, &message);
    }

    /// What was begun ends with its passage.
    fn check_task(&self) {
        let gone = self.task().is_some_and(|task| {
            let (Task::Connect(id) | Task::Relink(id)) = task;
            self.passage(&id).is_none()
        });
        if gone {
            self.set_task(None);
        }
    }

    fn delete(&self, id: &str) {
        let delete = |pane: &Self, id: &str| {
            pane.change(|editor| {
                editor.remove_passage(id);
                Ok(())
            });
        };
        let connected = |section: &&readero::notebook::Section| {
            section.passages.iter().any(|passage| passage == id)
        };
        let count = self
            .draft()
            .map_or(0, |n| n.sections.iter().filter(connected).count());
        if count == 0 {
            return delete(self, id);
        }
        let sections = match count {
            1 => "1 notebook section".to_owned(),
            count => format!("{count} notebook sections"),
        };
        let dialog = adw::AlertDialog::builder()
            .heading("Delete this saved passage?")
            .body(format!(
                "Disconnect it from {sections}. Your notebook text will remain unchanged."
            ))
            .build();
        dialog.add_responses(&[("cancel", "Cancel"), ("delete", "Delete and disconnect")]);
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        let weak = Weak::clone(&self.weak);
        let id = id.to_owned();
        dialog.connect_response(Some("delete"), move |_, _| {
            if let Some(pane) = weak.upgrade() {
                delete(&pane, &id);
            }
        });
        self.ask(&dialog);
    }

    /// Asks for one of these passages.
    fn choose(&self, heading: &str, ids: Vec<String>, choice: impl Fn(&Self, String) + 'static) {
        let dialog = adw::AlertDialog::builder().heading(heading).build();
        dialog.add_response("cancel", "Cancel");
        let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let choice = Rc::new(choice);
        for id in ids {
            let Some(saved) = self.passage(&id) else {
                continue;
            };
            let preview = saved.quotation.map_or_else(
                || saved.locator.label(),
                |quotation| quotation.quote.chars().take(150).collect(),
            );
            let label = gtk::Label::builder()
                .label(format!("{}\n{preview}", saved.label))
                .wrap(true)
                .xalign(0.0)
                .max_width_chars(40)
                .build();
            let button = gtk::Button::builder().child(&label).build();
            let weak = Weak::clone(&self.weak);
            let weak_dialog = dialog.downgrade();
            let choice = Rc::clone(&choice);
            button.connect_clicked(move |_| {
                if let Some(dialog) = weak_dialog.upgrade() {
                    dialog.close();
                }
                if let Some(pane) = weak.upgrade() {
                    choice(&pane, id.clone());
                }
            });
            list.append(&button);
        }
        let scroll = gtk::ScrolledWindow::builder()
            .child(&list)
            .max_content_height(350)
            .propagate_natural_height(true)
            .build();
        dialog.set_extra_child(Some(&scroll));
        self.ask(&dialog);
    }

    fn ask(&self, dialog: &adw::AlertDialog) {
        self.question.replace(dialog.downgrade());
        dialog.present(Some(&self.panel));
    }

    pub(super) fn set_source(&self, source: Source) {
        self.source.replace(source);
        self.show_source();
    }

    fn show_source(&self) {
        let source = self.source.borrow();
        let label = match source.words {
            Words::Turned => "Rotate upright to select",
            _ => "Save selected passage",
        };
        if self.save_words.label().as_deref() != Some(label) {
            self.save_words.set_label(label);
        }
        self.save_location
            .set_sensitive(self.is_loaded() && source.location.is_some());
        let location = source.location.as_deref();
        self.location
            .set_text(location.unwrap_or("Waiting for a reading position…"));
        drop(source);
        self.show_task();
    }

    /// Shows the connections of what is on screen, once it is laid out.
    fn queue_refresh(&self) {
        if self.refresh.borrow().is_some() {
            return;
        }
        let weak = Weak::clone(&self.weak);
        let idle = glib::idle_add_local_full(refresh_priority(), move || {
            if let Some(pane) = weak.upgrade() {
                pane.refresh.take();
                pane.show_connections();
            }
            glib::ControlFlow::Break
        });
        self.refresh.replace(Some(idle));
    }

    fn show_connections(&self) {
        let visible = self.text.visible().unwrap_or_default();
        let caret = self.text.view().buffer().cursor_position();
        let (sections, connected) = self
            .draft()
            .map(|notebook| {
                (
                    notebook.sections_between(visible.0, visible.1).to_vec(),
                    notebook.section_at(caret).map(|s| s.passages.clone()),
                )
            })
            .unwrap_or_default();
        self.connections
            .show(visible, &sections, |passages| match passages {
                [id] => {
                    let saved = self.passage(id);
                    let name = saved.map(|saved| {
                        let location = saved.locator.label();
                        format!("Open connected passage: {} — {location}", saved.label)
                    });
                    name.unwrap_or_else(|| "Open connected passage".into())
                }
                _ => format!("Choose from {} connected passages", passages.len()),
            });
        self.list.show_connected(&connected.unwrap_or_default());
    }
}

/// GTK goes on to lay out what is off screen, which can take seconds in a long
/// text. The connections are not to wait for that.
pub(super) fn refresh_priority() -> glib::Priority {
    glib::Priority::from(gtk::ffi::GTK_TEXT_VIEW_PRIORITY_VALIDATE - 1)
}

/// What the native checks look at and do in place of the reader.
#[cfg(feature = "smoke")]
impl Pane {
    pub(super) fn panel(&self) -> &gtk::Box {
        &self.panel
    }

    pub(super) fn split(&self) -> &gtk::Paned {
        self.layout.split()
    }

    pub(super) fn editor(&self) -> &gtk::TextView {
        self.text.view()
    }

    pub(super) fn scroll(&self) -> &gtk::ScrolledWindow {
        self.text.widget()
    }

    pub(super) fn status(&self) -> String {
        self.status.text().into()
    }

    /// What went wrong, and a button to try again.
    pub(super) fn trouble(&self) -> &gtk::Box {
        &self.trouble
    }

    pub(super) fn passage_list(&self) -> &gtk::ListBox {
        self.list.list()
    }

    pub(super) fn passage_row(&self, id: &str) -> Option<gtk::ListBoxRow> {
        self.list.row_of(id)
    }

    /// Opens the details of a passage, and returns the entry with its name.
    pub(super) fn open_details(&self, id: &str) -> gtk::Entry {
        self.list.open_details(id)
    }

    pub(super) fn top(&self) -> i32 {
        self.text.top()
    }

    /// Whether everything that can be used is within the pane, and that within
    /// the window. What scrolls is only looked at from outside.
    pub(super) fn is_contained(&self) -> bool {
        fn inside(widget: &gtk::Widget, whole: &impl IsA<gtk::Widget>) -> bool {
            let whole = whole.as_ref();
            widget.compute_bounds(whole).is_some_and(|bounds| {
                bounds.x() >= -1.0
                    && bounds.y() >= -1.0
                    && bounds.x() + bounds.width() <= whole.width() as f32 + 1.0
                    && bounds.y() + bounds.height() <= whole.height() as f32 + 1.0
            })
        }
        fn contained(widget: &gtk::Widget, whole: &gtk::Box) -> bool {
            if !widget.is_mapped() || widget.is::<gtk::Popover>() {
                return true;
            }
            if widget.is::<gtk::Button>() || widget.is::<gtk::ScrolledWindow>() {
                return inside(widget, whole);
            }
            std::iter::successors(widget.first_child(), gtk::Widget::next_sibling)
                .all(|child| contained(&child, whole))
        }
        contained(self.panel.upcast_ref(), &self.panel)
            && inside(self.panel.upcast_ref(), self.layout.split())
            && inside(self.layout.split().upcast_ref(), self.layout.area())
    }

    pub(super) fn has_text_on_show(&self) -> bool {
        self.text.view().is_mapped()
    }

    pub(super) fn lines_on_screen(&self) -> Option<(i32, i32)> {
        self.text.visible()
    }

    pub(super) fn resize_fixture(&self, width: i32) {
        self.resized(false, width);
    }

    /// As when another notebook arrives while this one is on screen.
    pub(super) fn show_other(&self, notebook: Notebook) {
        self.text.show(Some(notebook));
    }

    pub(super) fn step(&self, redo: bool) {
        self.text.step(redo);
    }

    pub(super) fn can_step(&self, redo: bool) -> bool {
        self.text.can_step(redo)
    }

    pub(super) fn can_save_words(&self) -> bool {
        self.save_words.is_sensitive()
    }

    pub(super) fn is_connecting(&self) -> bool {
        matches!(self.task(), Some(Task::Connect(_)))
    }

    pub(super) fn is_lost(&self, id: &str) -> bool {
        self.passage(id)
            .is_some_and(|saved| self.list.is_lost(&saved))
    }

    pub(super) fn follow(&self, id: &str) {
        self.open_passages(vec![id.into()]);
    }

    pub(super) fn open_section(&self, at: i32) {
        self.text_event(text::Event::Open(at));
    }

    pub(super) fn connect_to(&self, id: &str) {
        self.begin_connection(id);
    }

    pub(super) fn connect(&self) {
        self.connect_selection();
    }

    pub(super) fn delete_passage(&self, id: &str) {
        self.delete(id);
    }

    /// Changes the notebook into one that the reader could not make.
    pub(super) fn fixture<T>(&self, change: impl FnOnce(&mut Notebook) -> Result<T>) -> Option<T> {
        self.change(|editor| editor.fixture(change))
    }
}
