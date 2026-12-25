//! Work that Papers does on threads of its own.
use super::*;

/// A job, and what is to follow once it has finished. Papers lets go of a job on
/// the thread that ran it. Whatever is connected by then is dropped there, and
/// that belongs to this thread. So it is disconnected when this is dropped,
/// which also abandons a job that has not finished.
pub(super) struct Job<T: IsA<papers::Job>> {
    job: T,
    finished: Option<glib::SignalHandlerId>,
}

impl<T: IsA<papers::Job>> Job<T> {
    pub(super) fn start(
        job: T,
        priority: papers::JobPriority,
        finished: impl Fn(&T) + 'static,
    ) -> Self {
        let finished = Some(job.connect_finished(finished));
        job.scheduler_push_job(priority);
        Self { job, finished }
    }

    /// Runs the same job another time.
    pub(super) fn repeat(&self, priority: papers::JobPriority) {
        self.job.scheduler_push_job(priority);
    }
}

impl<T: IsA<papers::Job>> std::ops::Deref for Job<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.job
    }
}

impl<T: IsA<papers::Job>> Drop for Job<T> {
    fn drop(&mut self) {
        if let Some(finished) = self.finished.take() {
            self.job.disconnect(finished);
        }
        self.job.cancel();
    }
}
