//! What the user can change, and how it is kept.

use std::{fs, io, path::Path, path::PathBuf};

use serde::{Deserialize, Serialize};

use crate::{files::write_atomic, locale::Locale};

/// Version of the settings file that this program writes and reads.
const FORMAT: u32 = 1;

/// A word or phrase that the speech model gets wrong, and how to write it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replacement {
    /// What the model writes.
    pub heard: String,
    /// What the user wants to read.
    pub written: String,
}

/// Which sound of the Mac to record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemSound {
    /// Everything that the Mac plays.
    #[default]
    Everything,
    /// Only the app that is recorded.
    ChosenApp,
    /// Nothing.
    Off,
}

/// Which microphone to record.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Microphone {
    /// The input that is set in System Settings, also when it changes.
    #[default]
    Default,
    /// Always the same device.
    Device {
        /// Identifier that macOS gives the device.
        id: String,
        /// Name for the menu while the device is not connected.
        name: String,
    },
    /// Nothing.
    Off,
}

impl Microphone {
    /// The device to record now, by its identifier: the chosen one while it is connected,
    /// otherwise the one of the system. Nothing if there is none, or none is wanted.
    pub fn pick<'a>(
        &self,
        connected: impl IntoIterator<Item = &'a str>,
        default: Option<&'a str>,
    ) -> Option<&'a str> {
        match self {
            Self::Off => None,
            Self::Default => default,
            Self::Device { id, .. } => connected.into_iter().find(|c| c == id).or(default),
        }
    }
}

/// Limit for the longest side of the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoSize {
    /// 1920 pixels.
    #[default]
    FullHd,
    /// 2560 pixels.
    Large,
    /// All pixels of the screen.
    Native,
}

/// How the picture is compressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Codec {
    /// Small files.
    #[default]
    Hevc,
    /// Plays on every device.
    H264,
}

/// How much room the picture gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    /// Enough for slides, documents and faces.
    #[default]
    Standard,
    /// Twice as much, for film and animation.
    High,
}

/// Which speech model writes the transcript.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Model {
    /// Fast, for every Mac.
    #[default]
    Compact,
    /// Better with English words, for Macs with 16 GB of memory or more.
    Accurate,
    /// The smallest, for Macs with little memory or disk. Worse with English words.
    Tiny,
}

impl Model {
    /// Every model, the default first.
    pub const ALL: [Self; 3] = [Self::Compact, Self::Accurate, Self::Tiny];

    /// The model with a name in the catalogue.
    #[must_use]
    pub fn with_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|model| model.id() == id)
    }

    /// Name in the model catalogue.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Accurate => "accurate",
            Self::Tiny => "tiny",
        }
    }
}

/// Main language of the meetings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    /// Vietnamese, with English words in it.
    #[default]
    Vi,
    /// English.
    En,
}

impl Language {
    /// Code that the speech model understands.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Vi => "vi",
            Self::En => "en",
        }
    }
}

/// Colours of the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    /// Like the rest of the system.
    #[default]
    Automatic,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

/// Everything that the user can change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    format: u32,
    /// Folder for recordings. Without one, `~/Movies/MoonCapture`.
    pub folder: Option<PathBuf>,
    /// Which sound of the Mac to record.
    pub system_sound: SystemSound,
    /// Which microphone to record.
    pub microphone: Microphone,
    /// Limit for the longest side of the picture.
    pub video_size: VideoSize,
    /// Frames per second, 30 or 60.
    pub frame_rate: u32,
    /// How the picture is compressed.
    pub codec: Codec,
    /// How much room the picture gets.
    pub quality: Quality,
    /// Whether the mouse pointer is in the picture.
    pub show_pointer: bool,
    /// Whether to write a transcript.
    pub transcript: bool,
    /// Which speech model writes it.
    pub model: Model,
    /// Main language of the meetings.
    pub language: Language,
    /// Whether to add missing punctuation to Vietnamese.
    pub punctuation: bool,
    /// Words to write in another way.
    pub replacements: Vec<Replacement>,
    /// Language of the interface. Without one, the language of the system.
    pub locale: Option<Locale>,
    /// Colours of the app.
    pub appearance: Appearance,
    /// Whether to look for new versions of the app.
    pub updates: bool,
    /// Whether the user has seen the window of the first start.
    pub welcomed: bool,
    /// Whether macOS has shown its question about the screen. It does so only once.
    pub asked_for_screen: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            format: FORMAT,
            folder: None,
            system_sound: SystemSound::default(),
            microphone: Microphone::default(),
            video_size: VideoSize::default(),
            frame_rate: 30,
            codec: Codec::default(),
            quality: Quality::default(),
            show_pointer: true,
            transcript: true,
            model: Model::default(),
            language: Language::default(),
            punctuation: true,
            replacements: Vec::new(),
            locale: None,
            appearance: Appearance::default(),
            updates: true,
            welcomed: false,
            asked_for_screen: false,
        }
    }
}

impl Settings {
    /// Reads the settings for the app, which owns the file. A missing file gives the defaults.
    /// A file that we cannot read, or that a newer version wrote, is renamed to `….old` and
    /// the defaults are used.
    #[must_use]
    pub fn load(path: &Path) -> Self {
        Self::read(path).unwrap_or_else(|| {
            let _ = fs::rename(path, path.with_extension("json.old"));
            Self::default()
        })
    }

    /// Reads the settings and changes nothing. `None` if there are none that we can read.
    #[must_use]
    pub fn read(path: &Path) -> Option<Self> {
        let settings: Self = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        (settings.format == FORMAT).then(|| settings.repaired())
    }

    /// Writes the settings.
    ///
    /// # Errors
    ///
    /// Fails if the folder cannot be written.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        write_atomic(path, &serde_json::to_vec_pretty(self)?)
    }

    fn repaired(mut self) -> Self {
        if self.frame_rate != 60 {
            self.frame_rate = 30;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a/settings.json");
        assert_eq!(Settings::load(&path), Settings::default());
        let settings = Settings {
            microphone: Microphone::Device { id: "x:1".into(), name: "Tai nghe".into() },
            system_sound: SystemSound::ChosenApp,
            frame_rate: 60,
            replacements: vec![Replacement { heard: "a".into(), written: "b".into() }],
            locale: Some(Locale::Vi),
            ..Settings::default()
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
    }

    #[test]
    fn a_microphone_that_is_gone_is_replaced() {
        let chosen = Microphone::Device { id: "usb".into(), name: "Headset".into() };
        assert_eq!(chosen.pick(["mac", "usb"], Some("mac")), Some("usb"));
        assert_eq!(chosen.pick(["mac"], Some("mac")), Some("mac"));
        assert_eq!(chosen.pick([], None), None);
        assert_eq!(Microphone::Default.pick(["mac", "usb"], Some("usb")), Some("usb"));
        assert_eq!(Microphone::Off.pick(["mac"], Some("mac")), None);
    }

    #[test]
    fn missing_and_unknown_fields_are_fine() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, br#"{"format":1,"codec":"h264","frame_rate":25,"new":[1]}"#).unwrap();
        let expected = Settings { codec: Codec::H264, ..Settings::default() };
        assert_eq!(Settings::load(&path), expected);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for content in [&br#"{"format":2,"codec":"av1"}"#[..], b"{oh"] {
            fs::write(&path, content).unwrap();
            assert_eq!(Settings::read(&path), None);
            assert!(path.exists(), "only the app may move it");
            assert_eq!(Settings::load(&path), Settings::default());
            assert!(!path.exists());
            assert_eq!(fs::read(dir.path().join("settings.json.old")).unwrap(), content);
        }
    }
}
