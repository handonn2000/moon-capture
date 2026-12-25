//! From recognised words to the files that the user reads.
//!
//! The steps are [`replace`], [`remove_echo`], [`Transcript::new`], and then
//! [`Transcript::to_srt`] and [`Transcript::to_markdown`]. No step invents or rewords text.

mod echo;
mod export;
mod merge;
mod replace;
mod word;

pub use echo::remove_echo;
pub use export::Heading;
pub use merge::{Sentence, Track, Transcript};
pub use replace::replace;
pub use word::{Segment, Word};
