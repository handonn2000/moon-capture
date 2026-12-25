//! `mooncapture-transcriber` writes transcripts of recordings.
//!
//! The app starts it for every recording. It also works alone, see `--help`.

mod args;
mod failure;
mod output;
mod transcribe;

use std::{io, process::ExitCode};

use clap::Parser;
use mooncapture_core::{event::Event, paths::data_dir, settings::Model};
use mooncapture_speech::{Models, Processor};
use tracing_subscriber::{
    filter::{LevelFilter, Targets},
    fmt,
    layer::SubscriberExt,
    util::SubscriberInitExt,
};

use crate::{
    args::{Arguments, Command, ModelsCommand},
    failure::Failure,
    output::Output,
};

fn main() -> ExitCode {
    let arguments = Arguments::parse();
    start_log(arguments.verbose);
    let mut output = Output::new(arguments.json);
    match run(arguments, &mut output) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            output.send(&failure.event());
            failure.reason().exit_code().into()
        }
    }
}

fn run(arguments: Arguments, output: &mut Output) -> Result<(), Failure> {
    let data_dir = arguments.data_dir.or_else(data_dir).ok_or(Failure::NoHome)?;
    let models = Models::at(data_dir.join("Models"));
    let processor = if arguments.cpu { Processor::Main } else { Processor::Fastest };
    match arguments.command {
        Command::File(file) => {
            let outcome = transcribe::file(&file, &data_dir, &models, processor, output)?;
            output.send(&Event::Finished(outcome));
        }
        Command::Session { folder, model } => {
            let model = model.map(Model::from);
            let outcome = transcribe::session(&folder, model, &models, processor, output)?;
            output.send(&Event::Finished(outcome));
        }
        Command::Models(ModelsCommand::List) => {
            Model::ALL.iter().for_each(|model| show(&models, *model, output));
        }
        Command::Models(ModelsCommand::Pull { model }) => {
            let model = model.into();
            models.pull(model, &mut |done, total| {
                output.progress(Event::Downloading { done, total });
            })?;
            show(&models, model, output);
        }
        Command::Models(ModelsCommand::Verify { model }) => {
            let model = model.into();
            for file in models.verify(model)? {
                tracing::warn!("deleted {file}, which was damaged");
            }
            show(&models, model, output);
        }
        Command::Models(ModelsCommand::Remove { model }) => {
            let model = model.into();
            models.remove(model)?;
            show(&models, model, output);
        }
    }
    Ok(())
}

fn show(models: &Models, model: Model, output: &mut Output) {
    let (size, missing) = (Models::size(model), models.missing(model));
    output.send(&Event::Model { id: model.id().to_owned(), size, missing });
}

/// Logs to standard error. Nobody may be there to read it, which must not matter.
fn start_log(verbose: bool) {
    let own = if verbose { LevelFilter::DEBUG } else { LevelFilter::WARN };
    let filter = Targets::new()
        .with_default(LevelFilter::WARN)
        .with_target("mooncapture", own)
        // Warns about every file that is not exactly by the book.
        .with_target("symphonia", LevelFilter::ERROR);
    let lines = fmt::layer().with_writer(io::stderr).with_ansi(false).log_internal_errors(false);
    tracing_subscriber::registry().with(lines).with(filter).init();
}
