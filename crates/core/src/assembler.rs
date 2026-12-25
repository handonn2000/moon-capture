//! Puts captured pictures and sound together into the tracks of a movie.
//!
//! This is the part of the recorder that needs no Mac. Samples go in with the time at which they
//! were captured, tracks of equal length come out. `mooncapture-capture` brings the samples and
//! writes the tracks.

use std::{collections::VecDeque, mem, time::Duration};

use crate::{
    audio::{AudioLane, LevelMeter, Mixer, OUTPUT_RATE, SpeechTap},
    frame_grid::FrameGrid,
    session::Source,
    time::{CaptureTime, RecordingTime},
    timeline::Timeline,
};

/// How late a picture may come. After that, the last one is shown again.
const LATE_FRAME: Duration = Duration::from_millis(500);

/// How late sound may come. After that, there is silence.
const LATE_SOUND: Duration = Duration::from_millis(1500);

/// A sound track of the movie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Track {
    /// System sound and microphone together.
    Mix,
    /// One source alone.
    Only(Source),
}

impl Track {
    /// The tracks for a recording of these sources. The first one is what players play.
    #[must_use]
    pub fn all(sources: &[Source]) -> Vec<Self> {
        let mix = (sources.len() > 1).then_some(Self::Mix);
        mix.into_iter().chain(sources.iter().map(|source| Self::Only(*source))).collect()
    }

    /// Number of channels.
    #[must_use]
    pub fn channels(self) -> usize {
        match self {
            Self::Mix | Self::Only(Source::System) => 2,
            Self::Only(Source::Microphone) => 1,
        }
    }
}

/// A buffer of captured sound, as interleaved 32-bit float.
#[derive(Clone, Copy, Debug)]
pub struct Sound<'a> {
    /// Frames per second.
    pub rate: u32,
    /// Number of channels.
    pub channels: usize,
    /// The samples.
    pub samples: &'a [f32],
}

/// A part of a sound track.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// Place of its first frame in the track, counted at [`OUTPUT_RATE`].
    pub start: i64,
    /// Interleaved samples.
    pub samples: Vec<f32>,
}

/// Takes samples in the order in which they arrive, gives the tracks of the movie.
#[derive(Debug)]
pub struct Assembler<F> {
    timeline: Timeline,
    grid: FrameGrid<F>,
    inputs: Vec<Input>,
    mixer: Mixer,
    outputs: Vec<Output>,
}

/// One source of sound.
#[derive(Debug)]
struct Input {
    source: Source,
    lane: AudioLane,
    muted: bool,
    /// Whether more than zeros came since somebody asked.
    works: bool,
    meter: LevelMeter,
    tap: SpeechTap,
    speech: Vec<i16>,
}

/// One sound track that waits to be written.
#[derive(Debug)]
struct Output {
    track: Track,
    end: i64,
    pieces: VecDeque<Piece>,
}

impl<F: Clone> Assembler<F> {
    /// A recording that was asked for at `requested`.
    #[must_use]
    pub fn new(requested: CaptureTime, frame_rate: u32, sources: &[Source]) -> Self {
        Self {
            timeline: Timeline::new(requested),
            grid: FrameGrid::new(frame_rate),
            inputs: sources.iter().map(|source| Input::new(*source)).collect(),
            mixer: Mixer::default(),
            outputs: Track::all(sources)
                .into_iter()
                .map(|track| Output { track, end: 0, pieces: VecDeque::new() })
                .collect(),
        }
    }

    /// Takes a picture.
    pub fn frame(&mut self, at: CaptureTime, frame: F) {
        if let Some(at) = self.timeline.place(at) {
            self.grid.offer(at, frame);
        }
    }

    /// Shows a picture from the start of the recording on, if none was captured.
    pub fn first_frame(&mut self, frame: F) {
        self.grid.offer(RecordingTime::ZERO, frame);
    }

    /// Takes sound from one of the sources.
    pub fn sound(&mut self, source: Source, at: CaptureTime, sound: Sound<'_>) {
        let Some(input) = self.inputs.iter().position(|input| input.source == source) else {
            return;
        };
        let Some(at) = self.timeline.place(at) else { return };
        let Input { lane, muted, works, .. } = &mut self.inputs[input];
        *works |= sound.samples.iter().any(|sample| *sample != 0.0);
        let output = if *muted {
            lane.push(at, sound.rate, sound.channels, &vec![0.0; sound.samples.len()])
        } else {
            lane.push(at, sound.rate, sound.channels, sound.samples)
        };
        self.deliver(input, output);
    }

