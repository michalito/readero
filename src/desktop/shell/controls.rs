//! The window around the document: what its parts do besides the commands.
use super::commands::Zoom;
use super::*;

impl Shell {
    pub(super) fn wire(self: &Rc<Self>) {
        self.wire_page_entry();
        self.wire_drops();
        // GTK starts with the focus on the first button. It is for the document,
        // or for the first choice of Home, once there is one.
        self.window.connect_show(|window| {
            gtk::prelude::GtkWindowExt::set_focus(window, gtk::Widget::NONE);
        });
        // By then, the dialog has given the focus back to what had it before, if
        // that is still there.
        let weak = Rc::downgrade(self);
        self.window.connect_visible_dialog_notify(move |window| {
            if window.visible_dialog().is_none()
                && let Some(s) = weak.upgrade()
            {
                if s.drop_focus_later.get() {
                    s.drop_focus();
                }
                s.offer_focus();
            }
        });
        let weak = Rc::downgrade(self);
        self.window.connect_is_active_notify(move |window| {
            if !window.is_active()
                && let Some(s) = weak.upgrade()
            {
                s.save();
            }
        });
        let weak = Rc::downgrade(self);
        self.window.connect_close_request(move |_| {
            if let Some(s) = weak.upgrade() {
                s.close();
            }
            glib::Propagation::Stop
        });
        let weak = Rc::downgrade(self);
        self.object::<adw::Banner>("save_banner")
            .connect_button_clicked(move |_| {
                if let Some(s) = weak.upgrade() {
                    s.save();
                }
            });
    }

    fn wire_page_entry(self: &Rc<Self>) {
        let entry: gtk::Entry = self.object("page_entry");
        let unknown = self.label("page_unknown");
        entry.connect_changed({
            let unknown = unknown.clone();
            move |entry| {
                entry.remove_css_class("error");
                unknown.set_visible(false);
            }
        });
        let weak = Rc::downgrade(self);
        entry.connect_activate(move |entry| {
            let Some(s) = weak.upgrade() else {
                return;
            };
            let target = s
                .surface
                .borrow()
                .as_ref()
                .and_then(|surface| surface.page_named(&entry.text()));
            let Some(target) = target else {
                entry.add_css_class("error");
                unknown.set_visible(true);
                return;
            };
            s.object::<gtk::MenuButton>("page_button").popdown();
            s.goto(target, true);
        });
    }

    /// A file can be dropped anywhere. The document and the notebook would take
    /// it for a link or for text, so the window is asked first.
    fn wire_drops(self: &Rc<Self>) {
        let drops = gtk::DropTarget::new(gio::File::static_type(), gdk::DragAction::COPY);
        drops.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        drops.connect_accept(move |_, drop| {
            // What is dragged from the document or the notebook is not a file.
            drop.drag().is_none()
                && drop.formats().contains_type(gio::File::static_type())
                && weak
                    .upgrade()
                    .is_some_and(|s| s.window.visible_dialog().is_none())
        });
        let weak = Rc::downgrade(self);
        drops.connect_drop(move |_, value, _, _| {
            let path = value.get::<gio::File>().ok().and_then(|file| file.path());
            match (weak.upgrade(), path) {
                (Some(s), Some(path)) => {
                    s.open(path);
                    true
                }
                _ => false,
            }
        });
        self.window.add_controller(drops);
    }

    /// PDF alone has numbered pages, and pictures of text without the text.
    pub(super) fn is_pdf(&self) -> bool {
        self.current
            .borrow()
            .as_ref()
            .is_some_and(|record| record.format == Format::Pdf)
    }

    pub(super) fn change_settings(self: &Rc<Self>, change: impl FnOnce(&mut Settings)) {
        if !self.can_interact() {
            return;
        }
        let Some(before) = self.current.borrow().as_ref().map(|r| r.settings.clone()) else {
            return;
        };
        let mut settings = before.clone();
        change(&mut settings);
        settings.normalize();
        if settings == before {
            return;
        }
        self.let_go_of_words();
        if let Some(record) = self.current.borrow_mut().as_mut() {
            record.settings = settings.clone();
        }
        if let Some(surface) = self.surface.borrow().as_ref() {
            surface.apply(&settings);
        }
        self.update_controls();
        self.schedule_save();
    }

