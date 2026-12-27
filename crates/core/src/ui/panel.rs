//! The icon, the panel below it and the menu.

use jiff::ZonedDateTime;

use super::{
    Action, App, Block, Button, Change, Choice, Key, Levels, Live, MenuItem, News, Page, Phase,
    Problem, RecentItem, Remedy, Sign, SourceRow, Status, button,
    jobs::{self, Job},
    models::Work,
};
use crate::{
    format::{clock, length, moment},
    recording::{Permission, Reason},
    settings::{Language, Microphone, SystemSound},
};

/// Recordings in the panel.
const RECENT: usize = 2;

impl App {
    /// The icon in the menu bar.
    #[must_use]
    pub fn status(&self) -> Status {
        let text = self.text();
        let status = |sign, words: Option<String>, state: &str| {
            let label = match &words {
                Some(words) => format!("MoonCapture, {state}, {words}"),
                None => format!("MoonCapture, {state}"),
            };
            Status { sign, text: words, label }
        };
        match &self.phase {
            Phase::Stopping(live) => status(Sign::Crescent, Some(time(live)), text.saving()),
            Phase::Recording(live) | Phase::Starting(live) => {
                let paused = live.progress.paused;
                let state = if paused { text.paused().into() } else { text.recording(&live.title) };
                let sign = match () {
                    () if !self.warnings(live).is_empty() => Sign::Attention,
                    () if paused => Sign::Paused,
                    () => Sign::Recording,
                };
                status(sign, Some(time(live)), &state)
            }
            Phase::Idle | Phase::Choosing => {
                if let Some(job) = self.written_job() {
                    let progress = job.progress();
                    let moon = Sign::Moon(progress.unwrap_or(0.0));
                    return status(moon, progress.map(percent), text.writing());
                }
                let needed = !self.system.screen && self.settings.welcomed;
                if needed || self.problem.is_some() || self.failed_job().is_some() {
                    return status(Sign::Attention, None, text.needs_you());
                }
                status(Sign::Crescent, None, text.ready())
            }
        }
    }

    /// The panel, from top to bottom.
    #[must_use]
    pub fn panel(&self, now: &ZonedDateTime) -> Vec<Block> {
        let text = self.text();
        let (sign, title) = match &self.phase {
            Phase::Starting(_) => (Sign::Recording, text.starting().to_owned()),
            Phase::Stopping(_) => (Sign::Crescent, text.saving().to_owned()),
            Phase::Recording(live) if live.progress.paused => {
                (Sign::Paused, text.paused().to_owned())
            }
            Phase::Recording(live) => (Sign::Recording, text.recording(&live.title)),
            Phase::Idle | Phase::Choosing => (Sign::Crescent, "MoonCapture".to_owned()),
        };
        let mut blocks = vec![Block::Header { sign, title, settings: text.settings().into() }];
        match &self.phase {
            Phase::Starting(live) | Phase::Stopping(live) => {
                blocks.push(self.clock(live));
                if live.interrupted && matches!(self.phase, Phase::Starting(_)) {
                    let cancel = Remedy::Button(button(text.cancel(), Action::Stop));
                    let text = text.slow_start().into();
                    blocks.push(Block::Warning { text, remedy: Some(cancel) });
                }
            }
            Phase::Recording(live) => blocks.extend(self.live_blocks(live)),
            Phase::Idle | Phase::Choosing if self.system.screen => {
                blocks.push(Block::Start {
                    main: button(text.choose(), Action::Choose),
                    other: button(text.record_screen(), Action::RecordScreen),
                });
                let news = self.news();
                let quiet = news.is_empty();
                blocks.extend(news);
                if quiet {
                    blocks.extend(self.updates.card(text));
                    blocks.push(self.sources());
                }
                blocks.extend(self.recent(now));
            }
            Phase::Idle | Phase::Choosing => {
                blocks.push(Block::Card {
                    sign: Sign::Attention,
                    title: text.screen_missing().into(),
                    note: text.screen_missing_note().into(),
                    progress: None,
                    buttons: vec![button(text.open_system_settings(), Action::AllowScreen)],
                    close: None,
                });
                blocks.extend(self.updates.card(text));
                blocks.push(self.sources());
            }
        }
        if self.system.icon_hidden {
            blocks.push(Block::Warning { text: text.icon_hidden().into(), remedy: None });
        }
        blocks
    }

