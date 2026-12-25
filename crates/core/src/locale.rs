//! The two languages of the interface.

use serde::{Deserialize, Serialize};

/// Language of the interface and of the headings in a transcript.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Locale {
    /// English.
    #[default]
    En,
    /// Vietnamese.
    Vi,
}

impl Locale {
    /// The best language for a list of preferences such as `["vi-VN", "en-US"]`.
    pub fn best<S: AsRef<str>>(preferred: impl IntoIterator<Item = S>) -> Self {
        preferred
            .into_iter()
            .find_map(|tag| match tag.as_ref().split(['-', '_']).next() {
                Some("vi") => Some(Self::Vi),
                Some("en") => Some(Self::En),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// Picks the text for this language.
    #[must_use]
    pub fn pick<T>(self, en: T, vi: T) -> T {
        match self {
            Self::En => en,
            Self::Vi => vi,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_order_of_the_user() {
        assert_eq!(Locale::best(["vi-VN", "en-US"]), Locale::Vi);
        assert_eq!(Locale::best(["fr-FR", "en-GB", "vi"]), Locale::En);
        assert_eq!(Locale::best(["ja"]), Locale::En);
        assert_eq!(Locale::best::<&str>([]), Locale::En);
    }
}
