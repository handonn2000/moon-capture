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
| `recorder.lock` | Recorder | Locked while the recorder works on the folder |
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
6. **A lock says who is there.** The system frees it when its process ends, also after a crash.
   The recorder takes its lock before it starts a transcriber.

## `session.json`

```json
{
  "format": 1,
  "title": "Zoom",
  "started_at": "2026-12-25T14:03:11+07:00[Asia/Ho_Chi_Minh]",
  "movie": "/Users/me/Movies/MoonCapture/2026-12-25_14.03_Zoom/2026-12-25_14.03_Zoom.mp4",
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

`started_at` is missing when the sound comes from an existing file.

`state` becomes `"stopped"` once, after the last sound was written. The transcriber looks
at it once per second while it has nothing to do. If it is still `"recording"` but nobody
holds `recorder.lock`, the recorder crashed, and the sound that is there is the whole
recording.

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
  without a `segment` after it. After two such lines in a row with the same `from` and `to`
  the segment is `skipped`.
- `quiet` says that there is no speech up to a point, so that a restart need not listen
  to hours of silence again.

## `result.json`

```json
{ "format": 1, "files": ["….srt", "….md"], "words": 9213, "echo_words": 41, "skipped_segments": 0 }
```

The recorder deletes the folder when it has seen this file. Without speech, `files` is empty.

## Events of the transcriber

The app starts `mooncapture-transcriber --json session <folder> --model <model>` and reads one
JSON object per line from its standard output (`crates/core/src/event.rs`). These lines are for
display only. What counts is in the folder. The model is the one in `session.json`, unless the
user has chosen another one while the transcript waited for it.

```json
{"event":"progress","done_ms":1204000,"total_ms":1210000}
{"event":"finished","format":1,"files":["….srt","….md"],"words":9213,"echo_words":41,"skipped_segments":0}
{"event":"failed","reason":"model_missing","message":"…"}
```

| Exit code | `reason` | What the app does |
|---|---|---|
| 0 | | Reads `result.json`, deletes the folder |
| 1, or killed | `other` | Starts it again, up to five times |
| 3 | `model_missing` | Waits until the model is downloaded |
| 4 | `busy` | Another transcriber is at work. Looks again later |
| 5 | `offline` | Only for `models pull`: says so, and goes on later |
