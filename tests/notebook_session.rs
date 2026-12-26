//! What a text widget reports, in the order GTK does, and the steps it makes.
use readero::{
    document::{Anchor, Locator},
    notebook::{Notebook, SavedPassage, Session},
};

const TEXT: &str = "old\n\nnext";

/// A text view with "old" connected to a passage. One method is one event, and
/// a high-priority idle follows each, unless `during` keeps the event going.
struct View {
    session: Session,
    caret: (i32, i32),
}

impl View {
    fn new() -> Self {
        let mut notebook = Notebook {
            text: TEXT.into(),
            ..Notebook::default()
        };
        notebook.passages.push(SavedPassage {
            id: "source".into(),
            label: "Source".into(),
            locator: Locator {
                version: 1,
                anchor: Anchor::Pdf {
                    page: 0,
                    x: 0.0,
                    y: 0.0,
                    viewport_y: 0.0,
                },
            },
            quotation: None,
        });
        notebook.connect(0, 3, "source").unwrap();
        Self {
            session: Session::new(notebook),
            caret: (0, 0),
        }
    }

    fn text(&self) -> &str {
        &self.session.notebook().text
    }

    /// The text that is connected, if any.
    fn connected(&self) -> Option<String> {
        let notebook = self.session.notebook();
        let section = notebook.sections.first()?;
        let length = (section.end - section.start) as usize;
        let start = section.start as usize;
        Some(notebook.text.chars().skip(start).take(length).collect())
    }

    /// How many times Undo does something.
    fn steps(&mut self) -> usize {
        std::iter::from_fn(|| self.session.undo()).count()
    }

    fn idle(&mut self) {
        if self.session.awaits_event_over() {
            self.session.event_over();
        }
    }

    /// An action of the buffer that replaces the selection with this.
    fn action(&mut self, text: &str) {
        let (cursor, bound) = self.caret;
        let (start, end) = (cursor.min(bound), cursor.max(bound));
        self.session.action_began(Some(self.caret));
        if start < end {
            self.session.edit(start, end, "", Some(self.caret)).unwrap();
            self.caret = (start, start);
        }
        if !text.is_empty() {
            self.session
                .edit(start, start, text, Some(self.caret))
                .unwrap();
            let at = start + text.chars().count() as i32;
            self.caret = (at, at);
        }
        self.session.action_ended(Some(self.caret));
    }

    /// A key: GTK deletes a longer selection in an action of its own first.
    fn key(&mut self, text: &str) {
        if (self.caret.0 - self.caret.1).abs() > 1 {
            self.action("");
        }
        self.action(text);
        self.idle();
    }

    fn keys(&mut self, text: &str) {
        for key in text.chars() {
            self.key(&key.to_string());
        }
    }

    fn delete(&mut self) {
        self.action("");
        self.idle();
    }

    fn select(&mut self, cursor: i32, bound: i32) {
        self.caret = (cursor, bound);
        self.session.caret_moved();
        self.idle();
    }

    /// The input method shows a composition, or an empty one when it is over.
    fn compose(&mut self, preedit: &str) {
        if !preedit.is_empty() && self.caret.0 != self.caret.1 {
            self.action("");
        }
        self.session.set_composing(!preedit.is_empty());
        self.idle();
    }

    /// The input method inserts what was composed, and perhaps goes on with
    /// the next word. On Wayland, it shows that afterwards.
    fn commit(&mut self, text: &str, preedit: &str) {
        self.action(text);
        self.compose(preedit);
    }

    /// GTK's own input method takes the composition away first.
    fn clear_and_commit(&mut self, text: &str) {
        self.session.set_composing(false);
        self.action(text);
        self.idle();
    }

    /// The clipboard answers.
    fn paste(&mut self, text: &str) {
        self.action(text);
        self.session.pasted();
        self.idle();
    }
}

#[test]
fn typing_over_a_connected_section_keeps_its_connection() {
    let mut view = View::new();
    view.select(3, 0);
    view.keys("new");
    assert_eq!(view.connected().as_deref(), Some("new"));
    assert_eq!(view.steps(), 1);
    assert_eq!(view.text(), TEXT);
    assert_eq!(view.connected().as_deref(), Some("old"));

    // A single character goes in the action of the key.
    let mut view = View::new();
    view.select(3, 0);
    view.key("x");
    view.select(1, 0);
    view.keys("new");
    assert_eq!(view.connected().as_deref(), Some("new"));
    assert_eq!(view.steps(), 2);
}

#[test]
fn a_deletion_and_a_later_key_are_two_steps() {
    let mut view = View::new();
    view.select(3, 0);
    view.delete();
    view.keys("new");
    assert_eq!(view.connected(), None);
    assert_eq!(view.steps(), 2);
}

#[test]
fn a_composition_replaces_the_selection_whenever_it_is_committed() {
    let mut view = View::new();
    view.select(0, 3);
    for preedit in ["に", "にほ", "にほん"] {
        view.compose(preedit);
    }
    view.commit("日本", "");
    assert_eq!(view.connected().as_deref(), Some("日本"));
    assert_eq!(view.steps(), 1);

    let mut view = View::new();
    view.select(0, 3);
    view.compose("´");
    view.clear_and_commit("é");
    view.key("a");
    assert_eq!(view.connected().as_deref(), Some("éa"));
    assert_eq!(view.steps(), 1);

    // One that is given up leaves a deletion. What is typed next is new.
    let mut view = View::new();
    view.select(0, 3);
    view.compose("に");
    view.compose("");
    view.keys("new");
    assert_eq!(view.connected(), None);
    assert_eq!(view.steps(), 2);

    // It does not join a deletion that was made before it.
    let mut view = View::new();
    view.select(0, 3);
    view.delete();
    view.compose("に");
    view.commit("日", "");
    assert_eq!(view.connected(), None);
}

