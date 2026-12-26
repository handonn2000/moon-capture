//! The way to a new version of the app.

use super::{Action, Block, News, Sign, Text, button};
use crate::update::{News as UpdaterNews, Version};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The user can have it.
    Found,
    Loading,
    /// The app only has to end.
    Ready,
    Failed,
}

/// A version that is newer than this one, if there is one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Updates {
    newer: Option<(Version, Stage)>,
    /// Whether the user has closed the message about it. The menu still has it.
    hidden: bool,
}

impl Updates {
    pub(super) fn hear(&mut self, news: UpdaterNews) {
        match (news, &mut self.newer) {
            (UpdaterNews::Newest(None), _) => {}
            (UpdaterNews::Newest(Some(version)), newer) => {
                let known = newer.map_or(Version::current(), |(version, _)| version);
                let busy = matches!(newer, Some((_, Stage::Loading | Stage::Ready)));
                if version > known && !busy {
                    *self = Self { newer: Some((version, Stage::Found)), hidden: false };
                }
            }
            (news, Some((_, stage))) => {
                *stage = if news == UpdaterNews::Ready { Stage::Ready } else { Stage::Failed };
                self.hidden = false;
            }
            (_, None) => {}
        }
    }

    /// The version to download, if it is not on its way already.
    pub(super) fn begin(&mut self) -> Option<Version> {
        let (version, stage) = self.newer.as_mut()?;
        let begins = matches!(stage, Stage::Found | Stage::Failed);
        *stage = if begins { Stage::Loading } else { *stage };
        self.hidden &= !begins;
        begins.then_some(*version)
    }

    pub(super) fn is_ready(&self) -> bool {
        matches!(self.newer, Some((_, Stage::Ready)))
    }

    pub(super) fn hide(&mut self) {
        self.hidden = true;
    }

    /// The version that a click would bring.
    pub(super) fn offer(&self) -> Option<Version> {
        self.newer.filter(|(_, stage)| *stage != Stage::Loading).map(|(version, _)| version)
    }

    pub(super) fn card(&self, text: Text) -> Option<Block> {
        let (version, stage) = self.newer.filter(|_| !self.hidden)?;
        let (sign, title, note, click) = match stage {
            Stage::Found => (
                Sign::Crescent,
                text.new_version(version),
                text.new_version_note(),
                Some(text.update()),
            ),
            Stage::Loading => (Sign::Crescent, text.updating().into(), text.updating_note(), None),
            Stage::Ready => (
                Sign::Done,
                text.update_ready().into(),
                text.update_ready_note(),
                Some(text.open_again()),
            ),
            Stage::Failed => (
                Sign::Attention,
                text.update_failed().into(),
                text.update_failed_note(),
                Some(text.try_again()),
            ),
        };
        let mut buttons: Vec<_> =
            click.into_iter().map(|title| button(title, Action::Update)).collect();
        if stage == Stage::Failed {
            buttons.push(button(text.website(), Action::Website));
        }
        let close = button(text.close(), Action::Dismiss(News::Update));
        Some(Block::Card {
            sign,
            title,
            note: note.into(),
            progress: None,
            buttons,
            close: (stage != Stage::Loading).then_some(close),
        })
    }
}
