//! The settings window and the window of the first start.

use super::{
    Action, App, Change, Choice, Control, Field, Group, Page, Row, Sign, Welcome, button,
    models::Work,
};
use crate::{
    locale::Locale,
    recording::Permission,
    settings::{
        Appearance, Codec, Language, Microphone, Model, Quality, Settings, SystemSound, VideoSize,
    },
    video::{PixelSize, bit_rate, picture_size},
};

/// Size of the display if macOS has not told us: a 14-inch MacBook Pro.
const DISPLAY: PixelSize = PixelSize { width: 3024, height: 1964 };

/// Bits per second for the sound tracks.
const SOUND: u64 = 160_000 + 128_000 + 96_000;

fn choice(title: &str, chosen: bool, change: Change) -> Choice {
    Choice { title: title.to_owned(), chosen, action: Action::Set(change) }
}

fn row(name: &str, note: Option<&str>, control: Control) -> Row {
    Row { sign: None, name: name.to_owned(), note: note.map(str::to_owned), control }
}

fn group(title: Option<&str>, rows: Vec<Row>, note: Option<&str>) -> Group {
    Group { title: title.map(str::to_owned), rows, note: note.map(str::to_owned) }
}

impl App {
    /// Title of a page of the settings window.
    #[must_use]
    pub fn page_title(&self, page: Page) -> &'static str {
        let text = self.text();
        match page {
            Page::Video => text.page_video(),
            Page::Sound => text.page_sound(),
            Page::Transcript => text.page_transcript(),
            Page::Words => text.page_words(),
            Page::General => text.page_general(),
        }
    }

    /// A page of the settings window.
    #[must_use]
    pub fn page(&self, page: Page) -> Vec<Group> {
        match page {
            Page::Video => self.video_page(),
            Page::Sound => self.sound_page(),
            Page::Transcript => self.transcript_page(),
            Page::Words => self.words_page(),
            Page::General => self.general_page(),
        }
    }

    fn video_page(&self) -> Vec<Group> {
        let (text, s) = (self.text(), &self.settings);
        let folder = self.folder();
        let sizes = [
            ("Full HD", VideoSize::FullHd),
            ("2560", VideoSize::Large),
            (text.native(), VideoSize::Native),
        ];
        let sizes = sizes.map(|(name, v)| choice(name, v == s.video_size, Change::VideoSize(v)));
        let rates = [30, 60];
        let rates = rates.map(|v| choice(&v.to_string(), v == s.frame_rate, Change::FrameRate(v)));
        let codecs = [("HEVC", Codec::Hevc), ("H.264", Codec::H264)];
        let codecs = codecs.map(|(name, v)| choice(name, v == s.codec, Change::Codec(v)));
        let qualities = [(text.standard(), Quality::Standard), (text.high(), Quality::High)];
        let qualities = qualities.map(|(name, v)| choice(name, v == s.quality, Change::Quality(v)));
        let estimate = text.estimate(bytes_per_hour(s, self.system.display.unwrap_or(DISPLAY)));
        let pointer = Action::Set(Change::ShowPointer(!s.show_pointer));
        vec![
            group(
                None,
                vec![
                    Row {
                        note: Some(short_path(&folder)),
                        ..row(
                            text.save_to(),
                            None,
                            Control::Button(button(text.change_folder(), Action::ChooseFolder)),
                        )
                    },
                    row(text.show_pointer(), None, Control::Switch(s.show_pointer, pointer)),
                ],
                None,
            ),
            group(
                Some(text.picture()),
                vec![
                    row(
                        text.video_size(),
                        Some(text.video_size_note()),
                        Control::Segments(sizes.into()),
                    ),
                    row(
                        text.frame_rate(),
                        Some(text.frame_rate_note()),
                        Control::Segments(rates.into()),
                    ),
                    row(text.codec(), Some(text.codec_note()), Control::Segments(codecs.into())),
                    row(text.quality(), Some(&estimate), Control::Segments(qualities.into())),
                ],
                None,
            ),
        ]
    }

    fn sound_page(&self) -> Vec<Group> {
        let (text, s) = (self.text(), &self.settings);
        let sounds = [
            (text.every_app(), SystemSound::Everything),
            (text.chosen_app(), SystemSound::ChosenApp),
            (text.off(), SystemSound::Off),
        ];
        let sounds =
            sounds.map(|(name, v)| choice(name, v == s.system_sound, Change::SystemSound(v)));
        let off = s.microphone == Microphone::Off;
        let mut microphones = self.microphones();
        if off {
            microphones.iter_mut().for_each(|choice| choice.chosen = false);
        }
        microphones.push(choice(text.off(), off, Change::Microphone(Microphone::Off)));
        let mut rows = vec![
            row(text.system_sound(), Some(text.system_sound_note()), Control::Menu(sounds.into())),
            row(text.microphone(), Some(text.microphone_note()), Control::Menu(microphones)),
        ];
        match self.system.microphone {
            _ if off => {}
            Permission::Granted => {
                rows.push(row(text.level(), Some(text.level_note()), Control::Level));
            }
            Permission::Denied => {
                let open = button(text.open_system_settings(), Action::AllowMicrophone);
                rows.push(Row {
                    sign: Some(Sign::Attention),
                    ..row(text.microphone_denied(), None, Control::Button(open))
                });
            }
            Permission::NotAsked => {}
        }
        vec![group(None, rows, Some(text.headphones()))]
    }

    fn transcript_page(&self) -> Vec<Group> {
        let (text, s) = (self.text(), &self.settings);
        let languages = [(text.vietnamese_short(), Language::Vi), (text.english(), Language::En)];
        let languages =
            languages.map(|(name, v)| choice(name, v == s.language, Change::Language(v)));
        let write = Control::Switch(s.transcript, Action::Set(Change::Transcript(!s.transcript)));
        let marks =
            Control::Switch(s.punctuation, Action::Set(Change::Punctuation(!s.punctuation)));
        let mut rows =
            vec![row(text.write_transcript(), Some(text.write_transcript_note()), write)];
        rows.push(row(
            text.language(),
            Some(text.language_note()),
            Control::Segments(languages.into()),
        ));
        if s.language == Language::Vi {
            rows.push(row(text.punctuation(), Some(text.punctuation_note()), marks));
        }
        let models = Model::ALL.map(|model| self.model_row(model));
        vec![
            group(None, rows, None),
            group(Some(text.model()), models.into(), Some(text.model_note())),
        ]
    }

    #[allow(clippy::cast_precision_loss, reason = "only shown")]
    fn model_row(&self, model: Model) -> Row {
        let text = self.text();
        let (name, note) = match model {
            Model::Compact => (text.compact(), text.compact_note()),
            Model::Accurate => (text.accurate(), text.accurate_note()),
            Model::Tiny => (text.tiny(), text.tiny_note()),
        };
        let chosen = self.settings.model == model;
        let state = self.models.get(model);
        let there = state.size.saturating_sub(state.missing);
        let cancel = button(text.cancel(), Action::CancelDownload(model));
        let (words, action, progress) = match state.work {
            _ if self.models.is_ready(model) => {
                // The one in use cannot be removed by accident.
                let remove = button(text.remove(), Action::RemoveModel(model));
                (text.model_ready(state.size), (!chosen).then_some(remove), None)
            }
            Work::Loading | Work::Offline => {
                let words = match state.work {
                    Work::Offline => text.no_network().to_owned(),
                    _ => text.downloaded(there, state.size),
                };
                (words, Some(cancel), Some(there as f32 / state.size.max(1) as f32))
            }
            _ if state.size == 0 => (String::new(), None, None),
            work => {
                let title =
                    if work == Work::Broken { text.download_again() } else { text.download() };
                let words = crate::format::size(state.missing, text.0);
                (words, Some(button(title, Action::Download(model))), None)
            }
        };
        let choice = choice(name, chosen, Change::Model(model));
        row(name, Some(note), Control::Model { choice, state: words, button: action, progress })
    }

    fn words_page(&self) -> Vec<Group> {
        let text = self.text();
        let words = self.settings.replacements.iter().enumerate().map(|(index, word)| {
            let remove = button(text.remove(), Action::RemoveWord(index));
            let field = |name: &str, text: &str| Field { name: name.into(), text: text.into() };
            let heard = field(text.heard_as(), &word.heard);
            let written = field(text.written_as(), &word.written);
            row("", None, Control::Word { index, heard, written, remove })
        });
        let add = Control::Button(button(text.add_word(), Action::AddWord));
        let mut rows: Vec<Row> = words.collect();
        rows.push(row("", None, add));
        vec![group(None, rows, Some(text.words_note()))]
    }

    fn general_page(&self) -> Vec<Group> {
        let (text, s) = (self.text(), &self.settings);
        let login =
            Control::Switch(self.system.login_item, Action::LoginItem(!self.system.login_item));
        let looks = [
            (text.automatic(), Appearance::Automatic),
            (text.light(), Appearance::Light),
            (text.dark(), Appearance::Dark),
        ];
        let looks = looks.map(|(name, v)| choice(name, v == s.appearance, Change::Appearance(v)));
        // Everybody has to be able to read the name of their own language.
        let locales = [
            (text.automatic(), None),
            ("Tiếng Việt", Some(Locale::Vi)),
            ("English", Some(Locale::En)),
        ];
        let locales = locales.map(|(name, v)| choice(name, v == s.locale, Change::Locale(v)));
        let updates = Control::Switch(s.updates, Action::Set(Change::Updates(!s.updates)));
        vec![
            group(
                None,
                vec![
                    row(text.login_item(), None, login),
                    row(text.appearance(), None, Control::Segments(looks.into())),
                    row(text.app_language(), None, Control::Segments(locales.into())),
                ],
                None,
            ),
            group(
                None,
                vec![
                    row(text.look_for_updates(), Some(text.look_for_updates_note()), updates),
                    row(
                        &text.version(env!("CARGO_PKG_VERSION")),
                        Some(text.open_source()),
                        Control::Button(button(text.website(), Action::Website)),
                    ),
                ],
                None,
            ),
        ]
    }

    /// The window of the first start.
    #[must_use]
    #[allow(clippy::cast_precision_loss, reason = "only shown")]
    pub fn welcome(&self) -> Welcome {
        let text = self.text();
        let good = || Control::Good(text.allowed().into());
        let screen = if self.system.screen {
            good()
        } else {
            Control::Button(button(text.allow(), Action::AllowScreen))
        };
        let microphone = match self.system.microphone {
            Permission::Granted => good(),
            Permission::NotAsked => Control::Button(button(text.allow(), Action::AllowMicrophone)),
            Permission::Denied => {
                Control::Button(button(text.open_system_settings(), Action::AllowMicrophone))
            }
        };
        let model = self.settings.model;
        let state = self.models.get(model);
        let there = state.size.saturating_sub(state.missing);
        let part = there as f32 / state.size.max(1) as f32;
        let cancel = button(text.cancel(), Action::CancelDownload(model));
        let download = match state.work {
            _ if self.models.is_ready(model) => Control::Good(text.model_ready(state.size)),
            // The transcriber has not told us yet.
            _ if state.size == 0 => Control::Text(String::new()),
            Work::Loading => Control::Progress(part, text.downloaded(there, state.size), cancel),
            Work::Offline => Control::Progress(part, text.no_network().into(), cancel),
            Work::Broken => Control::Button(button(text.download_again(), Action::Download(model))),
            Work::Nothing => Control::Button(button(text.download(), Action::Download(model))),
        };
        let row = |sign, name: &str, note: String, control| Row {
            sign: Some(sign),
            name: name.to_owned(),
            note: Some(note),
            control,
        };
        Welcome {
            title: text.welcome().into(),
            note: text.welcome_note().into(),
            rows: vec![
                row(Sign::Screen, text.welcome_screen(), text.welcome_screen_note().into(), screen),
                row(
                    Sign::Microphone,
                    text.microphone(),
                    text.welcome_microphone_note().into(),
                    microphone,
                ),
                row(Sign::Speech, text.model(), text.welcome_model_note(state.size), download),
            ],
            begin: button(text.begin(), Action::Begin),
            consent: text.consent().into(),
        }
    }
}

/// How much an hour takes if the whole display changes all the time.
fn bytes_per_hour(s: &Settings, display: PixelSize) -> u64 {
    let (width, height) = (f64::from(display.width), f64::from(display.height));
    let size = picture_size(width, height, 1.0, s.video_size);
    (u64::from(bit_rate(size, s.frame_rate, s.codec, s.quality)) + SOUND) * 3600 / 8
}

/// A path with `~` for the home folder.
fn short_path(path: &std::path::Path) -> String {
    let home = std::env::home_dir();
    match home.as_deref().and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}
