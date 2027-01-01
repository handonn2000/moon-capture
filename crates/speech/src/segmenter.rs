//! Cuts a track into pieces that the recogniser can handle.
//!
//! The recogniser reads at most a few dozen seconds at once, and it writes better text and
//! punctuation when a piece starts and ends in a pause. The numbers below were chosen by
//! measuring the errors on several hours of Vietnamese speech, see
//! `docs/adr/0004-speech-model-and-runtime.md`.

use mooncapture_core::{journal::Span, transcript::Word};

use crate::engine::{FRAME, Pieces};

/// Samples per millisecond.
const MS: u64 = 16;
/// A frame with at least this probability starts speech.
const SPEECH: f32 = 0.5;
/// A frame below this probability may end speech.
const SILENCE: f32 = 0.35;
/// Shorter sounds are not speech.
const MIN_SPEECH: u64 = 200 * MS;
/// Shorter pauses are part of the speech.
const MIN_SILENCE: u64 = 350 * MS;
/// Kept around speech, because the first sound of a word is quiet.
const EDGE: u64 = 30 * MS;
/// Sound added on both sides of a piece. Without it the model writes no punctuation.
const PAD: u64 = 1_000 * MS;
/// Length of the pause that is looked for in speech without a break.
const BREATH: u64 = 100 * MS;

const FRAME_LENGTH: u64 = FRAME as u64;

/// Speech, ready for the recogniser.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Piece {
    /// Where it is in the track, without padding.
    pub(crate) span: Span,
    /// The sound with [`PAD`] on both sides.
    pub(crate) sound: Vec<f32>,
}

impl Piece {
    /// Moves words from the time of the piece to the time of the recording.
    pub(crate) fn place(&self, words: Vec<Word>) -> Vec<Word> {
        let (from, to) = (self.span.from / MS, self.span.to / MS);
        let at = |ms: u64| (from + ms).saturating_sub(PAD / MS).clamp(from, to);
        words
            .into_iter()
            .map(|w| Word { start_ms: at(w.start_ms), end_ms: at(w.end_ms), text: w.text })
            .collect()
    }
}

/// The part of a track that may still be needed.
#[derive(Debug)]
struct Tape {
    first: u64,
    sound: Vec<f32>,
}

impl Tape {
    fn end(&self) -> u64 {
        self.first + self.sound.len() as u64
    }

    fn get(&self, from: u64, to: u64) -> &[f32] {
        &self.sound[self.index(from)..self.index(to)]
    }

    fn index(&self, at: u64) -> usize {
        usize::try_from(at.saturating_sub(self.first))
            .map_or(usize::MAX, |i| i.min(self.sound.len()))
    }

    fn forget_before(&mut self, at: u64) {
        let count = self.index(at);
        self.sound.drain(..count);
        self.first += count as u64;
    }

    /// The middle of the quietest [`BREATH`] between two points.
    fn quietest(&self, from: u64, to: u64) -> u64 {
        let power = |at: &u64| -> f32 { self.get(*at, at + BREATH).iter().map(|x| x * x).sum() };
        let last = to - BREATH;
        let starts = (from..last).step_by(10 * MS as usize);
        starts.min_by(|a, b| power(a).total_cmp(&power(b))).unwrap_or(last) + BREATH / 2
    }
}

/// Decides where pieces start and end, from the probability of speech.
#[derive(Debug)]
struct Cutter {
    /// Speech after a shorter pause than this goes into the same piece.
    join: u64,
    /// Longest piece.
    longest: u64,
    /// Start of the speech that goes on now.
    start: Option<u64>,
    /// Start of the silence inside it.
    quiet: Option<u64>,
    /// Finished speech that may still be joined with the next.
    held: Option<Span>,
    /// End of the last speech.
    done: u64,
}

impl Cutter {
    /// Starts at a sample before which everything is done.
    fn new(done: u64, pieces: Pieces) -> Self {
        let (join, longest) = (pieces.join * MS, pieces.longest * MS);
        Self { join, longest, start: None, quiet: None, held: None, done }
    }

