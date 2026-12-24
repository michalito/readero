//! Selected passages: capturing one, finding it again and pointing it out.
use super::*;
use readero::{
    document::{Error, Result},
    passage::{
        Capture, MAX_PDF_PAGES, MAX_QUOTE_BYTES, PdfFragment, Quotation, Target as Source,
        unique_match,
    },
};

use std::cell::OnceCell;

/// Rectangles around words of one page, in upright page coordinates.
pub(super) struct Region {
    page: i32,
    lines: Vec<[f64; 4]>,
}

/// Where the words of a resolved passage are.
pub struct Passage {
    place: Place,
    regions: Vec<Region>,
}

fn failure() -> Error {
    Error::Invalid(
        "The saved words could not be identified confidently. This passage needs relinking.".into(),
    )
}

/// One page's words and where they are.
struct PageText {
    index: i32,
    page: document::Page,
    document: document::Document,
    text: String,
    layout: OnceCell<Option<Vec<document::Rectangle>>>,
}

/// Words Papers selects on a page.
struct Selected {
    points: document::Rectangle,
    style: document::SelectionStyle,
    quote: String,
    region: gtk::cairo::Region,
}

impl PageText {
    fn open(document: &document::Document, index: i32) -> Result<Self> {
        if !(0..document.n_pages()).contains(&index) {
            return Err(failure());
        }
        let page = document.page(index).ok_or_else(failure)?;
        let text = document
            .dynamic_cast_ref::<document::DocumentText>()
            .and_then(|source| source.text(&page))
            .map(String::from)
            .unwrap_or_default();
        Ok(Self {
            index,
            page,
            document: document.clone(),
            text,
            layout: OnceCell::new(),
        })
    }

    /// One rectangle for every character of the text.
    fn layout(&self) -> Option<&[document::Rectangle]> {
        self.layout
            .get_or_init(|| {
                self.document
                    .dynamic_cast_ref::<document::DocumentText>()?
                    .text_layout(&self.page)
            })
            .as_deref()
    }

    fn select(
        &self,
        mut points: document::Rectangle,
        style: document::SelectionStyle,
    ) -> Option<Selected> {
        let selector = self.document.dynamic_cast_ref::<document::Selection>()?;
        let quote = selector.selected_text(&self.page, style, &mut points)?;
        let context =
            document::RenderContext::new(&self.page, 0, 1.0, document::RenderAnnotsFlags::empty());
        let region = selector.selection_region(&context, style, &mut points)?;
        Some(Selected {
            points,
            style,
            quote: quote.into(),
            region,
        })
    }

    /// The words of a saved fragment, if they are still where it says.
    fn verify(&self, saved: &PdfFragment) -> Option<Selected> {
        let [x1, y1, x2, y2] = saved.points;
        let (width, height) = self.document.page_size(self.index);
        if x1.max(x2) > width || y1.max(y2) > height {
            return None;
        }
        let selected = self.select(
            document::Rectangle::from_coordinates(x1, y1, x2, y2),
            style(saved.style),
        )?;
        let (prefix, suffix) = self.context(&selected);
        (selected.quote == saved.quote
            && prefix.ends_with(&saved.prefix)
            && suffix.starts_with(&saved.suffix))
        .then_some(selected)
    }

    /// The words of a saved fragment elsewhere on its page, if nothing else
    /// could be meant.
    fn find(&self, saved: &PdfFragment) -> Option<Selected> {
        let offset = unique_match(&self.text, &saved.quote, &saved.prefix, &saved.suffix)?;
        let start = self.text[..offset].chars().count();
        let end = start + saved.quote.chars().count();
        let (first, last) = (self.layout()?.get(start)?, self.layout()?.get(end - 1)?);
        self.select(
            document::Rectangle::from_coordinates(
                first.x1(),
                (first.y1() + first.y2()) / 2.0,
                last.x2(),
                (last.y1() + last.y2()) / 2.0,
            ),
            document::SelectionStyle::Glyph,
        )
        .filter(|selected| selected.quote == saved.quote)
    }

    fn context(&self, selected: &Selected) -> (String, String) {
        context(&self.text, &selected.quote, &selected.region, || {
            self.layout()
        })
    }

    fn fragment(&self, selected: Selected) -> PdfFragment {
        let (prefix, suffix) = self.context(&selected);
        let points = &selected.points;
        PdfFragment {
            page: self.index,
            points: [points.x1(), points.y1(), points.x2(), points.y2()],
            style: match selected.style {
                document::SelectionStyle::Word => 1,
                document::SelectionStyle::Line => 2,
                _ => 0,
            },
            quote: selected.quote,
            prefix,
            suffix,
        }
    }
}

