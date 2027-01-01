<div align="center">

<img src="docs/images/icon.png" width="112" alt="">

# MoonCapture

**Record any meeting on your Mac. Get the transcript when it ends. Nothing leaves your machine.**

[![CI](https://github.com/handonn2000/moon-capture/actions/workflows/ci.yml/badge.svg)](https://github.com/handonn2000/moon-capture/actions/workflows/ci.yml)
![macOS 15.2 or newer](https://img.shields.io/badge/macOS-15.2%2B-black?logo=apple)
![Apple Silicon](https://img.shields.io/badge/Apple_Silicon-black)
[![MIT](https://img.shields.io/badge/licence-MIT-blue)](LICENSE)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/panel-dark.png">
  <img src="docs/images/panel-light.png" width="840"
    alt="The panel in the menu bar: ready, recording, and with a finished transcript">
</picture>

<sub>The app on macOS 27, with sample recordings</sub>

</div>

MoonCapture lives in the menu bar. It records Zoom, Google Meet, Teams or anything else on your
screen, with both sides of the conversation, and writes down who said what. It is made for
Vietnamese meetings full of English words, the kind that most tools get wrong. No account, no
subscription, no bot that joins your call.

```sh
curl -fsSL https://raw.githubusercontent.com/handonn2000/moon-capture/main/install.sh | sh
```

## What you can do with it

### Keep working while it records

Pick the window of the meeting, then use your Mac as usual. Mail, notes or a browser can cover the
meeting, and the movie still shows only the meeting. Just do not minimise the window to the Dock.

<img src="docs/images/work-meanwhile.gif" width="840"
  alt="You pick the meeting window, the recording starts, and another app covers the meeting. The recording still shows only the meeting">

### Mute the meeting for yourself, and still record it

Two meetings at once, or a long part that is not about you? Click the loudspeaker next to "Others".
You no longer hear the meeting and can listen to something else, while the movie and the transcript
keep its sound. Set "Sound of the Mac" to "Only the Recorded App" first, so that your music stays out
of the recording.

<img src="docs/images/mute-app.gif" width="840"
  alt="A click on the loudspeaker makes the meeting silent for you. The meeting and your voice are still recorded, your music is not">

### Talk now, read later

The transcript is written while you talk, so you hardly wait for it at the end. Every recording gets
a folder of its own, such as `2026-12-26_21.07_Zoom`, with the movie (`.mp4`), subtitles for it
(`.srt`) and a text to read and search (`.md`).

<img src="docs/images/transcript.gif" width="840"
  alt="After Stop and Save the transcript is ready. The folder has the movie, the subtitles and the text, which says who said what">

With the app in Vietnamese, the text looks like this:

> **00:00:03 Người khác:** Chào mọi người, hôm nay mình review lại roadmap quý một nhé.
>
> **00:00:09 Tôi:** Dạ, em share màn hình luôn. Phần backend đã deploy lên staging rồi ạ.

<sub>The animations are illustrations, made with pictures of the real app and an invented meeting.</sub>

### And also

- **Look up who said what:** search the text for a name or a number, then jump to that time in the
  movie
- **Keep a webinar or an online lesson:** record the browser and switch the microphone off
- **Make a demo or a tutorial with subtitles:** record the screen while you explain, and the `.srt`
  is there when you stop
- **Get the text of an old recording:** [transcribe a file](#transcribe-a-file) that another program
  has made

## Features

**Private by design**
- Speech is recognised on your Mac, and also works offline. The speech model is downloaded once
- The app itself has no network code. A small script asks GitHub for new versions, and you can turn
  that off

**A transcript that knows who is talking**
- "Me" and "Others" are kept apart, because your microphone has a track of its own
- Vietnamese with English words mixed in, or English
- The echo of your loudspeakers is removed from the text
- Your own list of names and terms that are often heard wrong

**Recording that you can rely on**
- One window, one app or the whole screen. The sound of all apps, of one app, or none
- Pause, mute yourself and change the microphone while it records
- Up to 60 pictures per second, HEVC or H.264, Full HD up to the full size of the screen
- If the app is killed, the movie still plays, up to the last ten seconds. The transcript is
  finished at the next start
- Warns you when the disk gets full, and saves in time

**At home on the Mac**
- A small native app, written in Rust with AppKit, with Liquid Glass on macOS 26 and newer
- In English and Vietnamese, light and dark
- Says when there is a new version, and installs it with one click

## Measured, not promised

| | Tiny model | Compact model (default) | Accurate model |
|---|---|---|---|
| Download | 102 MB | 557 MB | 1.4 GB |
| Memory for the transcript | about 0.2 GB | about 0.6 GB | about 1.6 GB |
| Wrong words in clear Vietnamese speech: news, talks, interviews | 2.4 % | 2.0 % | 1.3 % |
| English words and names that are right in it | 71 % | 81 % | 89 % |

All three heard the same 42 minutes. In interviews with people from all 63 provinces, the compact
model gets 10 % of the words wrong: 8 % in the South, 9 % in the North and 14 % in the Centre. The
[plan](docs/plan.md#6-implementation-phases) has all numbers and how they were measured.

## Install

You need a Mac with Apple Silicon and macOS 15.2 or newer.

### With one command

```sh
curl -fsSL https://raw.githubusercontent.com/handonn2000/moon-capture/main/install.sh | sh
```

It downloads the newest [release](https://github.com/handonn2000/moon-capture/releases), checks it,
copies the app to Applications and opens it. It never asks for your password. You can
[read the script](install.sh) first.

### With the disk image

Get the `.dmg` from the [releases](https://github.com/handonn2000/moon-capture/releases), open it
and drag MoonCapture to Applications. macOS refuses to open it the first time, because the app is
not notarised by Apple, which needs a paid developer account. Then go to System Settings > Privacy
& Security and click "Open Anyway". The command above does not lead to this question, so use it
only if you trust this repository.

### Updates

MoonCapture looks for new versions by itself. Click "Update" in the panel, and it downloads the new
version, checks it and opens again. It never does so while it records. To turn this off, go to
Settings > General. The command above updates the app as well, once you have quit it.

### First start

MoonCapture asks for the permission to record the screen and the microphone, and downloads the
speech model once. After that it is an icon in the menu bar and nothing else. If you do not see it,
because the menu bar is full or the camera of a MacBook is in the way, open the app again to get its
panel. When you mute a recorded app for the first time, macOS asks for one more permission.

Recordings are in `Movies/MoonCapture`. To remove the app, quit it and put it into the trash, together
with `~/Library/Application Support/MoonCapture`, which has the settings and the speech model, and
`~/Library/Logs/MoonCapture`.

## Good to know

This is version 0.1, and it is young.

- Not tested yet: a real meeting from start to end, recordings of more than ten minutes, and muting
  the recorded app on macOS 27. Choosing a window or an app has hardly been tried on real Macs.
  "Record This Screen" is tested on macOS 15, 26 and 27, from the click to the transcript. Try it
  before a meeting that matters, and [tell us](https://github.com/handonn2000/moon-capture/issues)
  what goes wrong
- macOS 26 sometimes stops delivering the sound of an app in the middle of a recording. MoonCapture
  gets it back after about five seconds, but it cannot notice this while another app plays sound,
  too. "Only the Recorded App" avoids that
- A browser counts as one app. "Only the Recorded App" records all of its tabs, and muting it mutes
  them all
- "Others" is everybody else together. It does not tell them apart
- Headphones give the best transcript
- Zoom closes and opens windows during a meeting. Choose "Share All Application Windows" and not one
  window, so that the picture does not stop
- There are no live captions, summaries or keyboard shortcuts yet. See [what comes
  next](docs/plan.md#32-later-in-this-order)
- Ask the people in your meeting before you record them

## Transcribe a file

The transcriber also works alone, for recordings of any other program:

```sh
alias transcribe=/Applications/MoonCapture.app/Contents/MacOS/mooncapture-transcriber
transcribe models pull
transcribe file meeting.mp4
```

This writes `meeting.srt` and `meeting.md` next to the recording. `--help` shows the options.

## Build it yourself

You need [Rust](https://rustup.rs), CMake (`brew install cmake`) and Xcode's command line tools.
With the tools of Xcode 26 or newer, the app has Liquid Glass.

```sh
git clone https://github.com/handonn2000/moon-capture.git
cd moon-capture
cargo xtask bundle
cp -R target/bundle/MoonCapture.app /Applications/
```

- [Implementation plan](docs/plan.md): goals, requirements, architecture, phases, testing, release
- [Decision records](docs/adr/README.md), [release checklist](docs/manual-test.md) and
  [changelog](CHANGELOG.md)

## Thanks

The way MoonCapture captures the screen follows
[BetterCapture](https://github.com/jsattler/BetterCapture). The libraries and speech models that it
is built on are in the [third-party notices](THIRD_PARTY_NOTICES.md).

[MIT](LICENSE)
