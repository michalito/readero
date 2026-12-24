//! The document being read, whichever way it is shown.
//!
//! This is the one place that knows there are two readers: Papers for PDF, and
//! WebKit for EPUB and Markdown. The shell asks a `Surface` and hears `Event`s.
use super::{pdf::Pdf, reflow::Reflow};
use gtk::prelude::*;
use readero::{
    document::{Locator, Result, Settings},
    passage::{Capture, Quotation},
};
use std::{pin::Pin, rc::Rc};

/// The answer of a surface, which outlives any borrow of it.
pub type Answer<T> = Pin<Box<dyn Future<Output = Result<T>>>>;

pub enum Surface {
    Pdf(Rc<Pdf>),
    Reflow(Reflow),
}

/// What a surface tells the shell.
pub enum Event {
    /// An EPUB or Markdown document can be shown. A PDF is ready on creation.
    Ready {
        title: String,
        contents: Vec<Entry>,
        position: Option<(Locator, String)>,
    },
    /// An EPUB or Markdown document cannot be shown. Only sent before `Ready`.
    Failed {
        message: String,
    },
    /// The reading position, and how to describe it.
    Location {
        locator: Locator,
        label: String,
    },
    /// The reader of a PDF moves on. What was selected or pointed out no longer
    /// counts. A web page tells by `Selection`, and clears its marks itself.
    Moved,
    /// The reader zoomed a PDF with the wheel or a pinch, and it shows.
    Zoomed {
        scale: f64,
    },
    /// The reader followed a link in the document from this place.
    Jump {
        from: Option<Locator>,
    },
    /// The reader followed a link to an address outside the document.
    External {
        href: String,
    },
    /// The reader followed a link to a neighboring Markdown document.
    Related {
        href: String,
    },
    Notice {
        message: String,
    },
    Selection {
        available: bool,
    },
    /// The reader asked to save the selected passage, or on a turned page to
    /// have it upright, so that something can be selected.
    Capture,
    /// The table of contents of a PDF, some time after opening.
    Contents(Vec<Entry>),
    Matches(Matches),
    /// Escape was pressed, and nothing in the document wanted it.
    Escape,
}

/// Something in the document to go to. Entries and matches belong to the
/// surface that listed them.
#[derive(Clone)]
pub enum Target {
    Place(Locator),
    Href(String),
    Entry(usize),
    Match(u32),
}

/// A line of the table of contents, or a match.
#[derive(Clone)]
pub struct Entry {
    pub label: String,
    pub depth: u32,
    pub target: Target,
}

/// The answer to a search, so far. Every search that is not replaced by
/// another gets a complete one.
pub struct Matches {
    pub query: String,
    pub items: Vec<Entry>,
    /// How many there are, unless counting stopped at the ones listed.
    pub total: Option<usize>,
    pub complete: bool,
}

/// A saved passage found in the document, ready for `Surface::show`.
pub struct Resolved {
    pub capture: Capture,
    /// Whether the words were found by their context, not where they were saved.
    pub recovered: bool,
    /// What a PDF needs to point them out. WebKit works from the capture.
    pub(super) regions: Option<super::pdf::Passage>,
}

impl Surface {
    pub fn focus(&self) {
        match self {
            Self::Pdf(pdf) => pdf.focus(),
            Self::Reflow(reflow) => {
                reflow.view.grab_focus();
            }
        }
    }

    pub fn apply(&self, settings: &Settings) {
        match self {
            Self::Pdf(pdf) => pdf.apply(settings),
            Self::Reflow(reflow) => reflow.apply(settings),
        }
    }

    pub fn turn(&self, next: bool) {
        match self {
            Self::Pdf(pdf) => pdf.turn(next),
            Self::Reflow(reflow) => reflow.turn(next),
        }
    }

    pub fn goto(&self, target: &Target) {
        match self {
            Self::Pdf(pdf) => pdf.goto(target),
            Self::Reflow(reflow) => reflow.goto(target),
        }
    }

    /// Searches, or ends the search when the query is empty.
    pub fn search(&self, query: &str) {
        match self {
            Self::Pdf(pdf) => pdf.search(query),
            Self::Reflow(reflow) => reflow.search(query),
        }
    }

    /// Offers Escape to the document, which may answer with `Event::Escape`.
    /// False when there is nothing in it that could want the key.
    pub fn escape(&self) -> bool {
        match self {
            Self::Pdf(_) => false,
            Self::Reflow(reflow) => {
                reflow.escape();
                true
            }
        }
    }

    /// Turns selecting with the keyboard on or off, and says which it now is.
    pub fn toggle_caret(&self) -> bool {
        match self {
            Self::Pdf(pdf) => pdf.toggle_caret(),
            Self::Reflow(reflow) => reflow.toggle_caret(),
        }
    }

    /// Whether text can be selected as the page is turned now.
    pub fn is_upright(&self) -> bool {
        match self {
            Self::Pdf(pdf) => pdf.is_upright(),
            Self::Reflow(_) => true,
        }
    }

    /// The scale one step closer to the page, or farther from it.
    pub fn zoomed(&self, closer: bool) -> Option<f64> {
        match self {
            Self::Pdf(pdf) => Some(pdf.zoomed(closer)),
            Self::Reflow(_) => None,
        }
    }

    /// The page with this label, or else with this number.
    pub fn page_named(&self, label: &str) -> Option<Target> {
        match self {
            Self::Pdf(pdf) => pdf.page_named(label),
            Self::Reflow(_) => None,
        }
    }

    /// The selected words, as a quotation of this revision of the document.
    pub fn capture(&self, revision: &str) -> Answer<Capture> {
        match self {
            Self::Pdf(pdf) => answer(pdf.capture_selection(revision)),
            Self::Reflow(reflow) => Box::pin(reflow.capture_selection()),
        }
    }

    /// Finds a saved passage. `None` if its words cannot be told for certain.
    pub fn resolve(&self, saved: &Quotation, revision: &str) -> Answer<Option<Resolved>> {
        match self {
            Self::Pdf(pdf) => answer(Ok(pdf.resolve_passage(saved, revision).ok())),
            Self::Reflow(reflow) => Box::pin(reflow.resolve_passage(saved)),
        }
    }

    /// Goes to a passage this surface has found and points it out.
    pub fn show(&self, passage: Resolved) {
        match self {
            Self::Pdf(pdf) => pdf.show_passage(passage),
            Self::Reflow(reflow) => reflow.show_passage(&passage.capture),
        }
    }

    /// The reader moves on: lets go of what was selected or pointed out.
    pub fn clear_passage(&self) {
        match self {
            Self::Pdf(pdf) => pdf.clear_passage(),
            Self::Reflow(reflow) => reflow.clear_passage(),
        }
    }

    /// The position once everything under way has settled, if that can still
    /// change what `Event::Location` said last.
    pub fn checkpoint(&self) -> Option<Answer<Option<Locator>>> {
        match self {
            Self::Pdf(_) => None,
            Self::Reflow(reflow) => Some(Box::pin(reflow.checkpoint())),
        }
    }

    /// Reports the position again.
    pub fn report(&self) {
        match self {
            Self::Pdf(pdf) => pdf.report(),
            Self::Reflow(reflow) => reflow.report(),
        }
    }

    pub fn close(&self) {
        match self {
            Self::Pdf(pdf) => pdf.close(),
            Self::Reflow(reflow) => reflow.close(),
        }
    }
}

fn answer<T: 'static>(result: Result<T>) -> Answer<T> {
    Box::pin(std::future::ready(result))
}
