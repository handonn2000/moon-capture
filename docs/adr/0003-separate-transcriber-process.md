# 3. The transcriber is a separate process that reads a folder

Date: 2026-12-25 · State: accepted

## Context

Speech recognition is native code that uses all the processor or GPU it can get, needs
half a gigabyte of memory or more, and can crash. The recorder must not lose a frame.
A meeting can last three hours, and the transcript should be ready when it ends.

## Decision

- The transcriber is its own program inside the app bundle. The app starts it with
  each recording, at low priority.
- They share a **session folder**. The recorder appends 16 kHz audio to one file per
  sound source. The transcriber reads these files, however far behind it is, and
  appends every finished segment to a journal.
- Every file has exactly one writer. The transcriber reports progress on standard
  output, but nothing depends on it.

## Alternatives

| Option | Why not |
|---|---|
| A thread in the app | A crash in the model would end the recording. The memory is not given back. Priority can only be set per thread, and the runtime starts its own |
| Audio through a pipe | Needs buffering for a slow reader, and a crash of either side loses audio |
| XPC service | The usual way on the Mac, but the transcriber could not run or be tested elsewhere, and a recording would still need a place for its backlog |
| Transcribe after the recording | Simplest. On four processor threads a 3-hour meeting would then take about 12 minutes with the default model, and about 45 with the large one |

## Consequences

- Each side can be stopped, updated and tested alone. A test session is a folder.
- About 115 MB of temporary audio per hour and track.
- The format of the folder is a contract and has a version number.
- After a crash of the app, the audio on disk is still turned into a transcript.
