//! What the PDF reader promises, checked on `structured.pdf`.
//!
//! Every page of that fixture has a square in a color of its own around the
//! same point. Positions are read from rendered pixels, not from the geometry
//! the reader itself uses, which would share its mistakes.
use super::*;

const MARK: (f64, f64) = (200.0, 300.0);
const PAGES: i32 = 8;
/// How far down the view the checks of a place want the square.
const DEPTH: f64 = 100.0;

/// The window as the reader sees it, with the place of the PDF view in it.
struct Picture {
    pixels: Vec<u8>,
    stride: usize,
    origin: (f64, f64),
    size: (f64, f64),
    scale: f64,
}

impl Picture {
    fn color(&self, x: f64, y: f64) -> Option<[u8; 3]> {
        if x < 0.0 || y < 0.0 || x >= self.size.0 || y >= self.size.1 {
            return None;
        }
        let (x, y) = ((self.origin.0 + x) as usize, (self.origin.1 + y) as usize);
        let at = y * self.stride + x * 4;
        self.pixels.get(at..at + 3).map(|c| [c[0], c[1], c[2]])
    }

    /// The middle of a page's square in the view.
    fn mark(&self, page: i32) -> Option<(f64, f64)> {
        let color = [200, (20 * page + 20) as u8, 60];
        let (mut x, mut y, mut count) = (0.0, 0.0, 0.0);
        for row in 0..self.size.1 as i32 {
            for column in 0..self.size.0 as i32 {
                let at = (f64::from(column), f64::from(row));
                let found = self.color(at.0, at.1)?;
                if found.iter().zip(color).all(|(a, b)| a.abs_diff(b) < 4) {
                    (x, y, count) = (x + at.0 + 0.5, y + at.1 + 0.5, count + 1.0);
                }
            }
        }
        // A sliver at the edge of the view does not show where the middle is.
        let whole = (10.0 * self.scale).powi(2);
        (count >= 1.0 && count > whole * 0.25 - 4.0).then(|| (x / count, y / count))
    }

    /// Whether words here are pointed out: the paper has some color. Letters
    /// and their edges are gray.
    fn is_tinted(&self, (x, y): (f64, f64)) -> bool {
        (-3..=3).any(|dx| {
            (-3..=3).any(|dy| {
                self.color(x + f64::from(dx), y + f64::from(dy))
                    .is_some_and(|c| c[0].abs_diff(c[1]) > 6)
            })
        })
    }
}

/// How a point of an upright page moves on screen when the page is turned.
fn turned(rotation: i32, (x, y): (f64, f64)) -> (f64, f64) {
    match rotation {
        90 => (-y, x),
        180 => (-x, -y),
        270 => (y, -x),
        _ => (x, y),
    }
}

fn mark_at(page: i32, viewport_y: f64) -> Target {
    Target::Place(Locator {
        version: 1,
        anchor: Anchor::Pdf {
            page,
            x: MARK.0,
            y: MARK.1,
            viewport_y,
        },
    })
}

thread_local! {
    static RESTLESS: Cell<u32> = const { Cell::new(0) };
}

/// Waits until the reader has taken in what was last done to it. That it does
/// is a check of its own.
async fn rest(pdf: &Pdf) {
    settle(60).await;
    for _ in 0..500 {
        if pdf.is_settled() {
            return;
        }
        settle(10).await;
    }
    RESTLESS.set(RESTLESS.get() + 1);
}

impl Shell {
    fn open_pdf(&self) -> Option<Rc<Pdf>> {
        match self.surface.borrow().as_ref() {
            Some(Surface::Pdf(pdf)) => Some(Rc::clone(pdf)),
            _ => None,
        }
    }

    fn picture(&self, pdf: &Pdf) -> Option<Picture> {
        // The picture includes the window's border, outside its own origin.
        let frame = self.window.compute_bounds(&self.window)?;
        let snapshot = gtk::Snapshot::new();
        gtk::WidgetPaintable::new(Some(&self.window)).snapshot(
            &snapshot,
            f64::from(frame.width()),
            f64::from(frame.height()),
        );
        let texture = self.window.renderer()?.render_texture(
            snapshot.to_node()?,
            Some(&gtk::graphene::Rect::new(
                0.0,
                0.0,
                frame.width(),
                frame.height(),
            )),
        );
        let mut downloader = gdk::TextureDownloader::new(&texture);
        downloader.set_format(gdk::MemoryFormat::R8g8b8a8);
        let (pixels, stride) = downloader.download_bytes();
        let origin = pdf
            .view()
            .compute_point(&self.window, &gtk::graphene::Point::zero())?;
        Some(Picture {
            pixels: pixels.to_vec(),
            stride,
            origin: (
                f64::from(origin.x() - frame.x()),
                f64::from(origin.y() - frame.y()),
            ),
            size: (
                f64::from(pdf.view().width()),
                f64::from(pdf.view().height()),
            ),
            scale: pdf.model().scale(),
        })
    }

    /// Where a page's square is, once Papers has drawn the page.
    async fn drawn_mark(&self, pdf: &Pdf, page: i32) -> Option<(f64, f64)> {
        for _ in 0..20 {
            let mark = self.picture(pdf).and_then(|picture| picture.mark(page));
            if mark.is_some() {
                return mark;
            }
            settle(50).await;
        }
        None
    }

