//! One bounded history for native text splices and semantic connections.
//!
//! Typing coalesces into word-sized groups, as GTK's own text history does:
//! adjacent single-kind edits chain while the caret stays where the previous
//! edit left it. Newlines, selection replacement, metadata changes, Undo, Redo
//! and an explicit seal all start a new group. There is no timer.
use super::{Notebook, SavedPassage, Section, chars};
use std::collections::{HashMap, HashSet, VecDeque};

/// Undo depth in user actions. Typing coalesces, so this is not a character count.
const LIMIT: usize = 100;
/// Scripts without spaces never reach a word boundary. Keep one group small
/// enough that a single Undo cannot remove a paragraph.
const GROUP: i32 = 100;

/// A replacement the native buffer replays after Undo or Redo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub start: i32,
    pub removed: i32,
    pub text: String,
}

/// A text replacement and the sections it touched, before and after. Sections
/// elsewhere move through the transform; touched ones are restored exactly.
#[derive(Clone)]
struct Splice {
    at: i32,
    removed: String,
    inserted: String,
    before: Vec<Section>,
    after: Vec<Section>,
}

/// Store only changed records. A metadata change must not retain another copy
/// of every quotation in the notebook.
#[derive(Clone)]
struct Delta<T> {
    before: Vec<(usize, T)>,
    after: Vec<(usize, T)>,
}

impl<T: Clone + PartialEq> Delta<T> {
    fn between(before: Vec<T>, after: &[T], id: fn(&T) -> &str) -> Self {
        let old: HashMap<_, _> = before.iter().map(|v| (id(v), v)).collect();
        let changed_after = after
            .iter()
            .enumerate()
            .filter(|(_, v)| old.get(id(v)).copied() != Some(v))
            .map(|(i, v)| (i, v.clone()))
            .collect();
        let new: HashMap<_, _> = after.iter().map(|v| (id(v), v)).collect();
        let changed_before = before
            .into_iter()
            .enumerate()
            .filter(|(_, v)| new.get(id(v)).copied() != Some(v))
            .collect();
        Self {
            before: changed_before,
            after: changed_after,
        }
    }

    fn restore(&self, records: &mut Vec<T>, forward: bool, id: fn(&T) -> &str) {
        let changed: HashSet<_> = self
            .before
            .iter()
            .chain(&self.after)
            .map(|(_, v)| id(v))
            .collect();
        records.retain(|v| !changed.contains(id(v)));
        let target = if forward { &self.after } else { &self.before };
        for (index, record) in target {
            records.insert((*index).min(records.len()), record.clone());
        }
    }

    fn is_empty(&self) -> bool {
        self.before.is_empty() && self.after.is_empty()
    }
}

#[derive(Clone)]
enum Change {
    Text(Splice),
    Metadata {
        passages: Delta<SavedPassage>,
        sections: Delta<Section>,
    },
    /// Names change at keystroke rate; record only the label.
    Rename {
        id: String,
        before: String,
        after: String,
    },
}

#[derive(Clone)]
struct Transaction {
    changes: Vec<Change>,
    /// Cursor and selection bound before and after the step.
    before: (i32, i32),
    after: (i32, i32),
    /// Something other than text happened during the action, even if it
    /// changed nothing: the action neither continues nor can be continued.
    sealed: bool,
    /// The native editor began this action as part of the input that deleted
    /// the selection before it, such as a typed key or a composed character.
    resumed: bool,
    /// While pending: the changes before this index happened before the
    /// action's latest interruption, so nothing after it pairs with them.
    boundary: usize,
    /// While pending: the action's own input, its caret before, and the step
    /// it reopened, so that `take_last` can replay it as an action of its own.
    input: Vec<Input>,
    began: (i32, i32),
    reopened: Option<Box<Transaction>>,
}

/// What an action received, in order, for replay.
#[derive(Clone)]
pub(super) enum Input {
    Edit(i32, i32, String),
    Interruption,
}

/// The newest action, as `History::take_last` hands it back: its input in
/// order and the caret before and after it.
pub(super) struct Action {
    pub(super) input: Vec<Input>,
    pub(super) before: (i32, i32),
    pub(super) after: (i32, i32),
    /// The step the action was folded into, as it was before.
    prior: Option<Transaction>,
}

