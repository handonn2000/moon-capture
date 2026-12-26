//! What is on the screen, described without macOS.
//!
//! The program draws these descriptions with the controls of the system and sends back the
//! [`Action`] of whatever the user clicks.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{
    locale::Locale,
    settings::{Appearance, Codec, Language, Microphone, Model, Quality, SystemSound, VideoSize},
};

/// Something that the user can do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Action {
    /// Choose what to record in the picker of macOS, and record it.
    Choose,
    /// Record the screen on which the panel is.
    RecordScreen,
    /// Stop the clock.
    Pause,
    /// Go on after a pause.
    Resume,
    /// End the recording.
    Stop,
    /// Record silence instead of the microphone, or the microphone again.
    Mute(bool),
    /// Mute the recorded app on this Mac, or let the user hear it again. The recording keeps the
    /// sound.
    MuteApp(bool),
    /// Change a setting.
    Set(Change),
    /// Open a file with its program.
    Open(PathBuf),
    /// Show a file in the Finder.
    Reveal(PathBuf),
    /// Open the folder with the recordings.
    OpenFolder,
    /// Ask for another folder.
    ChooseFolder,
    /// Allow recording of the screen. Asks macOS, or opens System Settings.
    AllowScreen,
    /// Allow the microphone. Asks macOS, or opens System Settings.
    AllowMicrophone,
    /// Download a speech model.
    Download(Model),
    /// Stop a download. What is there is kept.
    CancelDownload(Model),
    /// Delete a speech model.
    RemoveModel(Model),
    /// Try once more to write a transcript that failed.
    Retry(PathBuf),
    /// Give up a transcript that failed. The movie stays.
    Skip(PathBuf),
    /// Add an empty line to the words.
    AddWord,
    /// Change one side of a line in the words.
    EditWord {
        /// Number of the line.
        index: usize,
        /// Whether this is what was heard. Otherwise it is what to write.
        heard: bool,
        /// The new text.
        text: String,
    },
    /// Delete a line in the words.
    RemoveWord(usize),
    /// Open the panel.
    ShowPanel,
    /// Open the settings window on a page.
    ShowSettings(Page),
    /// The user has seen the first window.
    Begin,
    /// Open at login, or not.
    LoginItem(bool),
    /// Open the page of the project.
    Website,
    /// Install the new version of the app, and open the app again.
    Update,
    /// Take a message away.
    Dismiss(News),
    /// End the app. A recording is saved first.
    Quit,
}

impl Action {
    /// This action as text. A notification keeps it while the app is not running.
    #[must_use]
    pub fn to_text(&self) -> String {
        // Only a path that is not text cannot be written. Then a click does nothing.
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Reads what [`Self::to_text`] has written, perhaps in another version of the app.
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }
}

/// Messages that stay in the panel until the user has seen them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum News {
    /// A transcript is finished.
    Transcript,
    /// A recording has failed.
    Problem,
    /// There is a new version of the app.
    Update,
}

/// A change of one setting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[allow(missing_docs, reason = "named after the fields of `Settings`")]
pub enum Change {
    Folder(PathBuf),
    SystemSound(SystemSound),
    /// Records the sound of the Mac or not, without forgetting which sound.
    SystemSoundOn(bool),
    Microphone(Microphone),
    /// Records a microphone or not, without forgetting which one.
    MicrophoneOn(bool),
    VideoSize(VideoSize),
    FrameRate(u32),
    Codec(Codec),
    Quality(Quality),
    ShowPointer(bool),
    Transcript(bool),
    Model(Model),
    Language(Language),
    Punctuation(bool),
    Locale(Option<Locale>),
    Appearance(Appearance),
    Updates(bool),
}

/// The pages of the settings window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[allow(missing_docs, reason = "named after their titles")]
pub enum Page {
    #[default]
    Video,
    Sound,
    Transcript,
    Words,
    General,
}

impl Page {
    /// Every page, in order.
    pub const ALL: [Self; 5] =
        [Self::Video, Self::Sound, Self::Transcript, Self::Words, Self::General];
}

/// A small picture that tells the state. The words next to it say the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sign {
    /// A crescent: nothing is happening.
    Crescent,
    /// A red light.
    Recording,
    /// Two bars.
    Paused,
    /// A moon that is filled up to this part, from 0 to 1.
    Moon(f32),
    /// A full moon with a tick.
    Done,
    /// An orange triangle: the user is needed.
    Attention,
    /// The display.
    Screen,
    /// A microphone.
    Microphone,
    /// Speech that becomes text.
    Speech,
}

/// A button with words.
#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    /// Its words.
    pub title: String,
    /// What happens on a click.
    pub action: Action,
}

/// One of several possibilities.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// Its words.
    pub title: String,
    /// Whether it is the current one.
    pub chosen: bool,
    /// What happens when it is chosen.
    pub action: Action,
}

/// The icon in the menu bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    /// The picture.
    pub sign: Sign,
    /// Words or a time next to it.
    pub text: Option<String>,
    /// What VoiceOver says.
    pub label: String,
}

