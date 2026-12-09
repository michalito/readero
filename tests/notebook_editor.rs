//! The notebook editor: text splices, connected sections, and one undo history.
use readero::{
    document::{Anchor, Locator},
    notebook::{Editor, Notebook, SavedPassage, Section},
};

fn point() -> Locator {
    Locator {
        version: 1,
        anchor: Anchor::Pdf {
            page: 0,
            x: 10.0,
            y: 20.0,
            viewport_y: 24.0,
        },
    }
}

fn location(id: &str) -> SavedPassage {
    SavedPassage {
        id: id.into(),
        label: id.into(),
        locator: point(),
        quotation: None,
    }
}

const TEXT: &str = "Before.\n\nLinked café 👩‍🔬.\n\nAfter.";
/// "Linked café 👩‍🔬." in character offsets.
const LINKED: (i32, i32) = (9, 25);

fn notebook() -> Notebook {
    let mut n = Notebook {
        text: TEXT.into(),
        ..Notebook::default()
    };
    n.passages.push(location("source"));
    n.sections.push(Section {
        id: "linked".into(),
        start: LINKED.0,
        end: LINKED.1,
        passages: vec!["source".into()],
    });
    n
}

fn editor() -> Editor {
    Editor::new(notebook())
}

/// Type at the caret one key at a time, as GTK reports keystrokes.
fn type_keys(e: &mut Editor, text: &str) {
    for key in text.chars() {
        let at = e.notebook().cursor;
        e.begin();
        e.edit(at, at, &key.to_string()).unwrap();
        e.end();
    }
}

fn backspace(e: &mut Editor, times: usize) {
    for _ in 0..times {
        let at = e.notebook().cursor;
        e.begin();
        e.edit(at - 1, at, "").unwrap();
        e.end();
    }
}

fn delete(e: &mut Editor, times: usize) {
    for _ in 0..times {
        let at = e.notebook().cursor;
        e.begin();
        e.edit(at, at + 1, "").unwrap();
        e.end();
        e.set_selection(at, at);
    }
}

/// Select `start..end` and type over it, as GTK does: delete the selection in
/// one action, then insert the key in another that the pane resumes because it
/// belongs to the same key press. Then type the rest.
fn type_over(e: &mut Editor, start: i32, end: i32, text: &str) {
    let mut keys = text.chars();
    let first = keys.next().unwrap().to_string();
    delete_selection(e, start, end);
    e.resume();
    e.edit(start, start, &first).unwrap();
    e.end();
    type_keys(e, keys.as_str());
}

fn delete_selection(e: &mut Editor, start: i32, end: i32) {
    e.set_selection(end, start);
    e.begin();
    e.edit(start, end, "").unwrap();
    e.end();
}

fn undo_all(e: &mut Editor) -> usize {
    let mut steps = 0;
    while e.undo().is_some() {
        steps += 1;
    }
    steps
}

fn caret(e: &mut Editor, at: i32) {
    e.set_selection(at, at);
}

fn span(e: &Editor) -> (i32, i32) {
    let s = &e.notebook().sections[0];
    (s.start, s.end)
}

#[test]
fn native_replacement_transaction_keeps_section_and_undo_restores_both() {
    let mut e = editor();
    let original = notebook();
    e.begin();
    e.edit(LINKED.0, LINKED.1, "").unwrap();
    e.edit(LINKED.0, LINKED.0, "New 🦉 explanation").unwrap();
    e.end();
    assert_eq!(span(&e), (9, 26));
    let replaced = e.notebook().clone();
    let replay = e.undo().unwrap();
    assert!(!replay.metadata);
    assert_eq!(e.notebook().text, original.text);
    assert_eq!(e.notebook().sections, original.sections);
    e.redo().unwrap();
    assert_eq!(e.notebook().text, replaced.text);
    assert_eq!(e.notebook().sections, replaced.sections);
    e.notebook().validate().unwrap();
}

#[test]
fn deleting_linked_text_keeps_saved_passage_and_undo_restores_connection() {
    let mut e = editor();
    let section = e.notebook().sections[0].clone();
    e.edit(section.start, section.end, "").unwrap();
    assert!(e.notebook().sections.is_empty());
    assert_eq!(e.notebook().passages.len(), 1);
    e.undo().unwrap();
    assert_eq!(e.notebook().sections, vec![section]);
    e.redo().unwrap();
    assert!(e.notebook().sections.is_empty());
}