/// What the newest undo step still allows the next action to continue. Undo,
/// Redo, caret movement, every passage or connection operation (including one
/// that changes nothing or is refused) and `seal` clear it, so an older step
/// exposed by Undo never absorbs new typing.
enum Tail {
    Text {
        /// A section whose whole text the reader is retyping. Insertions at its
        /// end continue the replacement until the caret moves or a line ends.
        extending: Option<String>,
    },
    Rename(String),
}

#[derive(Default)]
pub(super) struct History {
    undo: VecDeque<Transaction>,
    redo: Vec<Transaction>,
    pending: Option<Transaction>,
    depth: u32,
    tail: Option<Tail>,
    /// The text action that produced or last joined the newest step.
    last: Option<Action>,
}

/// How a single splice related to the caret when it began.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Insert,
    Replace,
    Backspace,
    Delete,
    Other,
}

fn kind(splice: &Splice, (cursor, bound): (i32, i32)) -> Kind {
    let collapsed = cursor == bound;
    match (splice.removed.is_empty(), splice.inserted.is_empty()) {
        (true, false) if collapsed && cursor == splice.at => Kind::Insert,
        (false, false) => Kind::Replace,
        (false, true) if collapsed && cursor == splice.at + chars(&splice.removed) => {
            Kind::Backspace
        }
        (false, true) if collapsed && cursor == splice.at => Kind::Delete,
        _ => Kind::Other,
    }
}

fn space(c: char) -> bool {
    c.is_whitespace()
}

/// Typed text chains into the run before it unless it starts a new word.
/// Whitespace joins a run that already ends in whitespace (indentation).
fn chains_typing(run: &str, new: &str) -> bool {
    if run.contains('\n') || new.contains('\n') || chars(run) + chars(new) > GROUP {
        return false;
    }
    if run.chars().last().is_none_or(space) && new.chars().all(space) {
        return true;
    }
    !new.starts_with(space) && (chars(new) == 1 || !new.contains(space))
}

/// Backspace removes text before the run: stop where a word began.
fn chains_backspace(run: &str, new: &str) -> bool {
    !run.contains('\n')
        && !new.contains('\n')
        && chars(run) + chars(new) <= GROUP
        && !(run.starts_with(space) && !new.ends_with(space))
}

/// Delete removes text after the run: stop where the next word begins.
fn chains_delete(run: &str, new: &str) -> bool {
    !run.contains('\n')
        && !new.contains('\n')
        && chars(run) + chars(new) <= GROUP
        && !(run.ends_with(space) && !new.starts_with(space))
}

fn byte_at(text: &str, offset: i32) -> usize {
    text.char_indices()
        .nth(offset.max(0) as usize)
        .map_or(text.len(), |(i, _)| i)
}

fn ids(sections: &[Section]) -> HashSet<&str> {
    sections.iter().map(|s| s.id.as_str()).collect()
}

fn touching(sections: &[Section], start: i32, end: i32) -> Vec<Section> {
    sections
        .iter()
        .filter(|s| s.end >= start && s.start <= end)
        .cloned()
        .collect()
}

fn transform(sections: &mut Vec<Section>, start: i32, end: i32, inserted: i32) {
    let delta = inserted - (end - start);
    let crosses_sections = inserted > 0
        && sections
            .iter()
            .filter(|s| s.start < end && s.end > start)
            .take(2)
            .count()
            > 1;
    sections.retain_mut(|s| {
        if s.end <= start {
            return true;
        }
        if s.start >= end {
            s.start += delta;
            s.end += delta;
            return true;
        }
        if crosses_sections {
            return false;
        }
        if s.start == start && s.end == end && inserted > 0 {
            s.end = start + inserted;
            return true;
        }
        if start <= s.start && end >= s.end {
            return false;
        }
        if s.start >= start {
            s.start = start + inserted;
        }
        s.end = if s.end <= end { start } else { s.end + delta };
        s.end > s.start
    });
}