    /// The menu of a right click. Everything in the panel can be done here, too.
    #[must_use]
    pub fn menu(&self) -> Vec<MenuItem> {
        let text = self.text();
        let command = |title: &str, action, key| MenuItem::Command {
            title: title.to_owned(),
            action,
            key: Option::map(key, Key),
        };
        let mut items = Vec::new();
        match &self.phase {
            Phase::Recording(live) => {
                let paused = live.progress.paused;
                let state = if paused { text.paused().into() } else { text.recording(&live.title) };
                items.push(MenuItem::Title(format!("{state}, {}", time(live))));
                items.push(MenuItem::Separator);
                items.push(if paused {
                    command(text.resume(), Action::Resume, Some('p'))
                } else {
                    command(text.pause(), Action::Pause, Some('p'))
                });
                items.push(command(text.stop(), Action::Stop, Some('r')));
                items.push(MenuItem::Separator);
                if live.is_app {
                    let button = self.mute_app(live);
                    items.push(command(&button.title, button.action, None));
                }
                if live.progress.microphone.is_some() {
                    let title = if live.muted { text.unmute() } else { text.mute() };
                    items.push(command(title, Action::Mute(!live.muted), Some('m')));
                    let choices = self.microphones();
                    items.push(MenuItem::Choices { title: text.microphone().into(), choices });
                }
                if live.is_app || live.progress.microphone.is_some() {
                    items.push(MenuItem::Separator);
                }
            }
            Phase::Starting(_) => {
                items.push(MenuItem::Title(text.starting().into()));
                items.push(command(text.cancel(), Action::Stop, None));
                items.push(MenuItem::Separator);
            }
            Phase::Stopping(_) => {
                items.push(MenuItem::Title(text.saving().into()));
                items.push(MenuItem::Separator);
            }
            Phase::Idle | Phase::Choosing => {
                items.push(command(text.choose(), Action::Choose, Some('r')));
                items.push(command(text.record_screen(), Action::RecordScreen, None));
                items.push(MenuItem::Separator);
            }
        }
        if let (Some(version), Phase::Idle | Phase::Choosing) = (self.updates.offer(), &self.phase)
        {
            items.push(command(&text.update_to(version), Action::Update, None));
        }
        items.push(command(text.open_folder(), Action::OpenFolder, None));
        items.push(command(text.settings_menu(), Action::ShowSettings(Page::Video), Some(',')));
        items.push(MenuItem::Separator);
        items.push(command(text.quit(), Action::Quit, Some('q')));
        items
    }

    fn clock(&self, live: &Live) -> Block {
        let text = self.text();
        let running = matches!(self.phase, Phase::Recording(_)) && !live.progress.paused;
        let note = match &self.phase {
            Phase::Recording(_) if live.progress.paused => text.not_recorded().into(),
            Phase::Recording(_) if live.app_muted && live.muted => text.both_muted(&live.title),
            Phase::Recording(_) if live.app_muted => text.app_muted(&live.title),
            Phase::Recording(_) if live.muted => text.muted().into(),
            _ => text.started_at(&live.started_at.strftime("%H:%M").to_string()),
        };
        Block::Clock { time: time(live), note, running }
    }

    /// Mutes the recorded app for the user, or lets it be heard again.
    fn mute_app(&self, live: &Live) -> Button {
        let title = self.text().mute_app(&live.title, !live.app_muted);
        button(&title, Action::MuteApp(!live.app_muted))
    }