#[test]
fn insertion_gravity_excludes_edges_and_includes_interior() {
    let mut e = editor();
    e.edit(9, 9, "A").unwrap();
    assert_eq!(span(&e), (10, 26));
    e.edit(26, 26, "B").unwrap();
    assert_eq!(span(&e), (10, 26));
    e.edit(12, 12, "👩‍🔬").unwrap();
    assert_eq!(span(&e), (10, 29));
    assert_eq!(undo_all(&mut e), 3);
    assert_eq!(e.notebook().sections, notebook().sections);
}

#[test]
fn connections_share_passages_reject_overlap_and_undo_metadata() {
    let mut e = editor();
    assert!(e.connect(8, 11, "source").is_err());
    assert!(e.connect(0, 4, "missing").is_err());
    assert!(!e.can_undo(), "refused connections record nothing");
    e.connect(LINKED.0, LINKED.1, "source").unwrap();
    assert_eq!(e.notebook().sections[0].passages.len(), 1);
    e.connect(0, 7, "source").unwrap();
    assert_eq!(e.notebook().sections.len(), 2);
    let connected = e.notebook().clone();
    e.remove_passage("source");
    assert!(e.notebook().sections.is_empty() && e.notebook().passages.is_empty());
    assert!(e.undo().unwrap().metadata);
    assert_eq!(e.notebook().sections, connected.sections);
    assert_eq!(e.notebook().passages, connected.passages);
    e.undo().unwrap();
    assert_eq!(e.notebook().sections.len(), 1);
    e.edit(0, 0, "new ").unwrap();
    assert!(!e.can_redo());
}

#[test]
fn replacing_across_sections_disconnects_each_without_merging_identities() {
    let mut n = notebook();
    n.connect(0, 7, "source").unwrap();
    let original = n.clone();
    let mut e = Editor::new(n);
    e.begin();
    e.edit(3, 12, "").unwrap();
    e.edit(3, 3, "replacement").unwrap();
    e.end();
    assert!(e.notebook().sections.is_empty());
    assert_eq!(e.notebook().passages, original.passages);
    e.undo().unwrap();
    assert_eq!(e.notebook().text, original.text);
    assert_eq!(e.notebook().sections, original.sections);
    e.redo().unwrap();
    assert!(e.notebook().sections.is_empty());
}

#[test]
fn typing_undoes_by_word_and_reaches_the_first_keystroke() {
    let mut e = Editor::new(Notebook::default());
    let text = "The quick brown fox jumps over the lazy dog. ".repeat(4);
    type_keys(&mut e, &text);
    assert_eq!(e.notebook().text, text);
    e.undo().unwrap();
    assert_eq!(e.notebook().text, text.trim_end_matches(' '));
    e.undo().unwrap();
    assert!(
        e.notebook().text.ends_with("lazy"),
        "{:?}",
        e.notebook().text
    );
    assert_eq!(
        undo_all(&mut e),
        37 - 2,
        "nine words a line and a final space"
    );
    assert_eq!(e.notebook().text, "");
    while e.redo().is_some() {}
    assert_eq!(e.notebook().text, text);
}

#[test]
fn newlines_caret_moves_and_other_actions_start_new_groups() {
    let mut e = Editor::new(Notebook::default());
    type_keys(&mut e, "one\ntwo");
    assert_eq!(undo_all(&mut e), 3, "word, newline, word");

    let mut e = Editor::new(Notebook::default());
    type_keys(&mut e, "ab");
    caret(&mut e, 1);
    type_keys(&mut e, "X");
    caret(&mut e, 3);
    type_keys(&mut e, "c");
    assert_eq!(e.notebook().text, "aXbc");
    assert_eq!(undo_all(&mut e), 3);

    let mut e = editor();
    caret(&mut e, 0);
    type_keys(&mut e, "ab");
    e.rename("source", "Renamed").unwrap();
    type_keys(&mut e, "cd");
    assert_eq!(undo_all(&mut e), 3, "typing, rename, typing");

    let mut e = Editor::new(Notebook::default());
    type_keys(&mut e, "ab");
    e.seal();
    type_keys(&mut e, "cd");
    assert_eq!(undo_all(&mut e), 2);
}

