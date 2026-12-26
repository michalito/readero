//! Uses the window as a reader does: with keys, clicks and a dropped file.
use super::*;

impl Shell {
    /// Presses keys on the private display, such as `Control+Shift+n`.
    pub(super) async fn press(&self, keys: &[&str]) {
        self.input(&[&["press"], keys].concat()).await;
        settle(250).await;
    }

    pub(super) async fn input(&self, arguments: &[&str]) {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/native-input.py");
        let arguments: Vec<_> = [&["python3", script], arguments]
            .concat()
            .into_iter()
            .map(std::ffi::OsStr::new)
            .collect();
        gio::Subprocess::newv(&arguments, gio::SubprocessFlags::NONE)
            .expect("input for the check")
            .wait_check_future()
            .await
            .expect("input was sent");
    }

    fn place(&self) -> Option<Locator> {
        self.record_for_save().and_then(|record| record.locator)
    }

    fn settings(&self) -> Settings {
        self.current
            .borrow()
            .as_ref()
            .expect("open document")
            .settings
            .clone()
    }

    pub(super) fn has_focus(&self, widget: &impl IsA<gtk::Widget>) -> bool {
        gtk::prelude::RootExt::focus(&self.window)
            .is_some_and(|focus| focus == *widget.as_ref() || focus.is_ancestor(widget))
    }

    async fn stored_bookmarks(&self) -> Vec<Bookmark> {
        let id = self.current.borrow().as_ref().expect("document").id.clone();
        let reply = self.reading_state.bookmarks(id);
        reply.await.expect("stored bookmarks")
    }

    pub(super) async fn check_commands(self: &Rc<Self>, directory: &Path) -> Value {
        let layout = std::process::Command::new("setxkbmap")
            .args(["-layout", "us,gr"])
            .status();
        let mut checks = json!({"keyboard_has_two_layouts": layout.is_ok_and(|s| s.success())});
        self.wait_notebook().await;
        checks["first_document_has_the_focus"] = json!(self.has_focus(&self.content()));
        let mut add = |part: Value| {
            checks
                .as_object_mut()
                .expect("command results")
                .extend(part.as_object().expect("part of them").clone());
        };
        for (group, layout) in [("0", "latin"), ("1", "greek")] {
            add(self.check_keys(group, layout).await);
        }
        add(self.check_escape().await);
        add(self.check_changing_document(directory).await);
        add(self.check_search().await);
        add(self.check_menus(directory).await);
        add(self.check_appearance().await);
        add(self.check_notebook_by_hand().await);
        add(self.check_leaving(directory).await);
        add(self.check_locked_storage(directory).await);
        add(self.check_drops(directory).await);
        checks
    }