#[test]
fn a_composition_ends_when_the_caret_moves_or_the_focus_leaves() {
    for interrupt in [Session::caret_moved, Session::interrupt] {
        let mut view = View::new();
        view.select(0, 3);
        view.compose("に");
        interrupt(&mut view.session);
        view.commit("日", "");
        assert_eq!(view.connected(), None);
        assert_eq!(view.steps(), 2);
    }
}

#[test]
fn a_paste_is_a_step_of_its_own_whenever_it_arrives() {
    // Right away, over a selection: a replacement, and typing does not join.
    let mut view = View::new();
    view.select(0, 3);
    view.session.interrupt();
    view.paste("new");
    view.keys("er");
    assert_eq!(view.connected().as_deref(), Some("new"));
    assert_eq!(view.text(), "newer\n\nnext");
    assert_eq!(view.steps(), 2);

    // Amid the typing that replaced the section.
    let mut view = View::new();
    view.select(0, 3);
    view.key("a");
    view.session.interrupt();
    view.key("b");
    view.paste("PASTED");
    view.key("c");
    assert_eq!(view.text(), "abPASTEDc\n\nnext");
    assert_eq!(view.connected().as_deref(), Some("a"));
    assert_eq!(view.steps(), 4);
    assert_eq!(view.text(), TEXT);

    // While a composition shows, over the selection that it deleted.
    let mut view = View::new();
    view.select(0, 3);
    view.compose("に");
    view.paste("PASTED");
    assert_eq!(view.connected(), None);
    assert_eq!(view.steps(), 2);
}

#[test]
fn a_composition_can_be_committed_word_by_word() {
    let mut view = View::new();
    view.select(0, 3);
    view.compose("に");
    view.commit("日", "ほ");
    view.commit("本", "");
    assert_eq!(view.connected().as_deref(), Some("日本"));
    assert_eq!(view.steps(), 1);
}

#[test]
fn a_paste_that_brought_nothing_leaves_the_typing_before_it_alone() {
    // The composed word is not taken for the paste, though the composition
    // goes on.
    let mut view = View::new();
    view.select(0, 3);
    view.compose("に");
    view.commit("日", "ほ");
    view.session.pasted();
    assert_eq!(view.connected().as_deref(), Some("日"));

    let mut view = View::new();
    view.select(0, 3);
    view.keys("new");
    view.session.interrupt();
    view.session.pasted();
    view.idle();
    assert_eq!(view.connected().as_deref(), Some("new"));
    assert_eq!(view.steps(), 1);
}

#[test]
fn the_caret_that_typing_moves_does_not_end_a_word() {
    let mut view = View::new();
    view.select(9, 9);
    for (at, key) in [(9, "a"), (10, "b")] {
        view.session.action_began(Some((at, at)));
        view.session.edit(at, at, key, Some((at, at))).unwrap();
        view.session.caret_moved();
        view.session.action_ended(Some((at + 1, at + 1)));
        view.idle();
    }
    assert_eq!(view.steps(), 1);
}

#[test]
fn a_caret_that_moved_away_and_back_starts_a_new_step() {
    let mut view = View::new();
    view.select(9, 9);
    view.keys("ab");
    view.select(0, 0);
    view.select(11, 11);
    view.keys("cd");
    assert_eq!(view.text(), "old\n\nnextabcd");
    assert_eq!(view.steps(), 2);

    let mut view = View::new();
    view.select(9, 9);
    view.keys("ab");
    view.session.interrupt();
    view.keys("cd");
    assert_eq!(view.steps(), 2, "the focus left and came back");
}

#[test]
fn assistive_technology_edits_without_an_action_and_does_not_type() {
    let mut view = View::new();
    for (at, text) in [(9, "a"), (10, "b")] {
        view.session.edit(at, at, text, Some((at, at))).unwrap();
        assert!(!view.session.awaits_event_over());
    }
    assert_eq!(view.text(), "old\n\nnextab");
    assert_eq!(view.steps(), 2);

    // Nor does it join what is typed before or after it.
    let mut view = View::new();
    view.select(0, 3);
    view.key("z");
    view.session.edit(1, 1, "old", Some((1, 1))).unwrap();
    view.caret = (4, 4);
    view.key("a");
    assert_eq!(view.text(), "zolda\n\nnext");
    assert_eq!(view.connected().as_deref(), Some("z"));
    assert_eq!(view.steps(), 3);
}

#[test]
fn an_end_without_a_start_is_nothing() {
    let mut view = View::new();
    view.session.action_ended(Some((9, 9)));
    assert!(!view.session.awaits_event_over());
    assert_eq!(view.steps(), 0);
}

#[test]
fn connections_and_undo_end_what_was_being_typed() {
    let mut view = View::new();
    view.select(9, 9);
    view.keys("ab");
    view.session
        .change(Some((11, 11)), |editor| editor.rename("source", "Renamed"))
        .unwrap();
    view.keys("cd");
    assert_eq!(view.steps(), 3);

    let mut view = View::new();
    view.select(9, 9);
    view.keys("ab");
    assert!(view.session.undo().is_some());
    view.caret = (9, 9);
    view.keys("cd");
    assert_eq!(view.text(), "old\n\nnextcd");
    assert!(!view.session.can_redo());
    assert_eq!(view.steps(), 1);
}

#[test]
fn a_widget_that_cannot_tell_its_caret_leaves_the_last_one() {
    let mut view = View::new();
    view.session.set_caret(Some((4, 1)));
    view.session
        .change(None, |editor| editor.rename("source", "Renamed"))
        .unwrap();
    let notebook = view.session.notebook();
    assert_eq!((notebook.cursor, notebook.selection), (4, 1));
}
