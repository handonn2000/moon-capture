//! The app as its user sees it.

use std::fs;

use tempfile::TempDir;

use super::{
    tour::{Driver, moments, welcomed},
    *,
};
use crate::{
    session::tests::manifest,
    settings::{Language, Quality},
};

const MINUTE: u64 = 60_000;

fn now() -> ZonedDateTime {
    "2026-12-25T14:03:11+07:00[Asia/Ho_Chi_Minh]".parse().unwrap()
}

fn places(root: &TempDir) -> Places {
    Places { sessions: root.path().join("Sessions"), movies: root.path().join("Movies") }
}

fn driver() -> Driver {
    Driver::new(places(&tempfile::tempdir().unwrap()), Locale::En, now())
}

/// Titles of the cards in the panel.
fn cards(app: &App) -> Vec<String> {
    let title = |block| match block {
        Block::Card { title, .. } => Some(title),
        _ => None,
    };
    app.panel(&now()).into_iter().filter_map(title).collect()
}

fn warnings(app: &App) -> Vec<String> {
    let text = |block| match block {
        Block::Warning { text, .. } => Some(text),
        _ => None,
    };
    app.panel(&now()).into_iter().filter_map(text).collect()
}

fn notices(effects: &[Effect]) -> Vec<&Notice> {
    let all = effects.iter();
    all.filter_map(|effect| if let Effect::Notify(notice) = effect { Some(notice) } else { None })
        .collect()
}

fn order(effects: &[Effect]) -> &Order {
    match effects {
        [Effect::Record(order)] => order,
        other => panic!("{other:?}"),
    }
}

/// The rows with the switches in the panel.
fn sources(app: &App) -> Option<Vec<SourceRow>> {
    app.panel(&now()).into_iter().find_map(|block| match block {
        Block::Sources(rows) => Some(rows),
        _ => None,
    })
}

#[test]
fn a_meeting_from_the_first_click_to_the_transcript() {
    let mut d = driver();
    assert_eq!(d.app.status().sign, Sign::Crescent);
    assert_eq!(d.click(Action::Choose), [Effect::ClosePanel, Effect::OpenPicker]);
    let effects = d.send(Event::Chosen(Some("Zoom".into())));
    let order = order(&effects);
    assert!(
        order.movie.ends_with("Movies/2026-12-25_14.03_Zoom/2026-12-25_14.03_Zoom.mp4"),
        "{order:?}"
    );
    let (_, manifest) = order.session.as_ref().unwrap();
    assert_eq!((manifest.title.as_str(), &manifest.movie), ("Zoom", &order.movie));

    let session = PathBuf::from("/s");
    let started = RecorderEvent::Started { session: Some(session.clone()), bytes_per_second: 1 };
    let start =
        Effect::Transcribe { session: "/s".into(), model: Model::Compact, without_graphics: false };
    assert_eq!(d.send(Event::Recorder(started)), [start], "it is written while people speak");
    assert_eq!(d.progress(42 * MINUTE + 10_000, |_| {}), []);
    let status = d.app.status();
    assert_eq!((status.sign, status.text.as_deref()), (Sign::Recording, Some("00:42:10")));
    d.written(&session, 41 * MINUTE, 42 * MINUTE);
    let line = "Transcript written up to 00:41:00";
    assert!(format!("{:?}", d.app.panel(&now())).contains(line));

    assert_eq!(d.click(Action::Stop), [Effect::Stop]);
    assert_eq!(d.click(Action::Stop), [], "once is enough");
    let effects = d.finish(Reason::Asked, 50 * MINUTE, Some(session.clone()));
    let forget = Effect::ForgetNotices(&["disk", "window"]);
    assert_eq!(effects, [forget, Effect::SaveHistory], "nothing to tell");
    assert_eq!(cards(&d.app), ["Writing the transcript 82 %"]);
    assert_eq!(d.app.status().text.as_deref(), Some("82 %"));

    let effects = d.transcribed(&session, 9213);
    assert_eq!(effects[0], Effect::DeleteSession(session));
    let [notice] = notices(&effects)[..] else { panic!("{effects:?}") };
    assert_eq!(notice.title, "The transcript is ready");
    assert_eq!(notice.text, "Zoom, 50 min. Saved next to the video.");
    assert!(matches!(&notice.click, Action::Open(path) if path.extension().unwrap() == "md"));
    assert_eq!(cards(&d.app), ["The transcript is ready"]);
    assert_eq!(d.app.status().sign, Sign::Crescent);
    assert_eq!(d.app.history().iter().count(), 1);

    assert_eq!(sources(&d.app), None, "the message has the place");
    d.click(Action::Dismiss(News::Transcript));
    assert!(cards(&d.app).is_empty() && sources(&d.app).is_some());
}