    /// Whether the square is in the middle of the view at `DEPTH`, or as near
    /// to that as the edges of the page and the document allow.
    async fn is_placed(&self, pdf: &Pdf, page: i32) -> bool {
        let mark = self.drawn_mark(pdf, page).await;
        let near = |at: f64, wanted: f64, adjustment: gtk::Adjustment| {
            let end = adjustment.upper() - adjustment.page_size();
            (at - wanted).abs() < 2.5
                || (adjustment.value() >= end - 1.0 && at > wanted)
                || (adjustment.value() <= adjustment.lower() && at < wanted)
        };
        let middle = f64::from(pdf.view().width()) / 2.0;
        let placed = mark.is_some_and(|(x, y)| {
            near(x, middle, pdf.scroll().hadjustment())
                && near(y, DEPTH, pdf.scroll().vadjustment())
        });
        if !placed {
            let down = pdf.scroll().vadjustment();
            eprintln!(
                "PDF page {page} has its square at {mark:?}, scrolled to {} of {}",
                down.value(),
                down.upper() - down.page_size()
            );
        }
        placed
    }

    fn pdf_page(&self) -> i32 {
        match self.record_for_save().and_then(|r| r.locator) {
            Some(Locator {
                anchor: Anchor::Pdf { page, .. },
                ..
            }) => page,
            _ => -1,
        }
    }

    /// Whether a point of a page is in the view, by the page's square. The square
    /// may be out of view, so it is looked for from there.
    async fn is_in_view(self: &Rc<Self>, pdf: &Pdf, page: i32, (x, y): (f64, f64)) -> bool {
        let scale = pdf.model().scale();
        let (right, down) = turned(pdf.model().rotation(), (x - MARK.0, y - MARK.1));
        let (right, down) = (right * scale, down * scale);
        let place = self.record_for_save().and_then(|r| r.locator);
        let mark = match self.picture(pdf).and_then(|picture| picture.mark(page)) {
            Some(mark) => Some(mark),
            None => {
                let (across, along) = (pdf.scroll().hadjustment(), pdf.scroll().vadjustment());
                let before = (across.value(), along.value());
                across.set_value(before.0 - right);
                along.set_value(before.1 - down);
                rest(pdf).await;
                let moved = (across.value() - before.0, along.value() - before.1);
                let mark = self.drawn_mark(pdf, page).await;
                self.goto(Target::Place(place.expect("place in a PDF")), false);
                rest(pdf).await;
                mark.map(|mark| (mark.0 + moved.0, mark.1 + moved.1))
            }
        };
        let (width, height) = (
            f64::from(pdf.view().width()),
            f64::from(pdf.view().height()),
        );
        mark.map(|(x, y)| (x + right, y + down))
            .is_some_and(|(x, y)| x > 0.0 && x < width && y > 0.0 && y < height)
    }

    async fn find_text(self: &Rc<Self>, query: &str) {
        self.run("find");
        self.sidebar.entry().set_text(query);
        settle(900).await;
    }

    pub(super) async fn check_pdf(self: &Rc<Self>, directory: &std::path::Path) -> Value {
        let mut checks = json!({});
        let Some(pdf) = self.open_pdf() else {
            return json!({"pdf_is_open": false});
        };
        settle(400).await;
        // The first thing the reader may do in a new document is press Tab.
        self.goto(mark_at(5, 24.0), false);
        settle(200).await;
        self.button("sidebar_button").grab_focus();
        let entered = pdf.view().child_focus(gtk::DirectionType::TabForward);
        settle(300).await;
        checks["tab_enters_the_page_being_read"] = json!(
            entered
                && self.pdf_page() == 5
                && self
                    .drawn_mark(&pdf, 5)
                    .await
                    .is_some_and(|(_, y)| (y - 24.0).abs() < 2.5)
        );
        let mut add = |name: &str, part: Value| {
            eprintln!("PDF checked {name}");
            checks
                .as_object_mut()
                .expect("PDF checks")
                .extend(part.as_object().expect("PDF checks").clone());
        };
        add("focus", self.check_pdf_focus(&pdf).await);
        add("navigation", self.check_pdf_navigation(&pdf).await);
        add("turning", self.check_pdf_turning(&pdf).await);
        add("haste", self.check_pdf_haste(&pdf).await);
        add("search", self.check_pdf_search(&pdf).await);
        add("places", self.check_pdf_places(&pdf).await);
        add("passages", self.check_pdf_passages(&pdf).await);
        add("opening", self.check_pdf_opening(directory).await);
        add(
            "rest",
            json!({"reader_always_comes_to_rest": RESTLESS.get() == 0}),
        );
        checks
    }

    async fn check_pdf_focus(self: &Rc<Self>, pdf: &Rc<Pdf>) -> Value {
        let mut checks = json!({});
        for mode in [Mode::Scroll, Mode::Pages] {
            self.change_settings(|settings| {
                settings.mode = mode;
                settings.pdf_sizing = "page".into();
            });
            self.goto(mark_at(4, 24.0), false);
            rest(pdf).await;
            self.button("sidebar_button").grab_focus();
            pdf.view().child_focus(gtk::DirectionType::TabForward);
            rest(pdf).await;
            // Within the document it goes from page to page.
            let mut pages = vec![self.pdf_page()];
            for _ in 0..2 {
                pdf.view().child_focus(gtk::DirectionType::TabForward);
                rest(pdf).await;
                pages.push(self.pdf_page());
            }
            checks[format!("tab_goes_from_page_to_page_{mode:?}")] = json!(
                pages == [4, 5, 6]
                    && (mode == Mode::Scroll || pdf.model().page() == 6)
                    && self.drawn_mark(pdf, 6).await.is_some()
            );
            // Right after scrolling, before that has been laid out.
            self.change_settings(|settings| settings.pdf_sizing = "width".into());
            self.goto(mark_at(5, 24.0), false);
            rest(pdf).await;
            self.button("sidebar_button").grab_focus();
            let down = pdf.scroll().vadjustment();
            down.set_value(down.value() + 20.0);
            pdf.view().child_focus(gtk::DirectionType::TabForward);
            rest(pdf).await;
            checks[format!("tab_after_scrolling_keeps_the_page_{mode:?}")] =
                json!(self.pdf_page() == 5 && self.drawn_mark(pdf, 5).await.is_some());
        }
        self.change_settings(|settings| settings.mode = Mode::Scroll);
        self.button("sidebar_button").grab_focus();
        rest(pdf).await;
        checks
    }

