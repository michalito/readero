//! The live editing session for one notebook.
//!
//! The editor is the only way to change a loaded notebook's text, saved
//! passages, or connections, so every such change goes through one undo
//! history. Editing context (caret, scroll position, panel layout) is not
//! history and has plain setters.
use super::{
    Edit, Notebook, SavedPassage, chars,
    history::{History, Input},
};
use crate::document::{Error, Locator, Result};
use crate::passage::Capture;

/// What Undo or Redo changed.
#[derive(Debug)]
pub struct Replay {
    /// Replacements the native text buffer must apply, in order.
    pub edits: Vec<Edit>,
    /// Whether saved passages or connections changed, not only text.
    pub metadata: bool,
}

pub struct Editor {
    notebook: Notebook,
    history: History,
    /// Unicode character count of the text, kept to avoid rescanning it per keystroke.
    length: i32,
}

impl Editor {
    /// Start editing a notebook that has passed validation, as the store returns it.
    pub fn new(notebook: Notebook) -> Self {
        debug_assert!(notebook.validate().is_ok());
        Self {
            length: chars(&notebook.text),
            notebook,
            history: History::default(),
        }
    }

    pub fn notebook(&self) -> &Notebook {
        &self.notebook
    }

    /// Record the caret and selection bound. Edits leave the caret where the
    /// native buffer does, so any other position means the reader moved it,
    /// which ends the current typing group, rename, or retyped section.
    pub fn set_selection(&mut self, cursor: i32, selection: i32) {
        let moved = (
            cursor.clamp(0, self.length),
            selection.clamp(0, self.length),
        );
        if moved != (self.notebook.cursor, self.notebook.selection) {
            self.history.seal();
        }
        (self.notebook.cursor, self.notebook.selection) = moved;
    }

    /// First visible character in the editor.
    pub fn set_top(&mut self, top: i32) {
        self.notebook.top = top.clamp(0, self.length);
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.notebook.visible = visible;
    }

    pub fn set_width(&mut self, width: i32) {
        self.notebook.width = width.clamp(Notebook::MIN_WIDTH, Notebook::MAX_SIZE);
    }

    pub fn set_height(&mut self, height: i32) {
        self.notebook.height = height.clamp(Notebook::MIN_HEIGHT, Notebook::MAX_SIZE);
    }

    /// Group the following edits into one user action, as GTK's
    /// begin/end-user-action pairs do. Nested pairs form one action.
    pub fn begin(&mut self) {
        self.history.begin(&self.notebook);
    }

    /// Begin an action that is part of the same input as the action before
    /// it. GTK types over a selection as a deletion followed by an insertion,
    /// within one key press or, for a composed character, by the time the
    /// input method commits. If this action inserts where that deletion
    /// removed the selection, and nothing happened in between, the two are one
    /// replacement: a connected section keeps its connection. Otherwise this
    /// is `begin`.
    pub fn resume(&mut self) {
        self.history.resume(&self.notebook);
    }

    pub fn end(&mut self) {
        self.history.end(&self.notebook);
    }

    /// The newest action was input of its own after all, such as a paste that
    /// arrived while the reader was typing or composing: make it a step of its
    /// own, as if it had begun after `seal`. It no longer continues a typed
    /// word, a retyped section or a selection it seemed to replace, so a
    /// deleted section stays disconnected. The text does not change.
    pub fn separate(&mut self) {
        let Some(action) = self.history.take_last(&mut self.notebook) else {
            return;
        };
        self.length = chars(&self.notebook.text);
        (self.notebook.cursor, self.notebook.selection) = action.before;
        self.begin();
        for input in &action.input {
            match input {
                Input::Edit(start, end, text) => {
                    let replayed = self.edit(*start, *end, text);
                    debug_assert!(replayed.is_ok());
                }
                Input::Interruption => self.history.seal(),
            }
        }
        (self.notebook.cursor, self.notebook.selection) = action.after;
        self.end();
        self.history.seal();
    }

    /// End the current typing or rename group without changing anything, for
    /// interruptions the editor cannot see, such as a caret moved away and back.
    pub fn seal(&mut self) {
        self.history.seal();
    }

    /// Replace the characters `start..end` with `text`. Sections follow the
    /// editing rules in docs/PASSAGE_CONNECTIONS.md. Outside an action, the
    /// edit is its own action.
    pub fn edit(&mut self, start: i32, end: i32, text: &str) -> Result<()> {
        if start < 0 || end < start || end > self.length || text.contains('\0') {
            return Err(Error::Invalid(
                "The notebook edit has an invalid text range.".into(),
            ));
        }
        if start == end && text.is_empty() {
            return Ok(());
        }
        let own = !self.history.in_action();
        if own {
            self.begin();
        }
        self.history.edit(&mut self.notebook, start, end, text);
        let inserted = chars(text);
        self.length += inserted - (end - start);
        self.notebook.cursor = start + inserted;
        self.notebook.selection = self.notebook.cursor;
        self.notebook.top = self.notebook.top.min(self.length);
        if own {
            self.end();
        }
        Ok(())
    }

