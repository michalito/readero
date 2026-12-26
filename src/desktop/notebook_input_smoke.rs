//! Writes in the notebook with real keys and the mouse. What GTK makes of them
//! decides which undo steps there are, and what stays connected.
use super::*;

const NOTES: &str = "old\n\nnext";

/// Whether a button with this beginning of a name can be seen.
fn has_button(widget: &impl IsA<gtk::Widget>, name: &str) -> bool {
    let widget = widget.as_ref();
    let named = widget
        .tooltip_text()
        .is_some_and(|text| text.starts_with(name));
    if named && widget.is_mapped() && widget.is::<gtk::Button>() {
        return true;
    }
    let children = std::iter::successors(widget.first_child(), |child| child.next_sibling());
    children.into_iter().any(|child| has_button(&child, name))
}

impl Shell {
    /// The notes, and the ones that are connected.
    fn notes(&self) -> (String, Vec<String>) {
        let draft = self.notebook.draft();
        let notebook = draft.as_deref().expect("open notebook");
        let connected = |section: &readero::notebook::Section| {
            let length = (section.end - section.start) as usize;
            let text = notebook.text.chars().skip(section.start as usize);
            text.take(length).collect()
        };
        let sections = notebook.sections.iter().map(connected).collect();
        (notebook.text.clone(), sections)
    }

    /// A place in a widget, as the window has it.
    fn point(&self, widget: &impl IsA<gtk::Widget>, x: i32, y: i32) -> (i32, i32) {
        let point = gtk::graphene::Point::new(x as f32, y as f32);
        let point = widget.compute_point(&self.window, &point);
        let point = point.expect("place in the window");
        (point.x() as i32, point.y() as i32)
    }

    async fn click(&self, button: &str, (x, y): (i32, i32)) {
        self.input(&["click", button, &x.to_string(), &y.to_string()])
            .await;
        settle(250).await;
    }