#[test]
fn whatever_is_missing_is_asked_for_first() {
    let mut d = driver();
    let mut system = System { screen: false, ..Driver::system() };
    d.send(Event::System(system.clone()));
    assert_eq!(d.app.status().sign, Sign::Attention);
    assert!(!format!("{:?}", d.app.panel(&now())).contains("Start"), "it would not work");
    let ask = d.click(Action::RecordScreen);
    assert_eq!(ask, [Effect::ClosePanel, Effect::SaveSettings, Effect::AskScreen]);
    let again = d.click(Action::AllowScreen);
    assert_eq!(again.last(), Some(&Effect::OpenScreenSettings), "macOS asks only once");

    (system.screen, system.microphone) = (true, Permission::NotAsked);
    d.send(Event::System(system.clone()));
    assert_eq!(d.click(Action::RecordScreen), [Effect::AskMicrophone]);
    let go_on = d.send(Event::MicrophoneAnswer(true));
    assert_eq!(go_on, [Effect::ClosePanel, Effect::TakeScreen], "without another click");
    let effects = d.send(Event::Chosen(None));
    assert!(order(&effects).movie.ends_with("2026-12-25_14.03_Screen/2026-12-25_14.03_Screen.mp4"));
    assert_eq!(d.send(Event::MicrophoneAnswer(true)), [], "nobody waits for this");
}

#[test]
fn a_hidden_icon_is_explained() {
    let mut d = driver();
    let explained = |d: &Driver| {
        let last = d.app.panel(&now()).pop().unwrap();
        matches!(last, Block::Warning { text, remedy: None } if text.contains("menu bar is full"))
    };
    assert!(!explained(&d));
    d.send(Event::System(System { icon_hidden: true, ..Driver::system() }));
    assert!(explained(&d));
    d.start("Zoom");
    assert!(explained(&d), "nobody can see from the icon that it records");
    assert_eq!(d.app.status().sign, Sign::Recording, "the recording has no problem");
    d.send(Event::System(Driver::system()));
    assert!(!explained(&d));
}

#[test]
fn a_refused_microphone_is_not_recorded() {
    let mut d = driver();
    d.send(Event::System(System { microphone: Permission::NotAsked, ..Driver::system() }));
    d.click(Action::Choose);
    assert_eq!(d.send(Event::MicrophoneAnswer(false)), [Effect::ClosePanel, Effect::OpenPicker]);
    let effects = d.send(Event::Chosen(Some("Zoom".into())));
    assert_eq!(order(&effects).settings.microphone, Microphone::Off);
    assert_eq!(d.app.settings().microphone, Microphone::Default, "only for now");
    d.finish(Reason::Asked, 0, None);

    let row = sources(&d.app).unwrap().remove(1);
    assert_eq!((row.on, row.choices[0].title.as_str()), (false, "Not Allowed"));
    assert_eq!(d.click(row.switch), [Effect::OpenMicrophoneSettings]);
    d.click(Action::Set(Change::Microphone(Microphone::Off)));
    let effects = d.click(Action::AllowMicrophone);
    assert_eq!(effects, [Effect::SaveSettings, Effect::OpenMicrophoneSettings]);
    assert_eq!(d.app.settings().microphone, Microphone::Default, "the user wants it after all");
}

#[test]
fn closing_the_picker_changes_nothing() {
    let mut d = driver();
    let before = d.app.panel(&now());
    d.click(Action::Choose);
    d.send(Event::NotChosen);
    assert_eq!(d.app.panel(&now()), before);
    // macOS does not always say that it is closed.
    d.click(Action::Choose);
    assert_eq!(d.click(Action::Choose), [Effect::ClosePanel, Effect::OpenPicker]);

    d.send(Event::ChoosingFailed(CaptureError::NoDisplay));
    assert_eq!(cards(&d.app), ["The recording did not start"]);
    d.click(Action::Choose);
    assert!(cards(&d.app).is_empty(), "a new try");
    d.send(Event::ChoosingFailed(CaptureError::ScreenNotAllowed));
    assert_eq!(cards(&d.app), ["Screen recording is not allowed yet"]);
}

#[test]
fn what_was_chosen_is_recorded_once() {
    let mut d = driver();
    d.click(Action::Choose);
    // macOS can say that the picker was closed although the user goes on to choose.
    d.send(Event::NotChosen);
    let effects = d.send(Event::Chosen(Some("Zoom".into())));
    assert_eq!(order(&effects).session.as_ref().unwrap().1.title, "Zoom");
    assert_eq!(d.send(Event::Chosen(Some("Mail".into()))), [], "it records already");
    d.click(Action::Quit);
    d.finish(Reason::Asked, 0, None);
    assert_eq!(d.send(Event::Chosen(Some("Mail".into()))), [], "the app is about to end");
}

#[test]
fn quitting_saves_the_recording_first() {
    let mut d = driver();
    assert_eq!(d.clone().click(Action::Quit), [Effect::Quit]);
    let (session, _) = d.start("Zoom");
    d.progress(MINUTE, |_| {});
    assert_eq!(d.click(Action::Quit), [Effect::Stop]);
    assert_eq!(d.click(Action::Quit), [], "it is already on the way");
    let effects = d.finish(Reason::Asked, MINUTE, Some(session));
    assert!(effects.contains(&Effect::SaveHistory));
    assert_eq!(effects.last(), Some(&Effect::Quit));

    let mut d = driver();
    d.click(Action::Choose);
    d.send(Event::Chosen(None));
    assert_eq!(d.click(Action::Quit), [Effect::Stop], "it does not run yet");
    assert_eq!(d.click(Action::Choose), [], "nothing new begins");
    let nothing = Ending::nothing(Reason::Asked);
    let effects = d.send(Event::Recorder(RecorderEvent::Finished(nothing)));
    assert_eq!(effects.last(), Some(&Effect::Quit));

    let mut d = driver();
    d.models([5, 5, 5]);
    d.click(Action::Download(Model::Compact));
    let effects = d.click(Action::Quit);
    assert_eq!(effects, [Effect::StopDownload(Model::Compact), Effect::Quit]);
}