#[test]
fn undo_exposes_a_closed_step_that_new_typing_cannot_join() {
    let mut e = Editor::new(Notebook::default());
    type_keys(&mut e, "abc def");
    e.undo().unwrap();
    assert_eq!(e.notebook().text, "abc");
    type_keys(&mut e, "xy");
    assert_eq!(e.notebook().text, "abcxy");
    assert!(!e.can_redo());
    e.undo().unwrap();
    assert_eq!(e.notebook().text, "abc");
    e.undo().unwrap();
    assert_eq!(e.notebook().text, "");

    let mut e = Editor::new(Notebook::default());
    type_keys(&mut e, "abc");
    e.undo().unwrap();
    e.redo().unwrap();
    type_keys(&mut e, "d");
    assert_eq!(undo_all(&mut e), 2, "redo also closes the step");
}

#[test]
fn backspace_and_delete_runs_group_by_word() {
    let mut e = Editor::new(Notebook {
        text: "hello world\nnext".into(),
        ..Notebook::default()
    });
    caret(&mut e, 11);
    backspace(&mut e, 8);
    assert_eq!(e.notebook().text, "hel\nnext");
    e.undo().unwrap();
    assert_eq!(e.notebook().text, "hello\nnext", "the last group is \"lo\"");
    e.undo().unwrap();
    assert_eq!(e.notebook().text, "hello world\nnext");

    caret(&mut e, 0);
    delete(&mut e, 8);
    assert_eq!(e.notebook().text, "rld\nnext");
    e.undo().unwrap();
    assert_eq!(e.notebook().text, "world\nnext", "the last group is \"wo\"");
    e.undo().unwrap();
    assert_eq!(e.notebook().text, "hello world\nnext");

    caret(&mut e, 12);
    backspace(&mut e, 2);
    assert_eq!(e.notebook().text, "hello worlnext");
    assert_eq!(undo_all(&mut e), 2, "a deleted newline is its own step");
}

#[test]
fn deletion_runs_stop_at_a_section_edge() {
    let mut n = Notebook {
        text: "abcdef".into(),
        ..Notebook::default()
    };
    n.passages.push(location("source"));
    n.connect(0, 3, "source").unwrap();
    let mut e = Editor::new(n.clone());
    caret(&mut e, 5);
    backspace(&mut e, 3);
    assert_eq!(e.notebook().text, "abf");
    assert_eq!(span(&e), (0, 2));
    e.undo().unwrap();
    assert_eq!(
        e.notebook().text,
        "abcdf",
        "the run restarted at the section"
    );
    assert_eq!(e.notebook().sections, n.sections);
    e.undo().unwrap();
    assert_eq!(e.notebook().text, n.text);
    assert_eq!(e.notebook().sections, n.sections);
}

#[test]
fn typing_over_a_whole_section_keeps_the_connection_on_all_typed_text() {
    let mut e = editor();
    type_over(&mut e, LINKED.0, LINKED.1, "Rewritten thought");
    assert_eq!(span(&e), (9, 26));
    assert_eq!(e.notebook().sections[0].passages, ["source"]);
    type_keys(&mut e, "!\nUnrelated");
    assert_eq!(span(&e), (9, 27), "a new line ends the replacement");
    e.notebook().validate().unwrap();
    for _ in 0..3 {
        e.undo().unwrap();
    }
    assert_eq!(e.notebook().text, "Before.\n\nRewritten\n\nAfter.");
    assert_eq!(span(&e), (9, 18));
    e.undo().unwrap();
    assert_eq!(e.notebook().text, TEXT);
    assert_eq!(e.notebook().sections, notebook().sections);
    e.redo().unwrap();
    assert_eq!(span(&e), (9, 18));
    e.redo().unwrap();
    assert_eq!(span(&e), (9, 27));

    let mut e = editor();
    type_over(&mut e, LINKED.0, LINKED.1, "Re");
    caret(&mut e, 30);
    type_keys(&mut e, "zz");
    caret(&mut e, 11);
    type_keys(&mut e, "st");
    assert_eq!(span(&e), (9, 11), "typing elsewhere ends the replacement");

    let mut e = editor();
    type_over(&mut e, LINKED.0, LINKED.1, "Re");
    e.rename("source", "Renamed").unwrap();
    type_keys(&mut e, "st");
    assert_eq!(span(&e), (9, 11), "another action ends the replacement");
}

