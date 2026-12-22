use readero::{
    document::{Anchor, Locator},
    notebook::{Editor, Notebook, SavedPassage},
    passage::{Capture, PdfFragment, Quotation, Target, unique_match},
};

fn point() -> Locator {
    Locator {
        version: 1,
        anchor: Anchor::Pdf {
            page: 0,
            x: 10.0,
            y: 20.0,
            viewport_y: 24.0,
        },
    }
}
fn notebook() -> Notebook {
    let mut n = Notebook {
        text: "Before.\n\nLinked café 👩‍🔬.\n\nAfter.".into(),
        ..Notebook::default()
    };
    n.passages.push(SavedPassage {
        id: "source".into(),
        label: "Source".into(),
        locator: point(),
        quotation: None,
    });
    n.connect(9, 25, "source").unwrap();
    n
}

/// A position is compared with its stored form, so reading it back may not
/// round its last digit.
#[test]
fn stored_coordinates_read_back_exactly() {
    let mut locator = point();
    if let Anchor::Pdf { x, y, .. } = &mut locator.anchor {
        *x = 423.21999999999997;
        *y = 0.1 + 0.2;
    }
    let stored = serde_json::to_string(&locator).unwrap();
    assert_eq!(serde_json::from_str::<Locator>(&stored).unwrap(), locator);
}

#[test]
fn payload_v1_upgrades_without_inventing_quotations_or_sections() {
    let mut legacy = notebook();
    legacy.sections.clear();
    legacy.version = 1;
    let mut json = serde_json::to_value(&legacy).unwrap();
    json.as_object_mut().unwrap().remove("sections");
    let upgraded = serde_json::from_value::<Notebook>(json)
        .unwrap()
        .upgrade()
        .unwrap();
    assert_eq!(upgraded.version, 2);
    assert_eq!(upgraded.text, legacy.text);
    assert_eq!(upgraded.passages, legacy.passages);
    assert!(upgraded.sections.is_empty());
}

/// Code names follow CONTEXT.md; stored notebooks and the reader script keep
/// the payload v2 keys.
#[test]
fn saved_passages_keep_their_stored_and_bridge_keys() {
    let mut n = notebook();
    n.passages[0].quotation = Some(Quotation {
        quote: "words".into(),
        revision: "r1".into(),
        target: Target::Reflow {
            href: "chapter.xhtml".into(),
            cfi: "epubcfi(/6/2!/4/2,/1:0,/1:5)".into(),
            start: 0,
            end: 5,
            prefix: String::new(),
            suffix: String::new(),
        },
    });
    let json = serde_json::to_value(&n).unwrap();
    assert!(json.get("passages").is_none());
    let saved = &json["references"][0];
    assert_eq!(saved["passage"]["quote"], "words");
    assert!(saved.get("quotation").is_none());
    assert_eq!(serde_json::from_value::<Notebook>(json).unwrap(), n);
    let capture: Capture = serde_json::from_value(serde_json::json!({
        "locator": point(),
        "passage": serde_json::to_value(n.passages[0].quotation.as_ref().unwrap()).unwrap(),
    }))
    .unwrap();
    assert_eq!(Some(&capture.quotation), n.passages[0].quotation.as_ref());
}

#[test]
fn exact_quote_matching_rejects_ambiguous_and_overlapping_matches() {
    assert_eq!(unique_match("a word b word c", "word", "", ""), None);
    assert_eq!(unique_match("a word b word c", "word", "a ", " b"), Some(2));
    assert_eq!(unique_match("aaa", "aa", "", ""), None);
    assert_eq!(unique_match("é 🦉 word", "🦉", "é ", " word"), Some(3));
    assert_eq!(unique_match("word", "", "", ""), None);
}

#[test]
fn selection_validation_keeps_dom_utf16_distinct_from_notebook_characters() {
    let locator = Locator {
        version: 1,
        anchor: Anchor::Reflow {
            href: "chapter.xhtml".into(),
            cfi: "epubcfi(/6/2!/4/2/1:0)".into(),
            section: 0,
            fraction: 0.0,
            quote: String::new(),
            block: String::new(),
            block_offset: None,
            quote_offset: 0,
        },
    };
    let mut p = Quotation {
        quote: "🦉".into(),
        revision: "r1".into(),
        target: Target::Reflow {
            href: "chapter.xhtml".into(),
            cfi: "epubcfi(/6/2!/4/2,/1:0,/1:2)".into(),
            start: 0,
            end: 2,
            prefix: String::new(),
            suffix: String::new(),
        },
    };
    p.validate(&locator).unwrap();
    if let Target::Reflow { end, .. } = &mut p.target {
        *end = 1;
    }
    assert!(p.validate(&locator).is_err());
    assert!(p.validate(&point()).is_err());
}

#[test]
fn pdf_quote_validation_covers_fragments_in_order_with_page_separators() {
    let fragment = |page, quote: &str| PdfFragment {
        page,
        points: [10.0, 20.0, 80.0, 30.0],
        style: 0,
        quote: quote.into(),
        prefix: String::new(),
        suffix: String::new(),
    };
    let mut p = Quotation {
        quote: "First café.\n\u{c}Second 🦉.\n".into(),
        revision: "r1".into(),
        target: Target::Pdf {
            fragments: vec![fragment(0, "First café."), fragment(1, "Second 🦉.")],
        },
    };
    p.validate(&point()).unwrap();
    for invalid in [
        "Unrelated displayed quotation.",
        "Second 🦉. First café.",
        "First café.",
        "First café. unverified Second 🦉.",
        "Unverified First café. Second 🦉.",
        "First café. Second 🦉. Unverified",
    ] {
        p.quote = invalid.into();
        assert!(p.validate(&point()).is_err(), "accepted {invalid:?}");
    }
    p.target = Target::Pdf {
        fragments: vec![fragment(0, "aa"), fragment(1, "aa")],
    };
    p.quote = "aaa".into();
    assert!(p.validate(&point()).is_err(), "overlapping fragments");
    p.quote = "aa\n\naa".into();
    p.validate(&point()).unwrap();
}

#[test]
fn atomic_notebook_save_preserves_old_quote_text_and_ranges_on_failure() {
    use readero::{reading_state::ReadingState, state::Store};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.md");
    std::fs::write(&path, "# Source\n\nQuotation.").unwrap();
    let db = dir.path().join("reading.sqlite3");
    let state = ReadingState::start(db.clone());
    let record = state.document(path).wait().unwrap().record;
    let n = notebook();
    state
        .save_notebook(record.clone(), n.clone())
        .wait()
        .unwrap();
    let connection = rusqlite::Connection::open(&db).unwrap();
    connection.execute_batch("CREATE TRIGGER fail_notebook BEFORE INSERT ON notebooks BEGIN SELECT RAISE(FAIL, 'fixture'); END;").unwrap();
    let mut edited = Editor::new(n.clone());
    edited.edit(0, 0, "changed").unwrap();
    edited.rename("source", "changed").unwrap();
    assert!(
        state
            .save_notebook(record.clone(), edited.notebook().clone())
            .wait()
            .is_err()
    );
    assert_eq!(Store::open(&db).unwrap().notebook(&record).unwrap(), n);
}