fn style(value: i32) -> document::SelectionStyle {
    match value {
        1 => document::SelectionStyle::Word,
        2 => document::SelectionStyle::Line,
        _ => document::SelectionStyle::Glyph,
    }
}

impl Region {
    fn new(page: i32, selected: &Selected) -> Self {
        let region = &selected.region;
        Self {
            page,
            lines: (0..region.num_rectangles())
                .map(|index| {
                    let line = region.rectangle(index);
                    [
                        f64::from(line.x()),
                        f64::from(line.y()),
                        f64::from(line.x() + line.width()),
                        f64::from(line.y() + line.height()),
                    ]
                })
                .collect(),
        }
    }

    /// Where to read from to see these words, on a page turned by `rotation`.
    /// The ends of the selection would not do: a selection made upwards starts
    /// at its last line, and a rotated page has another corner on top.
    fn place(&self, rotation: i32) -> Option<Place> {
        let bounds = self.lines.iter().copied().reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        })?;
        let (x, y) = match rotation {
            90 => (bounds[0], bounds[3]),
            180 => (bounds[2], bounds[3]),
            270 => (bounds[2], bounds[1]),
            _ => (bounds[0], bounds[1]),
        };
        Some(Place {
            page: self.page,
            x: x.max(0.0),
            y: y.max(0.0),
            viewport_y: 24.0,
        })
    }
}

/// The words of fragments in page order, unchanged, so that they can be verified
/// one page at a time. Papers' own text of a selection is normalized, which
/// changes accents written separately, and runs one page into the next.
fn join(fragments: &[PdfFragment]) -> String {
    let mut quote = String::new();
    for fragment in fragments {
        if !quote.is_empty() && !quote.ends_with(char::is_whitespace) {
            quote.push('\n');
        }
        quote.push_str(&fragment.quote);
    }
    quote
}

fn capture(
    quote: String,
    fragments: Vec<PdfFragment>,
    regions: &[Region],
    revision: &str,
) -> Result<Capture> {
    let capture = Capture {
        locator: regions
            .first()
            .and_then(|region| region.place(0))
            .ok_or_else(failure)?
            .locator(),
        quotation: Quotation {
            quote,
            revision: revision.into(),
            target: Source::Pdf { fragments },
        },
    };
    capture.quotation.validate(&capture.locator)?;
    Ok(capture)
}

/// Up to 128 characters on either side of the quote. A quote that occurs more
/// than once is told apart by the glyphs that are selected.
fn context<'a>(
    text: &str,
    quote: &str,
    selected: &gtk::cairo::Region,
    layout: impl FnOnce() -> Option<&'a [document::Rectangle]>,
) -> (String, String) {
    let offset = unique_match(text, quote, "", "").or_else(|| {
        let layout = layout()?;
        let mut found = None;
        let mut offset = 0;
        let mut character_offset = 0;
        let quote_characters = quote.chars().count();
        while let Some(relative) = text[offset..].find(quote) {
            let start = offset + relative;
            // Each skipped span is counted once, including for overlapping
            // matches and multibyte text on pages with repeated quotations.
            character_offset += text[offset..start].chars().count();
            let glyphs = layout.get(character_offset..character_offset + quote_characters)?;
            let inside = |r: &document::Rectangle| {
                selected.contains_point(
                    ((r.x1() + r.x2()) / 2.0) as i32,
                    ((r.y1() + r.y2()) / 2.0) as i32,
                )
            };
            let mut visible = glyphs.iter().filter(|r| r.x2() > r.x1() && r.y2() > r.y1());
            if let Some(first) = visible.next()
                && inside(first)
                && visible.next_back().is_none_or(inside)
            {
                if found.is_some() {
                    return None;
                }
                found = Some(start);
            }
            offset = start + text[start..].chars().next()?.len_utf8();
            character_offset += 1;
        }
        found
    });
    offset.map_or_else(
        || (String::new(), String::new()),
        |start| {
            let prefix: String = text[..start]
                .chars()
                .rev()
                .take(128)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let suffix = text[start + quote.len()..].chars().take(128).collect();
            (prefix, suffix)
        },
    )
}