    /// Turning goes one page at a time to where that page begins on screen.
    async fn check_pdf_turning(self: &Rc<Self>, pdf: &Rc<Pdf>) -> Value {
        let mut checks = json!({});
        for mode in [Mode::Scroll, Mode::Pages] {
            for (rotation, scale) in [(0, 0.0), (90, 0.0), (180, 0.0), (270, 0.0), (0, 0.25)] {
                self.change_settings(|settings| {
                    settings.mode = mode;
                    settings.rotation = rotation;
                    settings.pdf_sizing = if scale > 0.0 { "custom" } else { "width" }.into();
                    settings.pdf_scale = scale;
                });
                let first = pdf.page_named("i").expect("first page label");
                self.goto(first, false);
                rest(pdf).await;
                let mut right = true;
                let forwards = (1..PAGES).map(|page| (true, page));
                let backwards = (0..PAGES - 1).rev().map(|page| (false, page));
                for (next, page) in forwards.chain(backwards) {
                    self.turn(next);
                    let at_once = self.pdf_page();
                    settle(120).await;
                    rest(pdf).await;
                    let (width, height) = pdf.model().document().expect("PDF").page_size(page);
                    let corner = match rotation {
                        90 => (0.0, height),
                        180 => (width, height),
                        270 => (width, 0.0),
                        _ => (0.0, 0.0),
                    };
                    let (_, down) = turned(rotation, (MARK.0 - corner.0, MARK.1 - corner.1));
                    let wanted = 12.0 + down * pdf.model().scale();
                    let down = pdf.scroll().vadjustment();
                    let at_end = down.value() >= down.upper() - down.page_size() - 1.0;
                    let shown = match self.drawn_mark(pdf, page).await {
                        Some((_, y)) => (y - wanted).abs() < 2.5 || at_end && y > wanted,
                        None => wanted > f64::from(pdf.view().height()) - 8.0,
                    };
                    if at_once != page || self.pdf_page() != page || !shown {
                        right = false;
                        eprintln!(
                            "PDF turn {mode:?} {rotation} {scale} to {page}: {at_once}, {}, {:?}, wanted {wanted}",
                            self.pdf_page(),
                            self.drawn_mark(pdf, page).await
                        );
                        break;
                    }
                }
                let name = if scale > 0.0 {
                    "small".into()
                } else {
                    rotation.to_string()
                };
                checks[format!("turning_visits_every_page_{mode:?}_{name}")] = json!(right);
            }
        }
        self.change_settings(|settings| {
            settings.mode = Mode::Scroll;
            settings.rotation = 0;
            settings.pdf_sizing = "width".into();
        });
        rest(pdf).await;
        checks
    }