    /// Save the current reading location without a quotation.
    pub fn save_location(&mut self, locator: Locator) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        self.history.metadata(&mut self.notebook, |n| {
            n.passages.push(SavedPassage {
                id: id.clone(),
                label: locator.label(),
                locator,
                quotation: None,
            });
            Ok(())
        })?;
        Ok(id)
    }

    /// Save a captured quotation. The same quotation saved again returns the
    /// existing passage; the flag tells whether a new one was created.
    pub fn save_quotation(&mut self, capture: Capture) -> Result<(String, bool)> {
        if let Some(existing) = self
            .notebook
            .passages
            .iter()
            .find(|r| r.quotation.as_ref() == Some(&capture.quotation))
        {
            let id = existing.id.clone();
            self.history.seal();
            return Ok((id, false));
        }
        let id = uuid::Uuid::new_v4().to_string();
        self.history.metadata(&mut self.notebook, |n| {
            n.passages.push(SavedPassage {
                id: id.clone(),
                label: capture.quotation.label(),
                locator: capture.locator,
                quotation: Some(capture.quotation),
            });
            Ok(())
        })?;
        Ok((id, true))
    }

    pub fn rename(&mut self, id: &str, label: &str) -> Result<()> {
        if label.contains('\0') {
            self.history.seal();
            return Err(Error::Invalid(
                "The notebook contains an invalid passage reference.".into(),
            ));
        }
        if self.history.rename(&mut self.notebook, id, label) {
            Ok(())
        } else {
            Err(Error::Invalid("This passage was removed.".into()))
        }
    }

    /// Point a saved quotation at a new source range, after recovery or an
    /// explicit relink. Refused if the passage changed since `expected` was read.
    pub fn retarget(&mut self, id: &str, expected: &SavedPassage, capture: Capture) -> Result<()> {
        self.history.metadata(&mut self.notebook, |n| {
            let current = n
                .passages
                .iter_mut()
                .find(|r| r.id == id)
                .ok_or_else(|| Error::Invalid("This passage was removed.".into()))?;
            if current.quotation != expected.quotation || current.locator != expected.locator {
                return Err(Error::Invalid(
                    "This passage changed. Select it again.".into(),
                ));
            }
            current.locator = capture.locator;
            current.quotation = Some(capture.quotation);
            Ok(())
        })
    }

    pub fn connect(&mut self, start: i32, end: i32, passage: &str) -> Result<()> {
        self.history
            .metadata(&mut self.notebook, |n| n.connect(start, end, passage))
    }

    pub fn disconnect(&mut self, section: &str, passage: &str) {
        let _ = self.history.metadata(&mut self.notebook, |n| {
            n.disconnect(section, passage);
            Ok(())
        });
    }

    /// Remove a saved passage and its connections. Notebook text is kept.
    pub fn remove_passage(&mut self, id: &str) {
        let _ = self.history.metadata(&mut self.notebook, |n| {
            n.remove_passage(id);
            Ok(())
        });
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn undo(&mut self) -> Option<Replay> {
        self.step(false)
    }

    pub fn redo(&mut self) -> Option<Replay> {
        self.step(true)
    }

    fn step(&mut self, forward: bool) -> Option<Replay> {
        let (edits, metadata) = self.history.step(&mut self.notebook, forward)?;
        for edit in &edits {
            self.length += chars(&edit.text) - edit.removed;
        }
        self.notebook.top = self.notebook.top.min(self.length);
        Some(Replay { edits, metadata })
    }

    /// Change saved passages or connections directly, as one undoable action.
    /// Native checks use it to build fixtures the reader cannot create.
    #[cfg(feature = "smoke")]
    pub fn fixture<T>(&mut self, change: impl FnOnce(&mut Notebook) -> Result<T>) -> Result<T> {
        self.change_directly(change)
    }

    /// Refused changes leave the whole notebook, editing context included, as it was.
    #[cfg(any(test, feature = "smoke"))]
    fn change_directly<T>(&mut self, change: impl FnOnce(&mut Notebook) -> Result<T>) -> Result<T> {
        let before = self.notebook.clone();
        let result = self.history.metadata(&mut self.notebook, |n| {
            let result = change(n)?;
            if n.text != before.text {
                return Err(Error::Invalid("Fixtures cannot change text.".into()));
            }
            Ok(result)
        });
        if result.is_err() {
            self.notebook = before;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refused_direct_changes_restore_the_whole_notebook() {
        let mut e = Editor::new(Notebook {
            text: "text".into(),
            ..Notebook::default()
        });
        let before = e.notebook().clone();
        assert!(
            e.change_directly(|n| {
                n.cursor = 100;
                Ok(())
            })
            .is_err()
        );
        assert!(
            e.change_directly(|n| {
                n.text.push('!');
                Ok(())
            })
            .is_err()
        );
        assert_eq!(e.notebook(), &before);
        assert!(!e.can_undo());
        e.change_directly(|n| n.connect(0, 4, "missing").map(|_| ()))
            .unwrap_err();
        assert_eq!(e.notebook(), &before);
    }
}