    async fn check_keys(self: &Rc<Self>, group: &str, layout: &str) -> Value {
        let mut checks = json!({});
        let mut check = |name: &str, passed: bool| {
            checks[format!("{layout}_{name}")] = json!(passed);
        };
        self.focus_reader();
        self.press(&["--group", group, "Control+f"]).await;
        check(
            "ctrl_f_opens_the_search",
            self.sidebar.is_open() && self.has_focus(self.sidebar.entry()),
        );
        self.press(&["--group", group, "Escape"]).await;
        check("escape_closes_the_search", !self.sidebar.is_open());
        self.focus_reader();
        self.press(&["--group", group, "F8"]).await;
        check("f8_opens_the_sidebar", self.sidebar.is_open());
        self.press(&["--group", group, "F8"]).await;
        check("f8_closes_the_sidebar", !self.sidebar.is_open());

        let bookmarks = self.stored_bookmarks().await.len();
        self.press(&["--group", group, "Control+d"]).await;
        check(
            "ctrl_d_bookmarks_once",
            self.stored_bookmarks().await.len() == bookmarks + 1,
        );
        let size = (self.settings().font_size, self.settings().pdf_sizing);
        self.press(&["--group", group, "Control+equal"]).await;
        let enlarged = (self.settings().font_size, self.settings().pdf_sizing);
        self.press(&["--group", group, "Control+0"]).await;
        check(
            "zoom_keys_enlarge_and_return",
            enlarged != size && (self.settings().font_size, self.settings().pdf_sizing) == size,
        );

        // With Shift, GTK does not find the key by its place.
        let notebook = &self.notebook;
        self.press(&["--group", group, "Control+Shift+n"]).await;
        check(
            "ctrl_shift_n_opens_the_notebook",
            notebook.panel().is_visible() && self.has_focus(notebook.editor()),
        );
        let text = || {
            let buffer = notebook.editor().buffer();
            buffer.text(&buffer.start_iter(), &buffer.end_iter(), true)
        };
        let before = text();
        self.press(&["a"]).await;
        let typed = text();
        self.press(&["--group", group, "Control+z"]).await;
        check("ctrl_z_undoes", typed != before && text() == before);
        self.press(&["--group", group, "Control+Shift+z"]).await;
        check("ctrl_shift_z_redoes", text() == typed);
        self.notebook.step(false);
        self.press(&["--group", group, "Control+Shift+n"]).await;
        check(
            "ctrl_shift_n_closes_the_notebook",
            !notebook.panel().is_visible(),
        );
        self.press(&["--group", group, "F9"]).await;
        let focused = self.focus.get() && !self.object::<gtk::Widget>("header").is_visible();
        self.press(&["--group", group, "F9"]).await;
        check("f9_turns_focus_on_and_off", focused && !self.focus.get());
        checks
    }

    fn focus_reader(&self) {
        if let Some(surface) = self.surface.borrow().as_ref() {
            surface.focus();
        }
    }

    /// Escape closes the innermost thing, and one thing only.
    async fn check_escape(self: &Rc<Self>) -> Value {
        let mut checks = json!({});
        self.focus_reader();
        self.press(&["F9", "Control+f", "r", "e", "a"]).await;
        settle(500).await;
        let searching = self.focus.get() && self.sidebar.is_open() && self.sidebar.is_searching();
        self.press(&["Escape"]).await;
        checks["escape_ends_a_search_before_focus"] = json!(
            searching
                && self.focus.get()
                && !self.sidebar.is_open()
                && !self.sidebar.is_searching()
                && self.has_focus(&self.content())
        );
        self.press(&["Escape"]).await;
        checks["escape_then_leaves_focus"] = json!(!self.focus.get());

        // A sidebar that was opened in Focus is not taken away with it.
        self.press(&["F9", "F8", "F9"]).await;
        checks["leaving_focus_keeps_an_open_sidebar"] =
            json!(!self.focus.get() && self.sidebar.is_open());

        self.press(&["Control+Shift+question"]).await;
        settle(300).await;
        let bookmarks = self.stored_bookmarks().await.len();
        let dialog = self.window.visible_dialog();
        self.press(&["Control+d", "F9"]).await;
        checks["commands_rest_under_a_dialog"] = json!(
            dialog.is_some_and(|dialog| dialog.is::<adw::ShortcutsDialog>())
                && self.stored_bookmarks().await.len() == bookmarks
                && !self.focus.get()
        );
        self.press(&["Escape"]).await;
        settle(400).await;
        checks["escape_closes_only_the_dialog"] =
            json!(self.window.visible_dialog().is_none() && self.sidebar.is_open());

        let appearance: gtk::MenuButton = self.object("appearance_button");
        appearance.popup();
        settle(300).await;
        let popover = appearance.popover().expect("appearance");
        let opened = popover.is_visible();
        self.press(&["Escape"]).await;
        checks["escape_closes_only_the_popover"] =
            json!(opened && !popover.is_visible() && self.sidebar.is_open());

        // From within the document, which gets the key first.
        self.focus_reader();
        self.press(&["Escape"]).await;
        checks["escape_in_the_document_closes_the_sidebar"] = json!(!self.sidebar.is_open());

        // A notice that happens to be there does not use up the key.
        self.show_sidebar(true);
        self.toast("A notice");
        settle(400).await;
        self.press(&["Escape"]).await;
        checks["escape_works_beside_a_notice"] = json!(!self.sidebar.is_open());
        // Nothing has the focus once the widget that had it is gone.
        self.show_sidebar(true);
        gtk::prelude::GtkWindowExt::set_focus(&self.window, gtk::Widget::NONE);
        self.press(&["Escape"]).await;
        checks["escape_works_without_a_focus"] = json!(!self.sidebar.is_open());

        // A search goes on without its sidebar, until it is ended.
        self.press(&["Control+f", "r", "e", "a"]).await;
        settle(500).await;
        self.press(&["F8"]).await;
        let hidden = !self.sidebar.is_open() && self.sidebar.is_searching();
        self.focus_reader();
        self.press(&["Escape"]).await;
        checks["escape_ends_a_search_without_its_sidebar"] =
            json!(hidden && !self.sidebar.is_searching());

        // A connection that waits for its notes is given up first.
        self.run("notebook");
        self.save_location_fixture();
        let passage = self.notebook.draft().as_deref().and_then(|notebook| {
            let passage = notebook.passages.last()?;
            Some(passage.id.clone())
        });
        let passage = passage.expect("saved location");
        self.notebook.connect_to(&passage);
        self.press(&["Control+f", "r", "e", "a"]).await;
        let waiting = self.notebook.is_connecting();
        self.press(&["Escape"]).await;
        checks["escape_gives_up_a_connection_first"] =
            json!(waiting && !self.notebook.is_connecting() && self.sidebar.is_searching());
        self.press(&["Escape"]).await;
        self.notebook.delete_passage(&passage);
        self.run("notebook");
        checks
    }