#[test]
fn typing_over_a_section_replaces_it_but_a_separate_deletion_does_not() {
    let mut e = editor();
    type_over(&mut e, LINKED.0, LINKED.1, "ab");
    assert_eq!(span(&e), (9, 11));
    assert_eq!(undo_all(&mut e), 1, "one replacement step");
    assert_eq!(e.notebook().text, TEXT);
    assert_eq!(e.notebook().sections, notebook().sections);

    // An input method deletes the selection when composition starts; the
    // pane resumes the commit that ends the composition, events later.
    let mut e = editor();
    delete_selection(&mut e, LINKED.0, LINKED.1);
    e.resume();
    e.edit(LINKED.0, LINKED.0, "é").unwrap();
    e.end();
    assert_eq!(span(&e), (9, 10));

    // Cut, Delete, Backspace, a drag or a cancelled composition is input of
    // its own: typing afterwards is new text.
    let mut e = editor();
    delete_selection(&mut e, LINKED.0, LINKED.1);
    type_keys(&mut e, "ab");
    assert!(e.notebook().sections.is_empty());
    assert_eq!(undo_all(&mut e), 2);
    assert_eq!(e.notebook().sections, notebook().sections);

    // Resuming joins only an insertion where the selection was deleted, with
    // nothing in between.
    let resumed_key = |e: &mut Editor, at| {
        e.resume();
        e.edit(at, at, "a").unwrap();
        e.end();
    };
    let mut e = editor();
    delete_selection(&mut e, LINKED.0, LINKED.1);
    caret(&mut e, 0);
    caret(&mut e, LINKED.0);
    resumed_key(&mut e, LINKED.0);
    assert!(
        e.notebook().sections.is_empty(),
        "the caret moved in between"
    );
    let mut e = editor();
    delete_selection(&mut e, LINKED.0, LINKED.1);
    backspace(&mut e, 1);
    resumed_key(&mut e, LINKED.0 - 1);
    assert!(
        e.notebook().sections.is_empty(),
        "another deletion in between"
    );
    assert_eq!(undo_all(&mut e), 3);
    let mut e = editor();
    caret(&mut e, 0);
    e.begin();
    e.edit(0, 7, "").unwrap();
    e.end();
    resumed_key(&mut e, 0);
    assert_eq!(undo_all(&mut e), 2, "a deletion that was not the selection");
    let mut e = editor();
    caret(&mut e, 0);
    resumed_key(&mut e, 0);
    resumed_key(&mut e, 1);
    assert_eq!(undo_all(&mut e), 1, "resuming typing is typing");
}

/// Deliver a paste the way GTK does: one action, possibly several insertions.
fn paste(e: &mut Editor, resumed: bool, pieces: &[&str]) {
    if resumed {
        e.resume();
    } else {
        e.begin();
    }
    for piece in pieces {
        let at = e.notebook().cursor;
        e.edit(at, at, piece).unwrap();
    }
    e.end();
}

