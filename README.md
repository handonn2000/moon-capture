# MoonCapture

A macOS menu-bar app that records any screen, window or app with the sound of the
meeting and your microphone, and writes a transcript on the same Mac. Made for
Vietnamese meetings with English words in them. Nothing is uploaded.

**State: in development.** See the [plan](docs/plan.md) for what is done and what comes next.

## How it works

- The recorder saves picture and sound to an MP4 file. Pieces are written every ten
  seconds, so a crash does not lose the meeting.
- A second program, `mooncapture-transcriber`, listens to the same sound at low priority
  and writes the transcript while the meeting runs.
- After "Stop" you find `meeting.mp4`, `meeting.srt` and `meeting.md` next to each other.

## Install

Get the `.dmg` from the [releases](https://github.com/handonn2000/moon-capture/releases), open it
and drag MoonCapture to Applications. Apple has not checked the app, because that needs a paid
developer account, so macOS refuses to open it the first time. Then go to System Settings >
Privacy & Security and choose "Open Anyway" next to MoonCapture.

If there is no release yet, or to change the app, build it on a Mac. That needs
[Rust](https://rustup.rs), CMake (`brew install cmake`) and Xcode's command line tools. With the
tools of Xcode 26 or newer, the app has Liquid Glass on macOS 26.

```sh
git clone https://github.com/handonn2000/moon-capture.git
cd moon-capture
cargo xtask bundle
cp -R target/bundle/MoonCapture.app /Applications/
open /Applications/MoonCapture.app
```

The first start asks for the permission to record the screen and the microphone, and downloads
the speech model (557 MB) once. `cargo xtask dmg` makes a disk image.

After that, MoonCapture is an icon in the menu bar and nothing else. If you do not see it, because
the menu bar is full or the camera of a MacBook is in the way, open the app again to get its panel.

## Transcribe a file

The transcriber also works alone, for recordings of any other program:

```sh
cargo build --release -p mooncapture-transcriber
target/release/mooncapture-transcriber models pull
target/release/mooncapture-transcriber file meeting.mp4
```

This writes `meeting.srt` and `meeting.md` next to the recording. `--help` shows the options.

## Requirements

- Mac with Apple Silicon, macOS 15.2 or newer
- 1 GB of free memory for the transcript (2 GB with the larger model)
- The consent of the people you record

## Documentation

- [Implementation plan](docs/plan.md): goals, requirements, architecture, phases, testing, release
- [Decision records](docs/adr/README.md)
- [Release checklist](docs/manual-test.md) and [changelog](CHANGELOG.md)
- [Third-party notices](THIRD_PARTY_NOTICES.md)

## Licence

[MIT](LICENSE)