    /// A picture that was enlarged with a click, and a file that changes, both
    /// in a document of their own.
    async fn check_changing_document(self: &Rc<Self>, directory: &Path) -> Value {
        let mut checks = json!({});
        let original = self
            .current
            .borrow()
            .as_ref()
            .expect("document")
            .path
            .clone();
        let path = directory.join("picture.md");
        std::fs::write(
            directory.join("picture.svg"),
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="500"><rect width="600" height="500" fill="#47694f"/></svg>"##,
        )
        .expect("picture");
        let text = "![A green picture](picture.svg)\n\nReading goes on below it.\n";
        std::fs::write(&path, text).expect("document with a picture");
        self.open(path.clone());
        self.wait_ready().await;
        settle(800).await;
        self.show_sidebar(true);
        let content = self.content();
        let middle = gtk::graphene::Point::new(content.width() as f32 / 2.0, 200.0);
        let at = content.compute_point(&self.window, &middle).expect("place");
        self.input(&[
            "click",
            "1",
            &(at.x() as i32).to_string(),
            &(at.y() as i32).to_string(),
        ])
        .await;
        settle(500).await;
        let opened = self.has_open_picture().await;
        self.press(&["Escape"]).await;
        let closed = !self.has_open_picture().await && self.sidebar.is_open();
        self.press(&["Escape"]).await;
        checks["escape_closes_a_picture_first"] =
            json!(opened && closed && !self.sidebar.is_open());

        self.focus_reader();
        self.press(&["F9"]).await;
        self.change_file(&path, &format!("{text}\nOne more line.\n"))
            .await;
        let focused = self.focus.get() && self.has_focus(&self.content());
        self.press(&["Escape"]).await;
        checks["reload_keeps_the_focus_in_the_document"] = json!(focused && !self.focus.get());

        // Both happen behind a dialog, which has the focus meanwhile.
        let mut returned = true;
        for reload in [true, false] {
            if reload {
                self.focus_reader();
            } else {
                self.button("open_button").grab_focus();
            }
            self.run("shortcuts");
            settle(500).await;
            let dialog = self.window.visible_dialog().expect("shortcut help");
            if reload {
                self.change_file(&path, &format!("{text}\nBehind a dialog.\n"))
                    .await;
            } else {
                self.open(original.clone());
                self.wait_ready().await;
            }
            returned &= !self.has_focus(&self.content());
            dialog.close();
            settle(600).await;
            returned &= self.has_focus(&self.content());
        }
        checks["document_has_the_focus_after_a_dialog"] = json!(returned);
        self.open(path.clone());
        self.wait_ready().await;
        settle(500).await;

        self.run("notebook");
        settle(400).await;
        let letters: Vec<_> = "abcdefghijklmnopqrstuvwxyz"
            .chars()
            .map(String::from)
            .collect();
        let typing = glib::MainContext::default().spawn_local({
            let (shell, letters) = (Rc::clone(self), letters.clone());
            async move {
                let keys: Vec<_> = letters.iter().map(String::as_str).collect();
                shell.press(&keys).await;
            }
        });
        self.change_file(&path, &format!("{text}\nWhile typing.\n"))
            .await;
        let notes = || {
            let draft = self.notebook.draft();
            draft.as_deref().map_or(String::new(), |n| n.text.clone())
        };
        let still_typing = notes().len() < letters.len();
        typing.await.expect("typed notes");
        checks["reload_keeps_every_word_of_the_notes"] =
            json!(still_typing && notes() == letters.concat());
        self.run("notebook");

        self.press(&["Control+f", "r", "e", "a"]).await;
        self.change_file(&path, &format!("{text}\nReading, and more.\n"))
            .await;
        self.press(&["d"]).await;
        settle(800).await;
        checks["reload_keeps_what_is_being_typed"] = json!(
            self.has_focus(self.sidebar.entry())
                && self.sidebar.entry().text() == "read"
                && self.sidebar.lines().len() == 2
        );
        self.change_file(&path, &format!("{text}\nReading. Read. Reader.\n"))
            .await;
        settle(800).await;
        checks["reload_searches_the_new_text"] = json!(self.sidebar.lines().len() == 4);
        let offered = self.offers("next-match");
        self.sidebar.entry().insert_text("s", &mut -1);
        checks["old_matches_cannot_be_stepped_to"] = json!(offered && !self.offers("next-match"));
        self.press(&["Escape"]).await;
        // Whatever had the focus: a button of the header, or notes.
        let mut taken = true;
        for path in [original.clone(), path, original] {
            if self.notebook.panel().is_visible() {
                self.notebook.editor().grab_focus();
            } else {
                self.button("open_button").grab_focus();
            }
            self.open(path);
            self.wait_ready().await;
            settle(500).await;
            taken &= self.has_focus(&self.content());
            self.toggle_notebook();
            settle(300).await;
        }
        if self.notebook.panel().is_visible() {
            self.toggle_notebook();
        }
        self.focus_reader();
        checks["opening_takes_the_focus_from_anywhere"] = json!(taken);
        checks
    }

