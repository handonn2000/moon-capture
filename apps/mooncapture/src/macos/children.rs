//! The transcribers that run now.

use std::{
    cell::{Cell, RefCell},
    path::Path,
};

use mooncapture_core::{
    helper::{Helper, News, Running, Task},
    settings::Model,
    ui::Event,
};

use super::program;

/// A process that we have started.
#[derive(Debug)]
struct Child {
    number: u64,
    task: Task,
    running: Running,
}

/// All of them.
#[derive(Debug)]
pub(super) struct Children {
    helper: Helper,
    running: RefCell<Vec<Child>>,
    last_number: Cell<u64>,
}

impl Children {
    pub(super) fn new(helper: Helper) -> Self {
        Self { helper, running: RefCell::default(), last_number: Cell::default() }
    }

    /// Starts one. Everything that it says arrives as an event.
    pub(super) fn start(&self, task: Task) {
        let number = self.last_number.get() + 1;
        self.last_number.set(number);
        let report = move |news| {
            program::post(move |program| {
                if let Some(event) = program.children.hear(number, news) {
                    program.send(event);
                }
            });
        };
        match self.helper.start(&task, report) {
            Ok(running) => self.running.borrow_mut().push(Child { number, task, running }),
            Err(error) => {
                tracing::error!(%error, "the transcriber does not start");
                program::post(move |program| {
                    if let Some(event) = event(&task, News::Ended(Some(1))) {
                        program.send(event);
                    }
                });
            }
        }
    }

    /// Ends one that works on this. Nothing is heard of it any more.
    fn stop(&self, is_it: impl Fn(&Task) -> bool) {
        self.running.borrow_mut().retain(|child| {
            let stop = is_it(&child.task);
            if stop {
                child.running.stop();
            }
            !stop
        });
    }

    pub(super) fn stop_transcript(&self, folder: &Path) {
        self.stop(|task| matches!(task, Task::Transcribe { session, .. } if session == folder));
    }

    pub(super) fn stop_download(&self, model: Model) {
        self.stop(|task| *task == Task::Download(model));
    }

    /// Translates news. Those of a process that was stopped are late, and about nothing.
    fn hear(&self, number: u64, news: News) -> Option<Event> {
        let mut running = self.running.borrow_mut();
        let at = running.iter().position(|child| child.number == number)?;
        let task = match news {
            News::Ended(_) => running.swap_remove(at).task,
            News::Said(_) => running[at].task.clone(),
        };
        event(&task, news)
    }
}

/// What the core wants to know.
fn event(task: &Task, news: News) -> Option<Event> {
    Some(match (task, news) {
        (Task::Transcribe { session, .. }, News::Said(line)) => {
            Event::Transcriber(session.clone(), line)
        }
        (Task::Transcribe { session, .. }, News::Ended(code)) => {
            Event::TranscriberEnded(session.clone(), code)
        }
        (Task::Download(model), News::Said(line)) => Event::Downloader(*model, line),
        (Task::Download(model), News::Ended(code)) => Event::DownloaderEnded(*model, code),
        (Task::List | Task::Remove(_), News::Said(line)) => Event::Models(line),
        (Task::List | Task::Remove(_), News::Ended(_)) => return None,
    })
}
