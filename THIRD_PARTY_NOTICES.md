# Third-party notices

MoonCapture is built on the work of others. Rust libraries are listed in `Cargo.lock`;
their licences are checked by `cargo deny`.

## Design

The way MoonCapture records follows
[BetterCapture](https://github.com/jsattler/BetterCapture), written in Swift: a second
stream for the sound of the whole Mac, repeating the last frame while the screen stands
still, following the default microphone, and writing movie fragments.

```
MIT License

Copyright (c) 2026 Joshua Sattler

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Speech recognition

The transcriber contains
[transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) with ggml (MIT), and [tinyASR](https://github.com/dkaraush/tinyasr) by Telegram (Apache-2.0),
whose source and licence are in `third_party/tinyasr`.

The user downloads these files on demand. They are not part of MoonCapture:

| File | Author | Licence |
|---|---|---|
| [Cohere Transcribe 2 Nano](https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf) and [Cohere Transcribe 2](https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf) | Cohere, converted by Handy | Apache-2.0 |
| [tinyASR](https://huggingface.co/TelegramMessenger/TinyASR), with a copy of Silero VAD (MIT) | Telegram | Apache-2.0 |
| [Silero VAD 6.2](https://huggingface.co/ggml-org/whisper-vad) | Silero, converted by ggml.org | MIT |
| [CunCAPU](https://huggingface.co/cun-research/CunCAPU), punctuation for Vietnamese | Cun Research | CC BY-SA 4.0 |
