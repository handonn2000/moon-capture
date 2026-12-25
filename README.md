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

## Transcribe a file

The transcriber works on its own, for recordings of any other program. It needs Rust, CMake
and a C++ compiler to build, and downloads its model (557 MB on a Mac) once.

```sh
cargo build --release -p mooncapture-transcriber
target/release/mooncapture-transcriber models pull
target/release/mooncapture-transcriber file meeting.mp4
```

This writes `meeting.srt` and `meeting.md` next to the recording. `--help` shows the options.

## Record without the app

Until the app is there, a small program records the main display on a Mac. The terminal in
which it runs needs the permissions for the screen and the microphone.

```sh
cargo run --release -p mooncapture-capture --example record -- ~/Movies/MoonCapture
```

Enter stops, `p` and Enter pauses. `--help` shows the options.

## Requirements

- Mac with Apple Silicon, macOS 15.2 or newer
- 1 GB of free memory for the transcript (2 GB with the larger model)
- The consent of the people you record

## Documentation

- [Implementation plan](docs/plan.md): goals, requirements, architecture, phases, testing, release
- [Decision records](docs/adr/README.md)
- [Third-party notices](THIRD_PARTY_NOTICES.md)

## Licence

[MIT](LICENSE)