impl Pdf {
    pub fn capture_selection(&self, revision: &str) -> Result<Capture> {
        if !self.is_upright() {
            return Err(Error::Invalid(
                "Rotate the PDF upright before selecting text.".into(),
            ));
        }
        let selections = self.view.selections();
        if selections.is_empty() {
            return Err(Error::Invalid(
                "Select text in the document first. Scanned pages may have no selectable text."
                    .into(),
            ));
        }
        if selections.len() > MAX_PDF_PAGES {
            return Err(Error::Invalid(
                "Select a shorter passage (at most 32 PDF pages).".into(),
            ));
        }
        let document = self.model.document().ok_or_else(failure)?;
        let (mut fragments, mut regions) = (Vec::new(), Vec::new());
        let mut bytes = 0;
        for selection in selections {
            let page = PageText::open(&document, selection.page())?;
            let selected = page
                .select(selection.rect(), selection.style())
                .ok_or_else(failure)?;
            if selected.quote.trim().is_empty() {
                continue;
            }
            bytes += selected.quote.len();
            if bytes > MAX_QUOTE_BYTES {
                return Err(Error::Invalid(
                    "Select a shorter passage (at most 64 KiB of text).".into(),
                ));
            }
            regions.push(Region::new(page.index, &selected));
            fragments.push(page.fragment(selected));
        }
        fragments.sort_by_key(|fragment| fragment.page);
        regions.sort_by_key(|region| region.page);
        capture(join(&fragments), fragments, &regions, revision)
    }

    /// Finds a saved passage on the pages it was saved from. The words are
    /// taken from the document again, never from what was saved.
    pub fn resolve_passage(&self, saved: &Quotation, revision: &str) -> Result<Resolved> {
        let Source::Pdf { fragments } = &saved.target else {
            return Err(failure());
        };
        let document = self.model.document().ok_or_else(failure)?;
        let (mut found, mut regions) = (Vec::new(), Vec::new());
        let mut recovered = false;
        for fragment in fragments {
            let page = PageText::open(&document, fragment.page)?;
            let selected = match page.verify(fragment) {
                Some(selected) => selected,
                None => {
                    recovered = true;
                    page.find(fragment).ok_or_else(failure)?
                }
            };
            regions.push(Region::new(page.index, &selected));
            found.push(page.fragment(selected));
        }
        Ok(Resolved {
            // The saved words stay as they are, also where pages were joined in
            // another way. Only the reader replaces a quotation.
            capture: capture(saved.quote.clone(), found, &regions, revision)?,
            recovered,
            regions: Some(Passage {
                place: regions
                    .first()
                    .and_then(|region| region.place(self.model.rotation()))
                    .ok_or_else(failure)?,
                regions,
            }),
        })
    }

    pub fn show_passage(self: &Rc<Self>, resolved: Resolved) {
        if let Some(passage) = resolved.regions {
            self.passage_regions.replace(passage.regions);
            self.passage_overlay.queue_draw();
            self.go(passage.place);
        }
    }

    /// Lets go of what was selected or pointed out.
    pub fn clear_passage(&self) {
        self.selection_available.set(false);
        if !self.passage_regions.take().is_empty() {
            self.passage_overlay.queue_draw();
        }
    }