    async fn change_file(self: &Rc<Self>, path: &Path, text: &str) {
        let generation = self.generation();
        std::fs::write(path, text).expect("edit the document");
        for _ in 0..100 {
            settle(100).await;
            if self.generation() != generation && self.is_ready() {
                break;
            }
        }
        settle(400).await;
    }

    /// Bookmarks cannot be read while something else holds the database.
    async fn check_locked_storage(self: &Rc<Self>, directory: &Path) -> Value {
        let mut checks = json!({});
        let path = self
            .current
            .borrow()
            .as_ref()
            .expect("document")
            .path
            .clone();
        self.run("bookmark");
        settle(400).await;
        let kept = self.stored_bookmarks().await.len();
        let lock = rusqlite::Connection::open(directory.join("state/reading.sqlite3"))
            .expect("test database");
        lock.execute_batch("BEGIN EXCLUSIVE")
            .expect("lock database");
        self.home();
        let _ = self.reading_state.barrier(Duration::ZERO).await;
        settle(300).await;
        let unknown = !has_label(&self.content(), "Welcome back.");
        lock.execute_batch("ROLLBACK").expect("unlock database");
        self.save();
        let _ = self.reading_state.barrier(Duration::ZERO).await;
        settle(500).await;
        checks["home_returns_with_the_storage"] =
            json!(unknown && has_label(&self.content(), "Welcome back."));
        // A web page takes its time after its place was read. A PDF does not,
        // so its place cannot be read either.
        if !path.to_string_lossy().ends_with(".pdf") {
            crate::desktop::reflow::delay_next_start(1500);
            self.open(path);
            self.wait_candidate().await;
            lock.execute_batch("BEGIN EXCLUSIVE")
                .expect("lock database");
        } else {
            lock.execute_batch("BEGIN EXCLUSIVE")
                .expect("lock database");
            self.open(path);
        }
        self.wait_ready().await;
        // Everything asked for so far has had its answer.
        let _ = self.reading_state.barrier(Duration::ZERO).await;
        settle(300).await;
        let banner: adw::Banner = self.object("save_banner");
        let impaired = banner.is_revealed();
        lock.execute_batch("ROLLBACK").expect("unlock database");
        self.save();
        let _ = self.reading_state.barrier(Duration::ZERO).await;
        settle(500).await;
        self.sidebar.show(List::Bookmarks);
        checks["bookmarks_return_with_the_storage"] = json!(
            impaired && !banner.is_revealed() && kept > 0 && self.sidebar.lines().len() == kept
        );
        self.sidebar.show(List::Contents);
        checks
    }