    /// Stops the clock of the recording.
    pub fn pause(&mut self, at: CaptureTime) {
        self.timeline.pause(at);
    }

    /// Lets the clock of the recording go on.
    pub fn resume(&mut self, at: CaptureTime) {
        self.timeline.resume(at);
    }

    /// Records silence instead of a source, from the next buffer on.
    pub fn mute(&mut self, source: Source, muted: bool) {
        for input in self.inputs.iter_mut().filter(|input| input.source == source) {
            input.muted = muted;
        }
    }

    /// Lets time pass, so that a screen that stands still and a source that is gone do not hold
    /// up the others. Call this a few times per second.
    pub fn advance(&mut self, now: CaptureTime) {
        self.grid.advance(self.timeline.elapsed(now.minus(LATE_FRAME)));
        let until = self.timeline.elapsed(now.minus(LATE_SOUND));
        for input in 0..self.inputs.len() {
            let silence = self.inputs[input].lane.fill_to(until);
            self.deliver(input, silence);
        }
    }

    /// Ends all tracks at the same moment and returns it. Nothing may be added after this.
    pub fn finish(&mut self, at: CaptureTime) -> RecordingTime {
        let end = self.timeline.elapsed(at);
        self.grid.finish(end);
        for input in 0..self.inputs.len() {
            let channels = self.inputs[input].lane.channels();
            let lane = mem::replace(&mut self.inputs[input].lane, AudioLane::new(channels));
            self.deliver(input, lane.finish(end));
            let Input { tap, speech, .. } = &mut self.inputs[input];
            speech.extend(mem::replace(tap, SpeechTap::new(channels)).finish());
        }
        end
    }

    /// The next picture and the slot in which it is shown. Call this only when the movie can take
    /// a picture.
    pub fn next_frame(&mut self) -> Option<(i64, F)> {
        self.grid.pop()
    }

    /// The next piece of a sound track. Call this only when the movie can take one.
    pub fn next_piece(&mut self, track: Track) -> Option<Piece> {
        self.outputs.iter_mut().find(|output| output.track == track)?.pieces.pop_front()
    }

    /// Takes the sound for the transcriber that has come since the last call.
    pub fn take_speech(&mut self, source: Source) -> Vec<i16> {
        let input = self.inputs.iter_mut().find(|input| input.source == source);
        input.map(|input| mem::take(&mut input.speech)).unwrap_or_default()
    }

    /// How loud a source is, from 0 to 1. `None` if it is not recorded.
    #[must_use]
    pub fn level(&self, source: Source) -> Option<f32> {
        self.inputs.iter().find(|input| input.source == source).map(|input| input.meter.value())
    }

    /// Whether a source has sent more than zeros since the last call, even if it is muted.
    pub fn take_works(&mut self, source: Source) -> bool {
        let input = self.inputs.iter_mut().find(|input| input.source == source);
        input.is_some_and(|input| mem::take(&mut input.works))
    }

    /// Whether a picture has come yet.
    #[must_use]
    pub fn has_picture(&self) -> bool {
        self.grid.has_picture()
    }

    /// Whether pictures wait to be written.
    #[must_use]
    pub fn has_frames(&self) -> bool {
        self.grid.has_more()
    }

    /// Whether sound waits to be written into a track.
    #[must_use]
    pub fn has_pieces(&self, track: Track) -> bool {
        self.outputs.iter().any(|output| output.track == track && !output.pieces.is_empty())
    }

    /// Start, pauses and length so far.
    #[must_use]
    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// Passes sound of one source to everybody who needs it.
    fn deliver(&mut self, input: usize, samples: Vec<f32>) {
        if samples.is_empty() {
            return;
        }
        let Input { source, meter, tap, speech, .. } = &mut self.inputs[input];
        let track = Track::Only(*source);
        let rate = OUTPUT_RATE * u32::try_from(track.channels()).unwrap_or(1);
        meter.push(&samples, rate);
        speech.extend(tap.push(&samples));
        if self.inputs.len() > 1 {
            match track {
                Track::Only(Source::Microphone) => self.mixer.push_microphone(&samples),
                _ => self.mixer.push_system(&samples),
            }
            let mix = self.mixer.take();
            self.queue(Track::Mix, mix);
        }
        self.queue(track, samples);
    }

    fn queue(&mut self, track: Track, samples: Vec<f32>) {
        let output = self.outputs.iter_mut().find(|output| output.track == track);
        if let Some(output) = output.filter(|_| !samples.is_empty()) {
            let start = output.end;
            output.end += i64::try_from(samples.len() / track.channels()).unwrap_or(0);
            output.pieces.push_back(Piece { start, samples });
        }
    }
}

