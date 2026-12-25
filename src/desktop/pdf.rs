//! The PDF reader. Papers draws, selects and searches; this module turns that
//! into the few things the shell needs and keeps every Papers type to itself.
use super::surface::{Entry, Event, Matches, Resolved, Target};
use gtk::{gio, glib, prelude::*};
use papers_document::{self as document, prelude::*};
use papers_view::{self as papers, prelude::*};
use readero::document::{Anchor, Locator, Mode, Settings};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
mod geometry;
#[cfg(feature = "smoke")]
mod inspect;
mod job;
mod links;
mod loading;
mod passages;
mod position;
mod search;
use geometry::Place;
use job::Job;
pub use loading::{Document, Loading, Outcome};
pub use passages::Passage;
use position::Position;

/// How much one step of zoom enlarges the page.
const ZOOM_STEP: f64 = 1.2;

pub struct Pdf {
    view: papers::View,
    model: papers::DocumentModel,
    scroll: gtk::ScrolledWindow,
    widget: gtk::Overlay,
    position: Position,
    search: papers::SearchContext,
    searching: Cell<bool>,
    contents: RefCell<Vec<document::Link>>,
    outline: RefCell<Option<Job<papers::JobLinks>>>,
    passage_overlay: gtk::DrawingArea,
    passage_regions: RefCell<Vec<passages::Region>>,
    selection_available: Cell<bool>,
    on_event: Box<dyn Fn(Event)>,
    // AnnotationsContext borrows this context; keep it alive through view disposal.
    _undo: papers::UndoContext,
}

impl Pdf {
    pub fn new(
        document: &Document,
        settings: &Settings,
        locator: Option<&Locator>,
        on_event: impl Fn(Event) + 'static,
    ) -> Rc<Self> {
        let document = &document.0;
        // Papers 50 requires all four model/context objects before first display.
        let annotations: papers::AnnotationModel = glib::Object::new();
        let model: papers::DocumentModel = glib::Object::builder()
            .property("annotation-model", &annotations)
            .build();
        let undo = papers::UndoContext::new(&model);
        let context: papers::AnnotationsContext = glib::Object::builder()
            .property("document-model", &model)
            .property("undo-context", &undo)
            .build();
        let search = papers::SearchContext::new(&model);
        let view = papers::View::new();
        view.set_model(&model);
        view.set_annotations_context(&context);
        view.set_search_context(&search);
        // This also bounds how far Papers lets a page be enlarged.
        view.set_page_cache_size(64 * 1024 * 1024);
        view.set_allow_links_change_zoom(false);
        model.set_page_layout(papers::PageLayout::Single);
        let scroll = gtk::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .child(&view)
            .build();
        scroll.add_css_class("pdf-surface");
        let widget = gtk::Overlay::new();
        widget.set_child(Some(&scroll));
        let passage_overlay = gtk::DrawingArea::new();
        passage_overlay.add_css_class("passage-overlay");
        passage_overlay.set_can_target(false);
        widget.add_overlay(&passage_overlay);
        let pdf = Rc::new(Self {
            view,
            model,
            scroll,
            widget,
            position: Position::default(),
            search,
            searching: Cell::new(false),
            contents: RefCell::new(Vec::new()),
            outline: RefCell::new(None),
            passage_overlay,
            passage_regions: RefCell::new(Vec::new()),
            selection_available: Cell::new(false),
            on_event: Box::new(on_event),
            _undo: undo,
        });
        // Papers sets its limits of scale by the document.
        pdf.model.set_document(Some(document));
        pdf.configure(settings);
        pdf.position.start_at(
            locator
                .and_then(|locator| pdf.place_at(locator))
                .unwrap_or_else(|| pdf.top_of(0)),
        );
        pdf.wire_position();
        pdf.wire_links(document);
        pdf.wire_search();
        pdf.wire_passages();
        pdf
    }

    pub fn widget(&self) -> &gtk::Widget {
        self.widget.upcast_ref()
    }

    pub fn apply(self: &Rc<Self>, settings: &Settings) {
        self.keep_place(|| self.configure(settings));
    }

    fn configure(&self, settings: &Settings) {
        self.model.set_continuous(settings.mode == Mode::Scroll);
        self.model.set_rotation(settings.rotation);
        self.model
            .set_sizing_mode(match settings.pdf_sizing.as_str() {
                "page" => papers::SizingMode::FitPage,
                "custom" => papers::SizingMode::Free,
                _ => papers::SizingMode::FitWidth,
            });
        if settings.pdf_sizing == "custom" {
            self.model.set_scale(settings.pdf_scale);
        }
    }

    /// The scale one step closer to the page, or farther from it.
    pub fn zoomed(&self, closer: bool) -> f64 {
        self.model.scale() * if closer { ZOOM_STEP } else { ZOOM_STEP.recip() }
    }

    pub fn goto(self: &Rc<Self>, target: &Target) {
        match target {
            Target::Place(locator) => {
                if let Some(place) = self.place_at(locator) {
                    self.go(place);
                }
            }
            Target::Entry(index) => self.goto_entry(*index),
            Target::Match(index) => self.goto_match(*index),
            // Addresses are for documents that have files.
            Target::Href(_) => {}
        }
    }

    pub fn turn(self: &Rc<Self>, next: bool) {
        let page = self.page() + if next { 1 } else { -1 };
        if (0..self.pages()).contains(&page) {
            self.go(self.top_of(page));
        }
    }

    /// The page with this label, or else with this number.
    pub fn page_named(&self, label: &str) -> Option<Target> {
        let page = self.model.document()?.find_page_by_label(label.trim())?;
        Some(Target::Place(self.top_of(page).locator()))
    }

    fn pages(&self) -> i32 {
        self.model.document().map_or(0, |doc| doc.n_pages())
    }

    fn page_label(&self, page: i32) -> String {
        self.model
            .document()
            .and_then(|document| document.page_label(page))
            .map_or_else(|| (page + 1).to_string(), Into::into)
    }

    fn position_label(&self) -> String {
        format!("Page {} of {}", self.page_label(self.page()), self.pages())
    }

    /// Papers takes selections on an upright page only.
    pub fn is_upright(&self) -> bool {
        self.model.rotation() == 0
    }

    /// Turns selecting with the keyboard on or off, and says which it now is.
    pub fn toggle_caret(&self) -> bool {
        let enabled = !self.view.is_caret_navigation_enabled();
        self.view.set_caret_navigation_enabled(enabled);
        enabled
    }

    pub fn close(&self) {
        if self.search.is_active() {
            self.search.release();
        }
    }

    fn moved(&self) {
        self.clear_passage();
        self.emit(Event::Moved);
    }

    fn emit(&self, event: Event) {
        (self.on_event)(event);
    }
}
