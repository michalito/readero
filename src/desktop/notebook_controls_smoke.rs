//! Native delegated actions and delayed clipboard delivery in the isolated driver.
use super::*;
use glib::subclass::prelude::*;

mod delayed {
    use super::*;
    use gdk::subclass::prelude::*;
    #[derive(Default)]
    pub struct Provider {
        pub release: RefCell<Option<async_channel::Receiver<()>>>,
        pub started: Cell<bool>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Provider {
        const NAME: &'static str = "ReaderoSmokeDelayedClipboard";
        type Type = super::DelayedClipboard;
        type ParentType = gdk::ContentProvider;
    }
    impl ObjectImpl for Provider {}
    impl ContentProviderImpl for Provider {
        fn formats(&self) -> gdk::ContentFormats {
            gdk::ContentFormats::new(&["text/plain;charset=utf-8"])
        }
        fn write_mime_type_future(
            &self,
            _: &str,
            stream: &gio::OutputStream,
            priority: glib::Priority,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = std::result::Result<(), glib::Error>> + 'static>,
        > {
            self.started.set(true);
            let release = self.release.borrow().clone().unwrap();
            let stream = stream.clone();
            Box::pin(async move {
                let _ = release.recv().await;
                stream
                    .write_all_future(b"LATE CLIPBOARD".to_vec(), priority)
                    .await
                    .map(|_| ())
                    .map_err(|(_, error)| error)
            })
        }
    }
}
glib::wrapper! {
    pub struct DelayedClipboard(ObjectSubclass<delayed::Provider>) @extends gdk::ContentProvider;
}
impl DelayedClipboard {
    fn install(clipboard: &gdk::Clipboard) -> (Self, async_channel::Sender<()>) {
        let provider: Self = glib::Object::new();
        let (send, receive) = async_channel::bounded(1);
        *provider.imp().release.borrow_mut() = Some(receive);
        clipboard.set_content(Some(&provider)).unwrap();
        (provider, send)
    }
    async fn started(&self) -> bool {
        for _ in 0..100 {
            if self.imp().started.get() {
                return true;
            }
            settle(10).await;
        }
        false
    }
}

impl Shell {
    pub(super) fn save_location_fixture(self: &Rc<Self>) {
        self.notebook_event(super::super::notebook::Event::SaveLocation);
    }

    pub(super) async fn check_passage_details(self: &Rc<Self>, id: &str) -> Value {
        let mut checks = json!({});
        let name = || self.notebook.passage(id).expect("saved passage").label;
        let initial = name();
        let insert = |entry: &gtk::Entry, text: &str| {
            entry.set_position(-1);
            let delegate = entry.delegate().unwrap().downcast::<gtk::Text>().unwrap();
            delegate.insert_text(text, &mut entry.position());
        };
        let entry = self.notebook.open_details(id);
        checks["passage_details_offer_the_name"] = json!(entry.text() == initial);
        insert(&entry, " and more");
        checks["passage_name_is_not_changed_with_every_key"] = json!(name() == initial);
        entry.emit_activate();
        let renamed = format!("{initial} and more");
        checks["passage_name_is_kept_on_enter"] = json!(name() == renamed);
        let row = self.notebook.passage_row(id).expect("row of the passage");
        checks["passage_row_says_the_new_name"] = json!(has_label(&row, &renamed));
        settle(150).await;
        self.notebook.step(false);
        checks["passage_name_is_undone_as_a_whole"] = json!(name() == initial);
        self.notebook.step(true);
        checks["passage_name_is_redone"] = json!(name() == renamed);
        checks["passage_keeps_its_row"] =
            json!(self.notebook.passage_row(id).as_ref() == Some(&row));
        self.notebook.step(false);

        let entry = self.notebook.open_details(id);
        entry.set_text("  ");
        entry.emit_activate();
        checks["passage_name_cannot_be_blank"] = json!(name() == initial);
        settle(150).await;

        let entry = self.notebook.open_details(id);
        insert(&entry, " before");
        let row = self.notebook.passage_row(id).expect("row of the passage");
        self.notebook
            .fixture(|notebook| notebook.connect(0, 2, id))
            .expect("a connection");
        click_button(&row, "Delete saved passage");
        settle(150).await;
        let question = self.window.visible_dialog();
        let question = question.and_downcast::<adw::AlertDialog>();
        checks["passage_name_survives_a_deletion_that_is_cancelled"] = json!(
            question.is_some_and(|question| click_button(&question, "Cancel"))
                && name() == format!("{initial} before")
        );
        settle(300).await;
        self.notebook.step(false);
        self.notebook.step(false);

        // What is being typed counts when the document is left.
        let entry = self.notebook.open_details(id);
        insert(&entry, " unfinished");
        self.notebook.settle();
        checks["unfinished_passage_name_is_kept"] =
            json!(name() == format!("{initial} unfinished"));
        self.notebook.step(false);
        settle(150).await;

        // The clipboard may answer when the details are closed.
        let entry = self.notebook.open_details(id);
        entry.grab_focus();
        let text = entry.delegate().unwrap().downcast::<gtk::Text>().unwrap();
        let clipboard = text.clipboard();
        let (provider, release) = DelayedClipboard::install(&clipboard);
        settle(50).await;
        text.emit_by_name::<()>("paste-clipboard", &[]);
        checks["passage_name_delayed_paste_started"] = json!(provider.started().await);
        self.notebook.settle();
        release.send(()).await.unwrap();
        settle(100).await;
        checks["late_paste_does_not_change_the_passage"] =
            json!(name() == initial && self.notebook.can_step(true));
        clipboard.set_text("");
        self.notebook.grab_focus();
        checks
    }