/// A part of the panel, from top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// The first line, with a button for the settings.
    Header {
        /// The state.
        sign: Sign,
        /// The state in words.
        title: String,
        /// What VoiceOver says for the button.
        settings: String,
    },
    /// The large time of a recording.
    Clock {
        /// The time.
        time: String,
        /// A line below it.
        note: String,
        /// Whether it runs.
        running: bool,
    },
    /// The two sources of sound.
    Levels(Levels),
    /// Something to know, with a bar if it takes a while, and buttons.
    Card {
        /// What kind of message it is.
        sign: Sign,
        /// The message.
        title: String,
        /// More about it.
        note: String,
        /// How far it is, from 0 to 1.
        progress: Option<f32>,
        /// What the user can do about it. The first one is the most likely.
        buttons: Vec<Button>,
        /// A small button in the corner that takes the card away.
        close: Option<Button>,
    },
    /// A short warning.
    Warning {
        /// The warning.
        text: String,
        /// What the user can do about it.
        remedy: Option<Remedy>,
    },
    /// A quiet line.
    Line {
        /// A picture.
        sign: Sign,
        /// The words.
        text: String,
    },
    /// The large buttons that begin a recording, one below the other.
    Start {
        /// The usual way.
        main: Button,
        /// Another way.
        other: Button,
    },
    /// Two buttons side by side. The second one is what Return does.
    Pair(Button, Button),
    /// What will be recorded.
    Sources(Vec<SourceRow>),
    /// The last recordings.
    Recent {
        /// Title of the list.
        title: String,
        /// The recordings.
        items: Vec<RecentItem>,
    },
}

/// What helps against a warning.
#[derive(Clone, Debug, PartialEq)]
pub enum Remedy {
    /// One thing.
    Button(Button),
    /// A choice, behind a button with a title.
    Menu(String, Vec<Choice>),
}

/// Loudness from 0 to 1, or nothing if a source is not recorded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Levels {
    /// Name of the other side.
    pub others: String,
    /// Its loudness.
    pub others_level: Option<f32>,
    /// The switch that mutes the recorded app on this Mac, and whether it is muted.
    pub mute_others: Option<(Button, bool)>,
    /// Name of the user.
    pub me: String,
    /// Loudness of the microphone.
    pub me_level: Option<f32>,
    /// The switch for the own microphone, and whether it is off.
    pub mute: Option<(Button, bool)>,
}

/// A source that can be switched on and off.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceRow {
    /// Its name.
    pub name: String,
    /// Which one of its kind.
    pub choices: Vec<Choice>,
    /// Whether it is on.
    pub on: bool,
    /// What a click on the switch does.
    pub switch: Action,
}

/// A recording in the list.
#[derive(Clone, Debug, PartialEq)]
pub struct RecentItem {
    /// What was recorded.
    pub title: String,
    /// When, and how long.
    pub note: String,
    /// What a click does.
    pub button: Button,
}

/// The keys for a command, together with Command. They work while the menu is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key(pub char);

/// A line in the menu.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuItem {
    /// Words that cannot be clicked.
    Title(String),
    /// A command.
    Command {
        /// Its words.
        title: String,
        /// What it does.
        action: Action,
        /// Keys for it.
        key: Option<Key>,
    },
    /// More choices behind a line.
    Choices {
        /// Its words.
        title: String,
        /// The choices.
        choices: Vec<Choice>,
    },
    /// A thin line.
    Separator,
}

/// Rows that belong together in a window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    /// Words above.
    pub title: Option<String>,
    /// The rows.
    pub rows: Vec<Row>,
    /// Words below.
    pub note: Option<String>,
}

/// A line with a name and a control.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// A picture in front.
    pub sign: Option<Sign>,
    /// Its name.
    pub name: String,
    /// More about it, below the name.
    pub note: Option<String>,
    /// The control.
    pub control: Control,
}

/// What stands at the end of a row.
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    /// A switch. The action is what a click does.
    Switch(bool, Action),
    /// A few choices next to each other.
    Segments(Vec<Choice>),
    /// Choices behind the current one.
    Menu(Vec<Choice>),
    /// A button.
    Button(Button),
    /// Words.
    Text(String),
    /// A state that is as it should be.
    Good(String),
    /// Something that takes a while: how far it is, words, and a way to stop it.
    Progress(f32, String, Button),
    /// A model: whether it is used, how to use it, and its state.
    Model {
        /// Whether it is used, and what makes it so.
        choice: Choice,
        /// Its state in words.
        state: String,
        /// What can be done with it.
        button: Option<Button>,
        /// How far a download is.
        progress: Option<f32>,
    },
    /// How loud the microphone is.
    Level,
    /// A line of the words that are replaced: what is heard, what is written, and a way to
    /// delete it.
    Word {
        /// Number of the line.
        index: usize,
        /// What the model writes.
        heard: Field,
        /// What the user wants to read.
        written: Field,
        /// Deletes the line.
        remove: Button,
    },
}

/// A place in which the user writes.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// What belongs here.
    pub name: String,
    /// What is there.
    pub text: String,
}

/// A message in the notification centre.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    /// Identifies its kind. A new notice of the same kind replaces the old one.
    pub kind: &'static str,
    /// The message.
    pub title: String,
    /// More about it.
    pub text: String,
    /// What a click on the message does. Never something that the user could regret.
    pub click: Action,
    /// What the user can do.
    pub buttons: Vec<Button>,
}

/// The window at the first start.
#[derive(Clone, Debug, PartialEq)]
pub struct Welcome {
    /// Large words.
    pub title: String,
    /// More about it.
    pub note: String,
    /// What has to be done.
    pub rows: Vec<Row>,
    /// Closes the window.
    pub begin: Button,
    /// A reminder.
    pub consent: String,
}
