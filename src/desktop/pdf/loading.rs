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
pub struct Loading(papers::JobLoad);

impl Loading {
    /// `finished` is called again after every `unlock`.
    pub fn start(path: &std::path::Path, finished: impl Fn(Outcome) + 'static) -> Self {
        let job = papers::JobLoad::new();
        job.set_uri(gio::File::for_path(path).uri().as_str());
        job.connect_finished(move |job| {
            finished(match job.is_succeeded() {
                Ok(()) => match job.loaded_document() {
                    Some(document) if document.n_pages() > 0 => Outcome::Opened(Document(document)),
                    Some(_) => Outcome::Failed("This PDF has no readable pages.".into()),
                    None => Outcome::Failed("The PDF could not be opened.".into()),
                },
                Err(error) if error.matches(document::DocumentError::Encrypted) => {
                    Outcome::Locked {
                        refused: job.password().is_some(),
                    }
                }
                Err(error) => Outcome::Failed(error.to_string()),
            });
        });
        job.scheduler_push_job(papers::JobPriority::PriorityUrgent);
        Self(job)
    }

    pub fn unlock(&self, password: &str) {
        // Papers keeps the encrypted document on its first job, and ignores the
        // password of a new one until that has failed too. Retry the same job.
        self.0.set_password(Some(password));
        self.0
            .scheduler_push_job(papers::JobPriority::PriorityUrgent);
    }
}

impl Drop for Loading {
    fn drop(&mut self) {
        self.0.cancel();
    }
}
