# MoonCapture: implementation plan

Status: accepted for v0.1 · Last updated: 2026-12-25

This is the end-to-end plan for MoonCapture. It says what we build, why it is built
this way, in which order, and how we know that each step works. Decisions with
alternatives have their own record in [`docs/adr`](adr/). The contract between the
two programs is in [`docs/session-format.md`](session-format.md).

Contents

1. [Project overview](#1-project-overview)
2. [Requirements](#2-requirements)
3. [Features](#3-features)
4. [System architecture](#4-system-architecture)
5. [Technical design](#5-technical-design)
6. [Implementation phases](#6-implementation-phases)
7. [Testing](#7-testing)
8. [Deployment](#8-deployment)
9. [Risks](#9-risks)
10. [Open decisions](#10-open-decisions)

---

## 1. Project overview

### 1.1 Problem

Online meetings happen in many apps: Zoom, Google Meet in a browser, Teams, Slack.
Each has its own recorder, often only for the host, often paid, and most send the
audio to a server to get a transcript. Meetings in Vietnam also mix Vietnamese with
English terms, which many transcription tools get wrong.

### 1.2 Product

MoonCapture is a small macOS menu-bar app that records any screen, window or app
together with the sound of the meeting and the microphone, and writes a transcript
of the meeting on the same Mac. Nothing is uploaded.

It follows the capture design of [BetterCapture](https://github.com/jsattler/BetterCapture)
(MIT, Swift), written again in Rust, and adds the transcript.

### 1.3 Goals

| # | Goal | How we measure it |
|---|---|---|
| G1 | A 1 to 3 hour meeting is recorded without babysitting | 3-hour soak test: no gap, sound and picture at most 50 ms apart at the end |
| G2 | A crash or power loss does not lose the meeting | After `kill -9`, the video plays up to at most 10 s before the kill, and no finished transcript line is lost |
| G3 | The transcript is ready when the meeting ends | At most 60 s after "Stop", for a recording of any length |
| G4 | It runs on an ordinary Mac | Transcriber uses at most 1 GB of memory with the default model, app at most 200 MB while recording |
| G5 | Meeting content stays on the machine | The app has no network code. The transcriber connects only to download a model that the user asked for, and `install.sh` only for new versions of the app |

### 1.4 Not in scope for v0.1

Live captions, meeting summaries, search across old transcripts, telling several
remote speakers apart, HDR and ProRes, camera overlay, video editing, Windows or
Linux capture. The transcriber and the core library do build on Linux and Windows,
so that a later version is not blocked.

---

## 2. Requirements

### 2.1 Functional

| ID | Requirement | Priority |
|---|---|---|
| F1 | Choose a display, a window or an app with the macOS picker, then record it | Must |
| F2 | Pause, resume and stop from the menu bar | Must |
| F3 | Record system sound and microphone, each on its own audio track | Must |
| F4 | The first audio track is a mix of both, so that every player plays both sides | Must |
| F5 | Choose which sound to record: everything the Mac plays, only the chosen app, or none | Must |
| F6 | Choose the microphone. Follow the system default when it changes, for example when a headset is plugged in | Must |
| F7 | Write the transcript while recording, next to the video, as `.srt` and `.md` | Must |
| F8 | Label who speaks: the microphone is "Me", system sound is "Others" | Must |
| F9 | Transcribe Vietnamese that contains English words | Must |
| F10 | Download, verify and remove speech models. Continue a broken download | Must |
| F11 | Finish recordings and transcripts that a crash interrupted, at the next start | Must |
| F12 | Transcribe an existing audio or video file from the command line | Should |
| F13 | Replace words that the model often gets wrong with the user's own spelling | Should |
| F14 | English and Vietnamese interface, following the system language | Should |
| F15 | Warn when disk space runs low, and stop safely before the disk is full | Should |
| F16 | Show the sound level of both sources, so that a wrong microphone is noticed early | Should |
| F17 | Switch the own microphone off and on while recording. Muting in the meeting app does not mute what MoonCapture hears | Must |
| F18 | Mute the recorded app on this Mac while the recording keeps its sound. It can be heard again when the recording ends, however it ends | Should |
| F19 | Say when there is a new version and install it with one click, never while recording. The user can turn this off | Should |

### 2.2 Non-functional

| ID | Requirement | Target |
|---|---|---|
| N1 | Length of one recording | 3 hours tested, no designed limit |
| N2 | Sound and picture in sync | Error of any audio sample at most 20 ms against the capture clock, at any length |
| N3 | Crash safety | See G2 |
| N4 | Memory | App: 200 MB while recording. Transcriber: 1 GB with the default model, 2 GB with the large one. Neither grows with the length of the recording |
| N5 | Processor | Transcriber at most 15 % of the time busy while recording two tracks, at low priority |
| N6 | Disk | 1080p, 30 fps, HEVC: about 1.5 GB per hour. Temporary audio for the transcript: 115 MB per hour and track, deleted when the transcript is written |
| N7 | Accuracy | Not worse than the measured baseline in [ADR 4](adr/0004-speech-model-and-runtime.md) |
| N8 | Privacy | See G5. Temporary files are readable by the user only |
| N9 | Platform | macOS 15.2 or newer, Apple Silicon. See [ADR 2](adr/0002-screencapturekit-and-avassetwriter.md) |
| N10 | Accessibility | Only standard controls with labels, and every function also in a native menu, so VoiceOver and the keyboard work. Follows Reduce Transparency, Increase Contrast and Reduce Motion |

### 2.3 Constraints and assumptions

- Language: Rust, stable toolchain, pinned in `rust-toolchain.toml`.
- Recording needs two macOS permissions: Screen & System Audio Recording, and Microphone. Muting
  the recorded app needs a third one, System Audio Recording, which macOS asks for the first time.
- People in the meeting must agree to be recorded. The app reminds the user in the
  README, and does not try to hide that it records.
- Headphones give the best result. With loudspeakers the microphone also hears the
  other side. Section 5.8 describes how the transcript handles this.

---

## 3. Features

### 3.1 v0.1

**Record**
- "Record…" opens the macOS picker. Recording starts as soon as something is chosen.
- "Record This Screen" starts at once with the main display.
- While recording, the menu bar shows a red dot and the elapsed time.
- A click on the icon opens a panel with the timer, the level of both sound sources, a
  switch for the own microphone, Pause or Resume, and Stop. A right click opens a menu
  with the same functions.
- The Mac does not go to sleep while recording.

**Sound**
- System sound: everything, only the chosen app, or off. "Only the chosen app" uses
  the app of the chosen window. For a browser this means all of its tabs.
- Microphone: system default, a fixed device, or off.

**Video**
- Size: Full HD (longest side 1920), 2560, or the full resolution of the screen.
- 30 or 60 frames per second. HEVC (small) or H.264 (plays everywhere).
- MP4 file in `~/Movies/MoonCapture` or another folder. Each recording has a folder of its own
  there, named after the time and the recorded app, such as `2026-12-26_21.07_Zoom`. The
  transcript goes there, too.

**Transcript**
- On or off. Three models: "Compact" (557 MB with its helpers, default), "Accurate" (1.4 GB,
  for Macs with 16 GB of memory or more) and "Tiny" (102 MB, for Macs with little memory or disk).
- `.srt` with short subtitles. `.md` with a heading every ten minutes, the speaker
  and the time of each paragraph.
- A replacement list for names and terms.
- Progress in the panel and the icon, and a notification when the transcript is ready.

**Command line**
- `mooncapture-transcriber file meeting.mp4` writes a transcript of any recording.
- `mooncapture-transcriber models list | pull | verify | remove`.

### 3.2 Later, in this order

1. Global keyboard shortcut for start, pause and stop.
2. Audio-only recording (`.m4a`).
3. Search in old transcripts.
4. Telling remote speakers apart.
5. Live captions.
6. Meeting summary with a model on the same machine.

---

## 4. System architecture

### 4.1 Two programs and a folder

```mermaid
flowchart LR
  subgraph mac["macOS"]
    SCK["ScreenCaptureKit<br/>picture, system sound, microphone"]
    AVF["AVAssetWriter<br/>HEVC / AAC"]
  end
  subgraph app["MoonCapture.app (menu bar)"]
    UI["Menu and state"]
    REC["Recorder thread"]
  end
  subgraph disk["Disk"]
    MOV[("video.mp4")]
    SES[("Session folder<br/>16 kHz audio, session.json, journal")]
    OUT[("video.srt<br/>video.md")]
  end
  subgraph helper["mooncapture-transcriber (low priority)"]
    VAD["Speech detection"]
    ASR["Speech recognition"]
    TXT["Punctuation, speakers, export"]
  end
  UI -- commands --> REC
  SCK -- sample buffers --> REC
  REC --> AVF --> MOV
  REC -- append --> SES
  SES -- read --> VAD --> ASR -- journal --> SES
  SES --> TXT --> OUT
  UI -- starts --> helper
  helper -- progress on stdout --> UI
```

The recorder must never miss a frame. Speech recognition is heavy native code that
may use the GPU and may crash. They are therefore separate processes that share only
a folder ([ADR 3](adr/0003-separate-transcriber-process.md)). Either side can stop
and start again without the other noticing.

### 4.2 Components

| Crate | Kind | Role | Depends on |
|---|---|---|---|
| `mooncapture-core` | library, any OS | Rules without side effects: time line, frame grid, audio alignment, session folder, journal, transcript assembly, settings, menu model | nothing of ours |
| `mooncapture-speech` | library, any OS | Speech detection, segmenting, recognition, punctuation, models | core |
| `mooncapture-transcriber` | program, any OS | Command line around `speech` | core, speech |
| `mooncapture-capture` | library, macOS | ScreenCaptureKit and AVAssetWriter behind a small Rust interface | core |
| `mooncapture` | program, macOS | Menu-bar app | core, capture |
| `xtask` | dev tool | Builds the `.app`, signs it, makes the `.dmg` | none |

Rules that keep it that way:

- `core` has no platform code, no network and no global state. Everything that can be
  decided without macOS is decided there, because that is what we can test everywhere.
- The app does not link the speech libraries. The transcriber does not link macOS UI.
- `unsafe` is forbidden in every crate except `capture` and the app, where calls into
  Apple's frameworks need it.

### 4.3 Life of a recording

```mermaid
sequenceDiagram
  actor User
  participant App
  participant Recorder as Recorder thread
  participant Disk as Session folder
  participant T as Transcriber
  User->>App: Record…, choose a window
  App->>Recorder: start
  Recorder->>Disk: session.json (recording)
  App->>T: start, low priority
  loop while recording
    Recorder->>Disk: append audio
    T->>Disk: read audio, append finished segments to the journal
    T-->>App: progress
  end
  User->>App: Stop
  Recorder->>Recorder: fill picture and sound to the same end, close the MP4
  Recorder->>Disk: session.json (stopped, duration)
  T->>Disk: last segments
  T->>T: punctuation, speakers, export .srt and .md
  T-->>App: finished
  App->>Disk: delete the session folder
  App->>User: "Transcript ready"
```

---

## 5. Technical design

### 5.1 One clock

ScreenCaptureKit stamps every picture and sound buffer with the host clock. The
`Timeline` turns this into recording time, in nanoseconds:

`recording time = capture time − first sample − time spent paused`

Samples captured during a pause are dropped. Everything that follows, both the video
and the transcript, uses recording time only. A transcript line at 00:42:10 is
therefore at 00:42:10 in the video, whatever was paused.

### 5.2 Picture: a constant frame rate

macOS delivers a frame only when something changes. Slides stay still for minutes,
and a file without frames confuses players and starves the writer. `FrameGrid` gives
every frame a slot on a fixed grid (30 or 60 per second), repeats the last frame for
empty slots and drops a second frame for the same slot. The recorder moves the grid
along ten times per second, so a still screen is filled as time passes, not at the
end. On stop, the grid is filled up to the moment of the stop.

At most two frames are held in memory. When the encoder is slow, frames are repeated
rather than queued. If it is more than five seconds behind, slots are left out, and
players show the frame before them for longer. If no frame comes in the first second,
for example because the window is hidden, the movie begins black.

### 5.3 Sound: one path for file and transcript

Every buffer goes through the same steps, written in Rust and tested without a Mac
([ADR 5](adr/0005-audio-pipeline-and-tracks.md)):

1. **Decode** any PCM layout that macOS may deliver to 32-bit float: 16, 24 or 32-bit
   integer, 16 bits in a 32-bit container, float, interleaved or not. The byte count
   is checked against the declared format. USB and Bluetooth headsets are known to
   deliver unusual layouts here.
2. **Align** to recording time. A gap over 20 ms is filled with silence, an overlap
   over 20 ms is cut. Device clocks drift against the host clock (50 ppm is half a
   second in three hours), so this happens on every buffer, not only at the start.
3. **Resample** to 48 kHz. When the microphone changes from 48 kHz to a 24 kHz
   headset, the track goes on without a break.
4. **Fan out**: AAC track in the file, mix, level meter, and a 16 kHz mono copy for
   the transcriber.

A source that delivers nothing, such as a microphone that was unplugged, is filled
with silence up to 1.5 s before the present. All tracks therefore always have the
same length.

### 5.4 File

| Track | Content | Format |
|---|---|---|
| Video | Screen, window or app | HEVC or H.264, constant frame rate, key frame every 4 s |
| Audio 1, enabled | Mix of system sound and microphone | AAC, stereo, 48 kHz, 160 kbit/s |
| Audio 2, disabled | System sound | AAC, stereo, 48 kHz, 128 kbit/s |
| Audio 3, disabled | Microphone | AAC, mono, 48 kHz, 96 kbit/s |

With only one sound source there is only one audio track. "Disabled" is a flag in the
file: players do not play the track by default, editors show it.

The writer closes a movie fragment after 1 s and then every 10 s. What is on disk can
be played even if the app is killed.

Average bit rate = width × height × frames per second × bits per pixel, with 0.045
for HEVC and 0.08 for H.264, and twice that for "High" quality. Full HD at 30 fps in
HEVC gives about 3 Mbit/s.

### 5.5 Capture sources

- One `SCStream` with the content that the user picked: picture and microphone.
- A second `SCStream` for the sound of the Mac, with a 2×2 pixel picture that is thrown
  away. Audio in ScreenCaptureKit is scoped by the picture filter, so this stream has the
  picked content if only the chosen app is wanted, and the display if all sound is wanted.
- On macOS 26 a stream can lose a program: it delivers zeros although the program can be
  heard, until there is a new stream. On the machines of GitHub this happens after 70 to 83 s
  of a tone, and [people with real Macs](https://obsproject.com/forum/threads/macos-screen-capture-audio-stops-after-10-minutes-of-recording.196331/)
  see something like it after ten minutes. So the stream for the sound is replaced after 5 s
  of nothing but zeros, then after 10 s and so on, up to 60 s. Picture and microphone do not
  notice. This does not help if another program plays at the same time and all sound of the
  Mac is recorded, because then there are no zeros.
- MoonCapture's own sounds are excluded.
- A stream always starts without the microphone, which joins right after it. If something is
  wrong with a microphone, the picture and the other side must not wait for it.
- When the default microphone changes, the running stream is switched to the new
  device with `updateConfiguration`. macOS does not do this by itself.
- Muting the recorded app for the user (F18) does not touch the recording. A Core Audio
  process tap with `CATapMutedWhenTapped` keeps the app away from the loudspeaker while
  somebody reads the tap, so a thread reads it and throws the sound away. ScreenCaptureKit
  still delivers the sound. A tap that nobody reads mutes nothing, whatever its settings say.
- The taps cover the app and its helpers, because the sound of a browser comes from one. A helper
  that appears later, or another loudspeaker, gets a further tap. They belong to our process, so
  macOS removes them when we end or crash.
- No tap is removed while we record. When the user wants to hear the app again, we only stop
  reading.
- A browser is one app: muting it mutes all its tabs.

### 5.6 Recorder thread

One thread owns the writer, the time line, the grid and the audio lanes. Capture
callbacks only retain the buffer and send it through a channel, in which at most 1000
buffers wait. There are no locks around the writer, and pause, resume and stop are
messages in the same channel, so their order against the samples is defined.

The `Assembler` in `core` is the part of the thread that decides: it takes frames and
sound as they arrive and gives back what the writer has to store. The thread itself only
carries data between it and macOS, so the difficult half is tested without a Mac.

The thread never waits for macOS. Starting a stream, finding a display and changing the
microphone are questions, and the answer is one more message in the channel. Only at the end
it waits up to 3 s for the last samples.

Ten times per second the same loop moves the grid along, fills silent sources, looks after the
streams and reports length and levels to the app. Every 2 s it checks the default microphone,
every 10 s the free disk space.

**Streams that macOS ends or forgets.** ScreenCaptureKit talks to a service of macOS
(`replayd`) that all apps share. It can end a stream with an error. It can also get stuck, and
then there is neither an answer nor a sample nor an error
([1](https://developer.apple.com/forums/thread/772365),
[2](https://developer.apple.com/forums/thread/812355)). `Supply` in `core` decides for each
stream when a new one is needed:

- macOS has not answered for 4 s. The next attempts get 8, 16 and 32 s, because the user may
  be reading a question of macOS.
- Nothing has come for 10 s from a stream with sound. Such a stream sends something all the
  time, because silence is sent as well.
- The stream has ended: at once, and after an error every 2 s.

A stream that was given up and starts after all is stopped again. The two streams of a
recording never start at the same time.

The service keeps one connection for each program, and it knows a program by its path. Two
processes of the same program take it from each other, hundreds of times in a second, and
neither gets an answer (seen in the log of `replayd` on macOS 26.7, and
[by others](https://developer.apple.com/forums/thread/759218)). So only one MoonCapture runs at
a time: a second one ends before it asks macOS for anything. A test that needs a second
recorder starts a copy of the program.

### 5.7 Transcriber

```mermaid
flowchart LR
  P["16 kHz audio<br/>1 s at a time"] --> V["Silero VAD<br/>speech or not, every 32 ms"]
  V --> C["Segmenter<br/>at most 15 or 30 s, cut at pauses"]
  C --> R["Cohere Transcribe 2 or tinyASR<br/>words with times"]
  R --> J[("Journal<br/>one line per segment")]
  J --> U["CunCAPU<br/>punctuation"]
  U --> D["Replacement list"]
  D --> E["Remove echo"]
  E --> M["Merge both tracks"]
  M --> X[".srt and .md"]
```

- **Constant memory.** Audio is read a second at a time and dropped once its segment
  is recognised. A backlog stays on disk.
- **Segments** end at pauses of at least 350 ms. Speech without a pause is cut at the
  quietest 100 ms in the second half of 15 s. Pauses shorter than 1 s are joined, and
  the model gets 1 s of context on both sides, without which it writes no punctuation.
  tinyASR gets pieces of up to 30 s, joined over pauses of up to 3 s ([ADR 6](adr/0006-tinyasr-as-the-light-model.md)).
- **Two tracks, one model.** The track with the oldest waiting segment is next.
- **Journal.** A finished segment is appended and synced to disk. After a restart the
  transcriber drops a line that was cut short and goes on after the last segment. A
  segment that brought the process down twice is marked and skipped.
- **Priority.** The app starts the transcriber with `taskpolicy -c utility`, so that
  it runs on efficiency cores when the machine is busy.
- **End.** The transcriber finishes when `session.json` says that the recording
  stopped, or when nobody holds the lock of the recorder because the app is gone.

### 5.8 From words to a transcript

1. **Punctuation.** The speech model leaves out many sentence ends. CunCAPU adds
   them. Marks that the speech model wrote are kept.
2. **Replacements.** Word sequences from the user's list are replaced, ignoring case.
   Times are kept.
3. **Echo.** Without headphones, the microphone hears the other side. A run of
   microphone words is dropped when the system track has the same words at the same
   time. What the user said over it is kept.
4. **Merge.** Sentences of both tracks are sorted by time. Neighbours of one speaker
   become a paragraph.
5. **Export.** Subtitles of at most 84 characters and 6 seconds of speech. Markdown with
   title, date, length and a heading every ten minutes.

The text is never rewritten by a language model. What is in the transcript was heard.

### 5.9 Models

| File | Size | Licence | Use |
|---|---|---|---|
| Cohere Transcribe 2 Nano, Q8 | 528 MB | Apache-2.0 | "Compact", with Metal |
| Cohere Transcribe 2 Nano, Q4 | 335 MB | Apache-2.0 | "Compact", processor only |
| Cohere Transcribe 2, Q4 | 1.4 GB | Apache-2.0 | "Accurate" |
| tinyASR for Vietnamese | 37 MB | Apache-2.0 | "Tiny", processor only |
| tinyASR for English | 33 MB | Apache-2.0 | "Tiny", processor only |
| Silero VAD in the format of tinyASR | 2 MB | MIT | "Tiny" |
| Silero VAD 6.2 | 0.9 MB | MIT | Speech detection |
| CunCAPU max 1.1.0 | 28 MB | CC BY-SA 4.0 | Punctuation |

The catalogue in the source code has the address with a fixed revision, the size and
the SHA-256 of every file. A download goes to a `.part` file, continues after a break
and is renamed only when the hash is right. Models are not part of the app bundle.

### 5.10 App

- AppKit through the `objc2` crates ([ADR 1](adr/0001-native-appkit-in-rust.md)). No web view.
- **Looks like macOS because it is macOS.** The panel is a system popover with system
  controls. Built with the SDK of macOS 26 or newer, they are Liquid Glass on macOS 26 and
  newer by themselves, and frosted material on macOS 15. We draw no glass of our own and
  put no glass on glass. Text stands on the system background, as Apple's guidelines ask.
- **The moon tells the state.** Crescent: ready. Crescent with a red light and the time:
  recording. A moon that fills up: the transcript is being written, by per cent. An orange
  triangle: the user is needed. The words say it as well, never only the colour.
- **One panel, three places.** Panel with a left click, menu with a right click, and a
  settings window with the pages Recording, Sound, Transcript, Words and General. The first
  start explains the two permissions and downloads the model.
- `core::ui` is the app without macOS. It is told what happens as events (a click, news from
  the recorder, a line from a transcriber), answers with effects (record, start a
  transcriber, tell the user), and describes the icon, the panel, the menu and the windows
  as plain values. The app only draws them, sends back what was clicked and carries out the
  effects. So every way through the app is tested on Linux, with more than 20 typical moments
  in both languages, and with the rule that no button may do nothing.
- Transcribers and downloads are processes in a group of their own. They go on when the app is
  closed, and the app finds their result at its next start.
- With the environment variable `MOONCAPTURE_HOME` everything that the app writes goes into
  one folder: settings, models, recordings and logs. For tests next to an app that is in use.
- Builds with the feature `tour` can show themselves. `--tour FOLDER` goes through these moments
  and takes a picture of each. `--rehearse SCENE FOLDER` uses the app like a person would.
- **New versions (F19).** `core::update` has `install.sh` inside and runs it, so there is one way to
  install. At the start and every six hours it asks for the newest release. If that is newer, the
  panel and the menu offer it. After the click the script downloads and checks everything while
  the app still runs, and says when it is ready. Only then the app tells it to go on and ends. The
  script waits for that end, replaces the app and opens it again. If a recording has begun in the
  meantime, nothing happens until the user clicks once more. If the app ends for any other reason,
  the script gives up and nothing changes.
- Settings are one JSON file. Unknown fields are kept out, missing ones get defaults,
  a broken file is set aside and replaced.

### 5.11 What can go wrong

| Event | What happens |
|---|---|
| The menu bar is full, or the camera of a MacBook covers the icon | Whoever opens the app again gets the panel in the middle, below the menu bar. It says why |
| Screen may not be recorded | The app explains which switch to turn on and opens that page of System Settings |
| Microphone was refused | It gets no track. Its switch in the panel says why and leads to System Settings |
| "Stop sharing" clicked in the menu bar of macOS | The recording ends normally and is saved |
| Chosen window closed or hidden | The sound goes on, because meeting apps close and open windows while people talk. The user is told. The recording ends once the Mac has also been silent for five minutes |
| macOS does not allow us to mute the app | The user goes on hearing it, and the recording is not touched. The panel says so and leads to System Settings |
| macOS does not answer when the recording starts | Asked again for up to a minute. After 4 s the panel says so and offers to cancel |
| macOS ends the stream, for example because a display is unplugged or the Mac wakes up, or sends nothing any more | It is started again, for up to a minute. In between, the movie shows the last frame and is silent. After a minute the recording ends and is saved. The user is told |
| Second sound stream fails | The recording goes on without system sound while the stream is started again every 2 s. The user is told |
| Microphone missing, unplugged or not usable | Silence until there is one that works, then that one. The picture and the other side do not wait for it |
| Microphone has sent nothing but zeros for 30 s | The user is told, and can choose another one with one click |
| Nothing at all was captured | The empty files are deleted. The user is told |
| Less than 2 GB free | Warning. At 500 MB the recording is stopped and saved |
| Encoder fails | The recording is stopped. The file is playable up to the last fragment |
| App crashes | The transcriber finishes the audio on disk. At the next start the app reports the recovered recording |
| Transcriber crashes | Started again, up to five times, and goes on after the last segment. From the third time on without the graphics processor. Then the user decides: again, or no transcript |
| Model missing | The recording and its audio are kept. The transcript is written once the model is there, or another one is chosen |
| A new version cannot be downloaded, is damaged, or macOS does not let us replace the app | The app goes on as it is. The panel says so and offers to try again |
| Mac sleeps after the meeting | The transcriber goes on when it wakes up |

### 5.12 Security and privacy

- The app has no networking code. The transcriber connects to `huggingface.co` only
  for `models pull`, over TLS, and checks the SHA-256 of every file.
- `install.sh`, started by the app, connects to `github.com` to ask for the newest version, unless
  the user has turned that off, and to download it after a click. It sends nothing about the user.
  Its SHA-256 comes from the same place as the disk image, so it finds damage and not an attack:
  whoever can change our releases can change what is installed, as with `curl … | sh`.
- The session folder is created with mode 0700. Its audio is deleted when the
  transcript is written.
- Hardened runtime, with one entitlement: audio input.
- Logs contain times, sizes and errors, never spoken text or window titles.
- `cargo deny` checks licences and known vulnerabilities of dependencies in CI.

---

## 6. Implementation phases

Each phase ends with something that runs and with checks that prove it. The state is
kept up to date here.

| Phase | Content | State |
|---|---|---|
| 0 | Plan, repository, continuous integration | done |
| 1 | Core library | done |
| 2 | Transcriber | done |
| 3 | Capture | done. A recording of three hours is part of phase 6 |
| 4 | Menu-bar app | built. Recording the screen works from click to transcript on macOS 26 and 27. Next: choosing a window or an app recorded nothing. That is corrected, but not checked on a Mac yet |
| 5 | Packaging and release | the disk image and `install.sh` work on a machine of GitHub. Next: a person installs it and goes through the checklist |
| 6 | Real meetings, tuning | not started |

### Phase 0: foundation

- [x] This plan, decision records, licence and third-party notices
- [x] Cargo workspace with shared lints, pinned toolchain
- [x] CI: format, lints, tests, licence check, on Linux and macOS

*Done when* a push runs all checks and they pass.

### Phase 1: core library

- [x] `Timeline`, `FrameGrid`
- [x] PCM decoding, alignment, resampler, mixer, level meter
- [x] Session folder: manifest, audio spool, journal with repair after a crash
- [x] Transcript: words, sentences, replacements, echo removal, merge, `.srt`, `.md`
- [x] Settings, file names, video size and bit rate, disk limits

*Done when* unit and property tests pass on Linux, among them: three simulated hours
with drift, gaps and pauses stay within 20 ms, and a journal cut at any byte is
repaired.

### Phase 2: transcriber

- [x] Speech detection and segmenter
- [x] Recogniser and punctuation behind traits, so that tests need no model
- [x] Live session loop, resume, skipping a poisonous segment
- [x] Models: catalogue, download with resume, verification
- [x] `file` command with audio decoding

*Done when* a two-track test meeting is transcribed with the real model, a killed run
continues without loss, and accuracy is not below the baseline.

Measured with the "Compact" model on Linux, 4 processor threads:

| Check | Result |
|---|---|
| Two-sided test meeting of 160 s, the microphone hears the loudspeaker at a quarter of its level | 757 words, every speaker right, 366 echo words removed, three stray words left |
| The same meeting, killed six times at random moments | Finished after each start. 748 of 775 words are the same as without a kill, the others only differ in wording where a segment was cut. Nothing is lost |
| MP4 of 3 minutes with the `file` command | 12.5 s |
| 3 hours and 7 minutes of news, talks and interviews, 19 recordings with known text | 3.46 % of the words wrong, 84.0 % of the English words and names right. ADR 4 measured 3.43 % and 84.2 % before. Took 16 minutes next to other work, at most 619 MB of memory |
| The first 42 minutes of them with the "Accurate" model | 1.28 % of the words wrong instead of 1.96 %, 89.0 % of the English words and names right instead of 80.8 %. Took 11.5 minutes, at most 1.6 GB of memory |
| The 3 hours and 7 minutes with the "Tiny" model | 3.80 % of the words wrong, 75.4 % of the English words and names right. 2.4 minutes of work for an hour, at most 0.2 GB of memory. See [ADR 6](adr/0006-tinyasr-as-the-light-model.md) |
| 560 interviews from all 63 provinces, three hours of speech from the test part of [ViMD](https://aclanthology.org/2024.emnlp-main.426) | 10.1 % of the words wrong: 7.6 % in the South, 9.1 % in the North, 14.0 % in the Centre, where Quảng Bình and Bình Định are the hardest with 22 %. Counted as the authors do, it is 11.5 %. The best model of their paper, which was trained on this collection, has 12.2 % |

### Phase 3: capture

- [x] Permissions, picker, display filter
- [x] Stream with picture, system sound and microphone. Second stream for sound
- [x] Movie writer with fragments
- [x] Recorder thread, microphone follow, disk space watch
- [x] Test program that records without the app (`--example record`)
- [x] Going on when macOS ends a stream or forgets it
- [x] Tests that record the screen of a real Mac pass

*Done when* a Mac records ten minutes with pause and resume, the file has the tracks
from 5.4 with equal length, and a killed recording plays.

Measured on the machines of GitHub, macOS 15 and 26:

| Check | Result |
|---|---|
| Display at 30 pictures per second with a pause | No picture missing, all tracks equally long, colours right |
| One window at 60 pictures per second, with all sound of the Mac | 308 pictures in 5.13 s |
| A tone that another program plays at a level of 0.25 | 0.25 on the track of the Mac and in the mix, silence on the microphone |
| Killed after 12.1 s | The movie has 11.1 s and plays |
| The service of macOS that captures is killed | The recording goes on after 10.3 s. The tracks stay equally long |
| The same service stands still for 15 s | The recording goes on 0.3 s after the service |
| Ten minutes with a tone in each minute, macOS 26 | All 18,010 pictures. The tracks are equally long to a millisecond, and each tone is in its place. 55 to 59 MB of memory, 15 % of one processor core |
| Bytes that could not be read, dropped sound | None |
| A muted app that plays a tone at a level of 0.25, macOS 26 | 0.25 in the movie, 0.00 at the loudspeaker |
| The process that mutes the app is killed, macOS 15 | The app is heard again at once, and the movie has the sound all the time |

### Phase 4: menu-bar app

- [x] State machine, panel, menu and windows as descriptions in `core`, English and Vietnamese
- [x] Status item, panel, menu, picker
- [x] Settings window, first start
- [x] Starting, watching and restarting the transcriber
- [x] Recovery at start, notifications, safe quit
- [x] Muting the recorded app for the user, a folder for each recording
- [x] Update from within the app. It needs a published release to find anything
- [ ] Rehearsal on macOS 15, 26 and 27: first start, recording with a pause, transcript, quit and
      crash while it records

*Done when* a meeting can be recorded from click to transcript without a terminal.

### Phase 5: packaging and release

- [x] `cargo xtask bundle`: app bundle with helper, icon, `Info.plist`, signature
- [x] `cargo xtask dmg`
- [x] Release workflow, which makes a draft
- [x] `install.sh`, tested by the workflow with the new disk image
- [ ] Release checklist

*Done when* the `.dmg` of a draft installs and runs on a second Mac account.

### Phase 6: real meetings

- [ ] 3-hour soak test with memory, drift and disk measurements
- [ ] Zoom, Google Meet in Chrome and Safari, Teams, with and without headphones
- [ ] Bluetooth headset, microphone change during the recording
- [ ] Accuracy on real two-sided meetings. Accents from the Centre need a look at the "Accurate" model
- [ ] Tuning of echo removal and segment settings on these recordings

*Done when* the goals in 1.3 are measured and met.

---

## 7. Testing

### 7.1 Levels

| Level | What | Where | When |
|---|---|---|---|
| Unit and property tests | All of `core`. Segmenter, journal, session loop with a fake recogniser | Linux and macOS, seconds | Every push |
| Build for macOS | `capture` and the app compile, link and pass Clippy | macOS | Every push |
| Model tests | Real model on a two-track recording: resume, echo, accuracy | Any machine with the models, `--ignored` | Before a release, and when `speech` changes |
| Capture tests | Record the real screen, check tracks, duration, crash recovery | macOS machines of GitHub, and any Mac with permissions | Every push |
| Manual checklist | Permissions, picker, devices, meeting apps ([list](manual-test.md)) | A person at a Mac | Before a release |
| Soak test | 3 hours with a tone in each minute: nothing missing, picture and sound in step, memory does not grow | macOS machines of GitHub (workflow `Long recording`), then a Mac with a real meeting | Before a release |

### 7.2 What the tests must prove

- **Time:** for any order of gaps, overlaps, pauses, late buffers and rate changes,
  every audio sample is at most 20 ms from its capture time and all tracks end together.
  The frame grid has no duplicate slot, and no hole while the encoder keeps up.
- **Crash:** a journal, a spool or a manifest cut at any byte is read back to its last
  complete state. Killing the transcriber at random points loses no finished segment.
- **Text:** no word is lost or doubled between journal and export, except those that
  echo removal reports.
- **Resources:** memory of the transcriber does not depend on the length of the audio.

### 7.3 Rules

- A bug gets a failing test first, then the fix.
- Tests do not use the network and do not sleep for more than a moment.
- Audio of real people is never committed. Tests use synthetic sound.

---

## 8. Deployment

### 8.1 Bundle

```
MoonCapture.app/Contents/
  Info.plist
  MacOS/MoonCapture, mooncapture-transcriber
  Resources/Assets.car, AppIcon.icns       the icon for macOS 26, and for older versions
  Resources/en.lproj, vi.lproj             the question for the microphone
  Resources/LICENSES.txt, …                licences of all libraries in the programs
```

`cargo xtask bundle` builds it and `cargo xtask dmg` packs it. Both only need what a Rust
developer on a Mac has. `Info.plist` has `LSUIElement` (no Dock icon) and
`LSMinimumSystemVersion` 15.2. The icon is made of layers (`AppIcon.icon`), which
`cargo xtask icon` compiles with Xcode 26 on macOS 26. The results are in the repository, so
that a build needs neither. The workflow `Icon` does the same for people without such a Mac.

### 8.2 Signing

| Stage | Signature | Effect |
|---|---|---|
| Development | Ad hoc, with a fixed designated requirement | Runs on the Mac that built it. macOS keeps the permissions between builds |
| Release | Developer ID, hardened runtime, notarised | Opens on any Mac without a warning |

A Developer ID needs a paid Apple Developer account. Until there is one, releases are
signed ad hoc, and the README explains how to open them the first time. The release
workflow signs and notarises as soon as the secrets are set, without a code change.

macOS gives permissions to whoever fulfils the designated requirement of an app. For an ad hoc
signature this is normally the hash of the program, so the user would have to allow every new
build again. We ask for the identifier instead. The price: another program on that Mac that
pretends to have our identifier would get the same permissions. A certificate has neither
problem.

### 8.3 Release

1. All checks pass on `main`, the manual checklist is done.
2. Update `CHANGELOG.md` and the version in `Cargo.toml`, commit.
3. Start the release workflow. It builds, signs and uploads the `.dmg` and its SHA-256 to a
   GitHub release that is still a draft.
   Do not push changes to a workflow until it is done, because GitHub then refuses the draft.
4. Install the draft on a clean account, then publish it. This makes the tag `vX.Y.Z`, and
   `install.sh` installs this version from then on.

`install.sh` is for people who install with `curl`. It takes the disk image of the newest published
release, compares the SHA-256 and copies the app. The app uses the same script for its updates, with
the copy that it was built with. So the names of the files in a release must stay as they are. macOS does not mark files from `curl` as
downloaded, so Gatekeeper does not ask. The README says so.

Versions follow Semantic Versioning. The session folder, the settings and the journal
have their own format number. A new version reads the old format or says clearly that
it cannot.

**Going back:** the previous `.dmg` stays available. Settings of a newer version are
set aside, not overwritten.

**Later:** a Homebrew cask.

### 8.4 Continuous integration

The repository is public, so GitHub's standard machines are free, the Macs included.

- Linux, every push: format, Clippy without warnings, tests, `cargo deny`.
- macOS on Apple silicon, every push: build of everything, Clippy and tests, among them
  a short real recording. GitHub's Macs allow screen and microphone access.
- macOS 15, 26 and 27 are used, from the oldest supported version to the newest one.
- `Rehearsal`, when a program changes: the real bundle is used like a person would. It records
  the screen while the voice of macOS speaks Vietnamese, pauses, stops and checks the words of the
  transcript. Then it quits and is killed while it records, and has to finish both recordings.
  It also updates the app from within, and takes pictures of it in more than 20 states.
- `Long recording`, by hand: records for as many minutes as one asks for.
- `Release`, by hand: builds, signs and uploads the disk image to a draft.

---

## 9. Risks

| Risk | Effect | What we do |
|---|---|---|
| Unusual sound formats of headsets | Noise or silence on the microphone track | Decode from the declared layout, check the byte count, show levels while recording, test with real devices |
| Echo without headphones | Words of the other side appear under "Me" | Removal by text and time, measured in phase 6. Headphones are recommended |
| Accuracy on accents and overlapping speech was measured on public recordings only | Transcript worse than expected | Phase 6 with real meetings. The recogniser is behind a trait and can be replaced |
| macOS asks again for screen permission from time to time | Recording cannot start | Check before start, explain, open the right settings page |
| A young runtime for the speech model | Bugs, breaking changes | Fixed version, separate process, journal, trait |
| Rust bindings to AppKit are low-level | Mistakes with threads or memory | Thin layer, one owner thread per object, logic in `core`, Clippy and review on every `unsafe` |
| CunCAPU licence is share-alike | Duties when it is passed on | It is downloaded unchanged by the user, credited in the notices, and can be turned off |

---

## 10. Open decisions

| Decision | Default until decided |
|---|---|
| Apple Developer account | None. Ad hoc signature |
| Name and bundle identifier | MoonCapture, `io.github.handonn2000.mooncapture` |

Decided: the repository is public and the licence is MIT.
