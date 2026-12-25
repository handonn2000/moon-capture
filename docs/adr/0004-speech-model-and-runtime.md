# 4. Cohere Transcribe 2 Nano with transcribe.cpp

Date: 2026-12-25 · State: accepted

## Context

The transcript must be good for Vietnamese with English words, run on an ordinary
machine without a network, and handle hours of audio in constant memory.

## Decision

Cohere Transcribe 2 Nano (Apache-2.0) through `transcribe.cpp` and its Rust crate
`transcribe-cpp`, version 0.6.0, fixed. Speech detection with Silero VAD from the same
runtime, punctuation with CunCAPU. The large Cohere Transcribe 2 is a second choice
for Macs with more memory. The recogniser sits behind a trait.

## Evidence

Measured for this project on Linux with 4 processor threads, before the app existed.

2.9 hours of real Vietnamese video with English terms:

| Model | English words right | Word error rate |
|---|---|---|
| **Cohere Transcribe 2 Nano** | **84.2 %** | **3.43 %** |
| VietNote | 69.7 % | 5.73 % |
| Gipformer 1.5 | 54.7 % | 5.31 % |
| hynt | 48.5 % | 6.28 % |
| VietASR | 21.9 % | 8.26 % |

Large against Nano on the same 71 minutes: 92.0 % against 87.1 % of English words
right, 2.83 % against 3.68 % word error rate, 14.6 against 4.1 minutes of work per hour
of audio, 1.6 GB against 0.6 GB of memory.

A 3 h 07 min track took 15 min 33 s, with 0.56 GB of memory at the peak and no drift of
times. Written live, text was on disk 4.6 s after a segment ended on average, 9.9 s at
worst, with the processor busy 9 % of the time. Six hard stops lost no finished text.

CunCAPU raised the share of sentence ends that are marked correctly from 20 % to 64 %,
and takes 49 s for a three-hour transcript on one thread.

## Not yet known

Speed and memory with Metal on a Mac, and people talking over each other. Phase 6 of the plan
measures these. Two tracks at once and the accents of all provinces were measured with the
finished program: see phase 2 of the [plan](../plan.md#phase-2-transcriber).

## Consequences

- The language is fixed to Vietnamese. English words inside are recognised. Meetings
  entirely in English can be set to English.
- The runtime is young. Its version is fixed, and an upgrade needs the model tests.
- Model files are downloaded by the user, not shipped, so the app stays small and does
  not pass on the CunCAPU files (CC BY-SA 4.0).
