//! What the shell says: passing notices, the banner, and the page that stands
//! in for a document.
use super::*;

impl Shell {
    pub(super) fn toast(&self, message: &str) {
        self.notify(message, adw::ToastPriority::Normal);
    }

    /// Feedback to an explicit action does not wait behind other notices.
    pub(super) fn action_error(&self, message: &str, error: impl std::fmt::Display) {
        self.notify(&format!("{message} {error}"), adw::ToastPriority::High);
    }

    fn notify(&self, message: &str, priority: adw::ToastPriority) {
        // Messages name files and quote parsers. None of them is markup.
        self.toasts.add_toast(
            adw::Toast::builder()
                .title(message)
                .use_markup(false)
                .priority(priority)
                .build(),
        );
    }

    pub(super) fn storage_error(&self, message: &str) {
        let banner: adw::Banner = self.object("save_banner");
        banner.set_title(&format!("Changes are not being saved. {message}"));
        banner.set_revealed(true);
    }

    pub(super) fn show_loading(&self) {
        let spinner = gtk::Spinner::builder()
            .spinning(true)
            .width_request(32)
            .height_request(32)
            .halign(gtk::Align::Center)
            .build();
        self.show_status("Opening your document…", "", None, &spinner);
    }

    /// Says why there is no document, and what the reader can do about it.
    pub(super) fn show_failure(&self, message: &str) {
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        actions.set_halign(gtk::Align::Center);
        for (label, action, class) in [
            ("Open another document", "win.open", "suggested-action"),
            ("Reading home", "win.home", "flat"),
        ] {
            let button = gtk::Button::builder()
                .label(label)
                .action_name(action)
                .css_classes([class, "home-open"])
                .build();
            actions.append(&button);
        }
        self.show_status(
            "Couldn’t open this document",
            message,
            Some("dialog-warning-symbolic"),
            &actions,
        );
    }

    fn show_status(
        &self,
        title: &str,
        description: &str,
        icon: Option<&str>,
        child: &impl IsA<gtk::Widget>,
    ) {
        if let Some(old) = self.content().child_by_name("status") {
            self.content().remove(&old);
        }
        let page = adw::StatusPage::builder()
            .title(title)
            .description(glib::markup_escape_text(description))
            .child(child)
            .build();
        page.set_icon_name(icon);
        self.content().add_named(&page, Some("status"));
        self.content().set_visible_child_name("status");
        self.offer_focus();
    }
}