    /// What the reader does counts, also when the layout is just changing.
    async fn check_pdf_haste(self: &Rc<Self>, pdf: &Rc<Pdf>) -> Value {
        let mut checks = json!({});
        let (width, height) = self.window.default_size();
        let down = pdf.scroll().vadjustment();
        // Resizing right after scrolling.
        let mut kept = true;
        for (page, change) in [(4, 210), (5, 0), (3, 210), (6, 0)] {
            self.goto(mark_at(page, 170.0), false);
            rest(pdf).await;
            down.set_value(down.value() + 70.0);
            self.window.set_default_size(width - change, height);
            rest(pdf).await;
            let mark = self.drawn_mark(pdf, page).await;
            let right = self.pdf_page() == page && mark.is_some_and(|(_, y)| y > 80.0 && y < 125.0);
            if !right {
                kept = false;
                eprintln!(
                    "PDF resized to page {} with {mark:?} from {page}",
                    self.pdf_page()
                );
            }
        }
        self.window.set_default_size(width, height);
        checks["resizing_after_scrolling_keeps_the_page"] = json!(kept);
        // Changing the settings right after a long way with the scrollbar.
        self.change_settings(|settings| {
            settings.pdf_sizing = "custom".into();
            settings.pdf_scale = 2.5;
        });
        self.goto(mark_at(0, 24.0), false);
        rest(pdf).await;
        down.set_value(down.upper() * 0.7);
        let at_once = self.pdf_page();
        rest(pdf).await;
        let reached = self.pdf_page();
        self.goto(mark_at(0, 24.0), false);
        rest(pdf).await;
        down.set_value(down.upper() * 0.7);
        self.change_settings(|settings| settings.mode = Mode::Pages);
        rest(pdf).await;
        checks["scrollbar_is_followed_at_once"] = json!(
            reached > 3
                && at_once == reached
                && self.pdf_page() == reached
                && pdf.model().page() == reached
        );
        // Next, right after a long way with the scrollbar.
        self.change_settings(|settings| settings.mode = Mode::Scroll);
        self.goto(mark_at(0, 24.0), false);
        rest(pdf).await;
        down.set_value(down.upper() * 0.6);
        let page = self.pdf_page();
        let label = self.label("position_label").text();
        self.turn(true);
        checks["next_after_the_scrollbar_goes_on_from_there"] = json!(
            page > 2
                && self.pdf_page() == page + 1
                && label.starts_with(&format!("Page {} ", page - 1))
        );
        rest(pdf).await;
        // Beside a narrow page there is only the space around the pages.
        self.goto(mark_at(2, 24.0), false);
        rest(pdf).await;
        let readable = self.record_for_save().and_then(|r| r.locator);
        let across = pdf.scroll().hadjustment();
        across.set_value(across.upper());
        down.set_value(down.value() + 60.0);
        rest(pdf).await;
        down.set_value(down.value() + 60.0);
        rest(pdf).await;
        checks["space_around_pages_is_not_a_place"] = json!(
            pdf.visible_location().is_none()
                && self.record_for_save().and_then(|r| r.locator) == readable
        );
        self.change_settings(|settings| settings.mode = Mode::Pages);
        rest(pdf).await;
        // Turning the page with the keyboard while the view is being resized.
        self.goto(mark_at(4, 24.0), false);
        rest(pdf).await;
        self.window.set_default_size(width - 100, height);
        settle(22).await;
        pdf.view().next_page();
        rest(pdf).await;
        checks["page_turn_while_resizing_counts"] =
            json!(self.pdf_page() == 5 && pdf.model().page() == 5);
        self.window.set_default_size(width, height);
        // Dragging the scrollbar right after going somewhere.
        self.change_settings(|settings| settings.mode = Mode::Scroll);
        rest(pdf).await;
        self.goto(mark_at(2, 24.0), false);
        let from = down.value();
        down.set_value(from + 180.0);
        rest(pdf).await;
        checks["scrolling_right_after_a_jump_counts"] =
            json!((down.value() - from - 180.0).abs() < 1.0);
        // The wheel with Ctrl, or a pinch.
        pdf.view().zoom_in();
        rest(pdf).await;
        let settings = self.record_for_save().map(|record| record.settings);
        let scale = pdf.model().scale();
        self.change_settings(|settings| settings.mode = Mode::Pages);
        rest(pdf).await;
        checks["zoom_with_the_wheel_is_kept"] = json!(
            (scale - 3.0).abs() < 0.01
                && settings.is_some_and(|settings| (settings.pdf_scale - scale).abs() < 0.001)
                && (pdf.model().scale() - scale).abs() < 0.001
        );
        self.change_settings(|settings| {
            settings.mode = Mode::Scroll;
            settings.pdf_scale = 2.5;
        });
        self.goto(mark_at(2, 24.0), false);
        rest(pdf).await;
        across.set_value(1018.0);
        rest(pdf).await;
        let before = self.record_for_save().and_then(|r| r.locator);
        down.set_value(down.value() + 250.0);
        rest(pdf).await;
        let after = self.record_for_save().and_then(|r| r.locator);
        checks["panning_aside_still_tracks_the_page"] = json!(matches!(
            (before.map(|l| l.anchor), after.map(|l| l.anchor)),
            (Some(Anchor::Pdf { page: a, y: from, .. }), Some(Anchor::Pdf { page: b, y: to, .. }))
                if a == 2 && b == 2 && (to - from - 100.0).abs() < 2.0
        ));
        self.change_settings(|settings| settings.pdf_sizing = "width".into());
        rest(pdf).await;
        checks
    }

    async fn check_pdf_navigation(self: &Rc<Self>, pdf: &Rc<Pdf>) -> Value {
        let mut checks = json!({});
        let contents: Vec<_> = self
            .sidebar
            .contents()
            .iter()
            .map(|item| (item.label.clone(), item.depth))
            .collect();
        checks["contents_show_titles"] = json!(
            contents
                == [
                    ("Preface".to_owned(), 0),
                    ("Part one".to_owned(), 0),
                    ("Chapter one".to_owned(), 1)
                ]
        );
        self.goto(mark_at(0, 24.0), false);
        settle(200).await;
        checks["position_names_the_page_label"] =
            json!(self.label("position_label").text() == "Page i of 8");

        // Links of the first page, from the top: a place, an address, two
        // named actions. Chosen through the signals Papers sends for a click.
        let links = [
            papers_document::LinkAction::new_dest(&papers_document::LinkDest::new_xyz(
                4, 0.0, 342.0, 0.0, true, true, false,
            )),
            papers_document::LinkAction::new_named("NextPage"),
            papers_document::LinkAction::new_named("LastPage"),
            papers_document::LinkAction::new_dest(&papers_document::LinkDest::new_named("missing")),
        ];
        for mode in [Mode::Scroll, Mode::Pages] {
            self.change_settings(|settings| settings.mode = mode);
            settle(300).await;
            let mut reached = Vec::new();
            for link in &links {
                self.goto(mark_at(0, 24.0), false);
                settle(200).await;
                self.history.take();
                pdf.view()
                    .handle_link(&papers_document::Link::new(Some("A link"), link));
                let at_once = self.pdf_page();
                settle(300).await;
                reached.push((
                    at_once,
                    self.pdf_page(),
                    pdf.model().page(),
                    self.history_lengths().0,
                ));
            }
            checks[format!("links_lead_to_pages_{mode:?}")] =
                json!(reached == [(4, 4, 4, 1), (1, 1, 1, 1), (7, 7, 7, 1), (0, 0, 0, 0)]);
        }
        // A link to a place that is on screen already.
        self.change_settings(|settings| {
            settings.mode = Mode::Scroll;
            settings.pdf_sizing = "custom".into();
            settings.pdf_scale = 0.25;
        });
        self.goto(mark_at(0, 24.0), false);
        rest(pdf).await;
        let near = papers_document::LinkDest::new_xyz(1, 40.0, 300.0, 0.0, true, true, false);
        pdf.view().handle_link(&papers_document::Link::new(
            Some("A link"),
            &papers_document::LinkAction::new_dest(&near),
        ));
        rest(pdf).await;
        checks["link_to_what_is_in_view_is_exact"] = json!(matches!(
            self.record_for_save().and_then(|r| r.locator).map(|l| l.anchor),
            Some(Anchor::Pdf { page: 1, x, y, .. }) if x == 40.0 && y == 300.0
        ));
        self.change_settings(|settings| settings.pdf_sizing = "width".into());
        rest(pdf).await;
        let entry = self.object::<gtk::Entry>("page_entry");
        self.goto(mark_at(2, 24.0), false);
        settle(200).await;
        self.history.take();
        entry.set_text("no such page");
        entry.emit_activate();
        checks["unknown_page_is_reported"] = json!(
            self.history_lengths().0 == 0 && self.pdf_page() == 2 && entry.has_css_class("error")
        );
        entry.set_text("3");
        entry.emit_activate();
        checks["page_label_is_followed"] = json!(
            self.pdf_page() == 4 && self.history_lengths().0 == 1 && !entry.has_css_class("error")
        );
        settle(200).await;

        // Zooming in and out again returns to the same size.
        let before = pdf.model().scale();
        let mut scales = Vec::new();
        for closer in [true, true, false, false] {
            let scale = pdf.zoomed(closer);
            self.change_settings(|settings| {
                settings.pdf_sizing = "custom".into();
                settings.pdf_scale = scale;
            });
            settle(150).await;
            scales.push(pdf.model().scale() / before);
        }
        checks["zoom_steps_are_even"] = json!(
            scales
                .iter()
                .zip([1.2, 1.44, 1.2, 1.0])
                .all(|(scale, expected): (&f64, f64)| (scale - expected).abs() < 0.01)
        );
        self.change_settings(|settings| {
            settings.pdf_sizing = "width".into();
            settings.mode = Mode::Scroll;
        });
        self.history.take();
        settle(300).await;
        checks
    }