    /// Enlarges the page of a PDF, and the text of anything else.
    pub(super) fn zoom(self: &Rc<Self>, zoom: Zoom) {
        let closer = matches!(zoom, Zoom::In);
        let scale = self
            .surface
            .borrow()
            .as_ref()
            .and_then(|surface| surface.zoomed(closer));
        self.change_settings(|settings| match (zoom, scale) {
            (Zoom::Reset, Some(_)) => settings.pdf_sizing = "width".into(),
            (Zoom::Reset, None) => settings.font_size = Settings::default().font_size,
            (_, Some(scale)) => {
                settings.pdf_sizing = "custom".into();
                settings.pdf_scale = scale;
            }
            (_, None) => settings.font_size += if closer { 1.0 } else { -1.0 },
        });
    }

    pub(super) fn toggle_caret(&self) {
        let enabled = self
            .surface
            .borrow()
            .as_ref()
            .is_some_and(|surface| surface.toggle_caret());
        self.toast(if enabled {
            "Keyboard text selection enabled; Shift+arrows selects text"
        } else {
            "Keyboard text selection disabled"
        });
    }

    pub(super) fn show_sidebar(&self, open: bool) {
        if !open && self.sidebar.has_focus() {
            // While it is still there. Once it is hidden, GTK gives the focus
            // to whatever comes next.
            if self.focus.get() {
                self.focus_document();
            } else {
                self.button("sidebar_button").grab_focus();
            }
        }
        self.sidebar.set_open(open);
    }

    pub(super) fn toggle_focus(self: &Rc<Self>) {
        if !self.can_interact() || self.surface.borrow().is_none() {
            return;
        }
        let focus = !self.focus.get();
        self.focus.set(focus);
        if focus {
            if !gtk::prelude::RootExt::focus(&self.window)
                .is_some_and(|widget| widget.is_ancestor(&self.content()))
            {
                self.focus_document();
            }
            self.sidebar_before_focus.set(self.sidebar.is_open());
            self.show_sidebar(false);
        } else if self.sidebar_before_focus.get() {
            // One that was opened during Focus stays as well.
            self.show_sidebar(true);
        }
        self.update_controls();
        self.show_notebook();
        if focus {
            self.save();
        }
    }

    pub(super) fn toggle_notebook(self: &Rc<Self>) {
        if !self.can_interact() || self.current.borrow().is_none() {
            return;
        }
        let open = !self.notebook.is_open();
        if self.focus.get() {
            self.toggle_focus();
        }
        self.notebook.set_wanted(open);
        self.show_notebook();
        if open {
            self.notebook.grab_focus();
        } else {
            self.save();
        }
    }

    /// Shows the notebook if the reader wants to see it, except in Focus.
    pub(super) fn show_notebook(&self) {
        let open =
            self.current.borrow().is_some() && !self.focus.get() && self.notebook.is_wanted();
        if !open && self.notebook.has_focus() {
            // While it is still there, as for the sidebar.
            self.button("notebook_button").grab_focus();
        }
        self.notebook.set_open(open);
    }

    /// The current document was changed from this one. A new version of the same
    /// document keeps its notebook, with what is being written in it.
    pub(super) fn change_notebook(&self, left: Option<DocumentRecord>) {
        let same = left
            .zip(self.current.borrow().as_ref())
            .is_some_and(|(mut left, current)| {
                // It may have been moved, or got its identity, since it was opened.
                self.reading_state.reconcile(&mut left);
                left.id == current.id || left.path == current.path
            });
        if same {
            self.notebook.source_changed();
        } else {
            self.close_passage_dialog();
            self.notebook.clear();
            self.show_notebook();
            self.load_notebook();
        }
        self.forget_words();
    }

    fn focus_document(&self) {
        if let Some(surface) = self.surface.borrow().as_ref() {
            surface.focus();
        }
    }

    /// The document on screen is left for another, or for Home. What comes next
    /// takes the focus, wherever it was. To be called before anything is hidden:
    /// GTK gives the focus of a hidden button to the next one it finds.
    pub(super) fn drop_focus(&self) {
        let dialog = self.window.visible_dialog().is_some();
        self.drop_focus_later.set(dialog);
        if !dialog {
            gtk::prelude::GtkWindowExt::set_focus(&self.window, gtk::Widget::NONE);
        }
    }

    /// What the content shows now takes the focus: the document, or the first
    /// button of another page. Not if something else in the window has it. A
    /// container around the content has it when GTK is at a loss. Behind a dialog
    /// nothing can take it. It is offered again afterwards.
    pub(super) fn offer_focus(&self) {
        let content = self.content();
        let focus = gtk::prelude::RootExt::focus(&self.window);
        if focus
            .is_some_and(|focus| focus.is_ancestor(&self.toasts) && !content.is_ancestor(&focus))
        {
            return;
        }
        if content.visible_child_name().as_deref() == Some("reader") {
            self.focus_document();
        } else if let Some(page) = content.visible_child() {
            page.child_focus(gtk::DirectionType::TabForward);
        }
    }
}