#[test]
fn a_start_that_takes_long_can_be_cancelled() {
    let mut d = driver();
    d.click(Action::Choose);
    d.send(Event::Chosen(Some("Zoom".into())));
    assert!(warnings(&d.app).is_empty(), "normally it takes no time");
    d.send(Event::Recorder(RecorderEvent::Interrupted(true)));
    let warning = "macOS has not answered yet. If it asks for a permission, please allow it.";
    assert_eq!(warnings(&d.app), [warning]);

    // It works after all.
    let session = PathBuf::from("/s");
    let started = RecorderEvent::Started { session: Some(session.clone()), bytes_per_second: 1 };
    let mut later = d.clone();
    later.send(Event::Recorder(started.clone()));
    later.send(Event::Recorder(RecorderEvent::Interrupted(false)));
    assert!(warnings(&later.app).is_empty());

    assert_eq!(d.click(Action::Stop), [Effect::Stop]);
    let mut too_late = d.clone();
    let ending = Ending::nothing(Reason::Asked);
    d.send(Event::Recorder(RecorderEvent::Finished(ending)));
    assert!(cards(&d.app).is_empty() && sources(&d.app).is_some(), "as before");
    assert_eq!(d.app.history().iter().count(), 0);

    // The recording had just begun, so there is one.
    let effects = too_late.send(Event::Recorder(started));
    assert!(matches!(effects[..], [Effect::Transcribe { .. }]), "{effects:?}");
    assert!(too_late.app.status().text.is_some(), "still saving");
    too_late.finish(Reason::Asked, 300, Some(session.clone()));
    too_late.transcribed(&session, 0);
    assert!(too_late.app.jobs.iter().next().is_none());
    assert_eq!(too_late.app.history().iter().count(), 1);
}

#[test]
fn a_microphone_that_sends_nothing_is_noticed_in_time() {
    let mut d = driver();
    d.start("Zoom");
    let dead = |p: &mut Progress| (p.microphone, p.microphone_works) = (Some(0.0), false);
    d.progress(100, dead);
    d.progress(30_000, dead);
    assert!(warnings(&d.app).is_empty());
    d.progress(30_100, dead);
    let warning = "MacBook Pro Microphone has sent no sound for 30 seconds.";
    assert_eq!(warnings(&d.app), [warning]);
    assert_eq!(d.app.status().sign, Sign::Attention);
    d.click(Action::Mute(true));
    assert!(warnings(&d.app).is_empty(), "nobody expects anything");
    d.click(Action::Mute(false));

    // Another one gets its own time.
    let other = |p: &mut Progress| {
        dead(p);
        p.microphone_name = Some("AirPods Pro".into());
    };
    d.progress(31_000, other);
    assert!(warnings(&d.app).is_empty());
    d.progress(50_000, |p| {
        other(p);
        p.microphone_works = true;
    });
    d.progress(200_000, other);
    assert!(warnings(&d.app).is_empty(), "it worked, so now it is only quiet");
    d.progress(200_000, |p| p.microphone_name = None);
    assert_eq!(warnings(&d.app), ["No microphone is connected."]);
}

#[test]
fn a_full_disk_is_announced_once() {
    let mut d = driver();
    d.start("Zoom");
    let low = |p: &mut Progress| p.free = Some(1_800_000_000);
    let effects = d.progress(MINUTE, low);
    let [notice] = notices(&effects)[..] else { panic!("{effects:?}") };
    assert_eq!(notice.text, "Enough for about 50 min. Then the recording stops and is saved.");
    assert_eq!(notice.click, Action::ShowPanel, "a click by accident must not stop it");
    assert_eq!(d.progress(MINUTE + 1000, low), []);
    assert_eq!(warnings(&d.app).len(), 1);

    let effects = d.finish(Reason::DiskFull, MINUTE, Some("/s".into()));
    assert_eq!(effects[0], Effect::ForgetNotices(&["disk", "window"]));
    assert_eq!(notices(&effects)[0].title, "Stopped because the disk is full");
    assert_eq!(cards(&d.app)[0], "Stopped because the disk is full");
}

#[test]
fn a_closed_window_is_announced_until_it_is_open_again() {
    let mut d = driver();
    d.start("Zoom");
    let effects = d.send(Event::Recorder(RecorderEvent::Window(false)));
    assert_eq!(notices(&effects)[0].title, "The Zoom window is closed");
    assert_eq!(warnings(&d.app).len(), 1);
    let effects = d.send(Event::Recorder(RecorderEvent::Window(true)));
    assert_eq!(effects, [Effect::ForgetNotices(&["window"])]);
    assert!(warnings(&d.app).is_empty());

    d.send(Event::Recorder(RecorderEvent::Window(false)));
    let effects = d.finish(Reason::WindowClosed, 47 * MINUTE, Some("/s".into()));
    let notice = notices(&effects)[0];
    assert_eq!(notice.title, "Stopped because the Zoom window is closed");
    assert_eq!(notice.text, "The recording of 47 min is saved. The transcript follows.");
    assert!(!cards(&d.app).iter().any(|card| card.contains("stopped")), "that is as expected");
}