    async fn check_pdf_search(self: &Rc<Self>, pdf: &Rc<Pdf>) -> Value {
        let mut checks = json!({});
        self.goto(mark_at(0, 24.0), false);
        settle(200).await;
        let history = self.history.take();
        self.goto(mark_at(3, 24.0), true);
        settle(200).await;
        self.step_history(false);
        settle(300).await;
        self.find_text("cartography").await;
        checks["searching_is_not_a_jump"] = json!(self.history_lengths() == (0, 1));
        checks["match_has_page_label_and_words"] =
            json!(matches!(self.sidebar.lines().as_slice(), [row]
                if row.starts_with("Page 4 · A cartography of quiet reading.")));
        checks["one_match_is_counted"] = json!(self.sidebar.status() == "1 match");
        self.sidebar.show(List::Contents);
        settle(100).await;
        self.sidebar.show(List::Search);
        settle(300).await;
        checks["matches_return_with_their_list"] = json!(self.sidebar.lines().len() == 1);
        // Contents that arrive late belong to their own list.
        self.sidebar.set_contents(self.sidebar.contents());
        checks["late_contents_leave_matches"] = json!(self.sidebar.lines().len() == 1);

        // The line at the foot of the fifth page.
        let line = (50.0, 75.0 + 28.0 * 22.0 - 4.0);
        for mode in [Mode::Scroll, Mode::Pages] {
            self.change_settings(|settings| settings.mode = mode);
            self.goto(mark_at(0, 24.0), false);
            self.find_text("Line 5.28").await;
            let mut shown = Vec::new();
            for _ in 0..2 {
                self.sidebar.activate(0);
                settle(400).await;
                shown.push(self.is_in_view(pdf, 4, line).await);
                // Away from it, and then the same match again.
                self.goto(mark_at(0, 24.0), false);
                settle(200).await;
            }
            // The match is the place now, and stays in view.
            self.sidebar.activate(0);
            let at_once = self.pdf_page();
            let other = if mode == Mode::Scroll {
                Mode::Pages
            } else {
                Mode::Scroll
            };
            self.change_settings(|settings| settings.mode = other);
            settle(300).await;
            checks[format!("match_survives_change_from_{mode:?}")] =
                json!(at_once == 4 && self.is_in_view(pdf, 4, line).await);
            // From a view that shows the whole page to one that does not.
            self.change_settings(|settings| {
                settings.mode = mode;
                settings.pdf_sizing = "page".into();
            });
            rest(pdf).await;
            self.sidebar.activate(0);
            rest(pdf).await;
            let mut kept = true;
            for (sizing, scale) in [("width", 1.0), ("custom", 3.0)] {
                self.change_settings(|settings| {
                    settings.pdf_sizing = sizing.into();
                    settings.pdf_scale = scale;
                });
                rest(pdf).await;
                kept &= self.is_in_view(pdf, 4, line).await;
            }
            checks[format!("match_survives_zooming_{mode:?}")] = json!(kept);
            // Going through the matches faster than they can be shown.
            self.change_settings(|settings| {
                settings.mode = mode;
                settings.pdf_sizing = "custom".into();
                settings.pdf_scale = 2.0;
            });
            self.goto(mark_at(0, 24.0), false);
            self.find_text("Line 5.").await;
            self.sidebar.activate(0);
            self.sidebar.activate(27);
            settle(400).await;
            checks[format!("last_match_chosen_wins_{mode:?}")] =
                json!(self.is_in_view(pdf, 4, line).await);
            self.change_settings(|settings| settings.pdf_sizing = "width".into());
            checks[format!("match_is_shown_{mode:?}")] = json!(shown[0]);
            checks[format!("same_match_is_shown_again_{mode:?}")] = json!(shown[1]);
        }
        // Where a match is on its page, enlarged so that a guess would miss.
        self.change_settings(|settings| {
            settings.mode = Mode::Scroll;
            settings.pdf_sizing = "custom".into();
            settings.pdf_scale = 3.0;
        });
        let mut exact = true;
        for (query, row, matches, lines) in [
            ("target", 0, 2, 1.0),
            ("target", 1, 2, 20.0),
            ("care-", 0, 1, 2.0),
            ("with careful", 0, 1, 2.0),
        ] {
            self.find_text(query).await;
            let found = self.sidebar.lines().len();
            self.sidebar.activate(row);
            rest(pdf).await;
            let at = (70.0, 75.0 + lines * 22.0 - 4.0);
            let right = found == matches
                && self.is_in_view(pdf, 6, at).await
                && matches!(self.record_for_save().and_then(|r| r.locator).map(|l| l.anchor),
                    Some(Anchor::Pdf { page: 6, y, .. }) if (y - at.1).abs() < 8.0);
            if !right {
                exact = false;
                eprintln!(
                    "PDF match {row} of {found} for {query}: {:?}",
                    self.record_for_save().and_then(|r| r.locator)
                );
            }
        }
        checks["matches_are_shown_where_they_are"] = json!(exact);
        self.change_settings(|settings| settings.pdf_sizing = "width".into());
        // On turned pages of several sizes, which each have their own bounds.
        let mut reached = true;
        for rotation in [90, 180, 270] {
            self.change_settings(|settings| {
                settings.mode = Mode::Pages;
                settings.rotation = rotation;
                settings.pdf_sizing = "custom".into();
                settings.pdf_scale = 3.0;
            });
            self.find_text("Structured reading").await;
            for page in [7, 0, 5, 2] {
                self.sidebar.activate(page);
                rest(pdf).await;
                reached &= self.is_in_view(pdf, page, (60.0, 71.0)).await;
            }
        }
        checks["matches_are_reached_on_turned_pages"] = json!(reached);
        self.change_settings(|settings| {
            settings.mode = Mode::Scroll;
            settings.rotation = 0;
            settings.pdf_sizing = "width".into();
        });
        // Matches of other words cannot be chosen while the entry waits.
        self.sidebar.entry().set_text("Structured reading!");
        checks["old_matches_go_with_their_words"] = json!(self.sidebar.lines().is_empty());
        settle(500).await;
        // Next goes on from the match that was clicked.
        self.find_text("Keep").await;
        self.sidebar.activate(40);
        self.run("next-match");
        let next = self.record_for_save().and_then(|r| r.locator);
        self.sidebar.activate(41);
        checks["next_match_follows_the_chosen_one"] =
            json!(next.is_some() && next == self.record_for_save().and_then(|r| r.locator));
        self.find_text("zebra").await;
        checks["no_match_is_said"] = json!(self.sidebar.status().starts_with("No matches."));
        // Leaving the list before the entry has passed on what was typed.
        self.sidebar.entry().set_text("Line 5.");
        self.sidebar.show(List::Contents);
        settle(500).await;
        checks["late_typing_leaves_contents"] =
            json!(self.sidebar.lines() == ["Preface", "Part one", "Chapter one"]);
        self.sidebar.show(List::Search);
        settle(400).await;
        checks["typed_words_are_searched_on_return"] = json!(self.sidebar.lines().len() == 29);
        // The window handles the key before the entry does.
        self.escape();
        settle(300).await;
        self.run("find");
        settle(300).await;
        checks["search_starts_anew_after_escape"] = json!(
            self.sidebar.entry().text().is_empty()
                && self.sidebar.lines().is_empty()
                && self.sidebar.status() == "Search the whole document."
        );
        self.sidebar.entry().set_text("");
        settle(300).await;
        checks["empty_search_asks_for_words"] =
            json!(self.sidebar.status() == "Search the whole document.");
        self.show_sidebar(false);
        self.change_settings(|settings| settings.mode = Mode::Scroll);
        self.history.replace(history);
        settle(300).await;
        checks
    }