#[test]
fn an_action_that_was_other_input_is_separated_again() {
    // A paste delivered during a composition over the section was resumed.
    let mut e = editor();
    delete_selection(&mut e, LINKED.0, LINKED.1);
    paste(&mut e, true, &["A", "BC", "D"]);
    assert_eq!(span(&e), (9, 13), "joined with all its pieces");
    let text = e.notebook().text.clone();
    e.separate();
    assert_eq!(e.notebook().text, text, "the text does not change");
    assert!(e.notebook().sections.is_empty(), "the deletion removed it");
    assert_eq!(e.notebook().cursor, 13);
    e.notebook().validate().unwrap();
    e.undo().unwrap();
    assert_eq!(e.notebook().text, "Before.\n\n\n\nAfter.");
    e.undo().unwrap();
    assert_eq!(e.notebook().text, TEXT);
    assert_eq!(e.notebook().sections, notebook().sections);
    assert!(!e.can_undo());
    e.redo().unwrap();
    e.redo().unwrap();
    assert_eq!(e.notebook().text, text);
    assert!(e.notebook().sections.is_empty());

    // A paste over the section in one action keeps it, in however many pieces.
    let mut e = editor();
    e.set_selection(LINKED.1, LINKED.0);
    e.begin();
    e.edit(LINKED.0, LINKED.1, "").unwrap();
    for (at, piece) in [(9, "A"), (10, "B\nC"), (13, "D")] {
        e.edit(at, at, piece).unwrap();
    }
    e.end();
    assert_eq!(span(&e), (9, 14));
    e.separate();
    assert_eq!(
        span(&e),
        (9, 14),
        "a paste over the selection is a replacement"
    );
    assert_eq!(undo_all(&mut e), 1);
    assert_eq!(e.notebook().sections, notebook().sections);

    // A paste delivered after a retyping key joined its word and the section.
    let mut e = editor();
    type_over(&mut e, LINKED.0, LINKED.1, "a");
    paste(&mut e, false, &["PASTED"]);
    assert_eq!(span(&e), (9, 16));
    e.separate();
    assert_eq!(span(&e), (9, 10), "the paste does not extend the section");
    type_keys(&mut e, "z");
    assert_eq!(span(&e), (9, 10), "nor does typing after it");
    e.undo().unwrap();
    e.undo().unwrap();
    assert!(e.notebook().text.starts_with("Before.\n\na\n"));
    assert_eq!(span(&e), (9, 10));

    // An action that changed nothing, such as a refused paste, is not the
    // newest step: the retyping before it stays as it was.
    let mut e = editor();
    type_over(&mut e, LINKED.0, LINKED.1, "a");
    e.begin();
    e.end();
    e.separate();
    assert_eq!(span(&e), (9, 10));
    assert_eq!(undo_all(&mut e), 1);

    // A paste elsewhere that leaves the caret where it was keeps it there,
    // through Undo and Redo of the separated step.
    let mut e = editor();
    caret(&mut e, 0);
    e.begin();
    e.edit(4, 4, "PASTE").unwrap();
    e.set_selection(0, 0);
    e.end();
    e.separate();
    assert_eq!(e.notebook().cursor, 0);
    e.undo().unwrap();
    e.redo().unwrap();
    assert_eq!((e.notebook().cursor, e.notebook().selection), (0, 0));

    // Nothing to separate after another kind of step, or twice.
    let mut e = editor();
    type_keys(&mut e, "x");
    e.rename("source", "Renamed").unwrap();
    e.separate();
    assert_eq!(undo_all(&mut e), 2);
    let mut e = editor();
    type_keys(&mut e, "x");
    e.undo().unwrap();
    e.separate();
    assert_eq!(e.notebook().text, TEXT);
    assert!(e.can_redo());
}

/// "old" connected, then retyped as "a": the next key would extend it.
fn retyped() -> Editor {
    let mut n = Notebook {
        text: "old\n\nnext".into(),
        ..Notebook::default()
    };
    n.passages.push(location("p"));
    n.connect(0, 3, "p").unwrap();
    let mut e = Editor::new(n);
    type_over(&mut e, 0, 3, "a");
    assert_eq!(span(&e), (0, 1));
    e
}