/// What the switch next to the level of the others does, and whether the app is muted.
fn mute_switch(app: &App) -> Option<(Action, bool)> {
    app.panel(&now()).into_iter().find_map(|block| match block {
        Block::Levels(levels) => levels.mute_others.map(|(button, off)| (button.action, off)),
        _ => None,
    })
}

#[test]
fn the_recorded_app_can_be_muted_for_the_user() {
    let mut d = driver();
    d.start("Zoom");
    d.progress(1000, |_| {});
    assert_eq!(mute_switch(&d.app), Some((Action::MuteApp(true), false)));
    assert_eq!(d.click(Action::MuteApp(true)), [Effect::MuteApp(true)]);
    assert_eq!(mute_switch(&d.app), Some((Action::MuteApp(false), true)));
    let clock = |d: &Driver| match &d.app.panel(&now())[1] {
        Block::Clock { note, .. } => note.clone(),
        block => panic!("{block:?}"),
    };
    assert_eq!(clock(&d), "Zoom is muted for you, not in the recording");
    d.click(Action::Mute(true));
    assert_eq!(clock(&d), "Your microphone is off, Zoom is muted for you");
    d.click(Action::Mute(false));
    assert!(warnings(&d.app).is_empty());
    assert_eq!(d.click(Action::MuteApp(false)), [Effect::MuteApp(false)]);

    // macOS refuses.
    d.click(Action::MuteApp(true));
    let error = CaptureError::NoAnswer("muting an app");
    d.send(Event::Recorder(RecorderEvent::CannotMute(error)));
    assert_eq!(mute_switch(&d.app), Some((Action::MuteApp(true), false)));
    assert!(warnings(&d.app)[0].starts_with("macOS does not let MoonCapture mute Zoom."));
    d.click(Action::MuteApp(true));
    assert!(warnings(&d.app).is_empty(), "it is tried again");

    // The next recording begins with sound.
    d.finish(Reason::Asked, MINUTE, None);
    d.start("Zoom");
    d.progress(1000, |_| {});
    assert_eq!(mute_switch(&d.app), Some((Action::MuteApp(true), false)));
}

#[test]
fn a_screen_cannot_be_muted() {
    let mut d = driver();
    d.click(Action::RecordScreen);
    d.send(Event::Chosen(None));
    let started = RecorderEvent::Started { session: None, bytes_per_second: 1 };
    d.send(Event::Recorder(started));
    d.progress(1000, |_| {});
    assert_eq!(mute_switch(&d.app), None);
    assert_eq!(d.click(Action::MuteApp(true)), []);
}

#[test]
fn a_recording_that_fails_says_why() {
    let system = CaptureError::System {
        doing: "recording",
        domain: "SCStreamErrorDomain".into(),
        code: -3801,
        message: "Oh no".into(),
    };
    let nothing = CaptureError::NothingCaptured;
    for (error, card, words, buttons) in [
        (nothing, "The recording did not start", "neither a picture nor sound", 0),
        (CaptureError::TooSlow, "The recording did not start", "too busy", 0),
        (CaptureError::NoAnswer("x"), "The recording did not start", "did not answer", 0),
        (CaptureError::File("Full".into()), "The recording did not start", "written: Full", 1),
        (system, "The recording did not start", "Oh no (-3801)", 0),
        (CaptureError::ScreenNotAllowed, "Screen recording is not allowed yet", "Turn on", 1),
    ] {
        let mut d = driver();
        let (session, _) = d.start("Zoom");
        let failed = Ending::nothing(Reason::Failed(error.clone()));
        let effects = d.send(Event::Recorder(RecorderEvent::Finished(failed)));
        assert!(effects.contains(&Effect::StopTranscriber(session)), "there is nothing to write");
        assert!(!effects.contains(&Effect::SaveHistory));
        let notice = notices(&effects)[0];
        assert!(notice.text.contains(words), "{notice:?}");
        let panel = d.app.panel(&now());
        let Some(Block::Card { title, note, buttons: b, .. }) =
            panel.iter().find(|block| matches!(block, Block::Card { .. }))
        else {
            panic!("{panel:?}");
        };
        assert_eq!((title.as_str(), b.len()), (card, buttons), "{error:?}");
        assert!(note.contains(words), "{note}");
        assert_eq!(d.app.status().sign, Sign::Attention);
    }

    // What was recorded until then is kept, and the user hears about it.
    let mut d = driver();
    let (session, _) = d.start("Zoom");
    d.finish(Reason::Failed(CaptureError::TooSlow), MINUTE, Some(session));
    assert_eq!(cards(&d.app)[0], "The recording has stopped");
    d.click(Action::Dismiss(News::Problem));
    assert_eq!(cards(&d.app), ["Writing the transcript"]);

    // Ended with the button of macOS: just like our own.
    let mut d = driver();
    let (session, _) = d.start("Zoom");
    let effects = d.finish(Reason::Failed(CaptureError::StoppedByUser), MINUTE, Some(session));
    assert!(notices(&effects).is_empty());
    assert_eq!(cards(&d.app), ["Writing the transcript"]);
}

