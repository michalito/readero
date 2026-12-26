//! What the shell asks the document about words, for the notebook: which are
//! selected, and where the ones are that were saved.
//!
//! It asks one thing at a time. What the reader does in the document meanwhile
//! makes the answer worthless.
use super::notebook::{Event, Source, Words};
use super::*;
use readero::{notebook::SavedPassage, passage::Capture};

#[derive(Clone, Copy, PartialEq)]
enum Question {
    /// The words that are selected, to be saved.
    Save,
    /// The words that are selected, for a passage that has lost its own.
    Relink,
    /// Where the words of a passage are.
    Find,
}

#[derive(Default)]
pub(super) struct Questions {
    /// Words are selected in the document.
    selected: Cell<bool>,
    /// The question that is open, and its number.
    open: Cell<Option<(Question, u64)>>,
    asked: Cell<u64>,
    /// What the reader is asked in turn. It goes with the document.
    dialog: RefCell<glib::WeakRef<adw::AlertDialog>>,
}

impl Questions {
    fn ask(&self, question: Question) -> u64 {
        let number = self.asked.get() + 1;
        self.asked.set(number);
        self.open.set(Some((question, number)));
        number
    }

    /// The answer has come. False if nobody waits for it any more.
    fn answered(&self, number: u64) -> bool {
        let waiting = self.open.get().is_some_and(|(_, open)| open == number);
        if waiting {
            self.open.set(None);
        }
        waiting
    }

    /// Takes back what is open. True if the reader wanted to save something.
    fn withdraw(&self) -> bool {
        let open = self.open.take();
        open.is_some_and(|(question, _)| question != Question::Find)
    }

    fn is_saving(&self) -> bool {
        let open = self.open.get();
        open.is_some_and(|(question, _)| question != Question::Find)
    }
}

impl Shell {
    pub(super) fn notebook_event(self: &Rc<Self>, event: Event) {
        match event {
            Event::Loaded => self.show_notebook(),
            Event::Changed => self.schedule_save(),
            Event::Follow(id) => self.follow_passage(&id),
            Event::SaveSelection => self.save_selection(),
            Event::SaveLocation => {
                if self.can_interact()
                    && let Some(locator) = self.record_for_save().and_then(|r| r.locator)
                {
                    self.notebook.save_location(locator);
                }
            }
            Event::RelinkEnded => {
                if matches!(self.questions.open.get(), Some((Question::Relink, _))) {
                    self.questions.withdraw();
                    self.show_source();
                }
            }
            Event::Retry if self.notebook.is_loaded() => self.save(),
            Event::Retry => self.load_notebook(),
            Event::Hide => self.toggle_notebook(),
            Event::Notice(message) => self.toast(&message),
        }
    }

    /// Tells the notebook what there is to be saved.
    pub(super) fn show_source(&self) {
        let words = if !self.is_upright() {
            Words::Turned
        } else if self.questions.is_saving() {
            Words::Saving
        } else if self.questions.selected.get() {
            Words::Selected
        } else {
            Words::None
        };
        let locator = self.record_for_save().and_then(|record| record.locator);
        self.notebook.set_source(Source {
            words,
            location: locator.map(|locator| locator.label()),
        });
    }

    /// Whether words can be selected on the page as it is turned.
    fn is_upright(&self) -> bool {
        let surface = self.surface.borrow();
        surface.as_ref().is_none_or(Surface::is_upright)
    }

    /// Words were selected in the document, or are not selected any more.
    pub(super) fn selection_changed(&self, selected: bool) {
        self.questions.selected.set(selected);
        if self.questions.withdraw() {
            self.toast("The selection changed. Select the passage again.");
        }
        self.show_source();
    }

    /// The reader moves on in the document: it lets go of the words that are
    /// selected or pointed out.
    pub(super) fn let_go_of_words(&self) {
        if let Some(surface) = self.surface.borrow().as_ref() {
            surface.clear_passage();
        }
        self.selection_changed(false);
    }

    /// Nobody waits for the document any more.
    pub(super) fn forget_questions(&self) {
        self.questions.withdraw();
        self.show_source();
    }

    /// The passages that the reader is asked about are not there any more.
    pub(super) fn close_passage_dialog(&self) {
        if let Some(dialog) = self.questions.dialog.take().upgrade() {
            dialog.force_close();
        }
    }

