//! Where the reader is in a PDF, and keeping the view there.
//!
//! The place is a point on a page. Papers only knows a scroll offset, and keeps
//! that offset in proportion when the view changes shape, which shows other
//! words. So every movement is sorted by its cause: when the layout moved, the
//! view is brought back to the place; when the reader moved, the place follows.
use super::*;

/// The least of a page that has to stay in view below a place, in pixels.
const MARGIN: f64 = 24.0;
/// Layouts to wait for the view to reach a place before leaving it as it is.
const TRIES: u8 = 3;

#[derive(Clone, Copy, Default, PartialEq)]
enum Phase {
    /// The view shows the place. Whatever scrolls it now is the reader.
    Settled,
    /// The view still has to be laid out, or to be brought to the place.
    #[default]
    Placing,
    /// The reader is scrolling. The place has followed so far.
    Scrolling,
    /// The reader turned the page or zoomed, and Papers carries that out with
    /// the next layout. Only then is it known where the view ends up.
    Following,
}

#[derive(Default)]
pub(super) struct Position {
    place: Cell<Place>,
    phase: Cell<Phase>,
    /// Frames left until the layout under way is complete.
    frames: Cell<u8>,
    tries: Cell<u8>,
    /// Set while a frame is laid out. What Papers does then is not the reader.
    laying_out: Cell<bool>,
    /// Set from a change of settings until the pages are laid out by them. A
    /// scroll offset means nothing in between.
    outdated: Cell<bool>,
    /// Set while this module moves the view itself.
    moving: Cell<bool>,
    /// The scroll offsets at which the view last came to rest.
    rest: Cell<(f64, f64)>,
    /// The keyboard caret, as last announced by Papers.
    caret: Cell<(i32, i32)>,
    /// Keyboard focus has come to the view and may be on the wrong page.
    entering: Cell<bool>,
    clock: RefCell<Option<(gtk::gdk::FrameClock, Vec<glib::SignalHandlerId>)>>,
}

impl Position {
    pub fn start_at(&self, place: Place) {
        self.place.set(place);
    }

    #[cfg(feature = "smoke")]
    pub fn is_settled(&self) -> bool {
        self.phase.get() == Phase::Settled
    }
}

impl Pdf {
    pub(super) fn wire_position(self: &Rc<Self>) {
        for adjustment in [self.scroll.vadjustment(), self.scroll.hadjustment()] {
            // GTK announces new bounds before the value that goes with them.
            adjustment.connect_changed(glib::clone!(
                #[weak(rename_to = pdf)]
                self,
                move |_| pdf.reshaped()
            ));
            adjustment.connect_value_changed(glib::clone!(
                #[weak(rename_to = pdf)]
                self,
                move |_| pdf.scrolled()
            ));
        }
        self.model.connect_page_changed(glib::clone!(
            #[weak(rename_to = pdf)]
            self,
            move |_, _, page| pdf.turned(page)
        ));
        self.model.connect_scale_notify(glib::clone!(
            #[weak(rename_to = pdf)]
            self,
            move |_| pdf.zoomed_by_reader()
        ));
        self.view.connect_map(glib::clone!(
            #[weak(rename_to = pdf)]
            self,
            move |_| {
                if pdf.position.phase.get() != Phase::Settled {
                    pdf.settle();
                }
            }
        ));
        self.view.connect_cursor_moved(glib::clone!(
            #[weak(rename_to = pdf)]
            self,
            move |_, page, offset| pdf.position.caret.set((page, offset))
        ));
        let focus = gtk::EventControllerFocus::new();
        focus.connect_enter(glib::clone!(
            #[weak(rename_to = pdf)]
            self,
            move |_| pdf.entered()
        ));
        self.view.add_controller(focus);
        self.view.connect_realize(glib::clone!(
            #[weak(rename_to = pdf)]
            self,
            move |_| pdf.watch_frames()
        ));
        self.view.connect_unrealize(glib::clone!(
            #[weak(rename_to = pdf)]
            self,
            move |_| pdf.unwatch_frames()
        ));
        self.settle();
    }