    fn live_blocks(&self, live: &Live) -> Vec<Block> {
        let text = self.text();
        let progress = &live.progress;
        let mut blocks = vec![self.clock(live)];
        if progress.system.is_some() || progress.microphone.is_some() {
            let mute = if live.muted { text.unmute() } else { text.mute() };
            let mute = (button(mute, Action::Mute(!live.muted)), live.muted);
            blocks.push(Block::Levels(Levels {
                others: text.others().into(),
                others_level: progress.system,
                mute_others: (live.is_app && progress.system.is_some())
                    .then(|| (self.mute_app(live), live.app_muted)),
                me: text.me().into(),
                me_level: progress.microphone,
                mute: progress.microphone.is_some().then_some(mute),
            }));
        }
        blocks.extend(self.warnings(live));
        if live.session.is_some() {
            blocks.push(self.transcript_line(live));
        }
        let pause = if progress.paused {
            button(text.resume(), Action::Resume)
        } else {
            button(text.pause(), Action::Pause)
        };
        blocks.push(Block::Pair(pause, button(text.stop(), Action::Stop)));
        blocks
    }

    /// Everything that is not as it should be while recording.
    fn warnings(&self, live: &Live) -> Vec<Block> {
        let text = self.text();
        let mut warnings = Vec::new();
        let mut warn = |text: String, remedy| warnings.push(Block::Warning { text, remedy });
        if live.interrupted {
            warn(text.interrupted().into(), None);
        }
        if live.no_system_sound {
            warn(text.no_system_sound().into(), None);
        }
        if live.window_closed {
            warn(text.window_closed().into(), None);
        }
        if live.cannot_mute {
            let settings = button(text.open_system_settings(), Action::AllowScreen);
            warn(text.cannot_mute(&live.title), Some(Remedy::Button(settings)));
        }
        let other = || match self.microphones() {
            choices if choices.len() > 1 => {
                Some(Remedy::Menu(text.change_microphone().into(), choices))
            }
            _ => None,
        };
        match &live.progress.microphone_name {
            _ if live.progress.microphone.is_none() || live.interrupted => {}
            None => warn(text.no_microphone().into(), None),
            Some(name) if live.microphone_is_dead() => warn(text.quiet(name), other()),
            Some(_) => {}
        }
        if let Some((free, left)) = live.disk_left() {
            warn(text.disk_left(free, left), None);
        }
        warnings
    }

    /// How far the transcript is while the recording runs.
    fn transcript_line(&self, live: &Live) -> Block {
        let text = self.text();
        let job = self.jobs.iter().find(|job| Some(&job.session) == live.session.as_ref());
        let words = match job.map(|job| (job.state, job.done_ms)) {
            Some((jobs::State::NoModel, _)) => text.waiting_for_model().into(),
            Some((jobs::State::GivenUp, _)) => text.transcript_failed().into(),
            Some((jobs::State::Waiting, None)) => text.waiting_for_turn().into(),
            Some((_, Some(done))) if done >= 1000 => text.reached(done),
            _ => text.transcript_starts().into(),
        };
        Block::Line { sign: Sign::Moon(0.3), text: words }
    }