    async fn check_search(self: &Rc<Self>) -> Value {
        let mut checks = json!({});
        if let Some(start) = self.place() {
            // The first place in the document, wherever the flow has been.
            self.goto(
                self.sidebar
                    .contents()
                    .first()
                    .map_or(Target::Place(start), |entry| entry.target.clone()),
                false,
            );
        }
        settle(700).await;
        self.history.take();
        let begun = self.place();
        self.run("find");
        self.press(&["r", "e", "a", "d", "i", "n", "g", "Return"])
            .await;
        settle(1500).await;
        checks["return_waits_for_the_matches"] =
            json!(self.sidebar.current() == Some(0) && self.history_lengths() == (1, 0));
        // Unless the reader goes elsewhere before there is one.
        self.sidebar.entry().set_text("read");
        self.sidebar.entry().emit_activate();
        self.run("back");
        settle(1500).await;
        checks["going_back_calls_off_the_first_match"] = json!(
            self.place() == begun
                && self.history_lengths() == (0, 1)
                && self.sidebar.current().is_none()
        );
        // Scrolling on is going elsewhere as well.
        self.sidebar.entry().set_text("reading");
        self.sidebar.entry().emit_activate();
        self.move_by_hand().await;
        settle(1500).await;
        checks["reading_on_calls_off_the_first_match"] = json!(
            self.place() != begun && self.sidebar.current().is_none() && self.offers("next-match")
        );
        self.goto(Target::Place(begun.clone().expect("place")), false);
        settle(500).await;
        self.history.take();
        self.run("find");
        self.press(&["r", "e", "a", "d", "i", "n", "g"]).await;
        settle(1500).await;
        let count = self.sidebar.lines().len();
        checks["typed_words_are_found"] = json!(count > 3 && self.offers("next-match"));
        let start = self.place();
        self.press(&["Return"]).await;
        settle(500).await;
        checks["return_goes_to_the_first_match"] = json!(self.sidebar.current() == Some(0));

        // Stepping from the notebook, which keeps the focus.
        self.run("notebook");
        settle(400).await;
        self.press(&["Control+g", "Control+g", "Control+Shift+g"])
            .await;
        settle(600).await;
        checks["match_keys_step_both_ways"] = json!(self.sidebar.current() == Some(1));
        checks["stepping_leaves_the_focus_alone"] = json!(self.has_focus(self.notebook.editor()));
        self.run("previous-match");
        self.run("previous-match");
        settle(400).await;
        checks["steps_go_around"] = json!(self.sidebar.current() == Some(count - 1));
        self.run("next-match");
        settle(600).await;
        checks["stepping_is_one_journey"] = json!(self.history_lengths() == (1, 0));
        self.press(&["Alt+Left"]).await;
        settle(700).await;
        checks["back_returns_to_where_it_began"] = json!(start.is_some() && self.place() == start);

        // Whoever reads on from a match can come back to where that led.
        self.history.take();
        self.run("next-match");
        settle(600).await;
        for _ in 0..3 {
            self.turn(true);
            settle(300).await;
        }
        let read_on = self.place();
        self.run("next-match");
        settle(600).await;
        self.run("back");
        settle(700).await;
        checks["back_returns_to_where_reading_went_on"] =
            json!(read_on.is_some() && self.place() == read_on);
        self.run("notebook");

        // Bookmarks are listed as they are kept.
        for bookmark in self.stored_bookmarks().await {
            self.sidebar_event(sidebar::Event::RemoveBookmark(bookmark.id));
        }
        self.show_sidebar(true);
        self.sidebar.show(List::Bookmarks);
        settle(300).await;
        let hint = self.sidebar.status();
        self.run("bookmark");
        settle(400).await;
        checks["hint_goes_with_the_first_bookmark"] = json!(
            hint.contains("Ctrl+D")
                && self.sidebar.status().is_empty()
                && self.sidebar.lines().len() == 1
        );
        // Back to a match, and on from there: that is another journey.
        self.history.take();
        self.sidebar.show(List::Search);
        self.run("next-match");
        settle(500).await;
        let matched = self.place();
        let elsewhere = self
            .sidebar
            .contents()
            .last()
            .map(|entry| entry.target.clone());
        self.goto(elsewhere.expect("contents"), true);
        settle(600).await;
        self.run("back");
        settle(700).await;
        let returned = self.history_lengths().1 == 1 && self.place() == matched;
        self.run("next-match");
        settle(600).await;
        let ahead = self.history_lengths().1;
        self.run("back");
        settle(700).await;
        checks["match_after_back_starts_another_journey"] =
            json!(returned && ahead == 0 && self.place() == matched);
        self.sidebar.show(List::Bookmarks);
        let removed = click_button(
            &self.object::<gtk::Widget>("sidebar_list"),
            "Remove bookmark",
        );
        settle(400).await;
        checks["bookmark_is_removed_from_its_list"] = json!(
            removed && self.sidebar.lines().is_empty() && self.stored_bookmarks().await.is_empty()
        );
        self.sidebar.show(List::Search);
        checks["matches_outlast_other_lists"] = json!(self.sidebar.lines().len() == count);
        checks
    }