impl Splice {
    fn apply(&self, n: &mut Notebook, forward: bool) -> Edit {
        let (remove, insert, restore) = if forward {
            (&self.removed, &self.inserted, &self.after)
        } else {
            (&self.inserted, &self.removed, &self.before)
        };
        let end = self.at + chars(remove);
        let a = byte_at(&n.text, self.at);
        let b = byte_at(&n.text, end);
        n.text.replace_range(a..b, insert);
        transform(&mut n.sections, self.at, end, chars(insert));
        // Restore only sections touched at the splice, including fully deleted
        // sections. All later ranges move through the inverse transform.
        n.sections
            .retain(|s| !self.before.iter().chain(&self.after).any(|r| r.id == s.id));
        n.sections.extend(restore.iter().cloned());
        n.sections.sort_by_key(|s| s.start);
        Edit {
            start: self.at,
            removed: end - self.at,
            text: insert.clone(),
        }
    }

    /// The section this splice is retyping, if the reader may continue it in
    /// a later action: as `replacing`, but a new line ends the replacement.
    fn extending(&self) -> Option<String> {
        if self.inserted.contains('\n') {
            return None;
        }
        self.replacing()
    }

    /// The section whose text this splice replaced or extended: a whole-section
    /// replacement that kept its connection, or an insertion that extended one.
    fn replacing(&self) -> Option<String> {
        if self.inserted.is_empty() {
            return None;
        }
        let removed = chars(&self.removed);
        let end = self.at + chars(&self.inserted);
        self.after
            .iter()
            .find(|s| {
                s.end == end
                    && self.before.iter().any(|b| {
                        b.id == s.id
                            && b.end == self.at + removed
                            && (removed > 0 && b.start == self.at && s.start == self.at
                                || removed == 0 && b.start < self.at)
                    })
            })
            .map(|s| s.id.clone())
    }
}

impl Change {
    fn apply(&self, n: &mut Notebook, forward: bool, edits: &mut Vec<Edit>) {
        match self {
            Change::Text(splice) => edits.push(splice.apply(n, forward)),
            Change::Metadata { passages, sections } => {
                passages.restore(&mut n.passages, forward, |r| &r.id);
                sections.restore(&mut n.sections, forward, |s| &s.id);
            }
            Change::Rename { id, before, after } => {
                if let Some(saved) = n.passages.iter_mut().find(|r| &r.id == id) {
                    saved.label.clone_from(if forward { after } else { before });
                }
            }
        }
    }
}

impl History {
    pub(super) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(super) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub(super) fn in_action(&self) -> bool {
        self.depth > 0
    }

    /// End the current group: the next action starts a new undo step. Inside
    /// an action, that action also ends any group.
    pub(super) fn seal(&mut self) {
        self.tail = None;
        if let Some(pending) = self.pending.as_mut() {
            pending.sealed = true;
            pending.boundary = pending.changes.len();
            pending.input.push(Input::Interruption);
        }
    }

    pub(super) fn begin(&mut self, n: &Notebook) {
        if self.depth == 0 {
            self.pending = Some(Transaction {
                changes: Vec::new(),
                before: (n.cursor, n.selection),
                after: (n.cursor, n.selection),
                sealed: false,
                resumed: false,
                boundary: 0,
                input: Vec::new(),
                began: (n.cursor, n.selection),
                reopened: None,
            });
        }
        self.depth += 1;
    }

    pub(super) fn end(&mut self, n: &Notebook) {
        if self.depth == 0 {
            return;
        }
        self.depth -= 1;
        if self.depth > 0 {
            return;
        }
        let Some(mut transaction) = self.pending.take() else {
            return;
        };
        if transaction.changes.is_empty() {
            // The action that just ended changed nothing: it is not the one
            // that produced the newest step.
            self.last = None;
            return;
        }
        transaction.after = (n.cursor, n.selection);
        self.redo.clear();
        let tail = match transaction.changes.as_slice() {
            _ if transaction.sealed => None,
            [Change::Text(splice)] => Some(Tail::Text {
                extending: splice.extending(),
            }),
            [Change::Rename { id, .. }] => Some(Tail::Rename(id.clone())),
            changes if changes.iter().all(|c| matches!(c, Change::Text(_))) => {
                Some(Tail::Text { extending: None })
            }
            _ => None,
        };
        let text = transaction
            .changes
            .iter()
            .all(|c| matches!(c, Change::Text(_)));
        let mut action = Action {
            input: std::mem::take(&mut transaction.input),
            before: transaction.began,
            after: transaction.after,
            prior: transaction.reopened.take().map(|step| *step),
        };
        if let Some(previous) = self.coalesce(&transaction, n) {
            action.prior = Some(previous);
        } else {
            self.undo.push_back(transaction);
            while self.undo.len() > LIMIT {
                self.undo.pop_front();
            }
        }
        self.last = text.then_some(action);
        self.tail = tail;
    }

