//! Where pages and their points are in the view, and the other way round.
//!
//! Papers answers this for what it has laid out. Its answers are put right for
//! turned pages here, and worked out where it has none yet.
use super::*;

/// The space Papers leaves above a page.
const PAGE_GAP: f64 = 12.0;
/// Depths in the view at which to look for the page being read. A point near
/// the top represents the passage; the others are for the gaps between pages.
const DEPTHS: [f64; 5] = [24.0, 48.0, 96.0, 160.0, 0.0];
/// Where to look across the view. The middle represents the passage; the others
/// are for a page that has been moved mostly out of view.
const ACROSS: [f64; 7] = [0.5, 0.25, 0.75, 0.05, 0.95, 0.002, 0.998];

/// A point on an upright page, and where in the view it is: in the middle, and
/// this far below the top.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Place {
    pub page: i32,
    pub x: f64,
    pub y: f64,
    pub viewport_y: f64,
}

impl Place {
    pub fn locator(self) -> Locator {
        Locator {
            version: 1,
            anchor: Anchor::Pdf {
                page: self.page,
                x: self.x,
                y: self.y,
                viewport_y: self.viewport_y,
            },
        }
    }
}

/// A point of a page that is on screen, in view and in page coordinates.
/// Together with scale and rotation it locates every other point of that page.
#[derive(Clone, Copy)]
pub(super) struct Shown {
    view: (f64, f64),
    page: (f64, f64),
}

impl Pdf {
    /// A saved place, on a page this document has.
    pub(super) fn place_at(&self, locator: &Locator) -> Option<Place> {
        let Anchor::Pdf {
            page,
            x,
            y,
            viewport_y,
        } = locator.anchor
        else {
            return None;
        };
        let page = page.min(self.pages() - 1).max(0);
        let (width, height) = self.page_size(page);
        Some(Place {
            page,
            x: x.min(width),
            y: y.min(height),
            viewport_y,
        })
    }

    /// The beginning of a page, whichever way it is turned.
    pub(super) fn top_of(&self, page: i32) -> Place {
        let (x, y) = self.top_left(page);
        Place {
            page,
            x,
            y,
            viewport_y: PAGE_GAP,
        }
    }

    /// The point of a page that is at its top left as it is turned.
    pub(super) fn top_left(&self, page: i32) -> (f64, f64) {
        let (width, height) = self.page_size(page);
        match self.model.rotation() {
            90 => (0.0, height),
            180 => (width, height),
            270 => (width, 0.0),
            _ => (0.0, 0.0),
        }
    }

    pub(super) fn page_size(&self, page: i32) -> (f64, f64) {
        self.model
            .document()
            .map_or((0.0, 0.0), |document| document.page_size(page))
    }

    pub(super) fn offsets(&self) -> (f64, f64) {
        (
            self.scroll.hadjustment().value(),
            self.scroll.vadjustment().value(),
        )
    }

    /// The place on screen, or nothing when the view shows only a gap or has
    /// not been laid out since it moved.
    pub(super) fn sample(&self) -> Option<Place> {
        let (width, height) = (f64::from(self.view.width()), f64::from(self.view.height()));
        // Beside a narrow page the next one can begin far below the usual depths.
        let deeper = [height / 2.0, height - 1.0];
        let near = ACROSS
            .iter()
            .flat_map(|part| DEPTHS.map(|y| (width * part, y)));
        let far = ACROSS
            .iter()
            .flat_map(|part| deeper.map(|y| (width * part, y)));
        near.chain(far)
            .find_map(|view| {
                let (page, x, y) = self.page_point(view.0, view.1)?;
                let shown = Shown { view, page: (x, y) };
                Some(self.place_in_view(page, shown, view.1))
            })
            .filter(|place| self.model.is_continuous() || place.page == self.model.page())
    }

