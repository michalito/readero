//! Following changes to the Markdown file that is being read.
use super::*;

/// Long enough for an editor to finish what it writes in several steps.
const PAUSE: Duration = Duration::from_millis(450);

#[derive(Default)]
pub(super) struct Watch {
    monitor: RefCell<Option<gio::FileMonitor>>,
    timer: RefCell<Option<glib::SourceId>>,
    /// The file has changed since it was shown. It waits for the pause, and for
    /// whatever else is being opened or closed.
    changed: RefCell<Option<PathBuf>>,
}

impl Watch {
    pub(super) fn stop(&self) {
        if let Some(monitor) = self.monitor.take() {
            monitor.cancel();
        }
        self.cancel_timer();
        self.changed.take();
    }

    /// Showing the change did not come about. It is tried again, unless there
    /// has been another one since.
    pub(super) fn try_again(&self, path: PathBuf) {
        self.changed.borrow_mut().get_or_insert(path);
    }

    fn cancel_timer(&self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }

    #[cfg(feature = "smoke")]
    pub(super) fn is_pending(&self) -> bool {
        self.changed.borrow().is_some()
    }

    #[cfg(feature = "smoke")]
    pub(super) fn is_watching(&self) -> bool {
        self.monitor
            .borrow()
            .as_ref()
            .is_some_and(|monitor| !monitor.is_cancelled())
    }
}

impl Shell {
    pub(super) fn watch_markdown(self: &Rc<Self>) {
        if self.watch.monitor.borrow().is_some() {
            return;
        }
        let path = self
            .current
            .borrow()
            .as_ref()
            .filter(|r| r.format == Format::Markdown)
            .map(|r| r.path.clone());
        let Some(path) = path else {
            return;
        };
        let Some(parent) = path.parent() else {
            return;
        };
        // Watching the directory survives atomic replacement and deletion of
        // the source, including replacements that cannot yet be rendered.
        let Ok(monitor) = gio::File::for_path(parent)
            .monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
        else {
            return;
        };
        let weak = Rc::downgrade(self);
        monitor.connect_changed(move |_, file, other, event| {
            if file.path().as_ref() != Some(&path)
                && other.and_then(gio::File::path).as_ref() != Some(&path)
            {
                return;
            }
            if matches!(
                event,
                gio::FileMonitorEvent::ChangesDoneHint
                    | gio::FileMonitorEvent::Changed
                    | gio::FileMonitorEvent::Renamed
                    | gio::FileMonitorEvent::Created
                    | gio::FileMonitorEvent::Deleted
                    | gio::FileMonitorEvent::MovedIn
                    | gio::FileMonitorEvent::MovedOut
            ) && let Some(s) = weak.upgrade()
            {
                s.schedule_reload(path.clone());
            }
        });
        self.watch.monitor.replace(Some(monitor));
    }

    fn schedule_reload(self: &Rc<Self>, path: PathBuf) {
        if !self.is_reading_markdown(&path) {
            return;
        }
        self.watch.changed.replace(Some(path));
        self.watch.cancel_timer();
        self.arm_reload();
    }

    /// Reloads after a pause if there is something to reload. To be called when
    /// whatever has kept it waiting is over.
    pub(super) fn arm_reload(self: &Rc<Self>) {
        if self.is_opening()
            || self.is_closing()
            || self.watch.changed.borrow().is_none()
            || self.watch.timer.borrow().is_some()
        {
            return;
        }
        let weak = Rc::downgrade(self);
        let timer = glib::timeout_add_local_once(PAUSE, move || {
            if let Some(s) = weak.upgrade() {
                s.watch.timer.take();
                s.start_reload();
            }
        });
        self.watch.timer.replace(Some(timer));
    }

    fn start_reload(self: &Rc<Self>) {
        if self.is_opening() || self.is_closing() {
            return;
        }
        if let Some(path) = self.watch.changed.take()
            && self.is_reading_markdown(&path)
        {
            self.open_changed(path);
        }
    }

    fn is_reading_markdown(&self, path: &Path) -> bool {
        self.current
            .borrow()
            .as_ref()
            .is_some_and(|r| r.path == path && r.format == Format::Markdown)
    }

    #[cfg(feature = "smoke")]
    pub(super) fn reload(self: &Rc<Self>, path: PathBuf) {
        self.schedule_reload(path);
        self.watch.cancel_timer();
        self.start_reload();
    }
}
