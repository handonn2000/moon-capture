//! The command line.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use mooncapture_core::settings;

/// Writes transcripts of recordings on this machine.
///
/// Uses the speech models, the language and the word list of the MoonCapture app.
#[derive(Debug, Parser)]
#[command(version)]
pub(crate) struct Arguments {
    /// Folder of the app with settings and speech models, if it is not the usual one.
    #[arg(long, global = true, value_name = "FOLDER")]
    pub(crate) data_dir: Option<PathBuf>,

    /// Report what happens as one JSON object per line, for other programs.
    #[arg(long, global = true)]
    pub(crate) json: bool,

    /// Do not use the graphics processor. Slower, but works around faults of its driver.
    #[arg(long, global = true)]
    pub(crate) cpu: bool,

    /// Log more, to standard error.
    #[arg(short, long, global = true)]
    pub(crate) verbose: bool,

    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Write the transcript of an audio or video file next to it.
    File(FileArguments),
    /// Write the transcript of a session folder, also while the app still records into it.
    Session {
        /// The folder.
        folder: PathBuf,
        /// Speech model, if it is not the one that the session asks for.
        #[arg(long, value_enum)]
        model: Option<Model>,
    },
    /// Download, check and remove speech models.
    #[command(subcommand)]
    Models(ModelsCommand),
}

#[derive(Debug, Args)]
pub(crate) struct FileArguments {
    /// The audio or video file.
    pub(crate) file: PathBuf,
    /// Main language. English words in Vietnamese speech are understood.
    #[arg(long, value_enum)]
    pub(crate) language: Option<Language>,
    /// Speech model.
    #[arg(long, value_enum)]
    pub(crate) model: Option<Model>,
    /// Replace a transcript that exists.
    #[arg(long)]
    pub(crate) force: bool,
}

#[derive(Debug, Subcommand)]
pub(crate) enum ModelsCommand {
    /// Show all models and whether they are here.
    List,
    /// Download a model, or go on with a download that was interrupted.
    Pull {
        #[arg(value_enum, default_value = "compact")]
        model: Model,
    },
    /// Read a model completely and delete damaged files.
    Verify {
        #[arg(value_enum, default_value = "compact")]
        model: Model,
    },
    /// Delete a model.
    Remove {
        #[arg(value_enum)]
        model: Model,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum Model {
    /// Fast, for every machine.
    Compact,
    /// Better with English words, needs 2 GB of free memory.
    Accurate,
    /// Smallest and fastest, worse with English words.
    Tiny,
}

impl From<Model> for settings::Model {
    fn from(model: Model) -> Self {
        match model {
            Model::Compact => Self::Compact,
            Model::Accurate => Self::Accurate,
            Model::Tiny => Self::Tiny,
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum Language {
    /// Vietnamese.
    Vi,
    /// English.
    En,
}

impl From<Language> for settings::Language {
    fn from(language: Language) -> Self {
        match language {
            Language::Vi => Self::Vi,
            Language::En => Self::En,
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_command_line_makes_sense() {
        Arguments::command().debug_assert();
    }
}