    pub(super) async fn check_notebook_by_hand(self: &Rc<Self>) -> Value {
        let mut checks = json!({});
        if !self.notebook.is_open() {
            self.toggle_notebook();
        }
        self.save_location_fixture();
        let editor = self.notebook.editor().clone();
        editor.buffer().set_text(NOTES);
        let passage = self.notebook.draft().as_deref().unwrap().passages[0].clone();
        self.notebook.fixture(|notebook| {
            notebook.passages.truncate(1);
            notebook.sections.clear();
            notebook.connect(0, 3, &passage.id)
        });
        settle(400).await;
        let notes = |text: &str, connected: &[&str]| {
            let connected = connected.iter().map(|text| (*text).to_owned()).collect();
            (text.to_owned(), connected)
        };
        let before = notes(NOTES, &["old"]);
        checks["notes_by_hand_fixture"] = json!(self.notes() == before);
        self.notebook.grab_focus();

        // GTK's own input method composes with the dead keys of this layout.
        let intl = std::process::Command::new("setxkbmap")
            .args(["-layout", "us", "-variant", "intl"])
            .status();
        checks["keyboard_has_dead_keys"] = json!(intl.is_ok_and(|status| status.success()));
        settle(300).await;
        const FIRST_LINE: [&str; 2] = ["Control+Home", "Shift+End"];
        for (name, keys, expected, steps) in [
            (
                "typed_over",
                &["n", "e", "w"][..],
                notes("new\n\nnext", &["new"]),
                1,
            ),
            (
                "deleted_then_typed",
                &["BackSpace", "n"],
                notes("n\n\nnext", &[]),
                2,
            ),
            (
                "composed_over",
                &["apostrophe", "e"],
                notes("é\n\nnext", &["é"]),
                1,
            ),
            (
                "given_up_then_typed",
                &["apostrophe", "BackSpace", "n"],
                notes("n\n\nnext", &[]),
                2,
            ),
            (
                "pasted_over_then_typed",
                &["Control+c", "Control+v", "n"],
                notes("oldn\n\nnext", &["old"]),
                2,
            ),
        ] {
            self.press(&FIRST_LINE).await;
            for key in keys {
                self.press(&[key]).await;
            }
            checks[format!("notes_{name}")] = json!(self.notes() == expected);
            for _ in 0..steps {
                self.press(&["Control+z"]).await;
            }
            checks[format!("notes_{name}_and_undone")] = json!(self.notes() == before);
        }
        // The line below connected notes does not go with their text.
        self.press(&["Control+a", "Control+x", "Control+v"]).await;
        settle(300).await;
        let tags = editor.buffer().iter_at_offset(1).tags();
        checks["pasted_notes_are_not_marked"] =
            json!(self.notes() == notes(NOTES, &[]) && tags.is_empty());
        self.press(&["Control+z", "Control+z"]).await;
        checks["pasted_notes_are_undone"] = json!(self.notes() == before);
        let _ = std::process::Command::new("setxkbmap")
            .args(["-layout", "us,gr", "-variant", ","])
            .status();
        settle(300).await;

        let row = self.notebook.passage_row(&passage.id).expect("its row");
        let label = || self.notebook.passage(&passage.id).expect("passage").label;
        // By way of the button beside the notes that are connected, and of the
        // one that saves the place in the document.
        self.press(&["Control+End", "Tab", "Tab", "Tab"]).await;
        checks["tab_leads_from_the_notes_to_the_passages"] = json!(self.has_focus(&row));
        self.press(&["Tab", "space"]).await;
        settle(300).await;
        self.press(&["Control+a", "n", "e", "w", "Return"]).await;
        checks["passage_is_named_with_keys"] = json!(label() == "new");
        checks["naming_returns_to_the_row"] = json!(self.has_focus(&row));
        self.press(&["space"]).await;
        settle(300).await;
        self.press(&["Control+a", "x", "Escape"]).await;
        checks["escape_gives_the_name_up"] = json!(label() == "new");
        self.press(&["Control+z"]).await;
        checks["naming_is_undone_from_the_list"] = json!(label() == passage.label);

        let lines: String = (0..200).map(|line| format!("line {line}\n")).collect();
        editor.buffer().set_text(&lines);
        settle(400).await;
        let margin = self.point(&editor, 10, 100);
        let scroll = self.notebook.scroll().vadjustment();
        scroll.set_value(0.0);
        self.save();
        settle(500).await;
        for _ in 0..3 {
            self.click("5", margin).await;
        }
        checks["wheel_scrolls_over_the_margin"] = json!(scroll.value() > 0.0);
        checks["scrolling_is_no_unsaved_change"] = json!(self.notebook.status() == "Saved");
        self.click("3", margin).await;
        checks["menu_opens_in_the_margin"] = json!(has_label(&editor, "Select all"));
        self.press(&["Escape"]).await;

        // A paragraph at the end that takes more than one line.
        let words = "more than one line ".repeat(8);
        editor.buffer().set_text(&words);
        let end = words.chars().count() as i32;
        self.notebook
            .fixture(|notebook| notebook.connect(end - 9, end - 1, &passage.id));
        settle(400).await;
        let button = format!("Open connected passage: {}", passage.label);
        checks["last_wrapped_line_shows_its_connection"] = json!(has_button(&editor, &button));

        // A button that goes out of sight does not take the keyboard along.
        editor.buffer().set_text(&lines);
        for line in [0, 40, 80] {
            let start = editor.buffer().iter_at_line(line).unwrap().offset();
            self.notebook
                .fixture(|notebook| notebook.connect(start, start + 4, &passage.id));
        }
        self.notebook.grab_focus();
        self.press(&["Control+Home"]).await;
        settle(400).await;
        self.press(&["Tab"]).await;
        let on_button = || {
            let focus = gtk::prelude::RootExt::focus(&self.window);
            focus.is_some_and(|focus| focus.is::<gtk::Button>() && focus.is_ancestor(&editor))
        };
        let before = on_button();
        scroll.set_value(40.0 * 19.0);
        settle(400).await;
        checks["button_out_of_sight_returns_the_focus"] =
            json!(before && !on_button() && self.has_focus(&editor));

        for key in ["Return", "Escape"] {
            self.notebook.connect_to(&passage.id);
            settle(200).await;
            self.press(&["Shift+Tab", "Shift+Tab", key]).await;
            checks[format!("{key}_on_cancel_returns_to_the_notes")] =
                json!(!self.notebook.is_connecting() && self.has_focus(&editor));
        }

        // With the sidebar open, the split gets too narrow before it is turned.
        self.window.set_default_size(1080, 820);
        settle(500).await;
        let split = self.notebook.split();
        let width = || self.notebook.draft().as_deref().unwrap().width;
        let given = width();
        // Nobody has given it another width yet.
        checks["notebook_has_its_usual_width"] =
            json!(given == readero::notebook::Notebook::DEFAULT_WIDTH);
        for size in [1080, 1300, 910] {
            self.window.set_default_size(size, 820);
            settle(500).await;
            self.show_sidebar(true);
            settle(500).await;
            self.show_sidebar(false);
            settle(500).await;
        }
        self.window.set_default_size(1080, 820);
        settle(500).await;
        checks["sidebar_leaves_the_notebook_its_width"] =
            json!(width() == given && split.width() - split.position() == given);
        let (x, y) = self.point(split, split.position() + 2, 200);
        let [from, to, y] = [x, x - 60, y].map(|place| place.to_string());
        self.input(&["drag", &from, &y, &to, &y]).await;
        settle(400).await;
        checks["dragging_the_handle_sizes_the_notebook"] =
            json!((width() - given - 60).abs() < 4 && split.width() - split.position() == width());
        let given = width();
        self.notebook.grab_focus();
        self.press(&["Shift+F8", "Left", "Left", "Return"]).await;
        checks["keys_size_the_notebook"] =
            json!(width() > given && split.width() - split.position() == width());
        self.press(&["Shift+F8", "Home", "Return"]).await;
        settle(200).await;
        checks["document_keeps_a_part_of_the_window"] =
            json!(self.content().width() >= 320 && width() > given);

        editor.buffer().set_text("");
        self.notebook.delete_passage(&passage.id);
        self.toggle_notebook();
        settle(300).await;
        checks
    }
}
