# Session folder, format 1

The recorder and the transcriber share one folder per recording and nothing else. This
page is the contract between them. The types are in `crates/core/src/session.rs`,
`spool.rs` and `journal.rs`.

Folder: `~/Library/Application Support/MoonCapture/Sessions/<start time>/`, mode 0700.

| File | Written by | Content |
|---|---|---|
| `session.json` | Recorder | What is recorded, where the movie is, how to write the transcript |
| `system.pcm`, `microphone.pcm` | Recorder | Sound, 16 kHz, mono, signed 16-bit little-endian, no header |
| `system.jsonl`, `microphone.jsonl` | Transcriber | Journal: one JSON object per line |
| `result.json` | Transcriber | Exists once the transcript is written |
| `transcriber.lock` | Transcriber | Locked while a transcriber works on the folder |

## Rules

1. **One writer per file.** The other side only reads.
2. **JSON files are replaced as a whole**: written under another name, synced, renamed. A
   reader sees the old or the new version, never a half.
3. **Sound and journals only grow.** After a crash their end may be cut short. A reader
   ignores half a sample and half a line.
4. **Sample `n` of a sound file is at `n / 16000` seconds of the recording**, the same time
   as in the movie. Pauses are not in it. Silent sources are written as zeros, so both
   files have the same length when the recording stops.
5. **Nobody waits for the other side.** The transcriber may start late, stop and start again.

## `session.json`

```json
{
  "format": 1,
  "title": "Zoom",
  "started_at": "2026-12-25T14:03:11+07:00[Asia/Ho_Chi_Minh]",
  "movie": "/Users/me/Movies/MoonCapture/2026-12-25 14.03 Zoom.mp4",
  "state": "recording",
  "sources": ["system", "microphone"],
  "transcript": {
    "model": "compact",
    "language": "vi",
    "locale": "vi",
    "punctuation": true,
    "replacements": [{ "heard": "cu bơ nét", "written": "Kubernetes" }]
  }
}
```

`state` becomes `"stopped"` once, after the last sound was written. The transcriber looks
at it once per second while it has nothing to do. If the recorder is gone without having
set it, the sound that is there counts as the whole recording.

`sources` with two entries means that the transcript names the speakers.

## Journal

```json
{"journal":{"format":1,"source":"system","model":"compact","language":"vi"}}
{"trying":{"from":12800,"to":238400}}
{"segment":{"from":12800,"to":238400,"words":[{"w":"Xin","s":812,"e":960},{"w":"chào.","s":960,"e":1210}]}}
{"quiet":{"to":1198400}}
{"skipped":{"from":1200000,"to":1310000}}
```

`from` and `to` are samples, `s` and `e` are milliseconds of the recording. Entries are in
order of time, and everything before the latest `to` is finished.

- `trying` comes before a segment is recognised. If the process dies, the line stays
  without a `segment` after it. After two such lines in a row the segment is `skipped`.
- `quiet` says that there is no speech up to a point, so that a restart need not listen
  to hours of silence again.

## `result.json`

```json
{ "format": 1, "files": ["….srt", "….md"], "words": 9213, "echo_words": 41, "skipped_segments": 0 }
```

The recorder deletes the folder when it has seen this file. Without speech, `files` is empty.
