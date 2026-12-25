# 5. One audio path in Rust, and a mixed first track

Date: 2026-12-25 · State: accepted

## Context

Sound arrives in buffers of varying size, format and rate, sometimes late, sometimes
not at all. It has to go to the file and to the transcriber, with the same times.
Meeting recordings are shared, and browsers and chat apps play only the first audio
track of a file.

## Decision

- Every buffer is converted to 32-bit float in Rust, aligned to recording time,
  resampled to 48 kHz and only then given to the encoder. The 16 kHz audio for the
  transcriber is made from the same aligned stream.
- With two sound sources, the file has three audio tracks: a mix, which players use,
  then system sound and microphone alone, marked as disabled.

## Alternatives

| Option | Why not |
|---|---|
| Pass system buffers on with changed time stamps, as BetterCapture does | The writer lays audio end to end and ignores small overlaps, so a fast device clock slowly shifts the sound. Format changes need a converter from the system. None of it can be tested without a Mac |
| Two separate tracks only | In most players the user would hear only the other side of the meeting |
| Only a mix | The transcript could not be repeated per speaker, and editors could not balance the two sides |

## Consequences

- Time rules, resampler and mixer are ours to test. They are small, and the tests run
  everywhere.
- Corrections of clock drift are steps of at most 20 ms, a few times per hour.
- About 60 MB more per hour for the mix.