#[test]
fn a_missing_model_is_one_click_away() {
    let mut d = driver();
    d.models([500, 500, 500]);
    assert_eq!(cards(&d.app), ["The speech model is missing"]);
    let (session, _) = d.start("Zoom");
    let effects = d.send(Event::TranscriberEnded(session.clone(), Some(3)));
    assert_eq!(effects, [Effect::ListModels]);
    assert!(format!("{:?}", d.app.panel(&now())).contains("waits for the speech model"));
    d.finish(Reason::Asked, MINUTE, Some(session.clone()));

    // Even if no more transcripts are wanted, this one waits.
    d.click(Action::Set(Change::Transcript(false)));
    assert_eq!(cards(&d.app), ["The speech model is missing"]);
    let effects = d.click(Action::Download(Model::Compact));
    assert_eq!(effects, [Effect::Download(Model::Compact)]);
    assert_eq!(cards(&d.app), ["Downloading the speech model"]);
    let there = TranscriberEvent::Model { id: "compact".into(), size: 500, missing: 0 };
    d.send(Event::Downloader(Model::Compact, there));
    let effects = d.send(Event::DownloaderEnded(Model::Compact, Some(0)));
    let start = |model| Effect::Transcribe { session, model, without_graphics: false };
    assert_eq!(effects, [start(Model::Compact)]);
    assert_eq!(cards(&d.app), ["Writing the transcript"]);
}

#[test]
fn a_transcript_does_not_wait_for_a_model_that_nobody_wants() {
    let mut d = driver();
    d.models([0, 500, 500]);
    d.click(Action::Set(Change::Model(Model::Accurate)));
    let (session, _) = d.start("Zoom");
    d.send(Event::TranscriberEnded(session.clone(), Some(3)));
    let effects = d.click(Action::Set(Change::Model(Model::Compact)));
    let start = Effect::Transcribe { session, model: Model::Compact, without_graphics: false };
    assert_eq!(effects, [Effect::SaveSettings, start]);
}

#[test]
fn a_transcript_that_fails_can_be_tried_again_or_skipped() {
    let mut d = driver();
    let (session, _) = d.start("Zoom");
    d.finish(Reason::Asked, MINUTE, Some(session.clone()));
    let mut effects = Vec::new();
    for _ in 0..5 {
        effects = d.send(Event::TranscriberEnded(session.clone(), Some(1)));
        d.send(Event::Timer(Timer::Job(session.clone())));
    }
    assert_eq!(notices(&effects)[0].title, "The transcript was not written");
    assert_eq!(d.app.status().sign, Sign::Attention);
    assert_eq!(d.clone().click(Action::Retry(session.clone())).len(), 1);
    assert_eq!(d.click(Action::Skip(session.clone())), [Effect::DeleteSession(session)]);
    assert!(cards(&d.app).is_empty());
    assert_eq!(d.app.status().sign, Sign::Crescent);
}

#[test]
fn work_that_an_earlier_run_left_behind_goes_on() {
    let root = tempfile::tempdir().unwrap();
    let places = places(&root);
    fs::create_dir(&places.movies).unwrap();
    let session = |minute: u32, state, there: bool| {
        let mut manifest = manifest();
        let time = format!("2026-12-24T09:{minute:02}:00+07:00[Asia/Ho_Chi_Minh]");
        manifest.started_at = Some(time.parse().unwrap());
        manifest.movie = places.movies.join(format!("{minute}.mp4"));
        manifest.state = state;
        if there {
            fs::write(&manifest.movie, "").unwrap();
        }
        let session = Session::create(&places.sessions, &manifest).unwrap();
        fs::write(session.sound(Source::System), vec![0; 32_000 * 65]).unwrap();
        session
    };
    let crashed = session(1, State::Recording, true);
    let stopped = session(2, State::Stopped, true);
    let lost = session(3, State::Recording, false);
    let finished = session(4, State::Stopped, true);
    let files = vec![places.movies.join("4.md")];
    let outcome = Outcome { format: FORMAT, files, words: 5, echo_words: 0, skipped_segments: 0 };
    finished.save_outcome(&outcome).unwrap();
    let running = session(5, State::Recording, true);
    let _lock = running.lock(Role::Recorder).unwrap();

    let start = |history| {
        App::new(places.clone(), welcomed(), history, Locale::En, Driver::system(), &now())
    };
    let (app, effects) = start(History::default());
    let titles: Vec<_> = notices(&effects).iter().map(|n| (&*n.title, &*n.text)).collect();
    let note = "MoonCapture was interrupted while recording. The video of 1 min can be played, \
                and the transcript follows.";
    let expected = [
        ("Saved the recording from yesterday", note),
        ("The transcript is ready", "Zoom, 1 min. Saved next to the video."),
    ];
    assert_eq!(titles, expected);
    assert!(effects.contains(&Effect::DeleteSession(finished.dir().into())));
    let first = Effect::Transcribe {
        session: crashed.dir().into(),
        model: Model::Compact,
        without_graphics: false,
    };
    assert_eq!(effects.last(), Some(&first), "the oldest one first");
    let waiting: Vec<_> = app.jobs.iter().map(|job| job.session.as_path()).collect();
    assert_eq!(waiting, [crashed.dir(), stopped.dir(), lost.dir()]);
    assert_eq!(app.history().iter().count(), 1);

    finished.delete().unwrap();
    let (_, effects) = start(app.history().clone());
    assert!(notices(&effects).is_empty(), "the user knows");
}

