//! The place of the notebook in the window: beside the document, or below it
//! where the window is narrow, as `window.ui` has it. In each it has the size
//! that the reader gave it.
use super::*;

/// What is left of the document, beside the notebook or above it.
const DOCUMENT_WIDTH: i32 = 320;
const DOCUMENT_HEIGHT: i32 = 200;

pub(super) struct Layout {
    area: adw::BreakpointBin,
    split: gtk::Paned,
    panel: gtk::Box,
    /// The space that was shared last, and where the handle was put. Nothing
    /// while the notebook is closed.
    shared: Cell<Option<(Space, i32)>>,
    /// The handle has come to rest there. GTK moves it by itself until then:
    /// from now on it is the reader who does.
    at_rest: Cell<bool>,
    later: Cell<bool>,
    /// The size the notebook is to have, by whether it is below the document.
    wish: Box<dyn Fn(bool) -> i32>,
    on_resize: Box<dyn Fn(bool, i32)>,
}

/// What the document and the notebook share.
#[derive(Clone, Copy, PartialEq)]
struct Space {
    extent: i32,
    /// The notebook is below the document.
    stacked: bool,
}

impl Layout {
    /// `on_resize` is told when the reader gave the notebook another size.
    pub(super) fn new(
        ui: &gtk::Builder,
        wish: impl Fn(bool) -> i32 + 'static,
        on_resize: impl Fn(bool, i32) + 'static,
    ) -> Rc<Self> {
        let layout = Rc::new(Self {
            area: find(ui, "reading_area"),
            split: find(ui, "reading_split"),
            panel: find(ui, "notebook"),
            shared: Cell::default(),
            at_rest: Cell::default(),
            later: Cell::default(),
            wish: Box::new(wish),
            on_resize: Box::new(on_resize),
        });
        let weak = Rc::downgrade(&layout);
        layout.split.connect_position_notify(move |_| {
            if let Some(layout) = weak.upgrade() {
                layout.moved(true);
            }
        });
        // What the notebook needs changes with its arrangement.
        let weak = Rc::downgrade(&layout);
        layout.area.connect_current_breakpoint_notify(move |_| {
            if let Some(layout) = weak.upgrade()
                && layout.is_open()
            {
                layout.rest_later();
            }
        });
        // The handle may be able to go back to its place.
        let weak = Rc::downgrade(&layout);
        layout.split.connect_max_position_notify(move |_| {
            if let Some(layout) = weak.upgrade() {
                layout.moved(false);
            }
        });
        layout
    }

    pub(super) fn is_open(&self) -> bool {
        self.panel.is_visible()
    }

    pub(super) fn open(self: &Rc<Self>) {
        if self.shared.get().is_none() {
            self.panel.set_visible(true);
            self.share();
        }
    }

    pub(super) fn close(&self) {
        self.shared.set(None);
        self.panel.set_visible(false);
        self.document().set_size_request(-1, -1);
        self.fit();
    }

    fn space(&self) -> Space {
        let stacked = self.split.orientation() == gtk::Orientation::Vertical;
        Space {
            extent: if stacked {
                self.split.height()
            } else {
                self.split.width()
            },
            stacked,
        }
    }

    /// Gives the notebook its share. To be called when it wishes another one.
    pub(super) fn share(self: &Rc<Self>) {
        let space = self.space();
        // Neither is ever to push the other out of sight.
        if space.stacked {
            self.document().set_size_request(-1, DOCUMENT_HEIGHT);
            self.panel.set_size_request(-1, Notebook::MIN_HEIGHT);
        } else {
            self.document().set_size_request(DOCUMENT_WIDTH, -1);
            self.panel.set_size_request(Notebook::MIN_WIDTH, -1);
        }
        self.fit();
        let position = (space.extent - (self.wish)(space.stacked)).max(0);
        self.shared.set(None);
        self.split.set_position(position);
        self.shared.set(Some((space, position)));
        self.at_rest.set(false);
        self.rest_later();
    }

    fn document(&self) -> gtk::Widget {
        self.split.start_child().expect("the document in the split")
    }

    /// Does not let the window be lower than what is to be seen in it. To be
    /// called when that has changed.
    pub(super) fn fit(&self) {
        let mut least = 320;
        if self.is_open() {
            let needs = |orientation, size| self.panel.measure(orientation, size).0;
            let width = needs(gtk::Orientation::Horizontal, -1).max(self.panel.width());
            least = least.max(needs(gtk::Orientation::Vertical, width));
            if self.space().stacked {
                // The margins of the document alone take a part of its height.
                least = (least + DOCUMENT_HEIGHT).max(540);
            }
        }
        self.area.set_height_request(least);
    }

    /// Where the handle is to be, as far as the split lets it go there.
    fn place(&self) -> Option<(Space, i32)> {
        let (space, position) = self.shared.get()?;
        let limits = (self.split.min_position(), self.split.max_position());
        Some((space, position.min(limits.1).max(limits.0)))
    }

    /// The handle was moved, or could be.
    fn moved(self: &Rc<Self>, moved: bool) {
        let Some(place) = self.place() else {
            return;
        };
        let now = (self.space(), self.split.position());
        if now == place {
            return;
        }
        if moved && self.at_rest.get() && now.0 == place.0 {
            self.shared.set(Some(now));
            (self.on_resize)(now.0.stacked, now.0.extent - now.1);
        } else {
            self.at_rest.set(false);
            self.rest_later();
        }
    }

    /// When the split has been laid out with it, sees that the handle is in its
    /// place. After a turn, for one, GTK first adds what the extent has grown by.
    fn rest_later(self: &Rc<Self>) {
        if self.later.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        let laid_out = Cell::new(false);
        self.split.add_tick_callback(move |_, _| {
            if !laid_out.replace(true) {
                return glib::ControlFlow::Continue;
            }
            if let Some(layout) = weak.upgrade() {
                layout.later.set(false);
                let place = layout.place();
                if place == Some((layout.space(), layout.split.position())) {
                    layout.at_rest.set(true);
                    layout.fit();
                } else if place.is_some() {
                    layout.share();
                }
            }
            glib::ControlFlow::Break
        });
    }
}

/// What the native checks look at.
#[cfg(feature = "smoke")]
impl Layout {
    pub(super) fn split(&self) -> &gtk::Paned {
        &self.split
    }

    pub(super) fn area(&self) -> &adw::BreakpointBin {
        &self.area
    }
}