    /// Fold a typed edit into the newest undo step when it continues the same
    /// word. The merged splice keeps the first splice's `before` sections, so
    /// it is only exact when the new splice touched no section the first did not.
    fn coalesce(&mut self, next: &Transaction, n: &Notebook) -> Option<Transaction> {
        if !matches!(self.tail, Some(Tail::Text { .. })) {
            return None;
        }
        let previous = self.undo.back_mut()?;
        let ([Change::Text(a)], [Change::Text(b)]) =
            (previous.changes.as_slice(), next.changes.as_slice())
        else {
            return None;
        };
        if previous.after != next.before {
            return None;
        }
        let (at, removed, inserted) = match (kind(a, previous.before), kind(b, next.before)) {
            (Kind::Insert | Kind::Replace, Kind::Insert)
                if b.at == a.at + chars(&a.inserted) && chains_typing(&a.inserted, &b.inserted) =>
            {
                (a.at, a.removed.clone(), a.inserted.clone() + &b.inserted)
            }
            (Kind::Backspace, Kind::Backspace)
                if b.at + chars(&b.removed) == a.at && chains_backspace(&a.removed, &b.removed) =>
            {
                (b.at, b.removed.clone() + &a.removed, String::new())
            }
            (Kind::Delete, Kind::Delete)
                if b.at == a.at && chains_delete(&a.removed, &b.removed) =>
            {
                (a.at, a.removed.clone() + &b.removed, String::new())
            }
            _ => return None,
        };
        let first = ids(&a.before);
        if !ids(&b.before).is_subset(&first) {
            return None;
        }
        let after = n
            .sections
            .iter()
            .filter(|s| first.contains(s.id.as_str()))
            .cloned()
            .collect();
        let merged = Splice {
            at,
            removed,
            inserted,
            before: a.before.clone(),
            after,
        };
        let prior = previous.clone();
        previous.changes = vec![Change::Text(merged)];
        previous.after = next.after;
        Some(prior)
    }

    /// The section this insertion continues retyping, if any.
    fn extension(&self, n: &Notebook, at: i32, text: &str) -> Option<String> {
        let Some(Tail::Text {
            extending: Some(id),
        }) = &self.tail
        else {
            return None;
        };
        let pending = self.pending.as_ref()?;
        let previous = self.undo.back()?;
        (pending.changes.is_empty()
            && !text.contains('\n')
            && pending.before == (at, at)
            && previous.after == pending.before
            && n.sections.iter().any(|s| &s.id == id && s.end == at))
        .then(|| id.clone())
    }

    /// Begin an action that continues the input which deleted the selection
    /// in the action before it. See `edit`.
    pub(super) fn resume(&mut self, n: &Notebook) {
        self.begin(n);
        if self.depth == 1
            && let Some(pending) = self.pending.as_mut()
        {
            pending.resumed = true;
        }
    }

    /// Whether this resumed action inserts where the newest step deleted the
    /// selection, with nothing in between, so that the two form a replacement.
    fn replacing(&self, at: i32) -> bool {
        let Some(pending) = self.pending.as_ref() else {
            return false;
        };
        pending.resumed
            && pending.changes.is_empty()
            && pending.before == (at, at)
            && matches!(self.tail, Some(Tail::Text { .. }))
            && self.undo.back().is_some_and(|step| {
                let [Change::Text(splice)] = step.changes.as_slice() else {
                    return false;
                };
                let (cursor, bound) = step.before;
                splice.at == at
                    && splice.inserted.is_empty()
                    && !splice.removed.is_empty()
                    && (cursor.min(bound), cursor.max(bound)) == (at, at + chars(&splice.removed))
                    && step.after == (at, at)
            })
    }

