//! The reader's own text: a text view, and the session that owns what is in it.
//!
//! GTK edits the text and says so before it does. The session records each edit
//! or refuses it, so the two never differ.
use super::*;
use readero::notebook::{Caret, Session};

/// Room for the buttons beside connected notes.
const MARGIN: i32 = 40;

pub(super) enum Event {
    /// The text was changed, by the reader or by Undo.
    Edited,
    /// The caret or the view moved.
    Moved,
    /// Undo or Redo changed saved passages or connections.
    PassagesChanged,
    /// The reader asks to connect the notes that are selected.
    Connect,
    /// The reader asks for the passages of the section with this character.
    Open(i32),
    Refused(String),
}

pub(super) struct Text {
    view: gtk::TextView,
    scroll: gtk::ScrolledWindow,
    /// Nothing until a notebook is loaded.
    session: RefCell<Option<Session>>,
    /// The text or the caret is changed for the reader, not by them.
    quiet: Cell<bool>,
    /// `Session::event_over` is on its way.
    event_ends: Cell<bool>,
    actions: gio::SimpleActionGroup,
    /// The character that the menu was opened for.
    menu_at: Cell<i32>,
    /// The first visible line of a notebook that is shown again.
    place: gtk::TextMark,
    /// The view is not at that line yet, and does not count as moved.
    returning: Cell<bool>,
    return_idle: RefCell<Option<glib::SourceId>>,
    may_type: Box<dyn Fn() -> bool>,
    on_event: Box<dyn Fn(Event)>,
}

impl Text {
    /// `may_type` tells whether what the reader does to the text now is kept.
    pub(super) fn new(
        ui: &gtk::Builder,
        may_type: impl Fn() -> bool + 'static,
        on_event: impl Fn(Event) + 'static,
    ) -> Rc<Self> {
        let text = Rc::new(Self {
            view: find(ui, "notebook_editor"),
            scroll: find(ui, "notebook_text"),
            session: RefCell::default(),
            quiet: Cell::default(),
            event_ends: Cell::default(),
            actions: gio::SimpleActionGroup::new(),
            menu_at: Cell::default(),
            place: gtk::TextMark::new(None, true),
            returning: Cell::default(),
            return_idle: RefCell::default(),
            may_type: Box::new(may_type),
            on_event: Box::new(on_event),
        });
        text.renew_buffer();
        text.wire_input();
        text.wire_actions();
        text.wire_view();
        text
    }

    pub(super) fn view(&self) -> &gtk::TextView {
        &self.view
    }

    pub(super) fn widget(&self) -> &gtk::ScrolledWindow {
        &self.scroll
    }