    /// What has happened since the user looked the last time, and what is still going on.
    fn news(&self) -> Vec<Block> {
        let text = self.text();
        let mut cards = Vec::new();
        if let Some(problem) = &self.problem {
            cards.push(self.problem_card(problem));
        }
        if let Some(job) = self.written_job() {
            let progress = job.progress();
            let percent = progress.map(percent).unwrap_or_default();
            cards.push(Block::Card {
                sign: Sign::Moon(progress.unwrap_or(0.0)),
                title: format!("{} {percent}", text.writing()).trim_end().to_owned(),
                note: text.movie_ready(&job.title),
                progress,
                buttons: Vec::new(),
                close: None,
            });
        }
        if let Some(job) = self.failed_job() {
            cards.push(Block::Card {
                sign: Sign::Attention,
                title: text.transcript_failed().into(),
                note: text.transcript_failed_note().into(),
                progress: None,
                buttons: vec![
                    button(text.try_again(), Action::Retry(job.session.clone())),
                    button(text.skip(), Action::Skip(job.session.clone())),
                ],
                close: None,
            });
        }
        cards.extend(self.model_card());
        if let Some(done) = &self.done {
            let open = done.transcript.clone();
            let open = open.map(|path| button(text.open_transcript(), Action::Open(path)));
            let reveal = button(text.show_in_finder(), Action::Reveal(done.movie.clone()));
            cards.push(Block::Card {
                sign: Sign::Done,
                title: text.transcript_done().into(),
                note: text.done_note(&done.title, done.length_ms, done.words),
                progress: None,
                buttons: open.into_iter().chain([reveal]).collect(),
                close: Some(button(text.close(), Action::Dismiss(News::Transcript))),
            });
        }
        cards
    }

    fn problem_card(&self, problem: &Problem) -> Block {
        let text = self.text();
        let (title, mut lines) = match &problem.reason {
            Reason::Failed(error) => (text.has_stopped(), vec![self.explain(error)]),
            _ => (text.stopped_disk(), vec![text.disk_full().to_owned()]),
        };
        let title = if problem.movie.is_some() { title } else { text.not_started() };
        let mut buttons = Vec::new();
        if let Some(movie) = &problem.movie {
            lines.push(text.saved_notice(problem.length_ms, false));
            buttons.push(button(text.show_in_finder(), Action::Reveal(movie.clone())));
        }
        if matches!(problem.reason, Reason::Failed(crate::recording::CaptureError::File(_))) {
            buttons.push(button(text.change_folder(), Action::ChooseFolder));
        }
        Block::Card {
            sign: Sign::Attention,
            title: title.into(),
            note: lines.join(" "),
            progress: None,
            buttons,
            close: Some(button(text.close(), Action::Dismiss(News::Problem))),
        }
    }

    /// The model that the user wants, if it is not there.
    #[allow(clippy::cast_precision_loss, reason = "only shown")]
    fn model_card(&self) -> Option<Block> {
        let text = self.text();
        let model = self.settings.model;
        let state = self.models.get(model);
        let waits = self.jobs.iter().any(|job| job.state == jobs::State::NoModel);
        if !(self.settings.transcript || waits) || !self.models.is_missing(model) {
            return None;
        }
        let there = state.size.saturating_sub(state.missing);
        let part = there as f32 / state.size.max(1) as f32;
        let (sign, title, note, progress, action) = match state.work {
            Work::Loading | Work::Offline => (
                Sign::Moon(part),
                text.model_loading(),
                match state.work {
                    Work::Offline => text.no_network().to_owned(),
                    _ => text.downloaded(there, state.size),
                },
                Some(part),
                button(text.cancel(), Action::CancelDownload(model)),
            ),
            Work::Broken => (
                Sign::Attention,
                text.model_broken(),
                text.download_note(state.missing),
                None,
                button(text.download_again(), Action::Download(model)),
            ),
            Work::Nothing => (
                Sign::Speech,
                text.model_missing(),
                text.download_note(state.missing),
                None,
                button(text.download(), Action::Download(model)),
            ),
        };
        let (title, buttons) = (title.into(), vec![action]);
        Some(Block::Card { sign, title, note, progress, buttons, close: None })
    }

    /// The transcript on which the transcriber works while nothing is recorded.
    fn written_job(&self) -> Option<&Job> {
        let is_written = |job: &&Job| {
            let state = job.state;
            !job.live && matches!(state, jobs::State::Running | jobs::State::Resting)
        };
        self.jobs.iter().find(is_written)
    }

    fn failed_job(&self) -> Option<&Job> {
        self.jobs.iter().find(|job| job.state == jobs::State::GivenUp)
    }