    /// Takes the frame that starts at `at`. Adds pieces to `out` that cannot change any more.
    fn frame(&mut self, at: u64, speech: f32, tape: &Tape, out: &mut Vec<Span>) {
        if speech >= SPEECH {
            self.start.get_or_insert(at.saturating_sub(EDGE).max(self.done));
            self.quiet = None;
        } else if speech < SILENCE && self.start.is_some() {
            let quiet = *self.quiet.get_or_insert(at);
            if at - quiet >= MIN_SILENCE {
                self.close(quiet, out);
            }
        }
        if let Some(start) = self.start
            && at + FRAME_LENGTH - start > self.longest
        {
            let cut = tape.quietest(start + self.longest / 2, start + self.longest);
            self.add(Span { from: start, to: cut }, out);
            self.start = Some(cut);
        }
        if let Some(held) = self.held {
            let grows = match self.start {
                Some(_) => at - held.from <= self.longest,
                None => at.saturating_sub(held.to) < self.join,
            };
            if !grows {
                out.push(held);
                self.held = None;
            }
        }
    }

    /// Ends the speech that goes on now.
    fn close(&mut self, end: u64, out: &mut Vec<Span>) {
        if let Some(from) = self.start.take()
            && end.saturating_sub(from) > MIN_SPEECH
        {
            self.add(Span { from, to: end + EDGE }, out);
        }
        self.quiet = None;
    }

    fn add(&mut self, new: Span, out: &mut Vec<Span>) {
        self.done = new.to;
        self.held = Some(match self.held {
            Some(old) if new.from - old.to < self.join && new.to - old.from <= self.longest => {
                Span { from: old.from, to: new.to }
            }
            old => {
                out.extend(old);
                new
            }
        });
    }

    /// Where the speech starts that is not finished yet.
    fn open(&self) -> Option<u64> {
        self.held.map(|h| h.from).or(self.start)
    }
}

/// Collects sound and its speech probabilities, and returns pieces.
#[derive(Debug)]
pub(crate) struct Segmenter {
    tape: Tape,
    cutter: Cutter,
    /// Sample after the last frame that has a probability.
    judged: u64,
    /// End of the last piece that was returned.
    before: u64,
}

impl Segmenter {
    /// Starts at a sample before which everything is done.
    pub(crate) fn new(from: u64, pieces: Pieces) -> Self {
        Self {
            tape: Tape { first: from, sound: Vec::new() },
            cutter: Cutter::new(from, pieces),
            judged: from,
            before: from,
        }
    }

    /// Adds sound and the probabilities of the frames that it completed.
    pub(crate) fn push(&mut self, sound: &[f32], speech: &[f32]) -> Vec<Piece> {
        self.tape.sound.extend_from_slice(sound);
        let mut spans = Vec::new();
        for p in speech {
            self.cutter.frame(self.judged, *p, &self.tape, &mut spans);
            self.judged += FRAME_LENGTH;
        }
        let pieces = self.pieces(&spans);
        // Two paddings: one for the next piece, one for the end of silence before it.
        let needed = self.cutter.open().unwrap_or(self.judged).saturating_sub(2 * PAD);
        self.tape.forget_before(needed);
        pieces
    }

    /// Returns what is left once no more sound will come.
    pub(crate) fn finish(&mut self) -> Vec<Piece> {
        let mut spans = Vec::new();
        let end = self.cutter.quiet.unwrap_or(self.tape.end().saturating_sub(EDGE));
        self.cutter.close(end, &mut spans);
        spans.extend(self.cutter.held.take());
        self.judged = self.tape.end();
        self.pieces(&spans)
    }

    /// Samples before this point are silent or in a piece that was returned.
    pub(crate) fn settled(&self) -> u64 {
        self.cutter.open().unwrap_or(self.judged.saturating_sub(EDGE)).max(self.before)
    }

    /// Where a later run can start and find the same pieces as this one.
    pub(crate) fn quiet_until(&self) -> u64 {
        self.settled().saturating_sub(2 * PAD).max(self.before)
    }

