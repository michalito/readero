//! Closing the window, which waits until everything is saved.
use super::*;

impl Shell {
    pub(super) fn is_closing(&self) -> bool {
        self.closing.get()
    }

    pub(super) fn close(self: &Rc<Self>) {
        if self.closing.replace(true) {
            return;
        }
        self.queue_notebook();
        self.notebook.panel.set_sensitive(false);
        let mut record = self.record_for_save();
        let checkpoint = match self.surface.borrow().as_ref() {
            Some(surface) if record.is_some() => surface.checkpoint(),
            _ => None,
        };
        if let Some(timer) = self.save_timer.take() {
            timer.remove();
        }
        self.cancel_open();
        let shell = Rc::clone(self);
        glib::MainContext::default().spawn_local(async move {
            let result = async {
                if let Some(checkpoint) = checkpoint
                    && let Some(locator) = checkpoint.await?
                    && let Some(record) = record.as_mut()
                {
                    // Position notifications are suspended during Close. Keep
                    // the checkpoint in the live record as well as the save,
                    // so a failed save cannot make retry/reload use an old place.
                    record.locator = Some(locator.clone());
                    if let Some(current) = shell.current.borrow_mut().as_mut() {
                        current.locator = Some(locator);
                    }
                }
                shell.reading_state.save(record).await
            }
            .await;
            match result {
                Ok(()) => shell.finish_close(),
                Err(error) => {
                    shell.storage_error(&error.to_string());
                    shell.offer_to_stay();
                }
            }
        });
    }

    fn offer_to_stay(self: &Rc<Self>) {
        let dialog = adw::AlertDialog::builder()
            .heading("Your latest changes weren’t saved")
            .body("Keep open to preserve your drafts and retry. Closing anyway loses changes since the last successful save, including unsaved notebook text and references.")
            .build();
        dialog.add_responses(&[("stay", "Keep open"), ("close", "Close anyway")]);
        dialog.set_close_response("stay");
        let weak = Rc::downgrade(self);
        dialog.connect_response(None, move |_, response| {
            if let Some(s) = weak.upgrade() {
                if response == "close" {
                    s.finish_close();
                } else {
                    s.stay_open();
                }
            }
        });
        dialog.present(Some(&self.window));
    }

    fn stay_open(self: &Rc<Self>) {
        self.closing.set(false);
        self.notebook.panel.set_sensitive(true);
        self.notebook
            .editor
            .set_editable(self.notebook.draft().is_some());
        self.update_controls();
        if let Some(surface) = self.surface.borrow().as_ref() {
            surface.report();
        }
        self.arm_reload();
    }

    fn finish_close(&self) {
        self.discard_candidate(false);
        self.dispose_surface();
        self.window.destroy();
    }
}