    /// A place stays where the reader put it, whatever happens to the layout.
    async fn check_pdf_places(self: &Rc<Self>, pdf: &Rc<Pdf>) -> Value {
        let mut checks = json!({});
        let (width, height) = self.window.default_size();
        for mode in [Mode::Scroll, Mode::Pages] {
            for rotation in [0, 90, 180, 270] {
                self.change_settings(|settings| {
                    settings.mode = mode;
                    settings.rotation = rotation;
                });
                let (mut shown, mut resized, mut returned) = (true, true, true);
                for page in 0..PAGES {
                    self.goto(mark_at(page, DEPTH), false);
                    let asked = self.record_for_save().and_then(|r| r.locator);
                    rest(pdf).await;
                    shown &= self.is_placed(pdf, page).await;
                    for narrower in [220, 110, 0] {
                        self.window
                            .set_default_size(width - narrower, height - narrower / 2);
                        settle(120).await;
                        rest(pdf).await;
                        resized &= self.is_placed(pdf, page).await
                            && self.record_for_save().and_then(|r| r.locator) == asked;
                    }
                    // The reader scrolls a little. The new place is what is on
                    // screen, and going back to it changes nothing.
                    let down = pdf.scroll().vadjustment();
                    let (resting, end) = (down.value(), down.upper() - down.page_size());
                    let way = if resting > end / 2.0 { -40.0 } else { 40.0 };
                    down.set_value(resting + way);
                    rest(pdf).await;
                    let value = down.value();
                    returned &= end < 80.0 || (value - resting).abs() > 39.0;
                    let place = self.record_for_save().and_then(|r| r.locator);
                    self.goto(mark_at((page + 3) % PAGES, 24.0), false);
                    rest(pdf).await;
                    self.goto(Target::Place(place.expect("place in a PDF")), false);
                    rest(pdf).await;
                    if (down.value() - value).abs() >= 1.0 {
                        returned = false;
                        eprintln!(
                            "PDF return {mode:?} {rotation} page {page}: {value} became {}",
                            down.value()
                        );
                    }
                }
                checks[format!("place_is_shown_{mode:?}_{rotation}")] = json!(shown);
                checks[format!("place_survives_resizing_{mode:?}_{rotation}")] = json!(resized);
                checks[format!("scrolled_place_is_restored_{mode:?}_{rotation}")] = json!(returned);
            }
        }
        // Papers works out its scroll offset again in every layout, and rounds.
        let mut kept = true;
        for page in 0..PAGES {
            self.goto(mark_at(page, DEPTH), false);
            let asked = self.record_for_save().and_then(|r| r.locator);
            for _ in 0..8 {
                settle(25).await;
                pdf.view().queue_allocate();
            }
            settle(80).await;
            kept &= self.record_for_save().and_then(|r| r.locator) == asked;
        }
        checks["layouts_alone_move_nothing"] = json!(kept);
        // No other place is painted while the window changes shape.
        self.change_settings(|settings| {
            settings.mode = Mode::Scroll;
            settings.rotation = 0;
        });
        self.goto(mark_at(5, DEPTH), false);
        rest(pdf).await;
        let depths = Rc::new(RefCell::new(Vec::new()));
        let watch = pdf.view().add_tick_callback({
            let (shell, pdf, depths) = (Rc::clone(self), Rc::clone(pdf), Rc::clone(&depths));
            move |_, _| {
                // Ticks see the frame that was painted last. The page itself is
                // missing from some, until Papers has drawn it at its new size.
                let mark = shell.picture(&pdf).and_then(|picture| picture.mark(5));
                depths.borrow_mut().extend(mark.map(|(_, y)| y));
                glib::ControlFlow::Continue
            }
        });
        for step in (0..200).step_by(10).chain((0..200).step_by(10).rev()) {
            self.window.set_default_size(width - step, height);
            settle(30).await;
        }
        rest(pdf).await;
        watch.remove();
        let depths = depths.take();
        let astray = depths.iter().filter(|y| (*y - DEPTH).abs() >= 2.5).count();
        checks["resizing_paints_no_other_place"] = json!(depths.len() > 4 && astray == 0);
        eprintln!(
            "PDF resizing painted {astray} of {} frames astray",
            depths.len()
        );
        checks
    }

