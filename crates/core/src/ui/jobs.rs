//! The transcripts that have to be written, one after the other.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{
    event::{Event, Reason},
    session::Outcome,
    settings::Model,
};

/// How often a transcriber is started again when it gets nowhere.
const TRIES: u32 = 5;

/// From this start on, the graphics processor is not used. It may be the reason.
const WITHOUT_GRAPHICS: u32 = 2;

/// How long to wait when another transcriber works on a session.
const BUSY: Duration = Duration::from_secs(10);

/// What a transcript waits for, or what happens to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    /// Its turn has not come.
    Waiting,
    /// A transcriber works on it.
    Running,
    /// It is tried again after a while.
    Resting,
    /// The speech model has to be downloaded.
    NoModel,
    /// It failed too often.
    GivenUp,
}

/// A transcript that is not finished.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Job {
    /// The session folder.
    pub(super) session: PathBuf,
    /// What was recorded.
    pub(super) title: String,
    /// The movie next to which the transcript goes.
    pub(super) movie: PathBuf,
    /// The speech model that it needs.
    pub(super) model: Model,
    /// Whether it is still being recorded.
    pub(super) live: bool,
    /// Everything before this point is recognised, in milliseconds. Unknown until a transcriber
    /// has told us.
    pub(super) done_ms: Option<u64>,
    /// Length of the recording as far as it is known, in milliseconds.
    pub(super) total_ms: u64,
    /// What happens to it.
    pub(super) state: State,
    failures: u32,
    outcome: Option<Outcome>,
}

impl Job {
    /// A transcript that has not been started.
    pub(super) fn new(session: PathBuf, title: String, movie: PathBuf, model: Model) -> Self {
        Self {
            session,
            title,
            movie,
            model,
            live: false,
            done_ms: None,
            total_ms: 0,
            state: State::Waiting,
            failures: 0,
            outcome: None,
        }
    }

    /// How far it is, from 0 to 1. Never quite there, because the last steps take a moment.
    #[allow(clippy::cast_precision_loss, reason = "only shown")]
    pub(super) fn progress(&self) -> Option<f32> {
        let part = |done| (done as f32 / self.total_ms.max(1) as f32).clamp(0.0, 0.99);
        self.done_ms.map(part)
    }
}

/// What to do when a transcriber has ended.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Next {
    /// The transcript is written.
    Finished(Job, Outcome),
    /// Look again after a while.
    Rest(Duration),
    /// Nothing until a model is there.
    NoModel,
    /// The user should know that it failed.
    GivenUp,
}

/// All transcripts that are not finished, oldest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Jobs(Vec<Job>);

impl Jobs {
    /// Adds a transcript at the end.
    pub(super) fn add(&mut self, job: Job) {
        self.0.push(job);
    }

    /// Forgets a transcript.
    pub(super) fn remove(&mut self, session: &Path) {
        self.0.retain(|job| job.session != session);
    }

    /// One of them.
    pub(super) fn get(&mut self, session: &Path) -> Option<&mut Job> {
        self.0.iter_mut().find(|job| job.session == session)
    }

    /// All of them.
    pub(super) fn iter(&self) -> impl Iterator<Item = &Job> {
        self.0.iter()
    }

    /// The one to start now, and whether without the graphics processor. Only one runs at a
    /// time, because each needs hundreds of megabytes. Nothing is lost by waiting.
    pub(super) fn start_next(&mut self) -> Option<(&Job, bool)> {
        if self.0.iter().any(|job| job.state == State::Running) {
            return None;
        }
        let job = self.0.iter_mut().find(|job| job.state == State::Waiting)?;
        job.state = State::Running;
        Some((job, job.failures >= WITHOUT_GRAPHICS))
    }

    /// Takes what a transcriber says.
    pub(super) fn hear(&mut self, session: &Path, event: Event) {
        let Some(job) = self.get(session) else { return };
        match event {
            Event::Progress { done_ms, total_ms } => {
                if done_ms > job.done_ms.unwrap_or(0) {
                    // It gets somewhere, so whatever went wrong before does not count.
                    job.failures = 0;
                }
                (job.done_ms, job.total_ms) = (Some(done_ms), total_ms);
            }
            Event::Finished(outcome) => job.outcome = Some(outcome),
            _ => {}
        }
    }

    /// Decides what follows after a transcriber has ended. `code` is missing if a signal ended
    /// it.
    pub(super) fn ended(&mut self, session: &Path, code: Option<i32>) -> Option<Next> {
        let at = self.0.iter().position(|job| job.session == session)?;
        let job = &mut self.0[at];
        let is = |reason: Reason| code == Some(i32::from(reason.exit_code()));
        if code == Some(0)
            && let Some(outcome) = job.outcome.take()
        {
            return Some(Next::Finished(self.0.remove(at), outcome));
        }
        if is(Reason::ModelMissing) {
            job.state = State::NoModel;
            return Some(Next::NoModel);
        }
        if is(Reason::Busy) {
            job.state = State::Resting;
            return Some(Next::Rest(BUSY));
        }
        job.failures += 1;
        if job.failures >= TRIES {
            job.state = State::GivenUp;
            return Some(Next::GivenUp);
        }
        job.state = State::Resting;
        // One second, two, four, eight.
        Some(Next::Rest(Duration::from_secs(1 << (job.failures - 1))))
    }

    /// A pause is over.
    pub(super) fn wake(&mut self, session: &Path) {
        if let Some(job) = self.get(session).filter(|job| job.state == State::Resting) {
            job.state = State::Waiting;
        }
    }