    /// The place at the top of the view by the way Papers arranges its pages,
    /// for when it has not done so since the view moved. The next layout will
    /// tell for certain. Nothing when only the space around pages is in view.
    pub(super) fn estimate(&self) -> Option<Place> {
        let (scale, offsets) = (self.model.scale(), self.offsets());
        let view = (f64::from(self.view.width()), f64::from(self.view.height()));
        let centered = |space: f64, length: f64| PAGE_GAP.max((space - length) / 2.0);
        let continuous = self.model.is_continuous();
        let pages = if continuous {
            0..self.pages()
        } else {
            self.model.page()..self.model.page() + 1
        };
        let (mut above, mut gaps) = (0.0, 0.0);
        for page in pages {
            let (right, down) = self.as_turned(self.page_size(page));
            let (width, height) = (right.abs() * scale, down.abs() * scale);
            gaps += PAGE_GAP;
            let left = centered(view.0, width) - offsets.0;
            let top = if continuous {
                (above * scale).round() + gaps
            } else {
                centered(view.1, height)
            } - offsets.1;
            if top >= view.1 {
                break;
            }
            if top + height > DEPTHS[0] && left < view.0 && left + width > 0.0 {
                let shown = Shown {
                    view: (left, top),
                    page: self.top_left(page),
                };
                return Some(self.place_in_view(page, shown, DEPTHS[0].max(top)));
            }
            above += down.abs();
        }
        None
    }

    /// The place on a page that is in the middle of the view at some depth, or
    /// the nearest point of the page.
    fn place_in_view(&self, page: i32, shown: Shown, depth: f64) -> Place {
        let scale = self.model.scale();
        let (right, down) = (
            f64::from(self.view.width()) / 2.0 - shown.view.0,
            depth - shown.view.1,
        );
        let (x, y) = self.as_upright((right / scale, down / scale));
        let (width, height) = self.page_size(page);
        Place {
            page,
            x: (shown.page.0 + x).min(width).max(0.0),
            y: (shown.page.1 + y).min(height).max(0.0),
            viewport_y: depth,
        }
    }

    /// The page across the middle of the view.
    pub(super) fn page_in_view(&self) -> Option<i32> {
        let (width, height) = (f64::from(self.view.width()), f64::from(self.view.height()));
        ACROSS
            .iter()
            .find_map(|part| self.page_point(width * part, height / 2.0))
            .map(|(page, ..)| page)
    }

    /// The page at a point of the view, and the point on it, upright.
    fn page_point(&self, x: f64, y: f64) -> Option<(i32, f64, f64)> {
        let found = self.view.document_point_for_view_point(x, y)?;
        let (page, point) = (found.page_index(), found.point_on_page());
        // Papers turns the point upright with the size of its current page,
        // which need not be the size of the page it found.
        let (width, height) = self.page_size(page);
        let (assumed_width, assumed_height) = self.page_size(self.model.page());
        let (right, down) = (width - assumed_width, height - assumed_height);
        let (x, y) = match self.model.rotation() {
            90 => (point.x(), point.y() + down),
            180 => (point.x() + right, point.y() + down),
            270 => (point.x() + right, point.y()),
            _ => (point.x(), point.y()),
        };
        Some((page, x, y))
    }

    /// Some point of the page that is on screen.
    pub(super) fn shown(&self, page: i32) -> Option<Shown> {
        let width = f64::from(self.view.width());
        (0..self.view.height()).step_by(24).find_map(|y| {
            ACROSS.iter().find_map(|part| {
                let view = (width * part, f64::from(y));
                self.page_point(view.0, view.1)
                    .filter(|found| found.0 == page)
                    .map(|(_, x, y)| Shown { view, page: (x, y) })
            })
        })
    }

    /// Where a point of the same page is in the view.
    pub(super) fn view_point(&self, shown: Shown, (x, y): (f64, f64)) -> (f64, f64) {
        let scale = self.model.scale();
        let (right, down) = self.as_turned((x - shown.page.0, y - shown.page.1));
        (shown.view.0 + right * scale, shown.view.1 + down * scale)
    }

    /// A distance on the upright page as it is on the turned one.
    pub(super) fn as_turned(&self, (x, y): (f64, f64)) -> (f64, f64) {
        match self.model.rotation() {
            90 => (-y, x),
            180 => (-x, -y),
            270 => (y, -x),
            _ => (x, y),
        }
    }

    /// The reverse of `as_turned`.
    fn as_upright(&self, (right, down): (f64, f64)) -> (f64, f64) {
        match self.model.rotation() {
            90 => (down, -right),
            180 => (-right, -down),
            270 => (-down, right),
            _ => (right, down),
        }
    }
}