    async fn check_menus(self: &Rc<Self>, directory: &Path) -> Value {
        let mut checks = json!({});
        self.show_sidebar(false);
        self.focus_reader();
        let menu: gtk::MenuButton = self.object("menu_button");
        self.press(&["F10"]).await;
        checks["f10_opens_the_menu"] =
            json!(menu.popover().is_some_and(|popover| popover.is_visible()));
        self.snapshot(&directory.join("menu.png")).await;
        self.press(&["Down", "Down", "Return"]).await;
        settle(500).await;
        let help = self
            .window
            .visible_dialog()
            .and_downcast::<adw::ShortcutsDialog>();
        checks["menu_is_used_with_arrows"] = json!(help.is_some());
        self.snapshot(&directory.join("shortcuts.png")).await;
        if let Some(help) = help {
            help.close();
        }
        settle(400).await;

        let content = self.content();
        let (x, y) = (content.width() / 2, content.height() / 2);
        self.input(&["click", "3", &x.to_string(), &y.to_string()])
            .await;
        settle(600).await;
        checks["document_menu_is_about_reading"] = json!(
            has_label(&content, "Save selected passage")
                && !["Reload", "Back", "New Window"]
                    .iter()
                    .any(|label| has_label(&content, label))
        );
        self.press(&["Escape"]).await;

        let page: gtk::MenuButton = self.object("page_button");
        let popover = page.popover().expect("page popover");
        self.press(&["Control+l"]).await;
        checks["ctrl_l_asks_for_a_page_in_pdf_only"] =
            json!(popover.is_visible() == self.is_pdf() && page.is_visible() == self.is_pdf());
        page.popdown();
        // A message names files and quotes parsers.
        self.action_error("Neither <b>", "nor & is markup.");
        settle(400).await;
        checks["messages_are_not_markup"] =
            json!(has_label(&self.window, "Neither <b> nor & is markup."));
        checks
    }