#[test]
fn switches_remember_what_they_stand_for() {
    let mut d = driver();
    let headset = Microphone::Device { id: "air".into(), name: "AirPods Pro".into() };
    d.click(Action::Set(Change::Microphone(headset.clone())));
    d.click(Action::Set(Change::SystemSound(SystemSound::ChosenApp)));
    for row in sources(&d.app).unwrap() {
        assert!(row.on);
        assert_eq!(row.choices.iter().filter(|choice| choice.chosen).count(), 1, "{row:?}");
        assert_eq!(d.click(row.switch), [Effect::SaveSettings]);
    }
    let settings = d.app.settings().clone();
    assert_eq!(settings.microphone, Microphone::Off);
    assert_eq!((settings.system_sound, settings.transcript), (SystemSound::Off, false));

    let off = sources(&d.app).unwrap();
    assert!(off.iter().all(|row| !row.on));
    off.into_iter().for_each(|row| drop(d.click(row.switch)));
    assert_eq!(d.app.settings().microphone, headset);
    assert_eq!(d.app.settings().system_sound, SystemSound::ChosenApp);

    // The headset is in its box.
    d.send(Event::System(System { devices: Vec::new(), ..Driver::system() }));
    let names: Vec<_> = sources(&d.app).unwrap()[1].choices.clone();
    let names: Vec<_> = names.iter().map(|c| (c.title.as_str(), c.chosen)).collect();
    assert_eq!(names, [("System Default (MacBook Pro Microphone)", false), ("AirPods Pro", true)]);
}

#[test]
fn the_microphone_can_change_while_recording() {
    let mut d = driver();
    let set = |microphone| Action::Set(Change::Microphone(microphone));
    d.start("Zoom");
    d.progress(MINUTE, |_| {});
    let headset = Microphone::Device { id: "air".into(), name: "AirPods Pro".into() };
    let effects = d.click(set(headset.clone()));
    assert_eq!(effects, [Effect::SaveSettings, Effect::UseMicrophone(headset.clone())]);
    let effects = d.click(set(Microphone::Off));
    assert_eq!(effects, [Effect::SaveSettings, Effect::Mute(true)], "off means off, at once");
    assert_eq!(d.click(Action::Mute(false)), [Effect::Mute(false)]);

    let on = [Effect::SaveSettings, Effect::UseMicrophone(headset.clone()), Effect::Mute(false)];
    d.click(set(Microphone::Off));
    assert_eq!(d.click(set(headset.clone())), on, "whoever chooses a microphone wants to be heard");
    d.click(Action::Mute(true));
    for off in [false, true] {
        if off {
            d.click(set(Microphone::Off));
        }
        assert_eq!(d.click(set(headset.clone())), on[..2], "but not whoever has muted it");
    }

    // Without a track for it, a microphone would be open for nothing.
    d.progress(MINUTE, |p| p.microphone = None);
    assert_eq!(d.click(set(headset)), [Effect::SaveSettings]);
}

#[test]
fn recordings_without_a_transcript_have_no_session() {
    let without = |changes: &[Change]| {
        let mut d = driver();
        for change in changes {
            d.click(Action::Set(change.clone()));
        }
        d.click(Action::Choose);
        order(&d.send(Event::Chosen(None))).session.is_none()
    };
    assert!(!without(&[]));
    assert!(without(&[Change::Transcript(false)]));
    assert!(!without(&[Change::MicrophoneOn(false)]));
    assert!(without(&[Change::MicrophoneOn(false), Change::SystemSoundOn(false)]));
}

#[test]
fn words_are_edited_in_place() {
    let mut d = driver();
    d.click(Action::AddWord);
    d.click(Action::AddWord);
    let edit = |index, heard, text: &str| Action::EditWord { index, heard, text: text.into() };
    assert_eq!(d.click(edit(1, true, "đép lói")), [Effect::SaveSettings]);
    d.click(edit(1, false, "deploy"));
    d.click(Action::RemoveWord(0));
    assert_eq!(d.click(edit(7, false, "nothing")), []);
    let words = &d.app.settings().replacements;
    assert_eq!((words[0].heard.as_str(), words[0].written.as_str()), ("đép lói", "deploy"));
    assert_eq!(words.len(), 1);
}

/// The first thing that an app does about notices: those of a run that crashed are wrong now.
const FORGET: Effect = Effect::ForgetNotices(&["disk", "window"]);

#[test]
fn the_first_start_ends_with_one_click() {
    let root = tempfile::tempdir().unwrap();
    let system = System { screen: false, microphone: Permission::NotAsked, ..Driver::system() };
    let (mut app, effects) = App::new(
        places(&root),
        Settings::default(),
        History::default(),
        Locale::Vi,
        system,
        &now(),
    );
    let later = Effect::Later(LOOK, Timer::Update);
    let expected = [Effect::ListModels, FORGET, Effect::ShowWelcome, Effect::LookForUpdate, later];
    assert_eq!(effects, expected);
    assert_eq!(app.status().sign, Sign::Crescent, "the window says what is needed");
    let begin = app.welcome().begin.action;
    let effects = app.handle(Event::Clicked(begin), &now());
    assert_eq!(effects, [Effect::SaveSettings, Effect::CloseWelcome, Effect::AskNotices]);
    assert!(app.settings().welcomed);
    assert_eq!(app.status().sign, Sign::Attention);
}