    pub(super) fn notebook(&self) -> Option<Ref<'_, Notebook>> {
        Ref::filter_map(self.session.borrow(), |session| {
            session.as_ref().map(Session::notebook)
        })
        .ok()
    }

    /// Tells the session something, if a notebook is loaded.
    pub(super) fn tell<T>(&self, what: impl FnOnce(&mut Session) -> T) -> Option<T> {
        self.session.borrow_mut().as_mut().map(what)
    }

    /// Changes saved passages or connections, as a step that can be undone.
    pub(super) fn change<T>(&self, change: impl FnOnce(&mut Editor) -> Result<T>) -> Option<T> {
        let caret = self.caret();
        self.tell(|session| session.change(caret, change))?
            .map_err(|error| (self.on_event)(Event::Refused(error.to_string())))
            .ok()
    }

    /// The notebook with everything the reader did, for keeping.
    pub(super) fn snapshot(&self) -> Option<Notebook> {
        let caret = self.caret();
        let top = (caret.is_some() && !self.returning.get()).then(|| self.top());
        self.tell(|session| {
            session.set_caret(caret);
            if let Some(top) = top {
                session.set_top(top);
            }
            session.notebook().clone()
        })
    }

    /// Shows a notebook, or none. What was undone or typed before is forgotten.
    pub(super) fn show(self: &Rc<Self>, notebook: Option<Notebook>) {
        self.stop_scrolling();
        self.cancel_return();
        self.renew_buffer();
        self.view.set_editable(notebook.is_some());
        if let Some(notebook) = &notebook {
            self.quietly(|| self.view.buffer().set_text(&notebook.text));
        }
        self.returning.set(notebook.is_some());
        self.session.replace(notebook.map(Session::new));
        self.go_back();
    }

    /// Remembers the selection and the place in the text, both of which GTK
    /// loses while it hides the view.
    pub(super) fn while_hiding(&self, hide: impl FnOnce()) {
        self.cancel_return_idle();
        if self.view.is_mapped() && self.session.borrow().is_some() {
            self.stop_scrolling();
            self.snapshot();
            self.returning.set(true);
        }
        self.quietly(hide);
    }

    pub(super) fn step(self: &Rc<Self>, redo: bool) {
        if !self.view.is_editable() || !(self.may_type)() {
            return;
        }
        let replay = self.tell(if redo { Session::redo } else { Session::undo });
        let Some(replay) = replay.flatten() else {
            return;
        };
        self.cancel_return();
        self.quietly(|| {
            let buffer = self.view.buffer();
            for edit in replay.edits {
                let end = edit.start + edit.removed;
                buffer.delete(
                    &mut buffer.iter_at_offset(edit.start),
                    &mut buffer.iter_at_offset(end),
                );
                buffer.insert(&mut buffer.iter_at_offset(edit.start), &edit.text);
            }
            self.select_as_recorded();
        });
        if replay.metadata {
            (self.on_event)(Event::PassagesChanged);
        }
        (self.on_event)(Event::Edited);
    }

    /// The notes to connect: the ones selected, else the section or paragraph
    /// with the caret, which is selected to show what is meant.
    pub(super) fn notes_to_connect(&self) -> Option<(i32, i32)> {
        let buffer = self.view.buffer();
        let blank = |start: &gtk::TextIter, end: &gtk::TextIter| {
            buffer.text(start, end, true).trim().is_empty()
        };
        if let Some((start, end)) = buffer.selection_bounds() {
            return (!blank(&start, &end)).then_some((start.offset(), end.offset()));
        }
        let caret = buffer.cursor_position();
        let section = self
            .notebook()
            .and_then(|notebook| Some(notebook.section_at(caret)?.clone()));
        if let Some(section) = section {
            buffer.select_range(
                &buffer.iter_at_offset(section.start),
                &buffer.iter_at_offset(section.end),
            );
            return Some((section.start, section.end));
        }
        let mut start = buffer.iter_at_offset(caret);
        start.set_line_offset(0);
        let mut end = start;
        end.forward_line();
        if blank(&start, &end) {
            return None;
        }
        let mut line = start;
        while line.backward_line() && !blank(&line, &start) {
            start = line;
        }
        loop {
            let mut line = end;
            line.forward_line();
            if line == end || blank(&end, &line) {
                break;
            }
            end = line;
        }
        if end.starts_line() {
            end.backward_char();
        }
        buffer.select_range(&start, &end);
        Some((start.offset(), end.offset()))
    }

    /// The characters on screen, in whole lines. Nothing while the view is hidden.
    pub(super) fn visible(&self) -> Option<(i32, i32)> {
        if !self.view.is_mapped() {
            return None;
        }
        let rect = self.view.visible_rect();
        let start = self.top();
        let mut end = self.line_at(rect.y() + rect.height() - 1);
        self.view.forward_display_line(&mut end);
        Some((start, end.offset()))
    }

    /// Where the first visible line begins.
    pub(super) fn top(&self) -> i32 {
        let mut line = self.line_at(self.view.visible_rect().y());
        if !self.view.starts_display_line(&line) {
            self.view.backward_display_line_start(&mut line);
        }
        line.offset()
    }

    /// A character of the line at this height, or of the last one above it.
    fn line_at(&self, y: i32) -> gtk::TextIter {
        let rect = self.view.visible_rect();
        let middle = rect.x() + rect.width() / 2;
        // GTK finds nothing where a line has no text. Then the paragraph is
        // searched by height: walking all of its lines would make a long one
        // quadratic to save.
        self.view.iter_at_location(middle, y).unwrap_or_else(|| {
            let start = self.view.line_at_y(y).0;
            let mut end = start;
            end.forward_line();
            let (mut low, mut high) = (start.offset(), end.offset());
            let buffer = self.view.buffer();
            while high - low > 1 {
                let middle = low + (high - low) / 2;
                let place = self.view.iter_location(&buffer.iter_at_offset(middle));
                if place.y() <= y {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            buffer.iter_at_offset(low)
        })
    }

    /// Shows which actions the menu has something to do for.
    pub(super) fn update_actions(&self) {
        let buffer = self.view.buffer();
        let editable = self.view.is_editable() && (self.may_type)();
        let menu_at = self.menu_at.get();
        let (can_undo, can_redo, connected) = self
            .tell(|session| {
                let connected = session.notebook().section_at(menu_at).is_some();
                (session.can_undo(), session.can_redo(), connected)
            })
            .unwrap_or_default();
        for (name, enabled) in [
            ("undo", editable && can_undo),
            ("redo", editable && can_redo),
            ("cut", editable && buffer.has_selection()),
            ("copy", buffer.has_selection()),
            ("paste", editable),
            ("all", buffer.char_count() > 0),
            ("connect", editable && buffer.char_count() > 0),
            ("open", connected),
        ] {
            let action = self.actions.lookup_action(name);
            if let Some(action) = action.and_downcast::<gio::SimpleAction>() {
                action.set_enabled(enabled);
            }
        }
    }

    fn caret(&self) -> Caret {
        self.view.is_mapped().then(|| {
            let buffer = self.view.buffer();
            let bound = buffer.iter_at_mark(&buffer.selection_bound());
            (buffer.cursor_position(), bound.offset())
        })
    }

    fn quietly(&self, change: impl FnOnce()) {
        let before = self.quiet.replace(true);
        change();
        self.quiet.set(before);
    }

    fn select_as_recorded(&self) {
        let Some((cursor, bound)) = self.notebook().map(|n| (n.cursor, n.selection)) else {
            return;
        };
        let buffer = self.view.buffer();
        buffer.select_range(
            &buffer.iter_at_offset(cursor),
            &buffer.iter_at_offset(bound),
        );
    }

    /// A buffer of its own for every notebook: a late answer of the clipboard
    /// goes to the buffer it was asked for.
    fn renew_buffer(self: &Rc<Self>) {
        let old = self.view.buffer();
        let buffer = gtk::TextBuffer::new(Some(&old.tag_table()));
        buffer.set_enable_undo(false);
        if self.place.buffer().is_some() {
            old.delete_mark(&self.place);
        }
        buffer.add_mark(&self.place, &buffer.start_iter());
        // GTK 4.22 goes on to keep the layout of some lines of the old buffer. It
        // aborts when it finds them among those of the new one. Another margin
        // makes it forget them all.
        self.view.set_left_margin(MARGIN + 1);
        self.view.set_left_margin(MARGIN);
        self.view.set_buffer(Some(&buffer));

        /// The text of the buffer, unless another took its place or the change
        /// is none of the reader's.
        fn reporting(text: &Weak<Text>, buffer: &gtk::TextBuffer) -> Option<Rc<Text>> {
            text.upgrade()
                .filter(|text| !text.quiet.get() && text.view.buffer() == *buffer)
        }
        let weak = Rc::downgrade(self);
        buffer.connect_begin_user_action(move |buffer| {
            if let Some(text) = reporting(&weak, buffer) {
                let caret = text.caret();
                text.tell(|session| session.action_began(caret));
            }
        });
        let weak = Rc::downgrade(self);
        buffer.connect_end_user_action(move |buffer| {
            if let Some(text) = reporting(&weak, buffer) {
                let caret = text.caret();
                text.tell(|session| session.action_ended(caret));
                text.await_event_over();
            }
        });
        let weak = Rc::downgrade(self);
        buffer.connect_insert_text(move |buffer, at, inserted| {
            if let Some(text) = weak.upgrade()
                && !text.admits(buffer, at.offset(), at.offset(), inserted)
            {
                buffer.stop_signal_emission_by_name("insert-text");
            }
        });
        let weak = Rc::downgrade(self);
        buffer.connect_delete_range(move |buffer, start, end| {
            if let Some(text) = weak.upgrade()
                && !text.admits(buffer, start.offset(), end.offset(), "")
            {
                buffer.stop_signal_emission_by_name("delete-range");
            }
        });
        let weak = Rc::downgrade(self);
        buffer.connect_changed(move |buffer| {
            if let Some(text) = reporting(&weak, buffer) {
                text.cancel_return();
                (text.on_event)(Event::Edited);
            }
        });
        let weak = Rc::downgrade(self);
        buffer.connect_paste_done(move |buffer, _| {
            if let Some(text) = reporting(&weak, buffer) {
                text.tell(Session::pasted);
                (text.on_event)(Event::Edited);
            }
        });
        let weak = Rc::downgrade(self);
        buffer.connect_mark_set(move |buffer, _, mark| {
            if (*mark == buffer.get_insert() || *mark == buffer.selection_bound())
                && let Some(text) = reporting(&weak, buffer)
                && text.view.is_mapped()
            {
                text.tell(Session::caret_moved);
                text.cancel_return();
                (text.on_event)(Event::Moved);
            }
        });
    }

    /// Whether GTK may make this change to the buffer.
    fn admits(&self, buffer: &gtk::TextBuffer, start: i32, end: i32, inserted: &str) -> bool {
        if self.view.buffer() != *buffer {
            return false;
        }
        if self.quiet.get() {
            return true;
        }
        if !self.view.is_editable() || !(self.may_type)() {
            return false;
        }
        let caret = self.caret();
        match self.tell(|session| session.edit(start, end, inserted, caret)) {
            Some(Ok(())) => true,
            Some(Err(error)) => {
                (self.on_event)(Event::Refused(error.to_string()));
                false
            }
            None => false,
        }
    }

    /// A high-priority idle runs before GTK handles the next event.
    fn await_event_over(self: &Rc<Self>) {
        let awaited = self.tell(|session| session.awaits_event_over()) == Some(true);
        if !awaited || self.event_ends.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local_full(glib::Priority::HIGH, move || {
            if let Some(text) = weak.upgrade() {
                text.event_ends.set(false);
                text.tell(Session::event_over);
            }
            glib::ControlFlow::Break
        });
    }

    /// What the buffer does not say about typing.
    fn wire_input(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.view.connect_preedit_changed(move |_, preedit| {
            if let Some(text) = weak.upgrade() {
                text.tell(|session| session.set_composing(!preedit.is_empty()));
                text.await_event_over();
            }
        });
        let interrupt = || {
            let weak = Rc::downgrade(self);
            move || {
                if let Some(text) = weak.upgrade() {
                    text.tell(Session::interrupt);
                }
            }
        };
        let focus = gtk::EventControllerFocus::new();
        let left = interrupt();
        // The buttons in the margin belong to the view, but typing ends there.
        focus.connect_is_focus_notify(move |focus| {
            if !focus.is_focus() {
                left();
            }
        });
        self.view.add_controller(focus);
        // Asking for a paste ends a word even if nothing arrives. The middle
        // button pastes what is selected elsewhere.
        let asked = interrupt();
        self.view.connect_paste_clipboard(move |_| asked());
        let middle = gtk::GestureClick::builder()
            .button(2)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let asked = interrupt();
        middle.connect_pressed(move |_, _, _, _| asked());
        self.view.add_controller(middle);
    }

    fn wire_actions(self: &Rc<Self>) {
        for name in [
            "undo", "redo", "cut", "copy", "paste", "all", "connect", "open",
        ] {
            let action = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(text) = weak.upgrade() {
                    text.act(name);
                }
            });
            self.actions.add_action(&action);
        }
        self.view
            .insert_action_group("notebook", Some(&self.actions));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let menu = key == gdk::Key::Menu
                || key == gdk::Key::F10 && state.contains(gdk::ModifierType::SHIFT_MASK);
            if menu && let Some(text) = weak.upgrade() {
                let buffer = text.view.buffer();
                let caret = buffer.iter_at_offset(buffer.cursor_position());
                text.open_menu(&caret, &text.view.iter_location(&caret));
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.view.add_controller(keys);
        for (button, press) in [
            (1, Self::press_with_control as fn(&Rc<Self>, _, _) -> bool),
            (3, Self::press_for_menu),
        ] {
            let click = gtk::GestureClick::builder()
                .button(button)
                .propagation_phase(gtk::PropagationPhase::Capture)
                .build();
            let weak = Rc::downgrade(self);
            click.connect_pressed(move |click, _, x, y| {
                let control = gdk::ModifierType::CONTROL_MASK;
                if let Some(text) = weak.upgrade()
                    && (button != 1 || click.current_event_state().contains(control))
                {
                    let place = text.view.window_to_buffer_coords(
                        gtk::TextWindowType::Widget,
                        x as i32,
                        y as i32,
                    );
                    if press(&text, place.0, place.1) {
                        click.set_state(gtk::EventSequenceState::Claimed);
                    }
                }
            });
            self.view.add_controller(click);
        }
    }

    /// Ctrl and a click on connected notes open their passages.
    fn press_with_control(self: &Rc<Self>, x: i32, y: i32) -> bool {
        let at = self.view.iter_at_location(x, y).map(|at| at.offset());
        let connected =
            at.filter(|at| self.notebook().is_some_and(|n| n.section_at(*at).is_some()));
        if let Some(at) = connected {
            (self.on_event)(Event::Open(at));
        }
        connected.is_some()
    }

    fn press_for_menu(self: &Rc<Self>, x: i32, y: i32) -> bool {
        let at = self.view.iter_at_location(x, y);
        let at = at.unwrap_or_else(|| self.view.buffer().end_iter());
        self.open_menu(&at, &gdk::Rectangle::new(x, y, 1, 1));
        true
    }

    /// Opens the menu for the text at `at`, beside a place in the buffer.
    fn open_menu(&self, at: &gtk::TextIter, place: &gdk::Rectangle) {
        self.menu_at.set(at.offset());
        self.update_actions();
        let menu = gio::Menu::new();
        for (label, name) in [
            ("Undo notebook change", "undo"),
            ("Redo notebook change", "redo"),
            ("Cut", "cut"),
            ("Copy", "copy"),
            ("Paste", "paste"),
            ("Select all", "all"),
            ("Connect passage…", "connect"),
            ("Open connected passage", "open"),
        ] {
            menu.append(Some(label), Some(&format!("notebook.{name}")));
        }
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        popover.set_parent(&self.view);
        let (x, y) =
            self.view
                .buffer_to_window_coords(gtk::TextWindowType::Widget, place.x(), place.y());
        popover.set_pointing_to(Some(&gdk::Rectangle::new(
            x,
            y,
            place.width().max(1),
            place.height(),
        )));
        popover.connect_closed(|popover| popover.unparent());
        popover.popup();
    }

    fn act(self: &Rc<Self>, name: &str) {
        let buffer = self.view.buffer();
        let clipboard = self.view.clipboard();
        match name {
            "undo" => self.step(false),
            "redo" => self.step(true),
            "cut" => buffer.cut_clipboard(&clipboard, true),
            "copy" => buffer.copy_clipboard(&clipboard),
            "paste" => {
                self.tell(Session::interrupt);
                buffer.paste_clipboard(&clipboard, None, true);
            }
            "all" => buffer.select_range(&buffer.start_iter(), &buffer.end_iter()),
            "connect" => (self.on_event)(Event::Connect),
            "open" => (self.on_event)(Event::Open(self.menu_at.get())),
            _ => unreachable!("the menu names no other action"),
        }
    }

    fn wire_view(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.scroll.vadjustment().connect_value_changed(move |_| {
            if let Some(text) = weak.upgrade()
                && !text.returning.get()
                && !text.quiet.get()
                && text.view.is_mapped()
            {
                (text.on_event)(Event::Moved);
            }
        });
        let weak = Rc::downgrade(self);
        self.view.connect_map(move |_| {
            if let Some(text) = weak.upgrade() {
                text.go_back();
            }
        });
    }

    /// Shows the text where the reader left it, once the view can.
    fn go_back(self: &Rc<Self>) {
        if !self.returning.get() || !self.view.is_mapped() || self.return_idle.borrow().is_some() {
            return;
        }
        let Some(top) = self.notebook().map(|notebook| notebook.top) else {
            return;
        };
        self.quietly(|| self.select_as_recorded());
        // GTK scrolls to a mark once the lines before it have a height. The
        // value of a scroll bar would be cut to what is known of the text now.
        let buffer = self.view.buffer();
        buffer.move_mark(&self.place, &buffer.iter_at_offset(top));
        self.view.scroll_to_mark(&self.place, 0.0, true, 0.0, 0.0);
        // On a fractional scale, a later layout can stop that partway. When all
        // have run, go the rest of the way at once.
        let weak = Rc::downgrade(self);
        let idle = glib::idle_add_local_once(move || {
            if let Some(text) = weak.upgrade() {
                text.return_idle.take();
                let place = text.view.buffer().iter_at_mark(&text.place);
                let y = text.view.iter_location(&place).y() + text.view.top_margin();
                text.quietly(|| text.scroll.vadjustment().set_value(f64::from(y)));
                text.returning.set(false);
            }
        });
        self.return_idle.replace(Some(idle));
    }

    /// What the reader does now goes before where they were.
    fn cancel_return(&self) {
        self.cancel_return_idle();
        self.returning.set(false);
    }

    fn cancel_return_idle(&self) {
        if let Some(idle) = self.return_idle.take() {
            idle.remove();
        }
    }

    /// GTK 4.22 can end an animation twice if the buffer changes while the view
    /// is unmapped. Setting the value that is there stops it before.
    fn stop_scrolling(&self) {
        for adjustment in [self.scroll.hadjustment(), self.scroll.vadjustment()] {
            adjustment.set_value(adjustment.value());
        }
    }
}

/// What the native checks look at.
#[cfg(feature = "smoke")]
impl Text {
    pub(super) fn can_step(&self, redo: bool) -> bool {
        let can = if redo {
            Session::can_redo
        } else {
            Session::can_undo
        };
        self.session.borrow().as_ref().is_some_and(can)
    }
}
