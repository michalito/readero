//! What the native checks may look at, and ordinary builds may not.
use super::*;

impl Pdf {
    pub fn view(&self) -> &papers::View {
        &self.view
    }

    pub fn model(&self) -> &papers::DocumentModel {
        &self.model
    }

    pub fn scroll(&self) -> &gtk::ScrolledWindow {
        &self.scroll
    }

    /// The place on screen, measured again. `location` is what is remembered.
    pub fn visible_location(&self) -> Option<Locator> {
        self.sample().map(Place::locator)
    }

    /// Whether the view shows what was asked of it, and the reader is still.
    pub fn is_settled(&self) -> bool {
        self.position.is_settled()
    }

    pub fn passage_highlighted(&self) -> bool {
        !self.passage_regions.borrow().is_empty()
    }
}