impl Input {
    fn new(source: Source) -> Self {
        let channels = Track::Only(source).channels();
        Self {
            source,
            lane: AudioLane::new(channels),
            muted: false,
            works: false,
            meter: LevelMeter::default(),
            tap: SpeechTap::new(channels),
            speech: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::audio::SPEECH_RATE;
    use Source::{Microphone, System};
    use proptest::prelude::*;

    const BOTH: [Source; 2] = [System, Microphone];
    const TRACKS: [Track; 3] = [Track::Mix, Track::Only(System), Track::Only(Microphone)];

    fn ms(v: i64) -> CaptureTime {
        CaptureTime(v * 1_000_000)
    }

    /// Takes everything that waits and checks that the pieces follow each other.
    fn drain(a: &mut Assembler<i64>, tracks: &mut HashMap<usize, Vec<f32>>, slots: &mut Vec<i64>) {
        slots.extend(std::iter::from_fn(|| a.next_frame()).map(|(slot, _)| slot));
        for (i, track) in TRACKS.into_iter().enumerate() {
            let written = tracks.entry(i).or_default();
            while let Some(piece) = a.next_piece(track) {
                let start = usize::try_from(piece.start).unwrap();
                assert_eq!(start * track.channels(), written.len(), "a hole in {track:?}");
                written.extend(piece.samples);
            }
        }
    }

    /// Where a track first gets loud, in milliseconds.
    fn onset(samples: &[f32], channels: usize, rate: u32) -> i64 {
        let first = samples.iter().position(|v| v.abs() > 0.1).expect("silent") / channels;
        RecordingTime::of_frame(i64::try_from(first).unwrap(), rate).frame(1000)
    }

    #[test]
    fn a_single_source_needs_no_mix() {
        assert_eq!(Track::all(&BOTH), TRACKS);
        assert_eq!(Track::all(&[Microphone]), [Track::Only(Microphone)]);
        assert!(Track::all(&[]).is_empty());

        let mut a: Assembler<i64> = Assembler::new(ms(0), 30, &[Microphone]);
        a.sound(Microphone, ms(0), Sound { rate: 48_000, channels: 1, samples: &[0.5; 480] });
        a.sound(System, ms(0), Sound { rate: 48_000, channels: 2, samples: &[0.5; 960] });
        a.finish(ms(10));
        assert_eq!(a.next_piece(Track::Mix), None);
        let start = a.next_piece(Track::Only(Microphone)).unwrap().start;
        assert_eq!((start, a.level(System)), (0, None));
        assert!(a.level(Microphone).unwrap() > 0.8);
        assert!(a.take_speech(System).is_empty());
        assert_eq!(a.take_speech(Microphone).len(), 160);
    }

    /// A clap on both sides, 700 ms after a pause of 2 s, from devices with different rates.
    #[test]
    fn the_same_moment_is_at_the_same_place_in_every_track() {
        let mut a = Assembler::new(ms(0), 30, &BOTH);
        let clap = |t: i64| if (3700..3710).contains(&t) { 0.5 } else { 0.0 };
        for t in 0..5000_i64 {
            if t == 1000 {
                a.pause(ms(t));
            }
            if t == 3000 {
                a.resume(ms(t));
            }
            if t % 10 == 0 {
                let microphone: Vec<f32> = (0..160).map(|i| clap(t + i / 16)).collect();
                let microphone = Sound { rate: 16_000, channels: 1, samples: &microphone };
                a.sound(Microphone, ms(t), microphone);
                let system: Vec<f32> = (0..882).map(|i| clap(t + i / 2 * 10 / 441)).collect();
                a.sound(System, ms(t), Sound { rate: 44_100, channels: 2, samples: &system });
            }
            if t % 33 == 0 {
                a.frame(ms(t), t);
            }
        }
        let end = a.finish(ms(5000));
        assert_eq!(end.millis(), 3000);
        let speech: Vec<f32> =
            a.take_speech(System).into_iter().map(|v| f32::from(v) / 3e4).collect();
        assert!((onset(&speech, 1, SPEECH_RATE) - 1700).abs() <= 2);

        let (mut tracks, mut slots) = (HashMap::new(), Vec::new());
        drain(&mut a, &mut tracks, &mut slots);
        assert_eq!(slots.last(), Some(&89));
        for (i, track) in TRACKS.into_iter().enumerate() {
            assert_eq!(tracks[&i].len(), 144_000 * track.channels());
            let onset = onset(&tracks[&i], track.channels(), OUTPUT_RATE);
            assert!((onset - 1700).abs() <= 2, "{track:?} at {onset} ms");
        }
    }

    #[test]
    fn a_muted_source_is_silent_and_the_other_goes_on() {
        let mut a: Assembler<i64> = Assembler::new(ms(0), 30, &BOTH);
        for t in 0..100 {
            a.mute(Microphone, (30..60).contains(&t));
            for (source, channels) in [(Microphone, 1), (System, 2)] {
                let samples = vec![0.2; 480 * channels];
                a.sound(source, ms(t * 10), Sound { rate: 48_000, channels, samples: &samples });
            }
            if t == 59 {
                assert!(a.level(Microphone).unwrap() < a.level(System).unwrap());
            }
        }
        a.finish(ms(1000));
        let (mut tracks, mut slots) = (HashMap::new(), Vec::new());
        drain(&mut a, &mut tracks, &mut slots);
        let loud = |track: usize| {
            let samples = &tracks[&track];
            [4, 9, 14].map(|part| (samples[samples.len() * part / 20] * 10.0).round())
        };
        assert_eq!(loud(2), [2.0, 0.0, 2.0], "microphone");
        assert_eq!(loud(1), [2.0, 2.0, 2.0], "system");
        assert_eq!(loud(0), [4.0, 2.0, 4.0], "mix");
    }

    #[test]
    fn a_dead_source_does_not_hold_up_the_mix() {
        let mut a: Assembler<i64> = Assembler::new(ms(0), 30, &BOTH);
        a.frame(ms(0), 0);
        for t in 0..400 {
            a.sound(System, ms(t * 10), Sound { rate: 48_000, channels: 2, samples: &[0.2; 960] });
            a.advance(ms(t * 10));
        }
        let (mut tracks, mut slots) = (HashMap::new(), Vec::new());
        drain(&mut a, &mut tracks, &mut slots);
        assert!(tracks[&0].len() >= 2 * 48_000 * 24 / 10, "the mix is at most 1.6 s behind");
        assert!(slots.len() >= 30 * 34 / 10, "the picture is at most 0.6 s behind");
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(16))]

        /// Whatever happens to the sources: no hole, and all tracks end together.
        #[test]
        fn all_tracks_end_together(
            steps in proptest::collection::vec(
                (0_u8..12, 1_i64..120, -15_i64..15, any::<bool>()),
                20..400,
            ),
        ) {
            let mut a = Assembler::new(ms(0), 30, &BOTH);
            let (mut tracks, mut slots, mut speech) = (HashMap::new(), Vec::new(), [0, 0]);
            let mut now = 0;
            for (what, wait, jitter, slow) in steps {
                now += wait;
                let samples = vec![0.1; usize::try_from(wait).unwrap() * 48];
                match what {
                    0..4 => a.sound(
                        Microphone,
                        ms(now - wait + jitter),
                        Sound { rate: 48_000, channels: 1, samples: &samples },
                    ),
                    4..8 => a.sound(
                        System,
                        ms(now - wait + jitter),
                        Sound { rate: 24_000, channels: 2, samples: &samples },
                    ),
                    8 => a.pause(ms(now)),
                    9 => a.resume(ms(now)),
                    _ => a.frame(ms(now + jitter), now),
                }
                a.advance(ms(now));
                if !slow {
                    drain(&mut a, &mut tracks, &mut slots);
                }
                for (count, source) in speech.iter_mut().zip(BOTH) {
                    *count += a.take_speech(source).len();
                }
            }
            let end = a.finish(ms(now));
            drain(&mut a, &mut tracks, &mut slots);
            prop_assert!(!a.has_frames() && TRACKS.iter().all(|track| !a.has_pieces(*track)));
            // One source may have been ahead by a buffer.
            let frames = usize::try_from(end.frame(OUTPUT_RATE)).unwrap();
            let ahead = 48 * 140;
            for (i, track) in TRACKS.into_iter().enumerate() {
                let length = tracks[&i].len() / track.channels();
                prop_assert!((frames..=frames + ahead).contains(&length), "{track:?}: {length}");
            }
            for (count, source) in speech.iter_mut().zip(BOTH) {
                *count += a.take_speech(source).len();
                prop_assert!((frames / 3..=(frames + ahead) / 3 + 1).contains(count));
            }
            prop_assert!(slots.windows(2).all(|w| w[0] < w[1]));
            if let Some(last) = slots.last() {
                prop_assert!((last + 1 - end.frame(30)).abs() <= 5);
            }
        }
    }
}