/// A notification can be clicked after the app has started again, so it only has text.
#[test]
fn a_new_version_is_installed_with_one_click() {
    let mut d = driver();
    let newest = |text: &str| Event::Updater(UpdaterNews::Newest(text.parse().ok()));
    for old in ["", "0.0.9", env!("CARGO_PKG_VERSION")] {
        d.send(newest(old));
        assert!(cards(&d.app).is_empty(), "{old:?} is not new");
    }
    d.send(newest("9.0.0"));
    assert_eq!(cards(&d.app), ["MoonCapture 9.0.0 is available"]);
    assert!(sources(&d.app).is_some(), "nothing urgent");
    d.send(Event::System(System { screen: false, ..Driver::system() }));
    assert_eq!(cards(&d.app).len(), 2, "it may also help whoever cannot record");
    d.send(Event::System(Driver::system()));
    d.click(Action::Dismiss(News::Update));
    d.send(newest("9.0.0"));
    assert!(cards(&d.app).is_empty(), "once is enough");
    assert!(format!("{:?}", d.app.menu()).contains("Update to 9.0.0"));

    let version = "9.0.0".parse().unwrap();
    assert_eq!(d.click(Action::Update), [Effect::Update(version)]);
    assert_eq!(d.click(Action::Update), [], "it is on its way");
    d.send(Event::Updater(UpdaterNews::Failed));
    assert_eq!(cards(&d.app), ["The app was not updated"]);
    assert_eq!(d.click(Action::Update), [Effect::Update(version)]);
    let effects = d.send(Event::Updater(UpdaterNews::Ready));
    assert_eq!(effects, [Effect::FinishUpdate, Effect::Quit]);
}

#[test]
fn an_update_waits_for_the_recording() {
    let mut d = driver();
    d.send(Event::Updater(UpdaterNews::Newest("9.0.0".parse().ok())));
    d.click(Action::Update);
    d.start("Zoom");
    assert_eq!(d.send(Event::Updater(UpdaterNews::Ready)), []);
    assert_eq!(d.click(Action::Update), []);
    assert!(!format!("{:?}", d.app.menu()).contains("9.0.0"));
    d.finish(Reason::Asked, MINUTE, None);
    assert_eq!(cards(&d.app), ["The new version is ready"]);
    assert_eq!(d.click(Action::Update), [Effect::FinishUpdate, Effect::Quit]);
}

#[test]
fn nobody_looks_for_new_versions_against_the_will_of_the_user() {
    let mut d = driver();
    let later = Effect::Later(LOOK, Timer::Update);
    let timer = || Event::Timer(Timer::Update);
    assert_eq!(d.send(timer()), [Effect::LookForUpdate, later.clone()]);
    assert_eq!(d.click(Action::Set(Change::Updates(false))), [Effect::SaveSettings]);
    assert_eq!(d.send(timer()), [later]);
    let on = d.click(Action::Set(Change::Updates(true)));
    assert_eq!(on, [Effect::SaveSettings, Effect::LookForUpdate]);
}

#[test]
fn actions_survive_as_text() {
    let paths = [Action::Open("/a/Họp.md".into()), Action::Retry("/s".into())];
    for action in paths.into_iter().chain([
        Action::Stop,
        Action::ShowPanel,
        Action::Set(Change::Microphone(Microphone::Default)),
        Action::ShowSettings(Page::Words),
    ]) {
        assert_eq!(Action::from_text(&action.to_text()), Some(action));
    }
    assert_eq!(Action::from_text("something else"), None);
}

/// Everything that is on the screen at a moment: words, and what can be clicked.
#[derive(Clone, Debug, Default, PartialEq)]
struct Seen {
    words: Vec<String>,
    actions: Vec<Action>,
}

impl Seen {
    fn all(app: &App) -> Self {
        let mut seen = Self::default();
        seen.words.push(app.status().label);
        app.panel(&now()).into_iter().for_each(|block| seen.block(block));
        for item in app.menu() {
            match item {
                MenuItem::Title(title) => seen.words.push(title),
                MenuItem::Command { title, action, .. } => seen.add(title, action),
                MenuItem::Choices { title, choices } => {
                    seen.words.push(title);
                    seen.choices(choices);
                }
                MenuItem::Separator => {}
            }
        }
        for page in Page::ALL {
            seen.words.push(app.page_title(page).into());
            for group in app.page(page) {
                seen.words.extend(group.title.into_iter().chain(group.note));
                group.rows.into_iter().for_each(|row| seen.row(row));
            }
        }
        let welcome = app.welcome();
        seen.words.extend([welcome.title, welcome.note, welcome.consent]);
        welcome.rows.into_iter().for_each(|row| seen.row(row));
        seen.add(welcome.begin.title, welcome.begin.action);
        seen
    }

    fn add(&mut self, title: String, action: Action) {
        self.words.push(title);
        self.actions.push(action);
    }

    fn button(&mut self, button: Button) {
        self.add(button.title, button.action);
    }

    fn choices(&mut self, choices: Vec<Choice>) {
        choices.into_iter().for_each(|choice| self.add(choice.title, choice.action));
    }

