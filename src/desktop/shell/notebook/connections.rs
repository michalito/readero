//! Shows which notes are connected: a line below them, and a button in the
//! margin where they begin, which leads to their passages.
//!
//! Only what is on screen is marked. GTK would have to lay out the whole text to
//! mark the rest.
use super::*;
use readero::notebook::Section;

/// The button beside a line. GTK cannot take a widget off a text view again, so
/// one that is not needed is hidden until there is another line for it.
struct Source {
    button: gtk::Button,
    /// The first section of the line. Empty while the button is hidden.
    section: RefCell<String>,
    passages: Rc<RefCell<Vec<String>>>,
}

pub(super) struct Connections {
    view: gtk::TextView,
    tag: gtk::TextTag,
    /// The text that was marked last. Edits move the two.
    start: gtk::TextMark,
    end: gtk::TextMark,
    /// There are lines between the two.
    marked: Rc<Cell<bool>>,
    /// They are being drawn.
    marking: Rc<Cell<bool>>,
    /// Sections may have changed since.
    outdated: Cell<bool>,
    sources: RefCell<Vec<Source>>,
    on_open: Rc<dyn Fn(Vec<String>)>,
}

impl Connections {
    pub(super) fn new(view: &gtk::TextView, on_open: impl Fn(Vec<String>) + 'static) -> Self {
        let tag = gtk::TextTag::builder()
            .underline(gtk::pango::Underline::Single)
            .build();
        view.buffer().tag_table().add(&tag);
        Self {
            view: view.clone(),
            tag,
            start: gtk::TextMark::new(None, true),
            end: gtk::TextMark::new(None, false),
            marked: Rc::default(),
            marking: Rc::default(),
            outdated: Cell::new(true),
            sources: RefCell::default(),
            on_open: Rc::new(on_open),
        }
    }

    pub(super) fn set_outdated(&self) {
        self.outdated.set(true);
    }

    /// Marks these sections, which are the ones between the two characters.
    /// Without a view to see them in, there are none.
    pub(super) fn show(
        &self,
        (first, last): (i32, i32),
        sections: &[Section],
        describe: impl Fn(&[String]) -> String,
    ) {
        self.underline(first, last, sections);
        let mut lines: Vec<(&str, i32, Vec<String>)> = Vec::new();
        let buffer = self.view.buffer();
        for section in sections {
            let begin = buffer.iter_at_offset(section.start.max(first));
            let y = self.view.iter_location(&begin).y();
            // Sections that begin on the same line share a button.
            match lines.last_mut() {
                Some((_, line, passages)) if *line == y => {
                    for id in &section.passages {
                        if !passages.contains(id) {
                            passages.push(id.clone());
                        }
                    }
                }
                _ => lines.push((&section.id, y, section.passages.clone())),
            }
        }
        self.place(lines, describe);
    }

    fn underline(&self, first: i32, last: i32, sections: &[Section]) {
        let buffer = self.view.buffer();
        if self.start.buffer().as_ref() != Some(&buffer) {
            self.follow(&buffer);
        }
        let (start, end) = (
            buffer.iter_at_mark(&self.start),
            buffer.iter_at_mark(&self.end),
        );
        let same = (start.offset(), end.offset()) == (first, last);
        if !self.outdated.replace(false) && same {
            return;
        }
        if self.marked.replace(!sections.is_empty()) {
            buffer.remove_tag(&self.tag, &start, &end);
        }
        buffer.move_mark(&self.start, &buffer.iter_at_offset(first));
        buffer.move_mark(&self.end, &buffer.iter_at_offset(last));
        self.marking.set(true);
        for section in sections {
            buffer.apply_tag(
                &self.tag,
                &buffer.iter_at_offset(section.start.max(first)),
                &buffer.iter_at_offset(section.end.min(last)),
            );
        }
        self.marking.set(false);
    }

    /// The view has another buffer, with nothing marked in it.
    fn follow(&self, buffer: &gtk::TextBuffer) {
        for mark in [&self.start, &self.end] {
            if let Some(old) = mark.buffer() {
                old.delete_mark(mark);
            }
            buffer.add_mark(mark, &buffer.start_iter());
        }
        self.marked.set(false);
        // GTK pastes text with the line that was below it where it was copied.
        let marking = Rc::clone(&self.marking);
        buffer.connect_apply_tag(move |buffer, _, _, _| {
            if !marking.get() {
                buffer.stop_signal_emission_by_name("apply-tag");
            }
        });
        // Text that replaces all that was marked comes between the two marks.
        // To look for lines in it could take long.
        let (marked, start, end) = (
            Rc::clone(&self.marked),
            self.start.clone(),
            self.end.clone(),
        );
        buffer.connect_delete_range(move |buffer, from, to| {
            if start.buffer().as_ref() == Some(buffer)
                && *from <= buffer.iter_at_mark(&start)
                && *to >= buffer.iter_at_mark(&end)
            {
                marked.set(false);
            }
        });
    }

    /// Puts a button beside each of these lines. A section keeps its button,
    /// and with it the focus.
    fn place(&self, lines: Vec<(&str, i32, Vec<String>)>, describe: impl Fn(&[String]) -> String) {
        let mut sources = self.sources.borrow_mut();
        for source in sources.iter() {
            if !lines
                .iter()
                .any(|(section, ..)| section == &source.section.borrow().as_str())
            {
                source.section.take();
                // It may be put beside other notes, where Enter would lead
                // somewhere else.
                if source.button.has_focus() {
                    self.view.grab_focus();
                }
            }
        }
        for (section, y, passages) in lines {
            let index = sources
                .iter()
                .position(|source| *source.section.borrow() == section)
                .or_else(|| {
                    sources
                        .iter()
                        .position(|source| source.section.borrow().is_empty())
                })
                .unwrap_or_else(|| {
                    sources.push(self.source());
                    sources.len() - 1
                });
            let source = &sources[index];
            let label = describe(&passages);
            if source.button.tooltip_text().as_deref() != Some(&label) {
                source.button.set_tooltip_text(Some(&label));
                source
                    .button
                    .update_property(&[gtk::accessible::Property::Label(&label)]);
            }
            source.section.replace(section.into());
            source.passages.replace(passages);
            self.view.move_overlay(&source.button, 8, y);
            source.button.set_visible(true);
        }
        for source in sources.iter() {
            if source.section.borrow().is_empty() && source.button.is_visible() {
                source.button.set_visible(false);
                source.button.set_tooltip_text(None);
            }
        }
    }

    fn source(&self) -> Source {
        let button = icon_button("go-jump-symbolic", "");
        button.add_css_class("passage-source");
        button.set_focus_on_click(false);
        let passages = Rc::new(RefCell::new(Vec::new()));
        let (on_open, open) = (Rc::clone(&self.on_open), Rc::clone(&passages));
        button.connect_clicked(move |_| {
            let passages = open.borrow().clone();
            on_open(passages);
        });
        self.view.add_overlay(&button, 0, 0);
        Source {
            button,
            section: RefCell::default(),
            passages,
        }
    }
}