    async fn check_pdf_passages(self: &Rc<Self>, pdf: &Rc<Pdf>) -> Value {
        let mut checks = json!({});
        self.change_settings(|settings| settings.mode = Mode::Pages);
        self.goto(mark_at(2, 24.0), false);
        rest(pdf).await;
        pdf.view().select_all();
        rest(pdf).await;
        let capture = pdf.capture_selection("structured");
        checks["separate_accents_are_captured"] = json!(capture.as_ref().is_ok_and(|capture| {
            capture
                .quotation
                .quote
                .contains("The cafe\u{301} is re\u{301}sume\u{301}.")
        }));
        let Ok(capture) = capture else {
            return checks;
        };
        checks["captured_words_verify"] = json!(
            pdf.resolve_passage(&capture.quotation, "structured")
                .is_ok_and(|found| !found.recovered && found.capture.quotation == capture.quotation)
        );
        // Point out every line of every page, then look at the first lines.
        for rotation in [0, 90, 180, 270] {
            self.change_settings(|settings| {
                settings.mode = Mode::Scroll;
                settings.rotation = rotation;
            });
            rest(pdf).await;
            pdf.show_passage(
                pdf.resolve_passage(&capture.quotation, "structured")
                    .expect("captured words"),
            );
            rest(pdf).await;
            // The words of the first page begin 24 pixels down, whichever side
            // of them is up: the heading, the left ends of the lines, the last
            // line, or their right ends.
            let first = match rotation {
                180 => (MARK.0, 716.0),
                270 => (257.0, MARK.1),
                _ => (40.0, 66.0),
            };
            let (_, way) = turned(rotation, (first.0 - MARK.0, first.1 - MARK.1));
            let mark = self.drawn_mark(pdf, 0).await;
            let begins = mark.map(|(_, y)| y + way * pdf.model().scale());
            checks[format!("passage_begins_in_view_{rotation}")] =
                json!(begins.is_some_and(|y| (y - 24.0).abs() < 20.0));
            let mut tinted = true;
            for page in 0..PAGES {
                let found = pdf
                    .resolve_passage(&capture.quotation, "structured")
                    .expect("captured words");
                pdf.show_passage(found);
                pdf.goto(&Target::Place(match mark_at(page, 200.0) {
                    Target::Place(locator) => locator,
                    _ => unreachable!("a mark is a place"),
                }));
                rest(pdf).await;
                let mark = self.drawn_mark(pdf, page).await;
                let (Some(mark), Some(picture)) = (mark, self.picture(pdf)) else {
                    tinted = false;
                    continue;
                };
                // The start of the sixth line, and the paper after its end.
                let scale = pdf.model().scale();
                let at = |x: f64, y: f64| {
                    let (dx, dy) = turned(rotation, (x - MARK.0, y - MARK.1));
                    (mark.0 + dx * scale, mark.1 + dy * scale)
                };
                let words = at(60.0, 75.0 + 5.0 * 22.0 - 4.0);
                let paper = at(290.0, 75.0 + 5.0 * 22.0 - 4.0);
                tinted &= picture.is_tinted(words)
                    && picture.color(paper.0, paper.1) == Some([255, 255, 255]);
            }
            checks[format!("passage_is_marked_on_its_words_{rotation}")] = json!(tinted);
        }
        self.cancel_passage_navigation();
        self.change_settings(|settings| settings.rotation = 0);
        rest(pdf).await;
        checks
    }