    fn sources(&self) -> Block {
        let text = self.text();
        let set = |title: &str, chosen, change| Choice {
            title: title.to_owned(),
            chosen,
            action: Action::Set(change),
        };
        let s = &self.settings;
        let system = s.system_sound != SystemSound::Off;
        let sound = if system { s.system_sound } else { self.last_system_sound };
        let sounds = [
            (text.every_app(), SystemSound::Everything),
            (text.chosen_app(), SystemSound::ChosenApp),
        ];
        let sounds = sounds.map(|(name, s)| set(name, s == sound, Change::SystemSound(s)));
        // macOS does not ask a second time, so the switch leads to System Settings.
        let denied = self.system.microphone == Permission::Denied;
        let refused = || Choice {
            title: text.denied().into(),
            chosen: true,
            action: Action::AllowMicrophone,
        };
        let microphone = s.microphone != Microphone::Off && !denied;
        let flip = Action::Set(Change::MicrophoneOn(!microphone));
        let languages = [(text.vietnamese(), Language::Vi), (text.english(), Language::En)];
        let languages = languages.map(|(name, l)| set(name, l == s.language, Change::Language(l)));
        Block::Sources(vec![
            SourceRow {
                name: text.system_sound().into(),
                choices: sounds.into(),
                on: system,
                switch: Action::Set(Change::SystemSoundOn(!system)),
            },
            SourceRow {
                name: text.microphone().into(),
                choices: if denied { vec![refused()] } else { self.microphones() },
                on: microphone,
                switch: if denied { Action::AllowMicrophone } else { flip },
            },
            SourceRow {
                name: text.transcript().into(),
                choices: languages.into(),
                on: s.transcript,
                switch: Action::Set(Change::Transcript(!s.transcript)),
            },
        ])
    }

    /// The default microphone and every one that is connected, or that was chosen before.
    pub(super) fn microphones(&self) -> Vec<Choice> {
        let default = self.system.default_device.as_ref().map(|device| device.name.as_str());
        let current = match &self.settings.microphone {
            Microphone::Off => &self.last_microphone,
            microphone => microphone,
        };
        let mut choices = vec![Choice {
            title: self.text().default_with_name(default),
            chosen: *current == Microphone::Default,
            action: Action::Set(Change::Microphone(Microphone::Default)),
        }];
        let mut found = *current == Microphone::Default;
        for device in &self.system.devices {
            let (id, name) = (device.id.clone(), device.name.clone());
            let chosen = matches!(current, Microphone::Device { id, .. } if *id == device.id);
            found |= chosen;
            let microphone = Microphone::Device { id, name };
            let action = Action::Set(Change::Microphone(microphone));
            choices.push(Choice { title: device.name.clone(), chosen, action });
        }
        if let (Microphone::Device { name, .. }, false) = (current, found) {
            let action = Action::Set(Change::Microphone(current.clone()));
            choices.push(Choice { title: name.clone(), chosen: true, action });
        }
        choices
    }

    fn recent(&self, now: &ZonedDateTime) -> Option<Block> {
        let text = self.text();
        let item = |recording: &super::Recording| {
            let when = moment(&recording.started_at, now, text.0);
            let note = format!("{when}, {}", length(recording.length_ms, text.0));
            // The transcript is next to it.
            let button = button(text.show_in_finder(), Action::Reveal(recording.movie.clone()));
            RecentItem { title: recording.title.clone(), note, button }
        };
        let items: Vec<_> = self.history.iter().take(RECENT).map(item).collect();
        (!items.is_empty()).then(|| Block::Recent { title: text.recent().into(), items })
    }
}

fn time(live: &Live) -> String {
    clock(u64::try_from(live.progress.length.0 / 1_000_000).unwrap_or(0))
}

/// Whole per cent, never 100 before the end.
fn percent(part: f32) -> String {
    format!("{:.0} %", (part * 100.0).floor())
}