    /// The user wants another try.
    pub(super) fn try_again(&mut self, session: &Path) {
        if let Some(job) = self.get(session).filter(|job| job.state == State::GivenUp) {
            (job.state, job.failures) = (State::Waiting, 0);
        }
    }

    /// A model can be used now.
    pub(super) fn model_is_there(&mut self, model: Model) {
        for job in self.0.iter_mut().filter(|job| job.model == model) {
            if job.state == State::NoModel {
                job.state = State::Waiting;
            }
        }
    }

    /// The user has chosen this model. Nobody would download another one, so whatever waits for
    /// one uses this.
    pub(super) fn use_model(&mut self, model: Model) {
        for job in self.0.iter_mut().filter(|job| job.model != model) {
            if job.state == State::NoModel {
                (job.model, job.state) = (model, State::Waiting);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jobs(names: &[&str]) -> Jobs {
        let job =
            |name: &&str| Job::new(name.into(), (*name).into(), "a.mp4".into(), Model::Compact);
        Jobs(names.iter().map(job).collect())
    }

    fn outcome() -> Outcome {
        Outcome { format: 1, files: Vec::new(), words: 5, echo_words: 0, skipped_segments: 0 }
    }

    /// Name of the next one, and whether it leaves the graphics processor alone.
    fn next(jobs: &mut Jobs) -> Option<(String, bool)> {
        jobs.start_next().map(|(job, without)| (job.title.clone(), without))
    }

    fn started(name: &str, without_graphics: bool) -> Option<(String, bool)> {
        Some((name.to_owned(), without_graphics))
    }

    #[test]
    fn one_after_the_other() {
        let mut jobs = jobs(&["a", "b"]);
        assert_eq!(next(&mut jobs), started("a", false));
        assert_eq!(next(&mut jobs), None);
        jobs.hear(Path::new("a"), Event::Finished(outcome()));
        let end = jobs.ended(Path::new("a"), Some(0));
        assert!(matches!(end, Some(Next::Finished(job, o)) if job.title == "a" && o.words == 5));
        assert_eq!(next(&mut jobs), started("b", false));
    }

    #[test]
    fn a_crash_is_tried_again_and_then_given_up() {
        let mut jobs = jobs(&["a"]);
        let session = Path::new("a");
        let mut without_graphics = Vec::new();
        for seconds in [1, 2, 4, 8] {
            without_graphics.push(next(&mut jobs).unwrap().1);
            let rest = Next::Rest(Duration::from_secs(seconds));
            assert_eq!(jobs.ended(session, None), Some(rest));
            assert_eq!(next(&mut jobs), None, "it rests");
            jobs.wake(session);
        }
        assert_eq!(without_graphics, [false, false, true, true]);
        next(&mut jobs).unwrap();
        assert_eq!(jobs.ended(session, Some(1)), Some(Next::GivenUp));
        jobs.wake(session);
        assert_eq!(next(&mut jobs), None, "only the user can change that");
        jobs.try_again(session);
        assert_eq!(next(&mut jobs), started("a", false));
    }

    #[test]
    fn progress_forgives_failures() {
        let mut jobs = jobs(&["a"]);
        let session = Path::new("a");
        assert_eq!(jobs.get(session).unwrap().progress(), None, "nobody has said anything");
        for minute in 1..20 {
            next(&mut jobs).unwrap();
            let done_ms = minute * 60_000;
            jobs.hear(session, Event::Progress { done_ms, total_ms: 1_200_000 });
            assert_eq!(jobs.ended(session, None), Some(Next::Rest(Duration::from_secs(1))));
            jobs.wake(session);
        }
        assert_eq!(jobs.get(session).unwrap().progress(), Some(0.95));
    }

    #[test]
    fn others_go_first_while_a_model_is_missing() {
        let mut jobs = jobs(&["a", "b"]);
        next(&mut jobs).unwrap();
        assert_eq!(jobs.ended(Path::new("a"), Some(3)), Some(Next::NoModel));
        assert_eq!(next(&mut jobs), started("b", false));
        assert_eq!(jobs.ended(Path::new("b"), Some(4)), Some(Next::Rest(BUSY)));
        jobs.model_is_there(Model::Accurate);
        assert_eq!(next(&mut jobs), None);
        jobs.model_is_there(Model::Compact);
        assert_eq!(next(&mut jobs), started("a", false));
    }

    #[test]
    fn whoever_waits_for_a_model_takes_the_one_that_is_chosen() {
        let mut jobs = jobs(&["a", "b"]);
        next(&mut jobs).unwrap();
        jobs.ended(Path::new("a"), Some(3));
        jobs.use_model(Model::Compact);
        assert_eq!(jobs.get(Path::new("a")).unwrap().state, State::NoModel, "nothing has changed");
        jobs.use_model(Model::Accurate);
        let models: Vec<_> = jobs.iter().map(|job| (job.model, job.state)).collect();
        let expected = [(Model::Accurate, State::Waiting), (Model::Compact, State::Waiting)];
        assert_eq!(models, expected, "the other one has not failed yet");
    }

    #[test]
    fn a_session_that_is_gone_is_ignored() {
        let mut jobs = jobs(&["a"]);
        next(&mut jobs).unwrap();
        jobs.remove(Path::new("a"));
        jobs.hear(Path::new("a"), Event::Progress { done_ms: 1, total_ms: 2 });
        assert_eq!(jobs.ended(Path::new("a"), Some(1)), None);
        assert_eq!(jobs.iter().count(), 0);
    }
}