    fn ask_reader(&self, dialog: &adw::AlertDialog) {
        self.questions.dialog.replace(dialog.downgrade());
        dialog.present(Some(&self.window));
    }

    /// Another document takes the place of this one, or a new version of it.
    pub(super) fn forget_words(&self) {
        self.questions.selected.set(false);
        self.forget_questions();
    }

    fn revision(&self) -> String {
        let current = self.current.borrow();
        current
            .as_ref()
            .map(|record| record.revision.clone())
            .unwrap_or_default()
    }

    /// Saves the words that are selected, as a new passage or for the one that
    /// is being relinked. A page that is turned is put upright first.
    pub(super) fn save_selection(self: &Rc<Self>) {
        if !self.can_interact() || self.questions.is_saving() {
            return;
        }
        if !self.is_upright() {
            self.change_settings(|settings| settings.rotation = 0);
            return self.toast("PDF upright. Select text, then save the passage.");
        }
        if !self.questions.selected.get() {
            return self.toast("Select text in the document first.");
        }
        if !self.notebook.is_loaded() {
            return self.toast("Wait for the notebook to finish loading.");
        }
        let answer = match self.surface.borrow().as_ref() {
            Some(surface) => surface.capture(&self.revision()),
            None => return,
        };
        let relinking = self.notebook.relinking();
        let number = self.questions.ask(match relinking {
            Some(_) => Question::Relink,
            None => Question::Save,
        });
        self.show_source();
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let result = answer.await;
            let Some(s) = weak.upgrade().filter(|s| s.questions.answered(number)) else {
                return;
            };
            s.show_source();
            let checked = result.and_then(|c| c.quotation.validate(&c.locator).map(|()| c));
            match (checked, relinking) {
                (Ok(capture), Some(saved)) => s.confirm_relink(saved, capture),
                (Ok(capture), None) => s.save_words(capture),
                (Err(error), _) => s.toast(&error.to_string()),
            }
        });
    }

    fn save_words(self: &Rc<Self>, capture: Capture) {
        let Some((id, new)) = self.notebook.save_words(capture) else {
            return;
        };
        self.bring_up_notebook();
        self.notebook.reveal(&id);
        self.toast(if new {
            "Selected passage saved"
        } else {
            "This passage is already saved"
        });
    }

    /// What the reader does with a passage is to be seen in the notebook.
    fn bring_up_notebook(self: &Rc<Self>) {
        if !self.notebook.is_wanted() {
            self.notebook.set_wanted(true);
        }
        if self.focus.get() {
            self.toggle_focus();
        }
        self.show_notebook();
    }

    /// Goes to a saved passage, and points out its words if they are known.
    fn follow_passage(self: &Rc<Self>, id: &str) {
        let Some(saved) = self.notebook.passage(id).filter(|_| self.can_interact()) else {
            return;
        };
        let Some(quotation) = &saved.quotation else {
            return self.goto(Target::Place(saved.locator), true);
        };
        self.let_go_of_words();
        let answer = match self.surface.borrow().as_ref() {
            Some(surface) => surface.resolve(quotation, &self.revision()),
            None => return,
        };
        let number = self.questions.ask(Question::Find);
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let result = answer.await;
            let Some(s) = weak.upgrade().filter(|s| s.questions.answered(number)) else {
                return;
            };
            // It may have been relinked, undone or deleted since.
            let now = s.notebook.passage(&saved.id);
            if now
                .is_none_or(|now| now.quotation != saved.quotation || now.locator != saved.locator)
            {
                return;
            }
            const FAILED: &str = "Could not open this passage. Please try again.";
            match result {
                Ok(Some(found)) if s.is_same_quotation(&saved, &found.capture) => {
                    s.show_words(&saved, found);
                }
                Ok(Some(_)) => {
                    s.action_error(FAILED, "The reader returned a different quotation.");
                }
                Ok(None) => s.offer_relink(saved),
                Err(error) => s.action_error(FAILED, error),
            }
        });
    }

    /// Finding a passage never changes the words that were saved. Only the
    /// reader does, by relinking it.
    fn is_same_quotation(&self, saved: &SavedPassage, found: &Capture) -> bool {
        let saved = saved.quotation.as_ref();
        saved.is_some_and(|saved| saved.quote == found.quotation.quote)
            && found.quotation.validate(&found.locator).is_ok()
    }

    fn show_words(self: &Rc<Self>, saved: &SavedPassage, found: surface::Resolved) {
        self.notebook.set_lost(saved, false);
        let recovered = found.recovered;
        if recovered && !self.notebook.retarget(saved, found.capture.clone()) {
            return;
        }
        // Before the words are pointed out: it lets go of any that are.
        if !self.prepare_navigation() {
            return;
        }
        self.remember_place();
        if let Some(surface) = self.surface.borrow().as_ref() {
            surface.show(found);
        }
        if recovered {
            self.toast("Passage recovered from its quotation");
        }
    }

    fn offer_relink(self: &Rc<Self>, saved: SavedPassage) {
        self.notebook.set_lost(&saved, true);
        let quote = excerpt(saved.quotation.as_ref().map_or("", |q| &q.quote), 600);
        let dialog = adw::AlertDialog::builder()
            .heading("Passage needs relinking")
            .body(format!(
                "The saved words could not be identified confidently. Your quotation and \
                 connections are preserved.\n\n{quote}"
            ))
            .build();
        dialog.add_responses(&[
            ("cancel", "Keep passage"),
            ("location", "Open last known location"),
            ("relink", "Relink to selected text"),
        ]);
        let weak = Rc::downgrade(self);
        dialog.connect_response(None, move |_, response| {
            // Another document has other passages.
            let Some(s) = weak
                .upgrade()
                .filter(|s| s.notebook.passage(&saved.id).is_some())
            else {
                return;
            };
            match response {
                "location" => {
                    s.goto(Target::Place(saved.locator.clone()), true);
                    s.toast("Last known location; the saved words are not verified");
                }
                "relink" => {
                    s.bring_up_notebook();
                    // Focus cannot be left while the document is read again.
                    if !s.notebook.begin_relink(&saved.id) {
                        s.toast(
                            "The document is still loading. Open the passage again to relink it.",
                        );
                    }
                }
                _ => {}
            }
        });
        self.ask_reader(&dialog);
    }

    fn confirm_relink(self: &Rc<Self>, saved: SavedPassage, capture: Capture) {
        let old = saved.quotation.as_ref().map_or("", |q| &q.quote);
        let new = &capture.quotation.quote;
        let (heading, accept) = if old == new {
            ("Relink this passage?", "Relink")
        } else {
            (
                "Replace the saved quotation?",
                "Replace passage with this selection",
            )
        };
        let dialog = adw::AlertDialog::builder()
            .heading(heading)
            .body(format!(
                "All connections to this passage will use the new selection.\n\n\
                 Saved: {}\n\nSelected: {}",
                excerpt(old, 400),
                excerpt(new, 400)
            ))
            .build();
        dialog.add_responses(&[("cancel", "Cancel"), ("relink", accept)]);
        dialog.set_close_response("cancel");
        let generation = self.generation();
        let weak = Rc::downgrade(self);
        dialog.connect_response(None, move |_, response| {
            let Some(s) = weak.upgrade().filter(|s| {
                let relinking = s.notebook.relinking();
                relinking.is_some_and(|relinking| relinking.id == saved.id)
            }) else {
                return;
            };
            if response == "relink" && !s.is_current(generation) {
                // The words were selected in what the document was before.
                return s.toast("The document changed. Select the passage again.");
            }
            s.notebook.end_relink();
            if response == "relink"
                && s.notebook.retarget(&saved, capture.clone())
                && let Some(relinked) = s.notebook.passage(&saved.id)
            {
                s.notebook.set_lost(&relinked, false);
            }
        });
        self.ask_reader(&dialog);
    }
}

fn excerpt(text: &str, length: usize) -> String {
    match text.char_indices().nth(length) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into(),
    }
}

/// What the native checks look at.
#[cfg(feature = "smoke")]
impl Shell {
    /// Whether words are selected, whether they can be saved, and are being so.
    pub(super) fn words_probe(&self) -> (bool, bool, bool) {
        (
            self.questions.selected.get(),
            self.notebook.can_save_words(),
            self.questions.is_saving(),
        )
    }
}