    pub(super) async fn check_clipboard_sessions(
        self: &Rc<Self>,
        directory: &std::path::Path,
    ) -> Value {
        let mut checks = json!({});
        let record = self.current.borrow().clone().unwrap();
        let buffer = self.notebook.editor().buffer();
        let before = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
        let (_provider, release) = self.begin_delayed_body_paste().await;
        let dialog = adw::AlertDialog::builder()
            .heading("Body clipboard guard fixture")
            .build();
        dialog.add_response("cancel", "Cancel");
        dialog.present(Some(&self.window));
        release.send(()).await.unwrap();
        settle(100).await;
        checks["body_modal_clipboard_cannot_edit_buffer_or_model"] = json!(
            buffer.text(&buffer.start_iter(), &buffer.end_iter(), true) == before
                && self.notebook.draft().as_deref().unwrap().text == before
        );
        dialog.close();
        settle(150).await;
        for mode in ["keyboard", "menu", "primary"] {
            if !self.notebook.panel().is_visible() {
                self.toggle_notebook();
            }
            settle(100).await;
            let old = self.notebook.editor().buffer();
            let before = old.text(&old.start_iter(), &old.end_iter(), true);
            let clipboard = if mode == "primary" {
                self.notebook.editor().primary_clipboard()
            } else {
                self.notebook.editor().clipboard()
            };
            let (provider, release) = DelayedClipboard::install(&clipboard);
            match mode {
                "keyboard" => self
                    .notebook
                    .editor()
                    .emit_by_name::<()>("paste-clipboard", &[]),
                "menu" => self
                    .notebook
                    .editor()
                    .activate_action("notebook.paste", None)
                    .unwrap(),
                _ => old.paste_clipboard(&clipboard, None, true),
            }
            checks[format!("{mode}_delayed_clipboard_started")] = json!(provider.started().await);
            // The same activation path used for a document switch installs a
            // different notebook, including a fresh buffer, before delivery.
            let other = directory.join(format!("clipboard-{mode}.md"));
            std::fs::write(
                &other,
                format!("# Clipboard {mode}\n\nSeparate notebook fixture."),
            )
            .unwrap();
            self.open(other);
            self.wait_ready().await;
            self.wait_notebook().await;
            let fresh = self.notebook.editor().buffer();
            release.send(()).await.unwrap();
            settle(100).await;
            checks[format!("{mode}_late_paste_cannot_mutate_new_document")] = json!(
                old != fresh
                    && fresh.char_count() == 0
                    && self.notebook.draft().as_deref().unwrap().text.is_empty()
            );
            checks[format!("{mode}_retired_buffer_rejects_delivery")] =
                json!(old.text(&old.start_iter(), &old.end_iter(), true) == before);
            self.open(record.path.clone());
            if let Ok(password) = std::env::var("READERO_SMOKE_PASSWORD") {
                self.unlock_fixture(&password).await;
            }
            self.wait_ready().await;
            self.wait_notebook().await;
            clipboard.set_text("");
        }
        checks
    }

    pub(super) async fn begin_delayed_body_paste(
        &self,
    ) -> (DelayedClipboard, async_channel::Sender<()>) {
        let result = DelayedClipboard::install(&self.notebook.editor().clipboard());
        self.notebook
            .editor()
            .emit_by_name::<()>("paste-clipboard", &[]);
        assert!(result.0.started().await, "delayed paste did not start");
        result
    }
}
