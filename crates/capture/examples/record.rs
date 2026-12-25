//! Records without the app: `cargo run -p mooncapture-capture --example record -- --help`.

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("This only works on macOS.");
}

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    mac::main()
}

#[cfg(target_os = "macos")]
mod mac {
    use std::{
        env,
        io::{self, BufRead, Write},
        path::PathBuf,
        process::ExitCode,
        sync::mpsc,
        thread,
        time::Duration,
    };

    use jiff::ZonedDateTime;
    use mooncapture_capture::{
        content::Content,
        permission,
        recorder::{Recorder, Request},
    };
    use mooncapture_core::{
        locale::Locale,
        naming::movie_path,
        recording::{Ending, Event, Reason},
        session::{FORMAT, Manifest, State, TranscriptRequest},
        settings::{Codec, Microphone, Settings, SystemSound},
    };

    const HELP: &str = "\
Records the main display, or a window, into a folder.

record [FOLDER] [options]

  --seconds N       stop after N seconds (otherwise: Enter)
  --window          record the window in front, not the display
  --app-sound       only the sound of what is recorded
  --no-sound        no sound of the Mac
  --no-microphone   no microphone
  --h264            H.264, not HEVC
  --60              60 pictures per second
  --session         also write the sound for the transcriber

While it runs: p pauses or goes on, m switches the microphone off or on, Enter stops.";

    enum News {
        Recorder(Event),
        Key(String),
        TimeIsUp,
    }

    pub(super) fn main() -> ExitCode {
        let mut settings = Settings::default();
        let mut folder = PathBuf::from(".");
        let (mut seconds, mut window, mut with_session) = (None, false, false);
        let mut arguments = env::args().skip(1);
        while let Some(argument) = arguments.next() {
            match argument.as_str() {
                "--seconds" => seconds = arguments.next().and_then(|n| n.parse().ok()),
                "--window" => window = true,
                "--app-sound" => settings.system_sound = SystemSound::ChosenApp,
                "--no-sound" => settings.system_sound = SystemSound::Off,
                "--no-microphone" => settings.microphone = Microphone::Off,
                "--h264" => settings.codec = Codec::H264,
                "--60" => settings.frame_rate = 60,
                "--session" => with_session = true,
                name if !name.starts_with('-') => folder = PathBuf::from(name),
                _ => {
                    println!("{HELP}");
                    return ExitCode::FAILURE;
                }
            }
        }
        if !permission::screen() {
            permission::ask_for_screen();
            eprintln!("Allow this program to record the screen, then start it again.");
            return ExitCode::FAILURE;
        }
        let content = if window {
            Content::windows().map(|windows| windows.into_iter().next())
        } else {
            Content::main_display().map(Some)
        };
        let content = match content {
            Ok(Some(content)) => content,
            Ok(None) => {
                eprintln!("There is no window.");
                return ExitCode::FAILURE;
            }
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
        };
        let start = ZonedDateTime::now();
        let title = content.app().unwrap_or("Screen").to_owned();
        let movie = movie_path(&folder, &start, &title);
        let session = with_session.then(|| {
            let manifest = Manifest {
                format: FORMAT,
                title,
                started_at: Some(start),
                movie: movie.clone(),
                state: State::Recording,
                sources: Vec::new(),
                transcript: TranscriptRequest::new(&settings, Locale::En),
            };
            (folder.join("Sessions"), manifest)
        });
        let ending = record(Request { content, movie, session, settings }, seconds);
        println!("\n{ending:#?}");
        if ending.reason == Reason::Asked { ExitCode::SUCCESS } else { ExitCode::FAILURE }
    }

    fn record(request: Request, seconds: Option<u64>) -> Ending {
        let (sender, news) = mpsc::channel();
        let from_recorder = sender.clone();
        let recorder = Recorder::start(request, move |event| {
            let _ = from_recorder.send(News::Recorder(event));
        });
        if let Some(seconds) = seconds {
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(seconds));
                let _ = sender.send(News::TimeIsUp);
            });
        } else {
            thread::spawn(move || {
                for line in io::stdin().lock().lines().map_while(Result::ok) {
                    let _ = sender.send(News::Key(line));
                }
            });
        }
        let (mut paused, mut muted) = (false, false);
        for event in news {
            match event {
                News::Recorder(Event::Progress(p)) => {
                    paused = p.paused;
                    let bar = |level: Option<f32>| {
                        level.map_or("-".into(), |level| format!("{:3.0}", level * 100.0))
                    };
                    print!(
                        "\r{:8.1} s  system {}  microphone {} ({}){} ",
                        p.length.0 as f64 / 1e9,
                        bar(p.system),
                        bar(p.microphone),
                        p.microphone_name.as_deref().unwrap_or("none"),
                        if p.paused { "  paused" } else { "" },
                    );
                    let _ = io::stdout().flush();
                }
                News::Recorder(Event::Finished(ending)) => return ending,
                News::Recorder(event) => println!("\r{event:?}"),
                News::Key(key) if key == "p" && paused => recorder.resume(),
                News::Key(key) if key == "p" => recorder.pause(),
                News::Key(key) if key == "m" => {
                    muted = !muted;
                    recorder.mute_microphone(muted);
                }
                News::Key(_) | News::TimeIsUp => recorder.stop(),
            }
        }
        unreachable!("the recorder always says how it ended")
    }
}
