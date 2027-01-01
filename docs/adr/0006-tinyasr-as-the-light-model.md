# 6. tinyASR as the light model

Date: 2027-01-01 · State: accepted

## Context

The default model takes 557 MB of disk and 0.6 GB of memory. On a Mac with 8 GB of memory that
also runs a video call, or with a full disk, that is a lot. In December 2026 Telegram
published [tinyASR](https://github.com/dkaraush/tinyasr): a library in Rust and a model of
about 35 MB for each group of languages, Apache-2.0.

## Decision

tinyASR becomes a third choice, "Tiny". The default stays Cohere Transcribe 2 Nano
([ADR 4](0004-speech-model-and-runtime.md)), because English words in Vietnamese speech are a
must (F9) and tinyASR gets more of them wrong.

- It sits behind the trait `Engine`, like the others. Speech detection, punctuation, journal
  and export are the same.
- The download has the models for Vietnamese and for English, 102 MB with all helpers. A change
  of the language in the settings therefore needs no download.
- It gets pieces of up to 30 s, joined over pauses of up to 3 s, instead of 15 s and 1 s. An
  engine can say which pieces it wants.
- The source is in `third_party/tinyasr`, unchanged. crates.io has only an old version under
  the GPL. The repository has 2 GB of history, mostly models, which every build on a new machine
  would have to download.

## Evidence

Measured with our transcriber on Linux, 4 processor threads, on the recordings of ADR 4:

| | tinyASR | Cohere Nano |
|---|---|---|
| Wrong words, 2.9 hours of Vietnamese video | 3.8 % | 3.5 % |
| English words right in it | 75.4 % | 84.0 % |
| Wrong words, 73 sentences of an English audio book (LibriSpeech) | 7.5 % | 3.9 % |
| Work for an hour of one track | 2.4 min | 3.9 min |
| Most memory | 0.2 GB | 0.6 GB |

On 508 short clips full of technical terms, tinyASR alone (without our transcriber) got 43.6 % of
the English words right, Nano 63.3 %. Twelve clips without speech gave no text.

On an hour of these recordings, pieces as the other models get them gave 6.2 % wrong words and
54.7 % right English words. With pieces of 30 s it was 4.7 % and 66.1 %. Pieces of 60 s gave 4.7 %
and 66.9 %, which is not worth twice the delay.

## Not yet known

Speed on a Mac. tinyASR uses only the processor there, while Nano uses Metal.

## Consequences

- We have to update the copy of tinyASR ourselves. Its README says how.
- Text reaches the disk later while recording: a piece is finished after at most 30 s of speech
  instead of 15 s. After a crash, that much is recognised again.
- Older versions of the app do not know the name `tiny`. Whoever goes back to one starts with new
  settings; the old file is set aside.