    /// Record a validated splice inside the current action.
    pub(super) fn edit(&mut self, n: &mut Notebook, start: i32, end: i32, text: &str) {
        debug_assert!(self.depth > 0, "edits belong to an action");
        if let Some(pending) = self.pending.as_mut() {
            pending.input.push(Input::Edit(start, end, text.to_owned()));
        }
        let mut end = end;
        // GTK types over a selection as two actions: it deletes the selection,
        // then inserts the key, or the composed text when an input method
        // commits, possibly events later. When the pane reports the insertion
        // as part of that input, reopen the deletion so that the pair below
        // makes them one replacement, as a paste over a selection already is.
        if start == end
            && !text.is_empty()
            && self.replacing(start)
            && let Some(step) = self.undo.pop_back()
            && let Some(pending) = self.pending.as_mut()
        {
            pending.before = step.before;
            pending.changes = step.changes.clone();
            pending.reopened = Some(Box::new(step));
        }
        // GTK replacement is a delete followed by an insert in one user action.
        // Treat that pair as one splice so replacing a linked section preserves
        // it, unless something interrupted the action between them.
        if start == end
            && !text.is_empty()
            && let Some(pending) = self.pending.as_mut()
            && pending.changes.len() > pending.boundary
            && let Some(Change::Text(previous)) = pending.changes.last()
            && previous.at == start
            && previous.inserted.is_empty()
            && !previous.removed.is_empty()
        {
            let Some(Change::Text(previous)) = pending.changes.pop() else {
                unreachable!()
            };
            previous.apply(n, false);
            end += chars(&previous.removed);
        }
        // A paste can arrive in pieces, split where the copied text had tags:
        // later pieces of the same action continue the replaced section too.
        let extending = if start == end {
            self.extension(n, start, text).or_else(|| {
                let pending = self
                    .pending
                    .as_ref()
                    .filter(|p| p.changes.len() > p.boundary)?;
                let Some(Change::Text(previous)) = pending.changes.last() else {
                    return None;
                };
                let id = previous.replacing()?;
                (start == previous.at + chars(&previous.inserted)
                    && n.sections.iter().any(|s| s.id == id && s.end == start))
                .then_some(id)
            })
        } else {
            None
        };
        let before = touching(&n.sections, start, end);
        let a = byte_at(&n.text, start);
        let b = byte_at(&n.text, end);
        let removed = n.text[a..b].to_owned();
        n.text.replace_range(a..b, text);
        let inserted = chars(text);
        transform(&mut n.sections, start, end, inserted);
        if let Some(id) = extending
            && let Some(section) = n.sections.iter_mut().find(|s| s.id == id)
        {
            section.end += inserted;
        }
        let touched = ids(&before);
        let after = n
            .sections
            .iter()
            .filter(|s| touched.contains(s.id.as_str()))
            .cloned()
            .collect();
        if let Some(pending) = self.pending.as_mut() {
            pending.changes.push(Change::Text(Splice {
                at: start,
                removed,
                inserted: text.into(),
                before,
                after,
            }));
        }
    }

    /// Apply a metadata change atomically: keep it if the notebook still
    /// validates, otherwise restore the previous passages and sections and
    /// record nothing. Either way the operation interrupts typing.
    pub(super) fn metadata<T>(
        &mut self,
        n: &mut Notebook,
        change: impl FnOnce(&mut Notebook) -> crate::document::Result<T>,
    ) -> crate::document::Result<T> {
        self.seal();
        let passages = n.passages.clone();
        let sections = n.sections.clone();
        let result = change(n).and_then(|result| n.validate().map(|()| result));
        if result.is_err() {
            n.passages = passages;
            n.sections = sections;
            return result;
        }
        let passages = Delta::between(passages, &n.passages, |r| &r.id);
        let sections = Delta::between(sections, &n.sections, |s| &s.id);
        if !passages.is_empty() || !sections.is_empty() {
            self.record(n, Change::Metadata { passages, sections });
        }
        result
    }

    /// Rename one saved passage. Consecutive renames of the same passage form
    /// one undo step, so typing a name is undone as a whole.
    pub(super) fn rename(&mut self, n: &mut Notebook, id: &str, label: &str) -> bool {
        let continuing =
            self.depth == 0 && matches!(&self.tail, Some(Tail::Rename(tail)) if tail == id);
        if !continuing {
            self.seal();
        }
        let Some(saved) = n.passages.iter_mut().find(|r| r.id == id) else {
            return false;
        };
        if saved.label == label {
            return true;
        }
        let before = std::mem::replace(&mut saved.label, label.into());
        if continuing
            && let Some(previous) = self.undo.back_mut()
            && let [Change::Rename { after, .. }] = previous.changes.as_mut_slice()
        {
            label.clone_into(after);
            self.redo.clear();
            return true;
        }
        self.record(
            n,
            Change::Rename {
                id: id.into(),
                before,
                after: label.into(),
            },
        );
        true
    }

