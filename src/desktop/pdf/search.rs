//! Searching the document. Papers finds and marks the matches.
use super::*;

const MAX_LISTED: u32 = 500;

impl Pdf {
    pub(super) fn wire_search(self: &Rc<Self>) {
        // The argument is the first matching page, not a number of matches.
        self.search.connect_finished(glib::clone!(
            #[weak(rename_to = pdf)]
            self,
            move |_, _| {
                pdf.searching.set(false);
                pdf.report_matches();
            }
        ));
    }

    /// Searches for the query, or ends the search when it is empty. An empty
    /// term and an inactive search go together, so Papers never holds matches
    /// for something that is no longer asked.
    pub fn search(&self, query: &str) {
        if query.is_empty() {
            if self.search.is_active() {
                self.search.release();
            }
            self.searching.set(false);
            self.search.set_search_term("");
            return;
        }
        if !self.search.is_active() {
            self.search.activate();
        }
        if self.search.search_term().as_deref() != Some(query) {
            self.searching.set(true);
            self.search.set_search_term(query);
        } else if !self.searching.get() {
            // Papers ignores a term it already has.
            self.report_matches();
        }
    }

    fn report_matches(&self) {
        let Some(found) = self.search.result_model() else {
            return;
        };
        let items = (0..found.n_items().min(MAX_LISTED))
            .filter_map(|index| {
                let result = found.item(index).and_downcast::<papers::SearchResult>()?;
                let words = result.markup().map(|markup| excerpt(&markup));
                Some(Entry {
                    label: format!(
                        "Page {} · {}",
                        self.page_label(result.page() as i32),
                        words.unwrap_or_default()
                    ),
                    depth: 0,
                    target: Target::Match(index),
                })
            })
            .collect();
        self.emit(Event::Matches(Matches {
            query: self
                .search
                .search_term()
                .map(String::from)
                .unwrap_or_default(),
            items,
            total: Some(found.n_items() as usize),
            complete: true,
        }));
    }

    pub(super) fn goto_match(self: &Rc<Self>, index: u32) {
        let Some(found) = self.search.result_model() else {
            return;
        };
        let Some(result) = found.item(index).and_downcast::<papers::SearchResult>() else {
            return;
        };
        let place = self.place_of_match(&result);
        // Papers marks the selected match. It also scrolls to it when that is
        // announced, but only just far enough, and in Pages not always.
        self.scroll_itself(|| found.set_selected(index));
        self.go(place);
    }

    /// Papers tells the page of a match, but not where on it. So the page is
    /// searched again, which finds the same matches in the same order.
    fn place_of_match(&self, result: &papers::SearchResult) -> Place {
        let page = result.page() as i32;
        let point = || {
            let document = self.model.document()?;
            let lines = document
                .dynamic_cast_ref::<document::DocumentFind>()?
                .find_text(
                    &document.page(page)?,
                    &self.search.search_term()?,
                    self.search.options(),
                );
            // One that runs on over lines has a rectangle on each.
            let mut goes_on = false;
            let mut matches = lines
                .iter()
                .filter(|line| !std::mem::replace(&mut goes_on, line.next_line()));
            let first = matches.nth(result.index() as usize)?;
            Some((
                (first.x1() + first.x2()) / 2.0,
                (first.y1() + first.y2()) / 2.0,
            ))
        };
        point().map_or_else(
            || self.top_of(page),
            |(x, y)| Place {
                page,
                x,
                y,
                // Neither at the edge nor in the middle, to show what led to it.
                viewport_y: f64::from(self.view.height()) / 3.0,
            },
        )
    }
}

/// The match and a few words after it, from the markup Papers makes of them.
fn excerpt(markup: &str) -> String {
    const LONGEST: usize = 64;
    let Ok((_, text, _)) = gtk::pango::parse_markup(markup, '\0') else {
        return String::new();
    };
    let text = text.trim();
    let Some((cut, _)) = text.char_indices().nth(LONGEST) else {
        return text.into();
    };
    let words = text[..cut].rsplit_once(char::is_whitespace);
    format!("{}…", words.map_or(&text[..cut], |(words, _)| words))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excerpts_are_plain_and_end_at_a_word() {
        assert_eq!(
            excerpt("é &amp; <span weight=\"bold\">word</span> after "),
            "é & word after"
        );
        assert_eq!(excerpt("<broken"), "");
        let long = excerpt(&"λέξη ".repeat(20));
        assert!(
            long.ends_with("λέξη…") && long.chars().count() <= 65,
            "{long}"
        );
        assert_eq!(excerpt(&"x".repeat(100)).chars().count(), 65);
    }
}