    async fn check_appearance(self: &Rc<Self>) -> Value {
        let mut checks = json!({});
        let original = self.settings();
        let popover = self
            .object::<gtk::MenuButton>("appearance_button")
            .popover()
            .expect("appearance");
        let choices = if self.is_pdf() {
            ["Fit page", "Fit width"]
        } else {
            ["Dark", "Light"]
        };
        for (step, label) in choices.into_iter().enumerate() {
            let clicked = click_button(&popover, label);
            settle(300).await;
            let other = choices[1 - step];
            checks[format!("choice_in_use_is_shown_{step}")] = json!(
                clicked
                    && is_chosen(&popover, label) == Some(true)
                    && is_chosen(&popover, other) == Some(false)
            );
        }
        if !self.is_pdf() {
            let scale: gtk::Scale = self.object("font_size");
            scale.set_value(25.0);
            checks["scale_changes_the_setting"] = json!(self.settings().font_size == 25.0);
            self.run("zoom-in");
            checks["scale_follows_the_setting"] = json!(scale.value() == 26.0);
        }
        self.change_settings(|settings| *settings = original);
        let modes: gtk::Widget = self.object("modes");
        let pages = self.settings().mode == Mode::Pages;
        checks["mode_buttons_follow_the_setting"] = json!(
            is_chosen(&modes, "Pages") == Some(pages)
                && is_chosen(&modes, "Scroll") == Some(!pages)
        );
        settle(300).await;
        checks
    }

    /// Going Home, to another document, and to one that cannot be opened.
    async fn check_leaving(self: &Rc<Self>, directory: &Path) -> Value {
        let mut checks = json!({});
        let path = self
            .current
            .borrow()
            .as_ref()
            .expect("document")
            .path
            .clone();
        let start = self.place();
        self.find("reading").await;
        self.remember_place();
        self.home();
        checks["home_does_not_greet_a_reader_as_new"] =
            json!(!has_label(&self.content(), "A little room to read."));
        settle(500).await;
        checks["home_welcomes_back"] = json!(has_label(&self.content(), "Welcome back."));
        let mut at_rest = true;
        for key in ["Control+f", "F8", "Control+l", "Alt+Left", "F9"] {
            self.press(&[key]).await;
            at_rest &= !self.sidebar.is_open()
                && !self.focus.get()
                && !self.is_opening()
                && self.content().visible_child_name().as_deref() == Some("home");
        }
        checks["document_commands_rest_at_home"] = json!(at_rest);
        self.snapshot(&directory.join("home-again.png")).await;

        // Refused at once, while a button of Home has the focus.
        self.home();
        settle(500).await;
        let first = self.has_focus(&self.content());
        self.open(directory.join("picture.svg"));
        settle(400).await;
        checks["home_and_a_failure_have_the_focus"] =
            json!(first && self.has_focus(&self.content()));
        self.open(directory.join("missing.md"));
        settle(700).await;
        checks["failure_offers_a_way_on"] = json!(
            has_label(&self.content(), "Couldn’t open this document")
                && has_label(&self.content(), "Open another document")
                && click_button(&self.content(), "Reading home")
        );
        settle(400).await;
        checks["failure_leads_home"] =
            json!(self.content().visible_child_name().as_deref() == Some("home"));

        self.open(path.clone());
        self.wait_ready().await;
        settle(500).await;
        checks["opened_document_has_the_focus"] = json!(self.has_focus(&self.content()));
        self.goto(Target::Place(start.expect("place")), false);
        settle(500).await;
        let before = self.place();
        self.press(&["Page_Down"]).await;
        settle(500).await;
        checks["opened_document_takes_the_keys"] = json!(self.place() != before);
        checks["search_ends_with_its_document"] =
            json!(!self.sidebar.is_searching() && self.sidebar.list() == List::Contents);
        if self.current.borrow().as_ref().expect("document").format == Format::Markdown {
            self.find("reading").await;
            let found = self.sidebar.lines().len();
            let generation = self.generation();
            self.reload(path);
            self.wait_ready().await;
            settle(900).await;
            checks["search_outlasts_a_reload"] = json!(
                self.generation() > generation
                    && found > 0
                    && self.sidebar.is_open()
                    && self.sidebar.lines().len() == found
            );
            self.sidebar.end_search();
        }
        self.show_sidebar(false);
        checks
    }