    pub(super) fn wire_passages(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.passage_overlay
            .set_draw_func(move |area, context, _, _| {
                if let Some(pdf) = weak.upgrade() {
                    pdf.draw_passage(&area.color(), context);
                }
            });
        self.view.connect_selection_changed(glib::clone!(
            #[weak(rename_to = pdf)]
            self,
            move |view| {
                pdf.clear_passage();
                pdf.selection_available.set(view.has_selection());
                pdf.emit(Event::Selection {
                    available: view.has_selection(),
                });
            }
        ));
        // The wheel and the keyboard say that the reader moves on before
        // anything scrolls, which can be a frame later or, at the end of the
        // document, never. Papers' keyboard actions send no wheel events.
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
        wheel.connect_scroll(glib::clone!(
            #[weak(rename_to = pdf)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, _, _| {
                pdf.moved();
                glib::Propagation::Proceed
            }
        ));
        self.view.add_controller(wheel);
        self.view.connect_scroll(glib::clone!(
            #[weak(rename_to = pdf)]
            self,
            #[upgrade_or]
            false,
            move |_, _, _| {
                pdf.moved();
                false
            }
        ));
        let weak = Rc::downgrade(self);
        self.view.connect_local("popup", false, move |values| {
            let at = |index: usize| {
                values
                    .get(index)
                    .and_then(|value| value.get::<f64>().ok())
                    .unwrap_or(24.0) as i32
            };
            if let Some(pdf) = weak.upgrade() {
                pdf.show_menu(at(2), at(3));
            }
            None
        });
    }

    fn draw_passage(&self, color: &gtk::gdk::RGBA, context: &gtk::cairo::Context) {
        context.set_source_rgba(
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
            0.3,
        );
        for region in self.passage_regions.borrow().iter() {
            let Some(shown) = self.shown(region.page) else {
                continue;
            };
            for line in &region.lines {
                let (x1, y1) = self.view_point(shown, (line[0], line[1]));
                let (x2, y2) = self.view_point(shown, (line[2], line[3]));
                context.rectangle(x1.min(x2), y1.min(y2), (x2 - x1).abs(), (y2 - y1).abs());
            }
        }
        // A failure stays with the drawing context, which GTK reports.
        let _ = context.fill();
    }

    fn show_menu(self: &Rc<Self>, x: i32, y: i32) {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let popover = gtk::Popover::builder().child(&column).build();
        let item = |label: &str, enabled: bool, action: fn(&Pdf)| {
            let button = gtk::Button::builder()
                .label(label)
                .sensitive(enabled)
                .build();
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = pdf)]
                self,
                #[weak]
                popover,
                move |_| {
                    action(&pdf);
                    popover.popdown();
                }
            ));
            column.append(&button);
        };
        let selected = self.view.has_selection();
        if self.is_upright() {
            item(
                "Save selected passage",
                selected && self.selection_available.get(),
                |pdf| pdf.emit(Event::Capture),
            );
        } else {
            item("Rotate upright to select", true, |pdf| {
                pdf.emit(Event::Capture)
            });
        }
        item("Copy selected text", selected, |pdf| pdf.view.copy());
        popover.set_parent(&self.view);
        popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x, y, 1, 1)));
        popover.connect_closed(|popover| popover.unparent());
        popover.popup();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyphs(text: &str) -> Vec<document::Rectangle> {
        text.chars()
            .enumerate()
            .map(|(i, _)| {
                document::Rectangle::from_coordinates(
                    i as f64 * 2.0,
                    0.0,
                    i as f64 * 2.0 + 2.0,
                    2.0,
                )
            })
            .collect()
    }

    #[test]
    fn dense_repeated_unicode_context_uses_character_layout_offsets() {
        let text = format!("{}éz", "éx".repeat(50_000));
        let layout = glyphs(&text);
        let selected =
            gtk::cairo::Region::create_rectangle(&gtk::cairo::RectangleInt::new(200_000, 0, 2, 2));
        assert_eq!(
            context(&text, "é", &selected, || Some(&layout)),
            ("éx".repeat(64), "z".into())
        );
    }

    #[test]
    fn overlapping_unicode_context_uses_selected_glyphs_without_guessing() {
        let text = "αααα";
        let layout = glyphs(text);
        let selected =
            gtk::cairo::Region::create_rectangle(&gtk::cairo::RectangleInt::new(4, 0, 4, 2));
        assert_eq!(
            context(text, "αα", &selected, || Some(&layout)),
            ("αα".into(), String::new())
        );
        let ambiguous =
            gtk::cairo::Region::create_rectangle(&gtk::cairo::RectangleInt::new(0, 0, 8, 2));
        assert_eq!(
            context(text, "αα", &ambiguous, || Some(&layout)),
            (String::new(), String::new())
        );
    }

    fn fragment(page: i32, quote: &str) -> PdfFragment {
        PdfFragment {
            page,
            points: [0.0, 0.0, 10.0, 10.0],
            style: 0,
            quote: quote.into(),
            prefix: String::new(),
            suffix: String::new(),
        }
    }

    #[test]
    fn pages_are_joined_by_a_line_break_unless_they_end_in_space() {
        assert_eq!(join(&[fragment(0, "one")]), "one");
        assert_eq!(
            join(&[
                fragment(0, "one"),
                fragment(1, "two "),
                fragment(2, "three")
            ]),
            "one\ntwo three"
        );
    }

    #[test]
    fn a_saved_quotation_keeps_its_own_words_at_the_size_limit() {
        // Saved before pages were joined by a line break, and exactly full.
        let half = "x".repeat(MAX_QUOTE_BYTES / 2);
        let fragments = vec![fragment(0, &half), fragment(1, &half)];
        let regions = [Region {
            page: 0,
            lines: vec![[1.0, 2.0, 9.0, 8.0]],
        }];
        let saved = format!("{half}{half}");
        let found = capture(saved.clone(), fragments, &regions, "").expect("valid quotation");
        assert_eq!(found.quotation.quote, saved);
        assert_eq!(
            found.locator,
            Place {
                page: 0,
                x: 1.0,
                y: 2.0,
                viewport_y: 24.0
            }
            .locator()
        );
    }
}