    fn record(&mut self, n: &Notebook, change: Change) {
        let own = self.depth == 0;
        if own {
            self.begin(n);
        }
        if let Some(pending) = self.pending.as_mut() {
            pending.changes.push(change);
        }
        if own {
            self.end(n);
        }
    }

    /// Take back the newest action, which turned out to be input of its own,
    /// such as a paste: restore the text and sections from before it, put back
    /// the step it was folded into as that step was, and hand the action back
    /// to be replayed as a step of its own.
    pub(super) fn take_last(&mut self, n: &mut Notebook) -> Option<Action> {
        if self.depth > 0 {
            return None;
        }
        let mut action = self.last.take()?;
        let step = self.undo.pop_back()?;
        let mut edits = Vec::new();
        for change in step.changes.iter().rev() {
            change.apply(n, false, &mut edits);
        }
        if let Some(prior) = action.prior.take() {
            for change in &prior.changes {
                change.apply(n, true, &mut edits);
            }
            self.undo.push_back(prior);
        }
        self.seal();
        Some(action)
    }

    /// Undo (or redo) the newest step. Returns the buffer replacements to
    /// replay and whether saved passages or connections changed.
    pub(super) fn step(&mut self, n: &mut Notebook, forward: bool) -> Option<(Vec<Edit>, bool)> {
        while self.depth > 0 {
            self.end(n);
        }
        self.seal();
        self.last = None;
        let transaction = if forward {
            self.redo.pop()
        } else {
            self.undo.pop_back()
        }?;
        let mut edits = Vec::new();
        let changes: Box<dyn Iterator<Item = &Change>> = if forward {
            Box::new(transaction.changes.iter())
        } else {
            Box::new(transaction.changes.iter().rev())
        };
        let mut metadata = false;
        for change in changes {
            metadata |= !matches!(change, Change::Text(_));
            change.apply(n, forward, &mut edits);
        }
        (n.cursor, n.selection) = if forward {
            transaction.after
        } else {
            transaction.before
        };
        if forward {
            self.undo.push_back(transaction);
        } else {
            self.redo.push(transaction);
        }
        Some((edits, metadata))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Anchor, Locator};

    fn saved(id: &str) -> SavedPassage {
        SavedPassage {
            id: id.into(),
            label: id.into(),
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
        }
    }

    #[test]
    fn metadata_deltas_keep_order_and_reject_invalid_changes() {
        let mut n = Notebook {
            passages: ["first", "second", "third", "fourth"].map(saved).to_vec(),
            ..Notebook::default()
        };
        let before = n.clone();
        let mut history = History::default();
        history
            .metadata(&mut n, |n| {
                n.remove_passage("second");
                n.remove_passage("fourth");
                n.passages[1].label = "renamed".into();
                n.passages.push(saved("last"));
                Ok(())
            })
            .unwrap();
        let after = n.clone();
        history.step(&mut n, false).unwrap();
        assert_eq!(n, before);
        history.step(&mut n, true).unwrap();
        assert_eq!(n, after);
        let rejected = history.metadata(&mut n, |n| {
            n.passages[0].id = String::new();
            Ok(())
        });
        assert!(rejected.is_err());
        assert_eq!(n, after);
        assert!(!history.can_redo(), "a rejected change records nothing");
    }

    #[test]
    fn word_boundaries_follow_native_text_history() {
        assert!(chains_typing("hel", "l"));
        assert!(!chains_typing("hello", " "));
        assert!(chains_typing(" ", "w"));
        assert!(chains_typing("  ", " "));
        assert!(!chains_typing("word", "\n"));
        assert!(!chains_typing("a", "pasted words"));
        assert!(chains_typing("a", "ā̀"), "composed input without spaces");
        assert!(chains_backspace("orld", "w"));
        assert!(chains_backspace("world", " "));
        assert!(!chains_backspace(" world", "o"));
        assert!(chains_delete("hello", " "));
        assert!(!chains_delete("hello ", "w"));
        assert!(!chains_delete("a", "\n"));
    }
}
