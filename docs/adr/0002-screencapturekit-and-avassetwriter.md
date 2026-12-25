# 2. ScreenCaptureKit and AVAssetWriter, macOS 15.2 or newer

Date: 2026-12-25 · State: accepted

## Context

We need the picture of a screen, window or app, the sound of the Mac, and the
microphone, all on one clock, for up to three hours, with little load.

## Decision

- **Capture:** `SCStream` for picture, system sound and microphone. The user picks the
  content in the system picker (`SCContentSharingPicker`).
- **File:** `AVAssetWriter` with hardware encoding, writing movie fragments.
- **Minimum system:** macOS 15.2. The microphone output of `SCStream` came with 15.0,
  and reading which windows and apps a picked filter contains came with 15.2.

## Alternatives

| Option | Why not |
|---|---|
| `SCRecordingOutput` (macOS 15) | Writes the file by itself, but has no pause and no control over the tracks, and our steps on the sound (alignment, mix) would not be in the file |
| Core Audio process taps for system sound | Works without the screen permission and per process. Interesting for an audio-only mode later. A second clock and a second permission for no gain now |
| `AVAudioEngine` for the microphone | Echo cancellation is possible, but it is a second clock, it lowers the volume of other apps, and it conflicts with meeting apps that do the same |
| FFmpeg | A large dependency with licence duties for something the system does in hardware |
| The `screencapturekit` crate | Needs the Swift toolchain, so it cannot be checked on Linux. `objc2-screen-capture-kit` covers the same interface |

## Consequences

- Macs on macOS 14 or older are not supported.
- macOS shows its own indicator while recording, and may ask again from time to time
  whether the app may record the screen.
