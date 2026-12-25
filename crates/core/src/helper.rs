//! Runs the transcriber as a process of its own and passes on what it says.

use std::{
    fs::File,
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::Duration,
};

use crate::{event::Event, settings::Model};

/// Starts a program so that it never slows down what the user does. Part of macOS.
const TASK_POLICY: &str = "/usr/sbin/taskpolicy";

/// Something for the transcriber to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    /// Write the transcript of a session.
    Transcribe {
        /// The session folder.
        session: PathBuf,
        /// The speech model.
        model: Model,
        /// Whether to leave the graphics processor alone.
        without_graphics: bool,
    },
    /// Say which models are there.
    List,
    /// Download a model.
    Download(Model),
    /// Delete a model.
    Remove(Model),
}

/// What a transcriber says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// A line of its output.
    Said(Event),
    /// It has ended, with this exit code. A signal gives none.
    Ended(Option<i32>),
}

/// How to start the transcriber.
#[derive(Clone, Debug)]
pub struct Helper {
    /// The program.
    pub program: PathBuf,
    /// The folder with settings and models.
    pub data: PathBuf,
    /// The file for its log.
    pub log: PathBuf,
}

/// A transcriber that was started. It goes on when this is dropped.
#[derive(Clone, Debug)]
pub struct Running(Arc<Mutex<Child>>);

impl Helper {
    /// Starts the transcriber. `report` is called on another thread, with [`News::Ended`] as the
    /// last thing.
    ///
    /// # Errors
    ///
    /// Fails if the program cannot be started. Then `report` is never called.
    pub fn start(
        &self,
        task: &Task,
        report: impl Fn(News) + Send + 'static,
    ) -> io::Result<Running> {
        let mut child = self.command(task).spawn()?;
        let output = child.stdout.take();
        let child = Arc::new(Mutex::new(child));
        let running = Running(child.clone());
        thread::Builder::new().name("transcriber".into()).spawn(move || {
            for line in output.into_iter().flat_map(|output| BufReader::new(output).lines()) {
                let Ok(line) = line else { break };
                // A line that we do not know is from a newer version.
                if let Ok(event) = serde_json::from_str(&line) {
                    report(News::Said(event));
                }
            }
            report(News::Ended(exit_code(&child)));
        })?;
        Ok(running)
    }

    fn command(&self, task: &Task) -> Command {
        let mut arguments = vec!["--json", "--data-dir"];
        let data = self.data.to_string_lossy();
        arguments.push(&data);
        let folder;
        match task {
            Task::Transcribe { session, model, without_graphics } => {
                folder = session.to_string_lossy();
                arguments.extend(["session", &*folder, "--model", model.id()]);
                arguments.extend(without_graphics.then_some("--cpu"));
            }
            Task::List => arguments.extend(["models", "list"]),
            Task::Download(model) => arguments.extend(["models", "pull", model.id()]),
            Task::Remove(model) => arguments.extend(["models", "remove", model.id()]),
        }
        let works_long = matches!(task, Task::Transcribe { .. });
        let mut command = if works_long && Path::new(TASK_POLICY).exists() {
            let mut command = Command::new(TASK_POLICY);
            command.args(["-c", "utility"]).arg(&self.program);
            command
        } else {
            Command::new(&self.program)
        };
        // Otherwise it could end together with the app.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let log = File::options().create(true).append(true).open(&self.log);
        command
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(log.map_or_else(|_| Stdio::null(), Stdio::from));
        command
    }
}

/// Waits for the end. The output is closed already, so this does not take long. The lock is free in
/// between, so that nobody who wants to stop it has to wait.
fn exit_code(child: &Mutex<Child>) -> Option<i32> {
    loop {
        match child.lock().unwrap_or_else(PoisonError::into_inner).try_wait() {
            Ok(Some(status)) => return status.code(),
            Ok(None) => {}
            Err(_) => return None,
        }
        thread::sleep(Duration::from_millis(5));
    }
}

impl Running {
    /// Ends it at once. What it has written so far stays, and another one can go on from there.
    pub fn stop(&self) {
        // It may have ended by itself.
        let _ = self.0.lock().unwrap_or_else(PoisonError::into_inner).kill();
    }
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        sync::mpsc::{Receiver, channel},
    };

    use super::*;

    /// Starts a script in the place of the transcriber.
    fn start(folder: &Path, script: &str, task: &Task) -> (Running, Receiver<News>) {
        let program = folder.join("transcriber");
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let helper = Helper { program, data: "/data".into(), log: folder.join("log") };
        let (sender, receiver) = channel();
        let running = helper.start(task, move |news| drop(sender.send(news))).unwrap();
        (running, receiver)
    }

    fn next(news: &Receiver<News>) -> News {
        news.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    #[test]
    fn passes_on_what_is_said() {
        let folder = tempfile::tempdir().unwrap();
        let script = r#"
            echo '{"event":"progress","done_ms":1,"total_ms":2}'
            echo '{"event":"something new"}'
            echo "$@" >&2
            exit 3"#;
        let session = "/some where/s".into();
        let task = Task::Transcribe { session, model: Model::Compact, without_graphics: true };
        let (_, news) = start(folder.path(), script, &task);
        assert_eq!(next(&news), News::Said(Event::Progress { done_ms: 1, total_ms: 2 }));
        assert_eq!(next(&news), News::Ended(Some(3)));
        assert!(news.recv().is_err(), "nothing comes after the end");
        let log = fs::read_to_string(folder.path().join("log")).unwrap();
        assert_eq!(
            log.trim(),
            "--json --data-dir /data session /some where/s --model compact --cpu"
        );
    }

    #[test]
    fn can_be_stopped() {
        let folder = tempfile::tempdir().unwrap();
        let script = r#"echo '{"event":"downloading","done":1,"total":2}'; exec sleep 60"#;
        let session = folder.path().into();
        // The first one is started by another program on a Mac, which must not stay in between.
        let transcribe =
            Task::Transcribe { session, model: Model::Compact, without_graphics: false };
        for task in [transcribe, Task::Download(Model::Accurate)] {
            let (running, news) = start(folder.path(), script, &task);
            assert!(matches!(next(&news), News::Said(_)));
            running.stop();
            assert_eq!(next(&news), News::Ended(None), "{task:?}");
            running.stop();
        }
    }

    #[test]
    fn goes_on_without_us() {
        let folder = tempfile::tempdir().unwrap();
        let done = folder.path().join("done");
        let script = format!("sleep 0.2; touch '{}'", done.display());
        drop(start(folder.path(), &script, &Task::List));
        let there = (0..100).any(|_| {
            thread::sleep(Duration::from_millis(50));
            done.exists()
        });
        assert!(there);
    }

    #[test]
    fn says_if_there_is_no_program() {
        let helper = Helper {
            program: "/nowhere/transcriber".into(),
            data: "/data".into(),
            log: "/nowhere/log".into(),
        };
        assert!(helper.start(&Task::List, |_| {}).is_err());
    }
}
