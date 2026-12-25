//! Opening a PDF, which may take a password and more than one try.
use super::*;

/// A PDF that can be read: unlocked, and with at least one page.
pub struct Document(pub(super) document::Document);

impl Document {
    pub fn title(&self) -> Option<String> {
        self.0
            .title()
            .map(String::from)
            .filter(|title| !title.trim().is_empty())
    }
}

pub enum Outcome {
    Opened(Document),
    /// `Loading::unlock` tries again; `refused` is a password that did not fit.
    Locked {
        refused: bool,
    },
    Failed(String),
}

/// A PDF being opened. Dropping it abandons the attempt.
pub struct Loading {
    load: Job<papers::JobLoad>,
    _annotations: Annotations,
}

type Annotations = Rc<RefCell<Option<Job<papers::JobAnnots>>>>;

impl Loading {
    /// `finished` is called again after every `unlock`.
    pub fn start(path: &std::path::Path, finished: impl Fn(Outcome) + 'static) -> Self {
        let load = papers::JobLoad::new();
        load.set_uri(gio::File::for_path(path).uri().as_str());
        let annotations = Annotations::default();
        let (finished, reading) = (Rc::new(finished), Rc::clone(&annotations));
        let load = Job::start(load, papers::JobPriority::PriorityUrgent, move |load| {
            finished(match load.is_succeeded() {
                Ok(()) => match load.loaded_document() {
                    Some(document) if document.n_pages() > 0 => {
                        let finished = Rc::clone(&finished);
                        reading.replace(read_annotations(document, move |document| {
                            finished(Outcome::Opened(document));
                        }));
                        return;
                    }
                    Some(_) => Outcome::Failed("This PDF has no readable pages.".into()),
                    None => Outcome::Failed("The PDF could not be opened.".into()),
                },
                Err(error) if error.matches(document::DocumentError::Encrypted) => {
                    Outcome::Locked {
                        refused: load.password().is_some(),
                    }
                }
                Err(error) => Outcome::Failed(error.to_string()),
            });
        });
        Self {
            load,
            _annotations: annotations,
        }
    }

    pub fn unlock(&self, password: &str) {
        // Papers keeps the encrypted document on its first job, and ignores the
        // password of a new one until that has failed too. Retry the same job.
        self.load.set_password(Some(password));
        self.load.repeat(papers::JobPriority::PriorityUrgent);
    }
}

/// Poppler lists the annotations of a page, links among them, when it is first
/// asked for them, and takes no lock. Papers asks from several threads as soon
/// as a document is shown. When two of them meet on a page, one frees what the
/// other is using, and the application crashes. So one job lists them all
/// before anything is shown.
fn read_annotations(
    document: document::Document,
    finished: impl Fn(Document) + 'static,
) -> Option<Job<papers::JobAnnots>> {
    if !document.is::<document::DocumentAnnotations>() {
        finished(Document(document));
        return None;
    }
    Some(Job::start(
        papers::JobAnnots::new(&document),
        papers::JobPriority::PriorityUrgent,
        move |_| finished(Document(document.clone())),
    ))
}
