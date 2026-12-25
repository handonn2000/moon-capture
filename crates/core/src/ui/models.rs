//! Which speech models are there, and downloads.

use std::time::Duration;

use super::{Effect, Timer};
use crate::{
    event::{Event, Reason},
    settings::Model,
};

/// How long to wait for the network before a download goes on.
const PAUSE: Duration = Duration::from_secs(15);

/// What happens to a model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Work {
    #[default]
    Nothing,
    Loading,
    /// The download goes on when the network is back.
    Offline,
    /// The download failed.
    Broken,
}

/// A model as far as the app knows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct State {
    /// Bytes that it takes. Zero until the transcriber has told us.
    pub(super) size: u64,
    /// Bytes that are missing.
    pub(super) missing: u64,
    pub(super) work: Work,
}

/// All models.
#[derive(Clone, Debug, Default)]
pub(super) struct Models([State; Model::ALL.len()]);

impl Models {
    pub(super) fn get(&self, model: Model) -> State {
        self.0[index(model)]
    }

    pub(super) fn is_ready(&self, model: Model) -> bool {
        let state = self.get(model);
        state.size > 0 && state.missing == 0
    }

    /// Whether we know that it is missing.
    pub(super) fn is_missing(&self, model: Model) -> bool {
        self.get(model).missing > 0
    }

    /// Takes a line of `models list` or of another command.
    pub(super) fn hear(&mut self, event: Event) {
        if let Event::Model { id, size, missing } = event
            && let Some(model) = Model::with_id(&id)
        {
            let state = &mut self.0[index(model)];
            (state.size, state.missing) = (size, missing);
            if missing == 0 {
                state.work = Work::Nothing;
            }
        }
    }

    /// Takes a line of the transcriber that downloads `model`.
    pub(super) fn hear_download(&mut self, model: Model, event: Event) {
        match event {
            Event::Downloading { done, total } => {
                let state = &mut self.0[index(model)];
                (state.size, state.missing) = (total, total.saturating_sub(done));
                // Zero would mean that the hashes are checked already.
                state.missing = state.missing.max(1);
            }
            event => self.hear(event),
        }
    }

    pub(super) fn download(&mut self, model: Model) -> Vec<Effect> {
        let state = &mut self.0[index(model)];
        if state.work == Work::Loading || (state.size > 0 && state.missing == 0) {
            return Vec::new();
        }
        state.work = Work::Loading;
        vec![Effect::Download(model)]
    }

    /// The network may be back.
    pub(super) fn go_on(&mut self, model: Model) -> Vec<Effect> {
        if self.get(model).work == Work::Offline { self.download(model) } else { Vec::new() }
    }

    pub(super) fn cancel(&mut self, model: Model) -> Vec<Effect> {
        let state = &mut self.0[index(model)];
        let was_loading = state.work == Work::Loading;
        state.work = Work::Nothing;
        if was_loading { vec![Effect::StopDownload(model)] } else { Vec::new() }
    }

    pub(super) fn cancel_all(&mut self) -> Vec<Effect> {
        Model::ALL.into_iter().flat_map(|model| self.cancel(model)).collect()
    }

    pub(super) fn download_ended(&mut self, model: Model, code: Option<i32>) -> Vec<Effect> {
        let state = &mut self.0[index(model)];
        // Cancelled, or finished with the line that says so.
        if state.work != Work::Loading {
            return Vec::new();
        }
        if code == Some(i32::from(Reason::Offline.exit_code())) {
            state.work = Work::Offline;
            return vec![Effect::Later(PAUSE, Timer::Download(model))];
        }
        state.work = Work::Broken;
        Vec::new()
    }
}

fn index(model: Model) -> usize {
    Model::ALL.iter().position(|m| *m == model).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMPACT: Model = Model::Compact;

    fn line(missing: u64) -> Event {
        Event::Model { id: "compact".into(), size: 100, missing }
    }

    #[test]
    fn a_download_from_the_start_to_the_end() {
        let mut models = Models::default();
        assert!(!models.is_ready(COMPACT) && !models.is_missing(COMPACT), "not known yet");
        models.hear(line(100));
        assert!(models.is_missing(COMPACT));
        assert_eq!(models.download(COMPACT), [Effect::Download(COMPACT)]);
        assert_eq!(models.download(COMPACT), [], "one is enough");
        models.hear_download(COMPACT, Event::Downloading { done: 100, total: 100 });
        assert!(!models.is_ready(COMPACT), "the hash is not checked");
        models.hear_download(COMPACT, line(0));
        assert_eq!(models.download_ended(COMPACT, Some(0)), []);
        assert!(models.is_ready(COMPACT));
        assert_eq!(models.download(COMPACT), []);
    }

    #[test]
    fn a_download_waits_for_the_network() {
        let mut models = Models::default();
        models.hear(line(100));
        models.download(COMPACT);
        let later = Effect::Later(PAUSE, Timer::Download(COMPACT));
        assert_eq!(models.download_ended(COMPACT, Some(5)), [later]);
        assert_eq!(models.go_on(COMPACT), [Effect::Download(COMPACT)]);
        assert_eq!(models.download_ended(COMPACT, Some(1)), []);
        assert_eq!(models.get(COMPACT).work, Work::Broken);
        assert_eq!(models.go_on(COMPACT), [], "only the user starts it again");
        assert_eq!(models.download(COMPACT), [Effect::Download(COMPACT)]);
    }

    #[test]
    fn a_cancelled_download_is_not_a_failure() {
        let mut models = Models::default();
        models.hear(line(100));
        models.download(COMPACT);
        assert_eq!(models.cancel_all(), [Effect::StopDownload(COMPACT)]);
        assert_eq!(models.download_ended(COMPACT, None), []);
        assert_eq!(models.get(COMPACT).work, Work::Nothing);
    }
}
