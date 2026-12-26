//! What a text widget reports while the reader writes, as steps of the history.
//!
//! The widget says what happens; which of it belongs together is decided here.
//! Three things make that more than passing it on:
//!
//! - GTK types over a selection of several characters as two actions: it deletes
//!   the selection, then inserts the key during the same event. An input method
//!   deletes it when a composition starts, and commits the text much later. In
//!   each case the two are one replacement.
//! - A paste arrives when the clipboard answers, perhaps amid other typing, and
//!   is reported right after its action. It is a step of its own.
//! - A caret that moved away and back, or a focus that left, ends a word, though
//!   the caret is where the last edit left it.
use super::{Editor, Notebook, Replay};
use crate::document::Result;

/// The caret and the other end of the selection, in characters. Nothing while
/// the widget cannot tell: GTK collapses the selection of a hidden text view.
pub type Caret = Option<(i32, i32)>;

/// A loaded notebook while it is open for writing.
pub struct Session {
    editor: Editor,
    /// An action of the widget is open.
    acting: bool,
    /// Something came between the last edit and the next one.
    interrupted: bool,
    /// The last action ended during the event that is being handled.
    just_ended: bool,
    /// The next action is still part of the input that the last one began. This
    /// lasts for the event, or for the composition that shows by its end.
    continuing: bool,
    /// An input method shows a composition.
    composing: bool,
}

impl Session {
    /// Opens a notebook that has passed validation, as the store returns it.
    pub fn new(notebook: Notebook) -> Self {
        Self {
            editor: Editor::new(notebook),
            acting: false,
            interrupted: false,
            just_ended: false,
            continuing: false,
            composing: false,
        }
    }

    pub fn notebook(&self) -> &Notebook {
        self.editor.notebook()
    }

    pub fn can_undo(&self) -> bool {
        self.editor.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.editor.can_redo()
    }

    /// The widget begins an action: what it changes until the end belongs
    /// together. GTK reports only the outermost of nested actions.
    pub fn action_began(&mut self, caret: Caret) {
        self.set_caret(caret);
        if std::mem::take(&mut self.interrupted) {
            self.editor.seal();
        }
        if self.continuing {
            self.editor.resume();
        } else {
            self.editor.begin();
        }
        self.acting = true;
    }

    pub fn action_ended(&mut self, caret: Caret) {
        if !std::mem::take(&mut self.acting) {
            return;
        }
        self.set_caret(caret);
        self.editor.end();
        self.just_ended = true;
        self.continuing = true;
    }

    /// The widget is about to replace the characters `start..end`. It is not to
    /// do so if this is refused. Outside an action the edit is not typed, but
    /// comes from assistive technology, and is a step of its own.
    pub fn edit(&mut self, start: i32, end: i32, text: &str, caret: Caret) -> Result<()> {
        self.set_caret(caret);
        if self.acting {
            return self.editor.edit(start, end, text);
        }
        self.editor.seal();
        let result = self.editor.edit(start, end, text);
        self.editor.seal();
        result
    }

    /// The caret or the selection was moved. Typing moves the caret as well,
    /// but does so within its action.
    pub fn caret_moved(&mut self) {
        self.interrupted |= !self.acting;
    }

    /// Whatever is typed from now on does not continue what was typed before:
    /// the focus left, or a paste was asked for.
    pub fn interrupt(&mut self) {
        self.interrupted = true;
    }

    /// The input method shows a composition, or has stopped showing it.
    pub fn set_composing(&mut self, composing: bool) {
        self.composing = composing;
    }

    /// The action that just ended was a paste.
    pub fn pasted(&mut self) {
        if std::mem::take(&mut self.just_ended) {
            self.editor.separate();
        }
    }

    /// Whether `event_over` is to be called once the widget has handled the
    /// event it is handling, and before it handles another.
    pub fn awaits_event_over(&self) -> bool {
        self.just_ended || self.continuing && !self.composing
    }

    pub fn event_over(&mut self) {
        self.just_ended = false;
        self.continuing &= self.composing;
    }

    /// Changes saved passages or connections with an operation of the editor,
    /// as a step of its own. Text changes with `edit`, `undo` and `redo` only.
    pub fn change<T>(
        &mut self,
        caret: Caret,
        change: impl FnOnce(&mut Editor) -> Result<T>,
    ) -> Result<T> {
        self.set_caret(caret);
        change(&mut self.editor)
    }

    /// The widget is to make the same edits, without reporting them.
    pub fn undo(&mut self) -> Option<Replay> {
        self.editor.undo()
    }

    /// As `undo`.
    pub fn redo(&mut self) -> Option<Replay> {
        self.editor.redo()
    }

    /// Where the reader is in the text, and how the notebook is laid out. None
    /// of it is history.
    pub fn set_caret(&mut self, caret: Caret) {
        if let Some((cursor, selection)) = caret {
            self.editor.set_selection(cursor, selection);
        }
    }

    pub fn set_top(&mut self, top: i32) {
        self.editor.set_top(top);
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.editor.set_visible(visible);
    }

    pub fn set_width(&mut self, width: i32) {
        self.editor.set_width(width);
    }

    pub fn set_height(&mut self, height: i32) {
        self.editor.set_height(height);
    }
}
