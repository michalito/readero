//! Real renderer selections and native notebook actions, in isolated test data.
use super::*;

const NOTES: &str = "My explanation → café 👩‍🔬.\n\nAnother thought.\n";

impl Shell {
    pub(super) async fn passage_script(&self, script: &str) -> Value {
        let view = match self.surface.borrow().as_ref() {
            Some(Surface::Reflow(reader)) => Some(reader.view.clone()),
            _ => None,
        };
        if let Some(view) = view {
            return view
                .evaluate_javascript_future(script, Some(crate::desktop::reflow::WORLD), None)
                .await
                .ok()
                .and_then(|v| serde_json::from_str(&v.to_str()).ok())
                .unwrap_or(Value::Null);
        }
        Value::Null
    }

    pub(super) async fn select_source_fixture(&self) -> String {
        let selected = match self.surface.borrow().as_ref() {
            Some(Surface::Pdf(pdf)) => {
                pdf.view().select_all();
                // Papers' own text of a selection runs one page's last word
                // into the next page's first.
                let document = pdf.model().document().expect("open PDF");
                let selector = document
                    .dynamic_cast_ref::<papers_document::Selection>()
                    .expect("selectable PDF");
                let pages: Vec<_> = pdf
                    .view()
                    .selections()
                    .iter()
                    .filter_map(|selection| {
                        let page = document.page(selection.page())?;
                        selector.selected_text(&page, selection.style(), &mut selection.rect())
                    })
                    .collect();
                Some(pages.join("\n"))
            }
            _ => None,
        };
        if let Some(selected) = selected {
            return selected;
        }
        self.passage_script(r#"JSON.stringify((() => {
            const docs = document.querySelector('foliate-paginator')?.getContents().map(c => c.doc) ?? Array.from(window.frames).map(f => f.document);
            const doc = docs.find(d => d.querySelector('p'));
            const range = doc.createRange();
            range.selectNodeContents(doc.querySelector('p'));
            const selection = doc.getSelection();
            selection.removeAllRanges(); selection.addRange(range);
            return range.toString();
        })())"#).await.as_str().unwrap_or_default().to_owned()
    }

    pub(super) async fn passage_is_highlighted(&self) -> bool {
        let pdf = match self.surface.borrow().as_ref() {
            Some(Surface::Pdf(pdf)) => Some(pdf.passage_highlighted()),
            _ => None,
        };
        if let Some(highlighted) = pdf {
            return highlighted;
        }
        self.passage_script("JSON.stringify((document.querySelector('foliate-paginator')?.getContents().map(c => c.doc.defaultView) ?? Array.from(window.frames)).some(f => f.CSS?.highlights?.has('readero-passage')))").await == true
    }

    pub(super) async fn delay_capture(&self) {
        self.passage_script(
            r#"JSON.stringify((() => {
            const capture = globalThis.readeroCaptureSelection;
            globalThis.smokeOriginalCapture = capture;
            globalThis.readeroCaptureSelection = async (...args) => {
                const result = capture(...args);
                await new Promise(resolve => globalThis.smokeReleaseCapture = resolve);
                return result;
            };
            return true;
        })())"#,
        )
        .await;
    }

    pub(super) async fn release_capture(&self) {
        self.passage_script(
            r#"JSON.stringify((() => {
            globalThis.readeroCaptureSelection = globalThis.smokeOriginalCapture;
            globalThis.smokeReleaseCapture?.(); return true;
        })())"#,
        )
        .await;
    }

    pub(super) async fn check_passages(
        self: &Rc<Self>,
        directory: &std::path::Path,
        restart: bool,
    ) -> Value {
        self.wait_notebook().await;
        if !self.notebook.panel().is_visible() {
            self.toggle_notebook();
        }
        settle(650).await;
        let mut checks = json!({});
        if restart {
            let draft = self.notebook.draft().as_deref().cloned().unwrap();
            checks["passage_restart_keeps_text_quote_and_connection"] = json!(
                draft.text == NOTES
                    && draft.passages.len() == 1
                    && draft.passages[0].quotation.is_some()
                    && draft.sections.len() == 1
                    && draft.sections[0].passages == [draft.passages[0].id.clone()]
            );
            if let Some(saved) = draft.passages.first() {
                let expected =
                    std::fs::read(directory.parent().unwrap().join("recovered-reference.json"))
                        .ok()
                        .and_then(|bytes| {
                            serde_json::from_slice::<readero::notebook::SavedPassage>(&bytes).ok()
                        });
                checks["recovered_target_survives_restart_exactly"] =
                    json!(expected.as_ref() == Some(saved));
                checks["recovered_target_restarts_without_contextual_scan"] =
                    json!(self.target_verifies_directly(saved).await);
                self.notebook.follow(&saved.id);
                settle(1200).await;
                checks["passage_restart_navigates_and_highlights"] = json!(
                    self.passage_is_highlighted().await && self.window.visible_dialog().is_none()
                );
            }
            return checks;
        }
        if matches!(self.surface.borrow().as_ref(), Some(Surface::Reflow(_))) {
            self.passage_script(include_str!("../../tests/passages.js"))
                .await;
            for _ in 0..100 {
                let result = self
                    .passage_script("JSON.stringify(globalThis.readeroPassageChecks ?? null)")
                    .await;
                if let Some(results) = result.as_object() {
                    checks["range_resolution_checks_completed"] =
                        json!(!results.contains_key("error"));
                    checks.as_object_mut().unwrap().extend(results.clone());
                    break;
                }
                settle(50).await;
            }
        }
        let buffer = self.notebook.editor().buffer();
        buffer.set_text(NOTES);
        let expected = self.select_source_fixture().await;
        settle(250).await;
        self.save_selection();
        settle(650).await;
        let captured = self.notebook.draft().as_deref().cloned().unwrap();
        checks["selected_quote_captured_exactly"] = json!(
            !expected.is_empty()
                && captured.passages.len() == 1
                && captured.passages[0]
                    .quotation
                    .as_ref()
                    .is_some_and(|p| p.quote == expected)
        );
        checks["capture_keeps_notebook_text"] = json!(captured.text == NOTES);
        let Some(saved) = captured.passages.first().cloned() else {
            self.snapshot(&directory.join("capture-failed.png")).await;
            return checks;
        };
        checks["saved_source_location_is_visible"] = json!(has_label(
            self.notebook.passage_list(),
            &saved.locator.label()
        ));
        checks.as_object_mut().unwrap().extend(
            self.check_passage_lifecycle(&saved)
                .await
                .as_object()
                .unwrap()
                .clone(),
        );
        // Put the original passage outside the visible list viewport. Saving
        // it again must reveal that exact row without disturbing the notes.
        self.notebook.fixture(|d| {
            for index in 0..20 {
                d.passages.push(readero::notebook::SavedPassage {
                    id: format!("scroll-fixture-{index}"),
                    label: format!("Scroll fixture {index}"),
                    locator: saved.locator.clone(),
                    quotation: None,
                });
            }
            Ok(())
        });
        settle(200).await;
        let list_adjustment = self
            .notebook
            .passage_list()
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
            .expect("saved passage scroll area")
            .vadjustment();
        list_adjustment.set_value(list_adjustment.upper() - list_adjustment.page_size());
        checks["duplicate_fixture_starts_offscreen"] = json!(list_adjustment.value() > 0.0);
        buffer.select_range(&buffer.iter_at_offset(5), &buffer.iter_at_offset(1));
        self.select_source_fixture().await;
        settle(200).await;
        // X11's primary selection can collapse the editor selection when the
        // source acquires it. Capture must preserve the state at invocation.
        let notebook_selection = (
            buffer.cursor_position(),
            buffer.iter_at_mark(&buffer.selection_bound()).offset(),
        );
        self.save_selection();
        settle(400).await;
        checks["identical_selection_deduplicated"] =
            json!(self.notebook.draft().as_deref().unwrap().passages.len() == 21);
        checks["duplicate_capture_selects_existing_passage"] = json!(
            self.notebook
                .passage_list()
                .selected_row()
                .is_some_and(|row| row.index() == 0)
        );
        checks["duplicate_capture_reveals_existing_passage"] = json!(
            self.notebook
                .passage_list()
                .row_at_index(0)
                .and_then(|row| row.compute_bounds(self.notebook.passage_list()))
                .is_some_and(|bounds| f64::from(bounds.y()) >= list_adjustment.value()
                    && f64::from(bounds.y() + bounds.height())
                        <= list_adjustment.value() + list_adjustment.page_size())
        );
        checks["duplicate_capture_preserves_notebook_selection"] = json!(
            (
                buffer.cursor_position(),
                buffer.iter_at_mark(&buffer.selection_bound()).offset(),
            ) == notebook_selection
        );
        checks["location_only_passage_is_distinguished"] =
            json!(has_label(self.notebook.passage_list(), "no quotation"));
        self.notebook.fixture(|d| {
            d.passages.retain(|r| r.id == saved.id);
            Ok(())
        });
        let end = NOTES
            .find('\n')
            .map(|at| NOTES[..at].chars().count() as i32)
            .unwrap();
        self.notebook.connect_to(&saved.id);
        self.settled_connections().await;
        checks["connection_controls_do_not_wait_for_background_layout"] = json!(has_label(
            self.notebook.panel(),
            "Select the notes to connect to"
        ));
        buffer.select_range(&buffer.start_iter(), &buffer.iter_at_offset(end));
        self.notebook.connect();
        settle(250).await;
        let section = self
            .notebook
            .draft()
            .as_deref()
            .unwrap()
            .sections
            .first()
            .cloned();
        checks["selected_notes_connected"] = json!(
            section
                .as_ref()
                .is_some_and(|s| s.start == 0 && s.end == end && s.passages == [saved.id.clone()])
        );
        let Some(section) = section else {
            return checks;
        };
        let expected_source = format!(
            "Open connected passage: {} — {}",
            saved.label,
            saved.locator.label()
        );
        checks["section_source_names_passage_and_location"] =
            json!(click_button(self.notebook.panel(), &expected_source));
        settle(800).await;
        self.snapshot(&directory.join("connected.png")).await;
        buffer.begin_user_action();
        buffer.insert(&mut buffer.start_iter(), "Before. ");
        buffer.end_user_action();
        checks["insertion_before_moves_section"] =
            json!(self.notebook.draft().as_deref().unwrap().sections[0].start == 8);
        self.notebook.step(false);
        checks["undo_keeps_text_and_range_together"] = json!(
            self.notebook
                .draft()
                .as_deref()
                .is_some_and(|d| d.text == NOTES && d.sections == [section.clone()])
        );
        buffer.begin_user_action();
        buffer.delete(&mut buffer.start_iter(), &mut buffer.iter_at_offset(end));
        buffer.insert(&mut buffer.start_iter(), "Rewritten thought.");
        buffer.end_user_action();
        checks["replacement_preserves_connection"] = json!(
            self.notebook
                .draft()
                .as_deref()
                .is_some_and(|d| d.sections.len() == 1
                    && d.sections[0].end == 18
                    && d.sections[0].passages == section.passages)
        );
        self.notebook.step(false);
        self.notebook.step(true);
        checks["redo_preserves_replacement_connection"] = json!(
            self.notebook
                .draft()
                .as_deref()
                .is_some_and(|d| d.text.starts_with("Rewritten thought.") && d.sections.len() == 1)
        );
        self.notebook.step(false);
        buffer.begin_user_action();
        buffer.delete(&mut buffer.start_iter(), &mut buffer.iter_at_offset(end));
        buffer.end_user_action();
        checks["deleting_linked_text_keeps_saved_passage"] = json!(
            self.notebook
                .draft()
                .as_deref()
                .is_some_and(|d| d.sections.is_empty() && d.passages.len() == 1)
        );
        self.notebook.step(false);
        checks["undo_restores_deleted_section"] = json!(
            self.notebook
                .draft()
                .as_deref()
                .is_some_and(|d| d.text == NOTES && d.sections == [section.clone()])
        );
        self.turn(true);
        settle(600).await;
        let before = self.record_for_save().and_then(|r| r.locator);
        self.notebook.open_section(0);
        settle(1200).await;
        checks["connected_section_navigates_and_highlights"] =
            json!(self.passage_is_highlighted().await && self.window.visible_dialog().is_none());
        self.snapshot(&directory.join("passage-opened.png")).await;
        self.step_history(false);
        settle(650).await;
        checks["back_restores_prior_reading_position"] =
            json!(self.record_for_save().and_then(|r| r.locator) == before);
        checks["navigation_clears_passage_highlight"] = json!(!self.passage_is_highlighted().await);
        self.notebook.follow(&saved.id);
        self.turn(true);
        settle(900).await;
        checks["new_navigation_cancels_pending_passage"] =
            json!(!self.passage_is_highlighted().await);
        if matches!(self.surface.borrow().as_ref(), Some(Surface::Reflow(_))) {
            let mode = self.current.borrow().as_ref().unwrap().settings.mode;
            self.change_settings(|settings| settings.mode = Mode::Pages);
            settle(500).await;
            self.notebook.follow(&saved.id);
            settle(800).await;
            self.passage_script(
                r#"JSON.stringify((() => {
                const doc = document.querySelector('foliate-paginator').getContents()[0].doc;
                doc.dispatchEvent(new doc.defaultView.KeyboardEvent('keydown', {key: 'PageDown'}));
                return true;
            })())"#,
            )
            .await;
            settle(400).await;
            checks["source_keyboard_navigation_clears_highlight"] =
                json!(!self.passage_is_highlighted().await);
            self.notebook.follow(&saved.id);
            settle(700).await;
            self.select_source_fixture().await;
            settle(150).await;
            let before = self.record_for_save().and_then(|r| r.locator);
            self.passage_script(
                r#"JSON.stringify((() => {
                const pages = document.querySelector('foliate-paginator');
                pages.scrollBy(pages.size * 0.8, pages.size * 0.8);
                pages.snap(-0.5, -0.5); return true;
            })())"#,
            )
            .await;
            settle(600).await;
            let (available, sensitive, _) = self.words_probe();
            checks["touch_snap_moves_reader"] =
                json!(self.record_for_save().and_then(|r| r.locator) != before);
            checks["touch_snap_invalidates_capture_and_highlight"] =
                json!(!available && !sensitive && !self.passage_is_highlighted().await);

            // Never synthesize input on an existing desktop session. The
            // wrapper marks only its own private Xvfb runs for this fixture.
            if std::env::var_os("READERO_SMOKE_PRIVATE_X11").is_some() {
                self.notebook.follow(&saved.id);
                settle(650).await;
                if let Some(Surface::Reflow(reader)) = self.surface.borrow().as_ref() {
                    reader.view.grab_focus();
                }
                self.passage_script(r#"JSON.stringify((() => {
                const pages = document.querySelector('foliate-paginator');
                const doc = pages.getContents()[0].doc;
                const link = doc.createElement('a'); link.href = '#smoke-link-target';
                link.textContent = 'Internal link fixture'; link.id = 'smoke-link-target';
                doc.body.prepend(link); link.focus();
                link.addEventListener('click', event => globalThis.smokeTrustedLink = event.isTrusted);
                const next = pages.next.bind(pages);
                pages.next = async () => { await new Promise(resolve => globalThis.smokeReleaseLayout = resolve); return next(); };
                readeroCommand({type:'next'}); return true;
            })())"#).await;
                settle(150).await;
                self.select_source_fixture().await;
                settle(100).await;
                self.passage_script("JSON.stringify((document.querySelector('foliate-paginator').getContents()[0].doc.getElementById('smoke-link-target').focus(),true))").await;
                self.press(&["Return"]).await;
                checks["internal_link_fixture_is_trusted"] = json!(
                    self.passage_script("JSON.stringify(globalThis.smokeTrustedLink === true)")
                        .await
                        == true
                );
                checks["queued_internal_link_immediately_invalidates_capture"] =
                    json!(!self.words_probe().0);
                self.passage_script("JSON.stringify((globalThis.smokeReleaseLayout(),true))")
                    .await;
                settle(650).await;
            }
            self.change_settings(|settings| settings.mode = Mode::Scroll);
            settle(650).await;
            self.notebook.follow(&saved.id);
            settle(700).await;
            checks["continuous_programmatic_passage_restore_keeps_highlight"] =
                json!(self.passage_is_highlighted().await);
            self.select_source_fixture().await;
            settle(150).await;
            let moved = self
                .passage_script(
                    r#"JSON.stringify((() => {
                const element = document.querySelector('.continuous');
                const before = element.scrollTop; element.scrollTop += 240;
                return element.scrollTop !== before;
            })())"#,
                )
                .await;
            settle(350).await;
            let (available, sensitive, _) = self.words_probe();
            checks["continuous_scrollbar_fixture_moves"] = moved;
            checks["continuous_scrollbar_invalidates_selection"] = json!(!available && !sensitive);
            checks["continuous_scrollbar_clears_passage_highlight"] =
                json!(!self.passage_is_highlighted().await);
            self.save_selection();
            checks["continuous_stale_capture_cannot_restart"] = json!(!self.words_probe().2);
            self.select_source_fixture().await;
            settle(150).await;
            checks["continuous_fresh_selection_after_scroll_is_available"] =
                json!(self.words_probe().1);
            checks["continuous_layout_controls_completed"] = json!(false);
            self.passage_script(include_str!("../../tests/views.js"))
                .await;
            for _ in 0..300 {
                let result = self
                    .passage_script("JSON.stringify(globalThis.readeroViewChecks ?? null)")
                    .await;
                if let Some(results) = result.as_object() {
                    checks["continuous_layout_controls_completed"] =
                        json!(!results.contains_key("error"));
                    checks.as_object_mut().unwrap().extend(results.clone());
                    break;
                }
                settle(50).await;
            }
            self.change_settings(|settings| settings.mode = mode);
            settle(500).await;
        }
        let pdf = match self.surface.borrow().as_ref() {
            Some(Surface::Pdf(pdf)) => Some(Rc::clone(pdf)),
            _ => None,
        };
        if let Some(pdf) = pdf {
            let settings = self.current.borrow().as_ref().unwrap().settings.clone();
            self.change_settings(|settings| {
                settings.mode = Mode::Pages;
                settings.pdf_sizing = "page".into();
            });
            self.notebook.follow(&saved.id);
            settle(800).await;
            pdf.turn(true);
            settle(350).await;
            pdf.view().select_all();
            settle(100).await;
            let (available, sensitive, _) = self.words_probe();
            checks["pdf_saved_follow_fixture_has_different_source_selection"] =
                json!(available && sensitive);
            self.notebook.follow(&saved.id);
            settle(650).await;
            let (available, sensitive, _) = self.words_probe();
            checks["pdf_saved_follow_invalidates_previous_capture"] =
                json!(!available && !sensitive);
            checks["pdf_saved_follow_preserves_verified_highlight"] =
                json!(self.passage_is_highlighted().await);
            let initial_page = pdf.model().page();
            pdf.turn(true);
            let turned_page = pdf.model().page();
            checks["pdf_immediate_save_keeps_announced_page"] = json!(
                turned_page != initial_page
                    && matches!(self.record_for_save().and_then(|r| r.locator),
                        Some(Locator { anchor: Anchor::Pdf { page, .. }, .. }) if page == turned_page)
            );
            self.bookmark();
            pdf.turn(true);
            let latest_page = pdf.model().page();
            self.change_settings(|settings| settings.pdf_sizing = "width".into());
            checks["pdf_immediate_settings_keeps_latest_page"] = json!(
                latest_page != turned_page
                    && matches!(Some(pdf.location()),
                        Some(Locator { anchor: Anchor::Pdf { page, .. }, .. }) if page == latest_page)
            );
            settle(500).await;
            checks["pdf_deferred_samples_do_not_restore_previous_page"] = json!(
                pdf.model().page() == latest_page
                    && matches!(Some(pdf.location()),
                        Some(Locator { anchor: Anchor::Pdf { page, .. }, .. }) if page == latest_page)
            );
            let document_id = self.current.borrow().as_ref().unwrap().id.clone();
            let bookmarks = self.reading_state.bookmarks(document_id).await.unwrap();
            checks["pdf_immediate_bookmark_persists_announced_page"] = json!(
                bookmarks.iter().any(|bookmark|
                    matches!(bookmark.locator.anchor, Anchor::Pdf { page, .. } if page == turned_page))
            );
            for bookmark in bookmarks {
                self.reading_state
                    .remove_bookmark(bookmark.id)
                    .await
                    .unwrap();
            }
            self.notebook.follow(&saved.id);
            settle(800).await;
            pdf.view().select_all();
            settle(100).await;
            let position = (pdf.model().page(), pdf.scroll().vadjustment().value());
            let (available, sensitive, _) = self.words_probe();
            checks["pdf_keyboard_fixture_has_selection"] =
                json!(pdf.view().has_selection() && available && sensitive);
            // This is the Papers action used by PageDown/PageUp. It does not
            // emit a wheel event or necessarily change the native selection.
            pdf.view()
                .emit_scroll(gtk::ScrollType::PageForward, gtk::Orientation::Vertical);
            settle(400).await;
            checks["pdf_keyboard_action_moves_reader"] =
                json!((pdf.model().page(), pdf.scroll().vadjustment().value()) != position);
            let (available, sensitive, _) = self.words_probe();
            checks["pdf_keyboard_navigation_invalidates_selection"] =
                json!(!available && !sensitive);
            self.save_selection();
            checks["pdf_keyboard_navigation_prevents_stale_capture"] = json!(!self.words_probe().2);
            settle(200).await;
            self.notebook.follow(&saved.id);
            settle(800).await;
            checks["pdf_programmatic_passage_restore_keeps_highlight"] =
                json!(pdf.passage_highlighted());
            pdf.view()
                .emit_scroll(gtk::ScrollType::PageForward, gtk::Orientation::Vertical);
            settle(250).await;
            checks["pdf_keyboard_navigation_clears_highlight"] = json!(!pdf.passage_highlighted());
            pdf.view()
                .emit_scroll(gtk::ScrollType::PageBackward, gtk::Orientation::Vertical);
            settle(250).await;
            checks["pdf_keyboard_return_does_not_restore_old_highlight"] =
                json!(!pdf.passage_highlighted());
            self.notebook.follow(&saved.id);
            pdf.view()
                .emit_scroll(gtk::ScrollType::PageForward, gtk::Orientation::Vertical);
            settle(800).await;
            checks["pdf_keyboard_navigation_cancels_pending_passage"] =
                json!(!pdf.passage_highlighted());
            self.change_settings(|settings| {
                settings.mode = Mode::Scroll;
                settings.pdf_sizing = "custom".into();
                settings.pdf_scale = 2.0;
            });
            settle(500).await;
            for (axis, adjustment) in [
                ("vertical", pdf.scroll().vadjustment()),
                ("horizontal", pdf.scroll().hadjustment()),
            ] {
                self.notebook.follow(&saved.id);
                settle(800).await;
                pdf.view().select_all();
                settle(100).await;
                let (available, sensitive, _) = self.words_probe();
                checks[format!("pdf_{axis}_scrollbar_fixture_has_selection")] =
                    json!(pdf.view().has_selection() && available && sensitive);
                let move_adjustment = || {
                    let before = adjustment.value();
                    let maximum = adjustment.upper() - adjustment.page_size();
                    let next = if before + 80.0 <= maximum {
                        before + 80.0
                    } else {
                        before - 80.0
                    };
                    adjustment.set_value(next.max(adjustment.lower()));
                    (adjustment.value() - before).abs() > 1.0
                };
                checks[format!("pdf_{axis}_scrollbar_moves_reader")] = json!(move_adjustment());
                settle(100).await;
                let (available, sensitive, _) = self.words_probe();
                checks[format!("pdf_{axis}_scrollbar_invalidates_selection")] =
                    json!(!available && !sensitive);
                self.save_selection();
                checks[format!("pdf_{axis}_scrollbar_prevents_stale_capture")] =
                    json!(!self.words_probe().2);
                self.notebook.follow(&saved.id);
                settle(800).await;
                checks[format!("pdf_{axis}_scrollbar_programmatic_restore_keeps_highlight")] =
                    json!(pdf.passage_highlighted());
                let before = adjustment.value();
                move_adjustment();
                adjustment.set_value(before);
                checks[format!("pdf_{axis}_scrollbar_return_does_not_restore_highlight")] =
                    json!(!pdf.passage_highlighted());
                self.notebook.follow(&saved.id);
                move_adjustment();
                settle(800).await;
                checks[format!("pdf_{axis}_scrollbar_cancels_pending_passage")] =
                    json!(!pdf.passage_highlighted());
                pdf.view().select_all();
                settle(100).await;
                checks[format!("pdf_{axis}_scrollbar_new_selection_is_available")] =
                    json!(self.words_probe().1);
            }
            self.change_settings(|current| *current = settings);
            settle(500).await;
        }
        self.save_location_fixture();
        let second = self
            .notebook
            .draft()
            .as_deref()
            .unwrap()
            .passages
            .last()
            .unwrap()
            .id
            .clone();
        buffer.select_range(&buffer.start_iter(), &buffer.iter_at_offset(end));
        self.notebook.connect();
        settle(150).await;
        let picker = self
            .window
            .visible_dialog()
            .and_downcast::<adw::AlertDialog>();
        checks["notes_first_opens_passage_picker"] = json!(
            picker
                .as_ref()
                .is_some_and(|d| d.heading().as_deref() == Some("Connect a saved passage"))
        );
        if let Some(picker) = picker {
            let scroll = picker
                .extra_child()
                .and_downcast::<gtk::ScrolledWindow>()
                .unwrap();
            // GtkScrolledWindow wraps non-scrollable content in a viewport.
            let mut child = scroll.child().unwrap();
            if let Some(viewport) = child.downcast_ref::<gtk::Viewport>() {
                child = viewport.child().unwrap();
            }
            if let Some(button) = child.last_child().and_downcast::<gtk::Button>() {
                button.emit_clicked();
            }
        }
        settle(200).await;
        checks["one_section_accepts_multiple_passages"] = json!(
            self.notebook.draft().as_deref().unwrap().sections[0]
                .passages
                .len()
                == 2
        );
        self.notebook.open_section(0);
        settle(150).await;
        let picker = self
            .window
            .visible_dialog()
            .and_downcast::<adw::AlertDialog>();
        checks["multiple_connections_offer_choice"] = json!(
            picker
                .as_ref()
                .is_some_and(|d| d.heading().as_deref() == Some("Open connected passage"))
        );
        if let Some(picker) = picker {
            click_button(&picker, "Cancel");
        }
        settle(200).await;
        self.notebook.fixture(|d| {
            d.sections.clear();
            d.connect(0, 2, &saved.id)?;
            d.connect(3, 5, &second)
        });
        settle(200).await;
        checks["same_line_sections_share_passage_chooser"] = json!(click_button(
            self.notebook.panel(),
            "Choose from 2 connected passages"
        ));
        settle(150).await;
        let picker = self
            .window
            .visible_dialog()
            .and_downcast::<adw::AlertDialog>();
        checks["same_line_chooser_opens"] = json!(
            picker
                .as_ref()
                .is_some_and(|d| d.heading().as_deref() == Some("Open connected passage"))
        );
        if let Some(picker) = picker {
            click_button(&picker, "Cancel");
        }
        self.notebook.step(false);
        settle(200).await;
        self.notebook.delete_passage(&second);
        settle(150).await;
        let deletion = self
            .window
            .visible_dialog()
            .and_downcast::<adw::AlertDialog>();
        checks["connected_passage_deletion_requires_explicit_choice"] = json!(
            deletion
                .as_ref()
                .is_some_and(|d| d.body().contains("1 notebook"))
        );
        if let Some(deletion) = deletion {
            click_button(&deletion, "Delete and disconnect");
        }
        settle(200).await;
        checks["deleting_passage_preserves_prose_and_other_connections"] = json!(
            self.notebook
                .draft()
                .as_deref()
                .is_some_and(|d| d.text == NOTES
                    && d.passages.len() == 1
                    && d.sections[0].passages == [saved.id.clone()])
        );
        self.notebook.fixture(|d| {
            let quotation = d.passages[0].quotation.as_mut().unwrap();
            quotation
                .quote
                .replace_range(..quotation.quote.chars().next().unwrap().len_utf8(), "§");
            if let readero::passage::Target::Pdf { fragments } = &mut quotation.target {
                let quote = &mut fragments[0].quote;
                quote.replace_range(..quote.chars().next().unwrap().len_utf8(), "§");
            }
            Ok(())
        });
        self.notebook.follow(&saved.id);
        settle(800).await;
        let missing = self
            .window
            .visible_dialog()
            .and_downcast::<adw::AlertDialog>();
        checks["missing_quote_keeps_connections_and_offers_relink"] = json!(
            missing
                .as_ref()
                .is_some_and(|d| d.heading().as_deref() == Some("Passage needs relinking"))
                && self.notebook.draft().as_deref().unwrap().sections.len() == 1
        );
        if let Some(missing) = missing {
            click_button(&missing, "Relink to selected text");
        }
        settle(250).await;
        self.select_source_fixture().await;
        settle(200).await;
        self.save_selection();
        settle(400).await;
        let relink = self
            .window
            .visible_dialog()
            .and_downcast::<adw::AlertDialog>();
        checks["relink_previews_changed_quotation"] =
            json!(relink.as_ref().is_some_and(|d| d.heading().as_deref()
                == Some("Replace the saved quotation?")
                && d.body().contains("Saved:")
                && d.body().contains("Selected:")));
        // All confirmation dismissals must leave ordinary capture mode, while
        // preserving the old quotation and connection until explicit acceptance.
        if let Some(relink) = relink {
            click_button(&relink, "Cancel");
        }
        settle(150).await;
        let missing_reference = self.notebook.draft().as_deref().unwrap().passages[0].clone();
        checks["relink_cancel_leaves_normal_capture_mode"] = json!(
            !self.notebook.relinking().is_some()
                && missing_reference
                    .quotation
                    .as_ref()
                    .unwrap()
                    .quote
                    .starts_with('§')
        );
        // The answer comes when the reader has gone on to read in Focus.
        self.notebook.follow(&saved.id);
        self.toggle_focus();
        settle(650).await;
        if let Some(dialog) = self
            .window
            .visible_dialog()
            .and_downcast::<adw::AlertDialog>()
        {
            click_button(&dialog, "Relink to selected text");
        }
        settle(300).await;
        checks["relinking_is_never_pending_unseen"] = json!(
            self.notebook.relinking().is_some() && self.notebook.is_open() && !self.focus.get()
        );
        self.notebook.cancel_task();
        let document = self.current.borrow().clone().expect("open document");
        if document.format == Format::Markdown {
            // Nor while the document is read again, when Focus cannot be left.
            self.notebook.follow(&saved.id);
            self.toggle_focus();
            settle(650).await;
            crate::desktop::reflow::delay_next_start(1500);
            self.reload(document.path);
            settle(500).await;
            let reading_again = !self.can_interact();
            let dialog = self.window.visible_dialog();
            let dialog = dialog.and_downcast::<adw::AlertDialog>();
            let answered =
                dialog.is_some_and(|dialog| click_button(&dialog, "Relink to selected text"));
            settle(200).await;
            checks["relinking_waits_for_the_notebook_to_be_seen"] =
                json!(reading_again && answered && self.notebook.relinking().is_none());
            for _ in 0..100 {
                if self.can_interact() {
                    break;
                }
                settle(50).await;
            }
            settle(500).await;
            self.toggle_focus();
            settle(300).await;
        }
        for dismissal in ["close", "escape_pending", "hide"] {
            self.notebook.follow(&saved.id);
            settle(650).await;
            if let Some(dialog) = self
                .window
                .visible_dialog()
                .and_downcast::<adw::AlertDialog>()
            {
                click_button(&dialog, "Relink to selected text");
            }
            settle(150).await;
            self.select_source_fixture().await;
            settle(150).await;
            let delayed = dismissal == "escape_pending"
                && matches!(self.surface.borrow().as_ref(), Some(Surface::Reflow(_)));
            if delayed {
                self.delay_capture().await;
            }
            if dismissal == "hide" {
                self.toggle_notebook();
                self.toggle_notebook();
            } else {
                self.save_selection();
            }
            settle(200).await;
            if delayed {
                checks["cancelled_relink_fixture_has_pending_capture"] =
                    json!(self.words_probe().2);
                self.notebook.cancel_task();
                self.release_capture().await;
            } else if let Some(dialog) = self
                .window
                .visible_dialog()
                .and_downcast::<adw::AlertDialog>()
            {
                dialog.close();
            }
            settle(200).await;
            checks[format!("relink_{dismissal}_preserves_reference_without_new_capture")] = json!(
                !self.notebook.relinking().is_some()
                    && !self.words_probe().2
                    && self.window.visible_dialog().is_none()
                    && self.notebook.draft().as_deref().unwrap().passages
                        == [missing_reference.clone()]
            );
        }
        if matches!(self.surface.borrow().as_ref(), Some(Surface::Reflow(_))) {
            let mut other = missing_reference.clone();
            other.id = "other-relink-intent".into();
            self.notebook.fixture(|d| {
                d.passages.push(other.clone());
                Ok(())
            });
            self.notebook.follow(&saved.id);
            settle(600).await;
            if let Some(dialog) = self
                .window
                .visible_dialog()
                .and_downcast::<adw::AlertDialog>()
            {
                click_button(&dialog, "Relink to selected text");
            }
            settle(150).await;
            self.select_source_fixture().await;
            settle(150).await;
            self.delay_capture().await;
            self.save_selection();
            settle(150).await;
            self.notebook.follow(&other.id);
            settle(600).await;
            if let Some(dialog) = self
                .window
                .visible_dialog()
                .and_downcast::<adw::AlertDialog>()
            {
                click_button(&dialog, "Relink to selected text");
            }
            settle(150).await;
            self.release_capture().await;
            settle(200).await;
            checks["changed_relink_target_rejects_previous_capture_reply"] = json!(
                self.window.visible_dialog().is_none()
                    && !self.words_probe().2
                    && self.notebook.relinking().is_some()
                    && self.notebook.draft().as_deref().unwrap().passages
                        == [missing_reference.clone(), other.clone()]
            );
            self.notebook.cancel_task();
            self.notebook.fixture(|d| {
                d.passages.retain(|r| r.id != other.id);
                Ok(())
            });
        }
        self.select_source_fixture().await;
        settle(150).await;
        self.save_selection();
        settle(350).await;
        checks["ordinary_capture_after_cancel_adds_without_relinking"] = json!(
            self.window.visible_dialog().is_none()
                && self.notebook.draft().as_deref().unwrap().passages.len() == 2
                && self.notebook.draft().as_deref().unwrap().passages[0] == missing_reference
        );
        self.notebook.step(false);
        self.notebook.follow(&saved.id);
        settle(650).await;
        if let Some(dialog) = self
            .window
            .visible_dialog()
            .and_downcast::<adw::AlertDialog>()
        {
            click_button(&dialog, "Relink to selected text");
        }
        settle(150).await;
        self.select_source_fixture().await;
        settle(150).await;
        self.save_selection();
        settle(300).await;
        if let Some(relink) = self
            .window
            .visible_dialog()
            .and_downcast::<adw::AlertDialog>()
        {
            click_button(&relink, "Replace passage with this selection");
        }
        settle(200).await;
        checks["explicit_relink_preserves_identity_and_connections"] =
            json!(self.notebook.draft().as_deref().is_some_and(
                |d| d.passages[0] == saved && d.sections[0].passages == [saved.id.clone()]
            ));
        checks["relink_new_target_has_no_old_failure"] = json!(!self.notebook.is_lost(&saved.id));
        self.notebook.step(false);
        checks["relink_undo_restores_failed_target_status"] =
            json!(self.notebook.is_lost(&saved.id));
        checks["relink_is_undoable"] = json!(
            self.notebook.draft().as_deref().unwrap().passages[0]
                .quotation
                .as_ref()
                .unwrap()
                .quote
                .starts_with('§')
        );
        self.notebook.step(true);
        checks["relink_redo_restores_verified_target_status"] =
            json!(!self.notebook.is_lost(&saved.id));
        self.notebook.step(false);
        self.notebook.fixture(|d| {
            d.passages[0].label.push_str(" renamed");
            Ok(())
        });
        checks["rename_keeps_exact_target_failure"] = json!(self.notebook.is_lost(&saved.id));
        self.notebook.step(false);
        checks["rename_undo_keeps_exact_target_failure"] = json!(self.notebook.is_lost(&saved.id));
        self.notebook.delete_passage(&saved.id);
        settle(150).await;
        if let Some(dialog) = self
            .window
            .visible_dialog()
            .and_downcast::<adw::AlertDialog>()
        {
            click_button(&dialog, "Delete and disconnect");
        }
        self.notebook.step(false);
        checks["undo_deleted_failed_target_restores_its_status_and_connections"] = json!(
            self.notebook.is_lost(&saved.id)
                && self.notebook.draft().as_deref().unwrap().sections[0].passages
                    == [saved.id.clone()]
        );
        // Simulate the source activation boundary used by same-document reload:
        // preserve the notebook/history, discard old-source classifications.
        let before_reload = self.notebook.draft().as_deref().cloned().unwrap();
        let current = self.current.borrow().clone();
        self.change_notebook(current);
        checks["same_source_activation_clears_old_failure_without_losing_notebook"] = json!(
            !self.notebook.is_lost(&saved.id)
                && self.notebook.draft().as_deref().unwrap().passages == before_reload.passages
        );
        // Restore the original successful relink after the rename branch replaced
        // its redo transaction, preserving the existing later fixture expectations.
        self.notebook.fixture(|d| {
            d.passages[0] = saved.clone();
            Ok(())
        });
        self.window.set_default_size(760, 480);
        settle(650).await;
        checks["connected_notebook_fits_small_window"] =
            json!(self.content().height() >= 180 && self.notebook.editor().height() >= 60);
        self.snapshot(&directory.join("connected-short.png")).await;
        self.window.set_default_size(1080, 820);
        self.notebook.fixture(|d| {
            d.disconnect(&section.id, &saved.id);
            Ok(())
        });
        checks["disconnect_preserves_text_and_passage"] = json!(
            self.notebook
                .draft()
                .as_deref()
                .is_some_and(|d| d.text == NOTES && d.sections.is_empty() && d.passages.len() == 1)
        );
        self.notebook.step(false);
        checks["undo_restores_connection"] = json!(
            self.notebook
                .draft()
                .as_deref()
                .is_some_and(|d| d.sections == [section])
        );
        if matches!(self.surface.borrow().as_ref(), Some(Surface::Pdf(_))) {
            let settings = self.current.borrow().as_ref().unwrap().settings.clone();
            for rotation in [0, 90, 180, 270] {
                self.change_settings(|s| {
                    s.rotation = rotation;
                    s.pdf_sizing = "page".into();
                });
                settle(400).await;
                self.select_source_fixture().await;
                settle(150).await;
                let captured = match self.surface.borrow().as_ref() {
                    Some(Surface::Pdf(pdf)) => {
                        pdf.capture_selection("rotation check").is_ok_and(|c| {
                            c.quotation.quote == expected
                                && pdf.resolve_passage(&c.quotation, "rotation check").is_ok()
                        })
                    }
                    _ => false,
                };
                checks[format!("pdf_selection_capability_at_{rotation}_degrees")] =
                    json!(if rotation == 0 {
                        captured
                    } else {
                        !captured && has_label(self.notebook.panel(), "Rotate upright to select")
                    });
                self.notebook.follow(&saved.id);
                settle(450).await;
                checks[format!("pdf_highlight_at_{rotation}_degrees")] = json!(
                    self.passage_is_highlighted().await && self.window.visible_dialog().is_none()
                );
                self.snapshot(&directory.join(format!("passage-rotation-{rotation}.png")))
                    .await;
            }
            self.save_selection();
            settle(350).await;
            checks["pdf_rotate_upright_action_enables_selection"] = json!(
                matches!(self.surface.borrow().as_ref(), Some(Surface::Pdf(pdf)) if pdf.model().rotation() == 0)
            );
            self.change_settings(|s| *s = settings);
            settle(300).await;
        }
        self.save_notebook();
        self.reading_state.barrier(Duration::ZERO).await.unwrap();
        let original = self.current.borrow().clone().unwrap();
        let fresh =
            readero::reading_state::ReadingState::start(directory.join("state/reading.sqlite3"));
        checks["passage_and_section_durable"] =
            json!(fresh.notebook(original).await.is_ok_and(|d| d.text == NOTES
                && d.passages == [saved.clone()]
                && d.sections.len() == 1));
        checks.as_object_mut().unwrap().extend(
            self.check_recovered_passage(directory)
                .await
                .as_object()
                .unwrap()
                .clone(),
        );
        if matches!(self.surface.borrow().as_ref(), Some(Surface::Reflow(_))) {
            self.passage_script(
                "JSON.stringify((globalThis.readeroResolvePassage=()=>({status:'unresolved'}),true))",
            )
            .await;
            self.notebook.follow(&saved.id);
            settle(400).await;
            checks["question_about_a_passage_is_open"] =
                json!(self.window.visible_dialog().is_some());
            self.change_notebook(None);
            settle(400).await;
            self.wait_notebook().await;
            checks["question_about_a_passage_goes_with_its_document"] =
                json!(self.window.visible_dialog().is_none());

            self.select_source_fixture().await;
            settle(150).await;
            self.delay_capture().await;
            self.save_selection();
            settle(100).await;
            let asked = self.words_probe().2;
            self.passage_script(
                r#"JSON.stringify((() => {
                    const pages = document.querySelector('foliate-paginator');
                    const docs = pages?.getContents().map(content => content.doc)
                        ?? Array.from(window.frames).map(frame => frame.document);
                    for (const doc of docs) doc.getSelection().removeAllRanges();
                    return true;
                })())"#,
            )
            .await;
            settle(250).await;
            let withdrawn = asked && !self.words_probe().2;
            // It may have to wait for another notice to go.
            let mut said = false;
            for _ in 0..120 {
                said = has_label(&self.window, "The selection changed");
                if said {
                    break;
                }
                settle(100).await;
            }
            checks["changed_selection_is_said"] = json!(withdrawn && said);
            self.release_capture().await;
        }
        checks
    }
}
