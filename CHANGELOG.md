# Changelog

All notable changes. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and versions follow [Semantic Versioning](https://semver.org).

## [0.2.0] - 2027-01-01

### Added

- A third speech model, "Tiny", for Macs with little memory or disk space: 102 MB instead of
  557 MB. It gets more English words wrong than the default model

## [0.1.2] - 2026-12-27

The first version.

### Added

- Records a window, an app or a screen as MP4, with the sound of the Mac or of one app, and with
  the microphone on a track of its own. Pause, mute, and change the microphone while it records
- A switch that mutes the recorded app for you, while the movie and the transcript keep its sound
- A folder for each recording, such as `2026-12-26_21.07_Zoom`, with the movie and its transcript
- Movies that play even if the app was killed, up to the last ten seconds
- Recordings that go on by themselves when macOS ends or forgets them
- The sound comes back by itself when macOS 26 loses the recorded app
- Transcripts for Vietnamese with English words and for English, written on the Mac while the
  meeting runs, as subtitles (`.srt`) and as text (`.md`)
- "Me" and "Others" in the transcript, without the echo of loudspeakers
- A list of words that are often heard wrong
- A menu-bar app in Vietnamese and English that looks like macOS, with Liquid Glass on macOS 26
- Says when there is a new version, and installs it with one click, never while it records
- `mooncapture-transcriber file` for recordings of other programs