    fn block(&mut self, block: Block) {
        match block {
            Block::Header { title, settings, .. } => self.words.extend([title, settings]),
            Block::Clock { time, note, .. } => self.words.extend([time, note]),
            Block::Levels(levels) => {
                self.words.extend([levels.others, levels.me]);
                levels.mute.into_iter().for_each(|(mute, _)| self.button(mute));
            }
            Block::Card { title, note, buttons, close, .. } => {
                self.words.extend([title, note]);
                buttons.into_iter().chain(close).for_each(|button| self.button(button));
            }
            Block::Warning { text, remedy } => {
                self.words.push(text);
                match remedy {
                    Some(Remedy::Button(button)) => self.button(button),
                    Some(Remedy::Menu(title, choices)) => {
                        self.words.push(title);
                        self.choices(choices);
                    }
                    None => {}
                }
            }
            Block::Line { text, .. } => self.words.push(text),
            Block::Start { main, other } | Block::Pair(main, other) => {
                self.button(main);
                self.button(other);
            }
            Block::Sources(rows) => {
                for row in rows {
                    self.add(row.name, row.switch);
                    self.choices(row.choices);
                }
            }
            Block::Recent { title, items } => {
                self.words.push(title);
                for item in items {
                    self.words.extend([item.title, item.note]);
                    self.button(item.button);
                }
            }
        }
    }

    fn row(&mut self, row: Row) {
        self.words.extend(row.note);
        match row.control {
            // These have a name of their own.
            Control::Word { remove, .. } => self.button(remove),
            Control::Button(button) => self.button(button),
            Control::Switch(_, action) => self.add(row.name, action),
            Control::Segments(choices) | Control::Menu(choices) => self.choices(choices),
            Control::Progress(_, words, button) => {
                self.words.push(words);
                self.button(button);
            }
            Control::Model { choice, button, .. } => {
                self.add(choice.title, choice.action);
                button.into_iter().for_each(|button| self.button(button));
            }
            Control::Good(words) => self.words.push(words),
            Control::Text(_) | Control::Level => {}
        }
    }
}

#[test]
fn no_button_is_dead() {
    let root = tempfile::tempdir().unwrap();
    for (name, app) in moments(&places(&root), Locale::Vi, &now()) {
        let seen = Seen::all(&app);
        assert!(seen.actions.len() > 10, "{name}");
        for action in seen.actions {
            let mut after = app.clone();
            let effects = after.handle(Event::Clicked(action.clone()), &now());
            let changed = Seen::all(&after) != Seen::all(&app) || after.quitting != app.quitting;
            assert!(!effects.is_empty() || changed, "{name}: nothing happens after {action:?}");
        }
    }
}

#[test]
fn both_languages_are_complete() {
    let root = tempfile::tempdir().unwrap();
    let all = |locale| moments(&places(&root), locale, &now());
    // Names, and words that are the same in both languages.
    let same = [
        "MoonCapture",
        "Transcript",
        "Zoom",
        "Google Chrome",
        "MacBook",
        "AirPods",
        " MB",
        "HEVC",
        "H.264",
        "Full HD",
        "Tiếng Việt",
        "English",
    ];
    let mut words = 0;
    for ((name, vi), (_, en)) in all(Locale::Vi).iter().zip(&all(Locale::En)) {
        let (vi, en) = (Seen::all(vi), Seen::all(en));
        assert_eq!(vi.words.len(), en.words.len(), "{name}");
        for (vi, en) in vi.words.iter().zip(&en.words) {
            assert!(!vi.trim().is_empty() && !en.trim().is_empty(), "{name}: {vi:?} {en:?}");
            for text in [vi, en] {
                assert_eq!(text.trim(), text, "{name}");
                assert!(!text.contains("  ") && !text.contains('\n'), "{name}: {text}");
            }
            let foreign = en
                .chars()
                .any(|c| "ăâđêôơưạảấầẩẫậắằẳẵặẹẻẽếềểễệỉịọỏốồổỗộớờởỡợụủứừửữựỳỵỷỹ".contains(c));
            assert!(!foreign || en == "Tiếng Việt", "{name}: {en}");
            let known = same.iter().any(|word| en.contains(word));
            let words_only = en.chars().any(char::is_alphabetic) && !en.starts_with('/');
            assert!(vi != en || known || !words_only, "{name}: {en:?} is not translated");
            words += 1;
        }
    }
    assert!(words > 1000, "{words}");
}

#[test]
fn the_settings_say_what_they_do() {
    let mut d = driver();
    let words = |d: &Driver, page| {
        let rows = d.app.page(page).into_iter().flat_map(|group| group.rows);
        rows.map(|row| format!("{:?}", (row.name, row.note, row.control))).collect::<String>()
    };
    assert!(
        words(&d, Page::Video).contains("At most 1.6 GB per hour."),
        "{}",
        words(&d, Page::Video)
    );
    d.click(Action::Set(Change::Quality(Quality::High)));
    assert!(
        words(&d, Page::Video).contains("At most 3.1 GB per hour."),
        "{}",
        words(&d, Page::Video)
    );

    assert!(words(&d, Page::Transcript).contains("Add punctuation"));
    d.click(Action::Set(Change::Language(Language::En)));
    assert!(!words(&d, Page::Transcript).contains("Add punctuation"), "only for Vietnamese");
    assert!(words(&d, Page::Transcript).contains("Downloaded, 557 MB"));
    let used = |d: &Driver| words(d, Page::Transcript).contains("RemoveModel(Compact)");
    assert!(!used(&d), "the one in use stays");
    d.click(Action::Set(Change::Model(Model::Accurate)));
    assert!(used(&d));

    assert!(words(&d, Page::Sound).contains("Level"));
    d.send(Event::System(System { microphone: Permission::Denied, ..Driver::system() }));
    let sound = words(&d, Page::Sound);
    assert!(sound.contains("AllowMicrophone") && !sound.contains("Level"), "{sound}");
}