    /// Papers drops what it was given to call on the thread that ran a job. What
    /// belongs to the window has to be gone from it by then.
    async fn check_abandoned_openings(&self, path: &std::path::Path) -> bool {
        use std::sync::{Arc, Mutex};
        use std::thread::{ThreadId, current};
        struct Witness(Arc<Mutex<Vec<ThreadId>>>);
        impl Drop for Witness {
            fn drop(&mut self) {
                self.0.lock().expect("witness").push(current().id());
            }
        }
        let ends = Arc::new(Mutex::new(Vec::new()));
        for attempt in 0..60 {
            let witness = Witness(Arc::clone(&ends));
            let loading = crate::desktop::pdf::Loading::start(path, move |_| {
                let _ = &witness;
            });
            settle(attempt % 12).await;
            drop(loading);
        }
        settle(1500).await;
        let ends = ends.lock().expect("witnesses");
        ends.len() == 60 && ends.iter().all(|end| *end == current().id())
    }

    /// The saved place is shown however slowly the window gets to draw.
    async fn check_pdf_opening(self: &Rc<Self>, directory: &std::path::Path) -> Value {
        let mut checks = json!({});
        let path = self
            .current
            .borrow()
            .as_ref()
            .expect("open PDF")
            .path
            .clone();
        checks["abandoned_openings_end_on_this_thread"] =
            json!(self.check_abandoned_openings(&path).await);
        for (stall, page) in [(0, 5), (120, 6), (400, 3)] {
            self.goto(mark_at(page, DEPTH), false);
            settle(200).await;
            let saved = self.record_for_save().and_then(|r| r.locator);
            self.home();
            settle(300).await;
            self.open(path.clone());
            for _ in 0..2000 {
                if self.is_ready() {
                    break;
                }
                settle(1).await;
            }
            // Nothing is drawn meanwhile, and every timer runs out.
            std::thread::sleep(Duration::from_millis(stall));
            settle(500).await;
            let pdf = self.open_pdf().expect("reopened PDF");
            checks[format!("place_is_shown_after_a_stall_of_{stall}")] = json!(
                self.record_for_save().and_then(|r| r.locator) == saved
                    && self.is_placed(&pdf, page).await
            );
        }
        // A document that was never open has a place as soon as it is ready.
        let unread = directory.join("unread.pdf");
        std::fs::copy(&path, &unread).expect("copy of the fixture");
        self.open(unread);
        for _ in 0..5000 {
            if self.is_ready() && !self.is_opening() {
                break;
            }
            settle(1).await;
        }
        checks["new_document_has_a_place_at_once"] = json!(self.pdf_page() == 0);
        // What arrives while another document is prepared over this one.
        let pdf = self.open_pdf().expect("unread PDF");
        rest(&pdf).await;
        settle(400).await;
        let contents = self.sidebar.contents();
        self.sidebar.set_contents(Vec::new());
        self.find_text("Line 5.").await;
        let other = directory.join("other.md");
        std::fs::write(&other, "# Another document").expect("document");
        crate::desktop::reflow::delay_next_start(4000);
        self.open(other);
        let mapped = self.wait_candidate().await;
        self.surface_event(self.generation(), Event::Contents(contents));
        self.find_text("cartography").await;
        self.cancel_open();
        checks["lists_arrive_during_a_cancelled_opening"] =
            json!(mapped && self.sidebar.contents().len() == 3 && self.sidebar.lines().len() == 1);
        // Given up for a file that cannot be opened either.
        crate::desktop::reflow::delay_next_start(4000);
        self.open(directory.join("other.md"));
        let mapped = self.wait_candidate().await && !self.offers("next-match");
        self.open(directory.join("other.txt"));
        settle(400).await;
        checks["matches_can_be_used_after_a_superseded_opening"] = json!(
            mapped
                && !self.is_opening()
                && self.sidebar.lines().len() == 1
                && self.offers("next-match")
        );
        // Given up for closing the window, which then stays open.
        let database = rusqlite::Connection::open(directory.join("state/reading.sqlite3"))
            .expect("test database");
        database
            .execute_batch(
                "CREATE TRIGGER reject_close BEFORE INSERT ON documents
                BEGIN SELECT RAISE(FAIL, 'fixture rejects close save'); END;",
            )
            .expect("reject the save");
        crate::desktop::reflow::delay_next_start(4000);
        self.open(directory.join("other.md"));
        let mapped = self.wait_candidate().await;
        self.sidebar.entry().set_text("Line 5.");
        self.close();
        let mut kept_open = false;
        for _ in 0..100 {
            settle(50).await;
            if let Some(dialog) = self
                .window
                .visible_dialog()
                .and_downcast::<adw::AlertDialog>()
            {
                database
                    .execute_batch("DROP TRIGGER reject_close")
                    .expect("allow saves again");
                kept_open = click_button(&dialog, "Keep open");
                break;
            }
        }
        settle(400).await;
        checks["matches_arrive_during_a_failed_close"] =
            json!(mapped && kept_open && self.sidebar.lines().len() == 29);
        self.escape();
        self.open(path.clone());
        self.wait_ready().await;
        // A large sheet can fit the window at less than a quarter of its size.
        self.change_settings(|settings| {
            settings.pdf_sizing = "custom".into();
            settings.pdf_scale = 0.15;
        });
        settle(200).await;
        self.home();
        settle(300).await;
        self.open(path);
        self.wait_ready().await;
        settle(400).await;
        checks["small_zoom_is_restored"] = json!(
            self.open_pdf()
                .is_some_and(|pdf| (pdf.model().scale() - 0.15).abs() < 0.001)
        );
        self.change_settings(|settings| settings.pdf_sizing = "width".into());
        settle(300).await;
        self.snapshot(&directory.join("pdf-reopened.png")).await;
        checks
    }
}