#[test]
fn anything_but_typing_ends_the_replacement_and_the_typing_step() {
    type Interruption = (&'static str, fn(&mut Editor));
    let interruptions: [Interruption; 6] = [
        ("caret away and back", |e| {
            caret(e, 0);
            caret(e, 1);
        }),
        ("explicit seal", Editor::seal),
        ("same-name rename", |e| e.rename("p", "p").unwrap()),
        ("refused rename", |e| {
            e.rename("missing", "x").unwrap_err();
        }),
        ("refused connection", |e| {
            e.connect(1, 3, "missing").unwrap_err();
        }),
        ("disconnecting nothing", |e| e.disconnect("missing", "p")),
    ];
    for (name, interrupt) in interruptions {
        let mut e = retyped();
        interrupt(&mut e);
        type_keys(&mut e, "b");
        assert_eq!(span(&e), (0, 1), "{name}");
        assert_eq!(undo_all(&mut e), 2, "{name}");
    }
    let mut e = retyped();
    e.begin();
    caret(&mut e, 0);
    caret(&mut e, 1);
    e.end();
    type_keys(&mut e, "b");
    assert_eq!(span(&e), (0, 1), "a caret moved inside an action");

    let mut e = retyped();
    e.set_selection(1, 0);
    e.begin();
    e.edit(0, 1, "").unwrap();
    e.edit(0, 0, "a").unwrap();
    e.seal();
    e.edit(1, 1, "b").unwrap();
    e.end();
    assert_eq!(span(&e), (0, 1), "an interruption within the action");

    // Separating keeps that interruption, and one between a deletion and an
    // insertion in the same action keeps them apart.
    e.separate();
    assert_eq!(
        span(&e),
        (0, 1),
        "an interruption within a separated action"
    );
    let mut e = Editor::new(notebook());
    e.set_selection(LINKED.1, LINKED.0);
    e.begin();
    e.edit(LINKED.0, LINKED.1, "").unwrap();
    e.disconnect("missing", "source");
    e.edit(LINKED.0, LINKED.0, "a").unwrap();
    e.end();
    assert!(
        e.notebook().sections.is_empty(),
        "deletion, interruption, insertion"
    );

    let mut e = retyped();
    e.begin();
    e.disconnect("missing", "p");
    e.edit(1, 1, "b").unwrap();
    e.end();
    type_keys(&mut e, "c");
    assert_eq!(span(&e), (0, 1), "a no-op inside the action");
    assert_eq!(undo_all(&mut e), 3, "a no-op inside the action");
}

#[test]
fn renaming_a_passage_is_one_step_until_another_action() {
    let mut e = editor();
    for label in ["S", "Sa", "Sav", "Saved"] {
        e.rename("source", label).unwrap();
    }
    e.rename("source", "Saved").unwrap();
    assert!(e.rename("missing", "Name").is_err());
    assert!(e.rename("source", "bad\0name").is_err());
    assert_eq!(e.notebook().passages[0].label, "Saved");
    assert!(e.undo().unwrap().metadata);
    assert_eq!(e.notebook().passages[0].label, "source");
    assert!(!e.can_undo());
    e.redo().unwrap();
    e.rename("source", "Saved again").unwrap();
    e.seal();
    e.rename("source", "Saved once more").unwrap();
    e.undo().unwrap();
    assert_eq!(e.notebook().passages[0].label, "Saved again");
    e.undo().unwrap();
    assert_eq!(e.notebook().passages[0].label, "Saved");
}

#[test]
fn saved_passages_and_targets_go_through_history() {
    let mut e = editor();
    let id = e.save_location(point()).unwrap();
    assert_eq!(e.notebook().passages.len(), 2);
    let saved = e.notebook().passages[1].clone();
    assert_eq!(saved.id, id);
    assert!(saved.quotation.is_none());
    e.undo().unwrap();
    assert_eq!(e.notebook().passages.len(), 1);
    e.redo().unwrap();
    let section = e.notebook().sections[0].id.clone();
    e.disconnect(&section, "source");
    assert!(e.notebook().sections.is_empty());
    e.undo().unwrap();
    assert_eq!(e.notebook().sections, notebook().sections);
}

#[test]
fn history_limit_evicts_oldest_actions_and_new_edit_discards_redo() {
    let mut e = editor();
    for _ in 0..105 {
        e.edit(0, 0, "x").unwrap();
    }
    assert_eq!(undo_all(&mut e), 100);
    assert_eq!(e.notebook().text, format!("xxxxx{TEXT}"));
    assert!(e.can_redo());
    e.edit(0, 0, "new").unwrap();
    assert!(!e.can_redo());
    e.notebook().validate().unwrap();
}

#[test]
fn invalid_edits_are_refused_without_recording() {
    let mut e = editor();
    for (start, end) in [(-1, 0), (3, 2), (0, 34)] {
        assert!(e.edit(start, end, "x").is_err());
    }
    assert!(e.edit(0, 0, "nul\0").is_err());
    e.edit(0, 0, "").unwrap();
    assert!(!e.can_undo());
    assert_eq!(e.notebook().text, TEXT);
}

/// Text, connections and saved passages: what Undo must restore exactly.
fn content(e: &Editor) -> (String, Vec<Section>, Vec<SavedPassage>) {
    let n = e.notebook();
    (n.text.clone(), n.sections.clone(), n.passages.clone())
}

struct Random(u64);
impl Random {
    fn below(&mut self, limit: i32) -> i32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % limit.max(1) as u64) as i32
    }
}