    fn watch_frames(self: &Rc<Self>) {
        self.unwatch_frames();
        let Some(clock) = self.view.frame_clock() else {
            return;
        };
        let begin = clock.connect_before_paint(glib::clone!(
            #[weak(rename_to = pdf)]
            self,
            move |_| pdf.position.laying_out.set(true)
        ));
        let laid_out = clock.connect_paint(glib::clone!(
            #[weak(rename_to = pdf)]
            self,
            move |_| {
                pdf.position.laying_out.set(false);
                pdf.position.outdated.set(false);
            }
        ));
        let end = clock.connect_after_paint(glib::clone!(
            #[weak(rename_to = pdf)]
            self,
            move |_| {
                pdf.position.laying_out.set(false);
                pdf.catch_up();
            }
        ));
        self.position
            .clock
            .replace(Some((clock, vec![begin, laid_out, end])));
    }

    fn unwatch_frames(&self) {
        if let Some((clock, handlers)) = self.position.clock.take() {
            for handler in handlers {
                clock.disconnect(handler);
            }
        }
        self.position.laying_out.set(false);
    }

    pub fn location(&self) -> Locator {
        self.position.place.get().locator()
    }

    /// Shows a place. It is the reading position from now on, also while the
    /// view cannot show it yet or can only show it lower than asked.
    pub(super) fn go(self: &Rc<Self>, place: Place) {
        self.position.place.set(place);
        self.approach();
        self.report();
    }

    /// Changes the layout and keeps the place.
    pub(super) fn keep_place(self: &Rc<Self>, change: impl FnOnce()) {
        self.position.phase.set(Phase::Placing);
        self.position.outdated.set(true);
        self.scroll_itself(change);
        self.approach();
    }

    /// The page being read. That is the one that takes up most of the view,
    /// except after turning to a page that is too short for that, or too close
    /// to the end of the document to be scrolled to.
    pub(super) fn page(&self) -> i32 {
        let place = self.position.place.get();
        let page = self.model.page();
        if place == self.top_of(place.page)
            // Papers finds out only with the next layout.
            || self.position.phase.get() == Phase::Scrolling && self.shown(page).is_none()
        {
            place.page
        } else {
            page
        }
    }

    pub fn focus(&self) {
        self.restore_caret();
        self.view.grab_focus();
    }

    /// Whether this module, and not the reader, is moving the view just now.
    pub(super) fn is_moving(&self) -> bool {
        self.position.moving.get()
    }

    /// Runs something that moves the view or the page, but is not the reader.
    pub(super) fn scroll_itself(&self, movement: impl FnOnce()) {
        self.position.moving.set(true);
        movement();
        self.position.moving.set(false);
    }

