//! Looks for a newer version of the app and installs it.
//!
//! Both is done by `install.sh`, the same script that people use for the first installation. It is
//! part of the program, so there is one way to install and the app needs no networking code.

use std::{
    ffi::OsStr,
    fmt,
    fs::File,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{ChildStdin, Command, Stdio},
    str::FromStr,
    thread,
};

/// Works without a file, as in `curl … | sh`.
const SCRIPT: &str = include_str!("../../../install.sh");

/// What the script says when only the end of the app is missing, and our answer.
const READY: &str = "ready";
const GO: &str = "go\n";

/// A version of the app, such as `0.1.2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl Version {
    /// The version of this program.
    #[must_use]
    pub fn current() -> Self {
        env!("CARGO_PKG_VERSION").parse().unwrap_or(Self([0; 3]))
    }
}

/// Only three numbers, so nothing else that comes from the network gets any further.
impl FromStr for Version {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let mut numbers = text.split('.').map(|number| number.parse().map_err(drop));
        let mut next = || numbers.next().unwrap_or(Err(()));
        let version = [next()?, next()?, next()?];
        if numbers.next().is_some() { Err(()) } else { Ok(Self(version)) }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// What the script has found out or done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// The newest version, if there is a release and a network.
    Newest(Option<Version>),
    /// The new version is on the disk and checked. It takes the place of the app when it ends.
    Ready,
    /// There is no new version on the disk.
    Failed,
}

/// How to run the script.
#[derive(Clone, Debug)]
pub struct Updater {
    script: String,
    /// The folder with the app.
    folder: PathBuf,
    /// The file for its log.
    log: PathBuf,
}

/// An update that waits for the end of the app. If the app ends without a word, nothing changes.
#[derive(Debug)]
pub struct Waiting(ChildStdin);

impl Updater {
    /// For the app with this program. `None` if it is not in a bundle with the usual name, because
    /// then somebody is working on the app.
    #[must_use]
    pub fn new(program: &Path, log: PathBuf) -> Option<Self> {
        let bundle = program.ancestors().nth(3)?;
        let is_app = bundle.file_name() == Some(OsStr::new("MoonCapture.app"));
        let folder = bundle.parent().filter(|_| is_app)?.to_path_buf();
        Some(Self { script: SCRIPT.to_owned(), folder, log })
    }

    /// Asks GitHub for the newest version. `report` is called once, on another thread.
    pub fn look(&self, report: impl FnOnce(News) + Send + 'static) {
        let mut command = self.command("newest");
        thread::spawn(move || {
            let output = command.stdin(Stdio::null()).stderr(Stdio::null()).output().ok();
            let text = output.and_then(|output| String::from_utf8(output.stdout).ok());
            report(News::Newest(text.and_then(|text| text.trim().parse().ok())));
        });
    }

    /// Downloads and checks a version. `report` is called once, on another thread.
    ///
    /// # Errors
    ///
    /// Fails if the script cannot be started. Then `report` is never called.
    pub fn install(
        &self,
        version: Version,
        report: impl FnOnce(News) + Send + 'static,
    ) -> io::Result<Waiting> {
        let mut command = self.command("update");
        // It has to live longer than the app.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let log = File::options().create(true).append(true).open(&self.log);
        let mut child = command
            .env("MOONCAPTURE_VERSION", version.to_string())
            .env("MOONCAPTURE_FOLDER", &self.folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log.map_or_else(|_| Stdio::null(), Stdio::from))
            .spawn()?;
        let input = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let output = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
        thread::spawn(move || {
            let mut lines = BufReader::new(output).lines().map_while(Result::ok);
            let ready = lines.any(|line| line == READY);
            report(if ready { News::Ready } else { News::Failed });
            let _ = child.wait();
        });
        Ok(Waiting(input))
    }

    fn command(&self, task: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", &self.script, "install.sh", task]);
        command
    }
}

impl Waiting {
    /// Lets the new version take the place of the app as soon as this process ends.
    ///
    /// # Errors
    ///
    /// Fails if the script does not wait any more.
    pub fn go(&mut self) -> io::Result<()> {
        self.0.write_all(GO.as_bytes())
    }
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
    use std::{sync::mpsc::channel, time::Duration};

    use super::*;

    fn updater(folder: &Path, script: &str) -> Updater {
        let program = folder.join("MoonCapture.app/Contents/MacOS/MoonCapture");
        let updater = Updater::new(&program, folder.join("log")).unwrap();
        assert_eq!(updater.folder, folder);
        Updater { script: script.to_owned(), ..updater }
    }

    #[test]
    fn versions_are_three_numbers_in_order() {
        let version = |text: &str| text.parse::<Version>();
        assert!(version("0.1.10") > version("0.1.9") && version("0.2.0") > version("0.1.10"));
        assert_eq!(version("0.1.2").unwrap().to_string(), "0.1.2");
        for text in ["", "0.1", "0.1.2.3", "0.1.x", "v0.1.2", "0.1.2; rm"] {
            assert_eq!(version(text), Err(()), "{text}");
        }
        assert_eq!(Version::current().to_string(), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn a_program_that_is_built_by_hand_is_not_updated() {
        let program = Path::new("/src/target/debug/mooncapture");
        assert!(Updater::new(program, "/log".into()).is_none());
    }

    #[test]
    fn hears_the_newest_version() {
        let folder = tempfile::tempdir().unwrap();
        let (sender, news) = channel();
        for (script, newest) in [("echo 1.2.3", Some(Version([1, 2, 3]))), ("exit 1", None)] {
            let sender = sender.clone();
            updater(folder.path(), script).look(move |news| sender.send(news).unwrap());
            let heard = news.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(heard, News::Newest(newest));
        }
    }

    #[test]
    fn waits_for_the_end_of_the_app() {
        let folder = tempfile::tempdir().unwrap();
        let script = r#"
            echo "Downloading"
            echo ready
            exec >&2
            read -r answer && [ "$answer" = go ] || exit 0
            cat
            touch "$MOONCAPTURE_FOLDER/$1-$MOONCAPTURE_VERSION""#;
        let done = folder.path().join("update-1.2.3");
        let (sender, news) = channel();
        let report = move |news| sender.send(news).unwrap();
        let updater = updater(folder.path(), script);
        let mut waiting = updater.install(Version([1, 2, 3]), report).unwrap();
        assert_eq!(news.recv_timeout(Duration::from_secs(10)), Ok(News::Ready));
        waiting.go().unwrap();
        thread::sleep(Duration::from_millis(200));
        assert!(!done.exists());
        // As the end of the app does.
        drop(waiting);
        let there = (0..100).any(|_| {
            thread::sleep(Duration::from_millis(50));
            done.exists()
        });
        assert!(there);
    }

    #[test]
    fn says_if_it_fails() {
        let folder = tempfile::tempdir().unwrap();
        let (sender, news) = channel();
        let report = move |news| sender.send(news).unwrap();
        let _waiting = updater(folder.path(), "exit 1").install(Version([1, 2, 3]), report);
        assert_eq!(news.recv_timeout(Duration::from_secs(10)), Ok(News::Failed));
    }
}