    async fn find(&self, query: &str) {
        self.run("find");
        self.sidebar.entry().set_text(query);
        settle(1000).await;
    }

    async fn check_drops(self: &Rc<Self>, directory: &Path) -> Value {
        let mut checks = json!({});
        for target in ["document", "notebook"] {
            let dropped = directory.join(format!("dropped-on-{target}.md"));
            std::fs::write(&dropped, "# Dropped\n\nA document that was dropped.").expect("file");
            let notebook = target == "notebook";
            if notebook != self.notebook.panel().is_visible() {
                self.toggle_notebook();
                settle(400).await;
            }
            let widget: gtk::Widget = if notebook {
                self.notebook.editor().clone().upcast()
            } else {
                self.content().upcast()
            };
            let middle = gtk::graphene::Point::new(
                widget.width() as f32 / 2.0,
                widget.height() as f32 / 2.0,
            );
            let at = widget
                .compute_point(&self.window, &middle)
                .expect("place in the window");
            self.input(&[
                "drop",
                &dropped.to_string_lossy(),
                &(at.x() as i32).to_string(),
                &(at.y() as i32).to_string(),
            ])
            .await;
            self.wait_ready().await;
            checks[format!("file_dropped_on_the_{target}_is_opened")] = json!(
                self.record_for_save()
                    .is_some_and(|record| record.path == dropped)
            );
        }
        checks
    }

    /// Scrolls, or swipes to the next page, without a command of the window.
    async fn move_by_hand(&self) {
        let scroll = match self.surface.borrow().as_ref() {
            Some(Surface::Pdf(pdf)) => Some(pdf.scroll().vadjustment()),
            _ => None,
        };
        if let Some(scroll) = scroll {
            scroll.set_value(scroll.value() + 400.0);
        }
        self.in_page(
            "(() => { const scroll = document.querySelector('.continuous');
                if (scroll) scroll.scrollBy(0, 400);
                else document.querySelector('foliate-paginator').next();
                return true; })()",
        )
        .await;
    }

    async fn has_open_picture(&self) -> bool {
        self.in_page("!!document.querySelector('.image-inspector')")
            .await
    }

    async fn in_page(&self, script: &str) -> bool {
        let view = match self.surface.borrow().as_ref() {
            Some(Surface::Reflow(reader)) => reader.view.clone(),
            _ => return false,
        };
        view.evaluate_javascript_future(script, Some(crate::desktop::reflow::WORLD), None)
            .await
            .is_ok_and(|value| value.to_boolean())
    }
}

/// Whether the toggle with this label is down.
fn is_chosen(widget: &impl IsA<gtk::Widget>, label: &str) -> Option<bool> {
    if let Some(button) = widget.as_ref().downcast_ref::<gtk::ToggleButton>()
        && button.label().is_some_and(|text| text == label)
    {
        return Some(button.is_active());
    }
    let mut child = widget.as_ref().first_child();
    while let Some(current) = child {
        if let Some(chosen) = is_chosen(&current, label) {
            return Some(chosen);
        }
        child = current.next_sibling();
    }
    None
}