    /// Papers follows a link by itself as soon as the handler of its signal
    /// returns. That is only roughly where the link leads, so what it does until
    /// the next event is put right, and is not taken for the reader's.
    pub(super) fn let_papers_finish(self: &Rc<Self>) {
        self.position.moving.set(true);
        glib::idle_add_local_full(
            glib::Priority::HIGH,
            glib::clone!(
                #[weak(rename_to = pdf)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    pdf.position.moving.set(false);
                    pdf.approach();
                    glib::ControlFlow::Break
                }
            ),
        );
    }

    fn reshaped(self: &Rc<Self>) {
        self.passage_overlay.queue_draw();
        // Another page or scale has other bounds. That is part of getting there.
        if !self.is_moving() && self.position.phase.get() != Phase::Following {
            self.approach();
        }
    }

    fn scrolled(self: &Rc<Self>) {
        self.passage_overlay.queue_draw();
        // Papers works its offsets out anew with every layout, which changes
        // their last digits. GTK also announces an adjustment that its own
        // handler moved once more afterwards. Neither is a movement.
        if self.is_moving() || close(self.offsets(), self.position.rest.get()) {
            return;
        }
        let laying_out = self.position.laying_out.get();
        match self.position.phase.get() {
            Phase::Placing if laying_out || self.position.outdated.get() => {
                return self.show_place();
            }
            Phase::Following if laying_out => return,
            _ => {}
        }
        self.moved();
        self.position.rest.set(self.offsets());
        self.position.phase.set(Phase::Scrolling);
        // Save or Bookmark can come before the next layout, which is when
        // Papers finds out what is on screen.
        if let Some(place) = self.sample().or_else(|| self.estimate()) {
            self.position.place.set(place);
            self.report();
        }
        self.settle();
    }

    fn turned(self: &Rc<Self>, page: i32) {
        if !self.model.is_continuous() && self.model.sizing_mode() == papers::SizingMode::Free {
            // Papers keeps the bounds of the page before, as if all were of one
            // size, unless it is asked to measure again.
            self.view.queue_resize();
        }
        if self.is_moving() {
            return;
        }
        if self.position.laying_out.get() {
            // Another page takes up most of the view. Nothing need have moved.
            if self.position.phase.get() != Phase::Placing {
                self.report();
            }
            return;
        }
        // Papers announces a page before showing it, and nothing need scroll
        // afterwards. The preceding page is no longer the place.
        self.moved();
        self.position.place.set(self.top_of(page));
        self.report();
        self.position.phase.set(Phase::Following);
        self.settle();
    }

    /// The wheel with Ctrl and a pinch are Papers' own. It keeps the point under
    /// the pointer where it is, so the place is what that leaves at the top.
    fn zoomed_by_reader(self: &Rc<Self>) {
        // Any other sizing works its scale out from the size of the view.
        if self.is_moving()
            || self.position.laying_out.get()
            || self.model.sizing_mode() != papers::SizingMode::Free
        {
            return;
        }
        self.moved();
        self.emit(Event::Zoomed {
            scale: self.model.scale(),
        });
        self.position.phase.set(Phase::Following);
        self.settle();
    }

    /// Going on by Tab shows another page in Pages without announcing it.
    fn catch_up(&self) {
        if self.model.is_continuous()
            || self.position.phase.get() == Phase::Placing
            || !self.has_layout()
        {
            return;
        }
        if let Some(page) = self.page_in_view()
            && page != self.model.page()
        {
            self.model.set_page(page);
        }
    }

    /// Keyboard focus came to the view. If it came by Tab, Papers has turned to
    /// the first page, but does not say so and shows it with the next layout.
    fn entered(self: &Rc<Self>) {
        // Within a layout Papers only hands the focus from page to page.
        if self.position.laying_out.get() {
            return;
        }
        if self.has_layout() {
            self.scroll_itself(|| {
                self.find_page();
            });
        }
        self.approach();
        self.position.entering.set(true);
    }

    /// Puts the caret on the page being read, unless the reader can see it on
    /// another. Papers focuses the caret's page, and Tab goes on from there.
    fn restore_caret(&self) {
        let (mut page, mut offset) = self.position.caret.get();
        if !self.view.is_caret_navigation_enabled() || self.shown(page).is_none() {
            (page, offset) = (self.position.place.get().page, 0);
        }
        self.view
            .set_caret_cursor_position(page as u32, offset as u32);
    }

    /// Brings the view to the place, now and when the layout is complete.
    /// Doing it now, within the layout itself, paints no other place between.
    fn approach(self: &Rc<Self>) {
        self.position.phase.set(Phase::Placing);
        self.position.tries.set(TRIES);
        self.show_place();
        self.settle();
    }

    fn settle(self: &Rc<Self>) {
        // A tick precedes the layout of its frame, so wait for the second.
        if self.position.frames.replace(2) > 0 {
            return;
        }
        self.view.add_tick_callback(glib::clone!(
            #[weak(rename_to = pdf)]
            self,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move |_, _| {
                let frames = pdf.position.frames.get() - 1;
                pdf.position.frames.set(frames);
                if frames > 0 {
                    return glib::ControlFlow::Continue;
                }
                pdf.settled();
                glib::ControlFlow::Break
            }
        ));
    }

    fn settled(self: &Rc<Self>) {
        // New bounds or mapping the view will bring us back here.
        if !self.has_layout() {
            return;
        }
        match self.position.phase.get() {
            Phase::Placing => {
                let tries = self.position.tries.get();
                if tries > 0 && !self.is_placed() {
                    self.position.tries.set(tries - 1);
                    self.show_place();
                    self.settle();
                    return;
                }
                if self.position.entering.take() {
                    self.restore_caret();
                    let focus = self.view.root().and_then(|root| root.focus());
                    if focus.is_some_and(|widget| {
                        widget == self.view
                            || widget.parent().as_ref() == Some(self.view.upcast_ref())
                    }) {
                        // On a page, that is, and not in a form field on it.
                        self.view.grab_focus();
                    }
                }
            }
            Phase::Scrolling | Phase::Following => {
                if let Some(place) = self.sample() {
                    self.position.place.set(place);
                }
            }
            Phase::Settled => return,
        }
        self.position.rest.set(self.offsets());
        self.position.outdated.set(false);
        self.position.phase.set(Phase::Settled);
        self.report();
    }

    pub fn report(&self) {
        self.emit(Event::Location {
            locator: self.location(),
            label: self.position_label(),
        });
    }

    fn has_layout(&self) -> bool {
        self.view.is_mapped() && self.view.width() > 0 && self.view.height() > 0
    }

    /// Scrolls the view to the place. This can be a little off when the page is
    /// neither on screen nor far enough from the end of the document.
    fn show_place(&self) {
        if !self.has_layout() {
            return;
        }
        self.scroll_itself(|| {
            let offsets = self.wanted_offsets().unwrap_or_else(|| self.find_page());
            self.scroll_to(offsets);
        });
        self.position.rest.set(self.offsets());
    }

    /// Has Papers turn to the page of the place, and works out from there what
    /// offsets will show the place.
    fn find_page(&self) -> (f64, f64) {
        let place = self.position.place.get();
        // Papers rounds a point to pixels, except this one.
        let corner = self.top_left(place.page);
        self.view.handle_link(&document::Link::new(
            None,
            &document::LinkAction::new_dest(&document::LinkDest::new_xyz(
                place.page, corner.0, corner.1, 0.0, true, true, false,
            )),
        ));
        let (x, y) = self.offsets();
        let (right, down) = self.as_turned((place.x - corner.0, place.y - corner.1));
        let scale = self.model.scale();
        (
            x + right * scale - f64::from(self.view.width()) / 2.0,
            y + down * scale - self.depth(place),
        )
    }

    /// How far below the top of the view a place goes. The view can have become
    /// too low for where the place was before.
    fn depth(&self, place: Place) -> f64 {
        place
            .viewport_y
            .min(f64::from(self.view.height()) - MARGIN)
            .max(0.0)
    }

    fn is_placed(&self) -> bool {
        self.wanted_offsets()
            .is_some_and(|wanted| close(wanted, self.offsets()))
    }

    /// The scroll offsets that show the place, or come as near to it as the
    /// edges of the document allow. Nothing if its page is not on screen.
    fn wanted_offsets(&self) -> Option<(f64, f64)> {
        let place = self.position.place.get();
        if !self.model.is_continuous() && self.model.page() != place.page {
            return None;
        }
        let (x, y) = self.view_point(self.shown(place.page)?, (place.x, place.y));
        let offset = |adjustment: gtk::Adjustment, distance: f64| {
            (adjustment.value() + distance)
                .min(adjustment.upper() - adjustment.page_size())
                .max(adjustment.lower())
        };
        Some((
            offset(
                self.scroll.hadjustment(),
                x - f64::from(self.view.width()) / 2.0,
            ),
            offset(self.scroll.vadjustment(), y - self.depth(place)),
        ))
    }

    fn scroll_to(&self, (x, y): (f64, f64)) {
        self.scroll.hadjustment().set_value(x);
        self.scroll.vadjustment().set_value(y);
    }
}

/// Whether two scroll offsets show the same pixels.
fn close(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5
}