    fn pieces(&mut self, spans: &[Span]) -> Vec<Piece> {
        let mut pieces = Vec::with_capacity(spans.len());
        for (i, span) in spans.iter().enumerate() {
            let next = spans.get(i + 1).map(|s| s.from).or(self.cutter.open());
            pieces.push(self.piece(*span, next));
        }
        pieces
    }

    /// Cuts out a piece. The padding is real sound up to the middle of the pause to its
    /// neighbours, so that no word is heard twice, and silence for the rest.
    fn piece(&mut self, span: Span, next: Option<u64>) -> Piece {
        let span = Span { from: span.from, to: span.to.min(self.tape.end()) };
        let from = span.from.saturating_sub(PAD).max(u64::midpoint(self.before, span.from));
        let to = next.map_or(u64::MAX, |n| u64::midpoint(span.to, n)).min(span.to + PAD);
        let length = |samples: u64| usize::try_from(samples).unwrap_or(0);
        let mut sound = vec![0.0; length(PAD - (span.from - from))];
        sound.extend_from_slice(self.tape.get(from, to));
        sound.resize(length(span.to - span.from + 2 * PAD), 0.0);
        self.before = span.to;
        Piece { span, sound }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A track of loud and silent parts, given in milliseconds.
    fn track(parts: &[(u64, f32)]) -> Vec<f32> {
        parts.iter().flat_map(|(ms, level)| vec![*level; (ms * MS) as usize]).collect()
    }

    /// Runs a track in blocks, with a perfect detector.
    fn cut(sound: &[f32], from: usize, block: usize) -> Vec<Piece> {
        cut_into(Pieces::default(), sound, from, block)
    }

    fn cut_into(limits: Pieces, sound: &[f32], from: usize, block: usize) -> Vec<Piece> {
        let mut segmenter = Segmenter::new(from as u64, limits);
        let (mut pieces, mut judged) = (Vec::new(), from);
        for part in sound[from..].chunks(block) {
            let heard = part.as_ptr() as usize - sound.as_ptr() as usize;
            let heard = heard / size_of::<f32>() + part.len();
            let mut speech = Vec::new();
            while judged + FRAME <= heard {
                let loud = sound[judged..judged + FRAME].iter().filter(|s| **s > 0.02).count();
                speech.push(if loud * 2 > FRAME { 0.9 } else { 0.1 });
                judged += FRAME;
            }
            pieces.extend(segmenter.push(part, &speech));
            let needed = (limits.longest + limits.join) * MS + 2 * PAD + block as u64;
            assert!(segmenter.tape.sound.len() as u64 <= needed);
        }
        pieces.extend(segmenter.finish());
        pieces
    }

    fn spans(pieces: &[Piece]) -> Vec<(u64, u64)> {
        pieces.iter().map(|p| (p.span.from / MS, p.span.to / MS)).collect()
    }

    fn near(actual: &[(u64, u64)], expected: &[(u64, u64)]) {
        assert_eq!(actual.len(), expected.len(), "{actual:?}");
        for (a, e) in actual.iter().zip(expected) {
            assert!(a.0.abs_diff(e.0) <= 64 && a.1.abs_diff(e.1) <= 64, "{actual:?} {expected:?}");
        }
    }

    #[test]
    fn short_pauses_join_and_long_ones_separate() {
        let sound = track(&[
            (2000, 0.0),
            (3000, 0.5),
            (600, 0.0),
            (2000, 0.5),
            (3000, 0.0),
            (1000, 0.5),
            (2000, 0.0),
            (100, 0.5), // a click
            (2000, 0.0),
        ]);
        near(&spans(&cut(&sound, 0, 16_000)), &[(2000, 7600), (10_600, 11_600)]);
    }

    #[test]
    fn an_engine_can_ask_for_longer_pieces() {
        let limits = Pieces { join: 3_000, longest: 30_000 };
        let sound = track(&[(12_000, 0.5), (2000, 0.0), (12_000, 0.5), (4000, 0.0), (40_000, 0.5)]);
        let pieces = spans(&cut_into(limits, &sound, 0, 16_000));
        near(&pieces[..1], &[(0, 26_000)]);
        assert!(pieces[1..].iter().all(|p| p.0 >= 29_900 && p.1 - p.0 <= 30_000), "{pieces:?}");
        assert!(pieces.last().unwrap().1 >= 69_900);
    }

    #[test]
    fn the_size_of_the_blocks_does_not_matter() {
        let sound = track(&[(500, 0.0), (4000, 0.3), (700, 0.0), (13_000, 0.2), (1500, 0.0)]);
        let whole = cut(&sound, 0, sound.len());
        for block in [160, 5_000, 16_000] {
            assert_eq!(cut(&sound, 0, block), whole);
        }
    }

    #[test]
    fn speech_without_a_pause_is_cut_where_it_is_quietest() {
        let sound = track(&[(11_000, 0.5), (150, 0.05), (30_000, 0.5)]);
        let pieces = spans(&cut(&sound, 0, 16_000));
        assert!(pieces[0].1.abs_diff(11_075) <= 30, "{pieces:?}");
        assert!(pieces.iter().all(|p| p.1 - p.0 <= 15_000), "{pieces:?}");
        assert!(pieces.windows(2).all(|w| w[0].1 == w[1].0), "nothing is left out: {pieces:?}");
        assert!(pieces.last().unwrap().1 >= 41_100);
    }

    #[test]
    fn padding_is_real_sound_without_words_of_the_neighbours() {
        let sound = track(&[(3000, 0.0), (2000, 0.5), (1200, 0.01), (14_500, 0.5), (400, 0.0)]);
        let pieces = cut(&sound, 0, 16_000);
        assert_eq!(pieces.len(), 2);
        for p in &pieces {
            assert_eq!(p.sound.len() as u64, p.span.to - p.span.from + 2 * PAD);
        }
        let after = &pieces[0].sound[pieces[0].sound.len() - PAD as usize..];
        assert!(after.iter().all(|s| *s < 0.5), "the next piece is not heard");
        assert!(after.contains(&0.01), "but the pause is");
        assert_eq!(*after.last().unwrap(), 0.0);
    }

    #[test]
    fn words_get_the_time_of_the_recording() {
        let sound = track(&[(4000, 0.0), (2000, 0.5), (2000, 0.0)]);
        let piece = &cut(&sound, 0, 16_000)[0];
        let first = piece.sound.iter().position(|s| *s > 0.0).unwrap() as u64 / MS;
        let words = [(first, first + 500), (0, 50), (2900, 9000)].map(|(start_ms, end_ms)| Word {
            text: "a".into(),
            start_ms,
            end_ms,
        });
        let placed = piece.place(words.to_vec());
        assert_eq!((placed[0].start_ms, placed[0].end_ms), (4000, 4500));
        let edge = (piece.span.from / MS, piece.span.to / MS);
        assert_eq!((placed[1].start_ms, placed[1].end_ms), (edge.0, edge.0));
        assert_eq!(placed[2].end_ms, edge.1);
    }

    #[test]
    fn a_later_start_in_silence_finds_the_same_pieces() {
        let sound = track(&[(1000, 0.5), (60_000, 0.0), (3000, 0.5), (3000, 0.0)]);
        let whole = cut(&sound, 0, 16_000);
        let mut segmenter = Segmenter::new(0, Pieces::default());
        let frames = 30 * 16_000 / FRAME;
        let speech: Vec<f32> = (0..frames).map(|f| if f < 31 { 0.9 } else { 0.1 }).collect();
        assert_eq!(segmenter.push(&sound[..frames * FRAME], &speech).len(), 1);
        let from = segmenter.quiet_until();
        assert!(from > 25 * 16_000, "most of the silence is skipped: {from}");
        // Frames start elsewhere now, so edges may move by one frame.
        near(&spans(&cut(&sound, from as usize, 16_000)), &spans(&whole[1..]));
    }

    #[test]
    fn silence_and_nothing_give_no_piece() {
        assert!(cut(&track(&[(20_000, 0.0)]), 0, 16_000).is_empty());
        assert!(Segmenter::new(0, Pieces::default()).finish().is_empty());
    }
}