fn record(e: &Editor, states: &mut Vec<(String, Vec<Section>, Vec<SavedPassage>)>) {
    let now = content(e);
    if states.last() != Some(&now) {
        states.push(now);
    }
}

/// Every Undo lands on a state the reader saw after some action, in reverse
/// order, and Redo replays the same steps. Coalescing may skip states but
/// never invents one.
#[test]
fn randomized_editing_undoes_and_redoes_through_observed_states() {
    for seed in 0..60 {
        let mut n = notebook();
        n.passages.push(location("other"));
        let mut e = Editor::new(n);
        let mut r = Random(seed);
        let mut states = vec![content(&e)];
        let mut actions = 0;
        // Each recorded state is at most one undo step; stay within the limit.
        while states.len() < 90 && actions < 400 {
            let length = e.notebook().text.chars().count() as i32;
            let at = r.below(length + 1);
            match r.below(10) {
                0 | 1 => {
                    caret(&mut e, at);
                    let words = ["word", " ", "é🦉", "  ", "a b", "\n"];
                    for _ in 0..=r.below(3) {
                        for key in words[r.below(words.len() as i32) as usize].chars() {
                            type_keys(&mut e, &key.to_string());
                            record(&e, &mut states);
                        }
                    }
                }
                2 => {
                    caret(&mut e, at);
                    for _ in 0..r.below(4).min(at) {
                        backspace(&mut e, 1);
                        record(&e, &mut states);
                    }
                }
                3 => {
                    caret(&mut e, at);
                    for _ in 0..r.below(4).min(length - at) {
                        delete(&mut e, 1);
                        record(&e, &mut states);
                    }
                }
                4 | 8 => {
                    let (start, end) = match e.notebook().sections.last() {
                        Some(section) if r.below(2) == 0 => (section.start, section.end),
                        _ => (at, (at + r.below(8)).min(length)),
                    };
                    if end > start {
                        type_over(&mut e, start, end, "n");
                        record(&e, &mut states);
                        for key in "ew 👩‍🔬".chars() {
                            type_keys(&mut e, &key.to_string());
                            record(&e, &mut states);
                        }
                    }
                }
                5 => {
                    let end = (at + 1 + r.below(10)).min(length);
                    let id = ["source", "other"][r.below(2) as usize];
                    let _ = e.connect(at, end, id);
                    record(&e, &mut states);
                }
                6 => {
                    if let Some(section) = e.notebook().sections.first().cloned() {
                        e.disconnect(&section.id, &section.passages[0]);
                        record(&e, &mut states);
                    }
                }
                7 => {
                    for label in ["N", "Na", "Name"] {
                        e.rename("other", label).unwrap();
                        record(&e, &mut states);
                    }
                }
                _ => {
                    // A paste, sometimes over a deleted selection as if
                    // resumed during a composition, sometimes taken back.
                    let end = (at + r.below(6)).min(length);
                    if end > at && r.below(2) == 0 {
                        delete_selection(&mut e, at, end);
                        record(&e, &mut states);
                        paste(&mut e, true, &["p", "q r"]);
                    } else {
                        caret(&mut e, at);
                        paste(&mut e, false, &["p", "q r"]);
                    }
                    record(&e, &mut states);
                    if r.below(2) == 0 {
                        e.separate();
                        record(&e, &mut states);
                    }
                }
            }
            e.notebook().validate().unwrap();
            actions += 1;
        }
        let mut index = states.len() - 1;
        let mut steps = 0;
        while e.undo().is_some() {
            e.notebook().validate().unwrap();
            let now = content(&e);
            index = states[..index]
                .iter()
                .rposition(|s| *s == now)
                .unwrap_or_else(|| panic!("seed {seed}: undo reached an unseen state"));
            steps += 1;
        }
        assert!(
            content(&e) == states[0],
            "seed {seed}: undo stops at the start"
        );
        for _ in 0..steps {
            e.redo().unwrap();
            e.notebook().validate().unwrap();
            let now = content(&e);
            index += 1 + states[index + 1..]
                .iter()
                .position(|s| *s == now)
                .unwrap_or_else(|| panic!("seed {seed}: redo reached an unseen state"));
        }
        assert!(
            Some(&content(&e)) == states.last(),
            "seed {seed}: redo returns to the end"
        );
    }
}
