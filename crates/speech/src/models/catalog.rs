//! Every file that can be downloaded, with its exact content.

use mooncapture_core::settings::Model;

use super::Recognizer;

/// A file on Hugging Face at a fixed revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Asset {
    pub(super) repository: &'static str,
    pub(super) revision: &'static str,
    pub(super) file: &'static str,
    /// Length in bytes.
    pub(super) size: u64,
    pub(super) sha256: &'static str,
}

impl Asset {
    pub(super) fn url(&self, host: &str) -> String {
        format!("{host}/{}/resolve/{}/{}", self.repository, self.revision, self.file)
    }

    /// Name on disk. The hash is part of it, so another version of the file has another name.
    pub(super) fn name(&self) -> String {
        let file = self.file.rsplit('/').next().unwrap_or(self.file);
        format!("{}-{file}", &self.sha256[..8])
    }
}

/// The files that one model needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Parts {
    pub(super) recognizer: Recognizer<Asset>,
    pub(super) detector: Asset,
    pub(super) punctuation: Asset,
    pub(super) vocabulary: Asset,
}

impl Parts {
    pub(super) fn of(model: Model) -> Self {
        let recognizer = match model {
            // The larger file is faster with Metal, the smaller one on a processor.
            Model::Compact if cfg!(target_os = "macos") => Recognizer::Cohere(NANO_Q8),
            Model::Compact => Recognizer::Cohere(NANO_Q4),
            Model::Accurate => Recognizer::Cohere(LARGE_Q4),
            // Both languages, so that changing the language needs no download.
            Model::Tiny => {
                Recognizer::Tiny { vietnamese: TINY_VI, english: TINY_EN, detector: TINY_SILERO }
            }
        };
        Self { recognizer, detector: SILERO, punctuation: CUN_CAPU, vocabulary: CUN_CAPU_WORDS }
    }

    pub(super) fn all(self) -> Vec<Asset> {
        let mut all = match self.recognizer {
            Recognizer::Cohere(model) => vec![model],
            Recognizer::Tiny { vietnamese, english, detector } => {
                vec![vietnamese, english, detector]
            }
        };
        all.extend([self.detector, self.punctuation, self.vocabulary]);
        all
    }
}

/// Cohere Transcribe 2 Nano, Apache-2.0.
const NANO_Q8: Asset = Asset {
    repository: "handy-computer/cohere-transcribe-2.0-nano-gguf",
    revision: "e964315c3683c5c767418452ccce0819f455ac11",
    file: "cohere-transcribe-2.0-nano-Q8_0.gguf",
    size: 527_797_280,
    sha256: "2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89",
};
const NANO_Q4: Asset = Asset {
    file: "cohere-transcribe-2.0-nano-Q4_K_M.gguf",
    size: 334_728_224,
    sha256: "96685bb54510d43e6cd7c729d02931a232466721cc4de3cec5d5d4f3438bcf81",
    ..NANO_Q8
};

/// Cohere Transcribe 2, Apache-2.0.
const LARGE_Q4: Asset = Asset {
    repository: "handy-computer/cohere-transcribe-2.0-gguf",
    revision: "c5ee570b152bafdede71a08da15a10526d889209",
    file: "cohere-transcribe-2.0-Q4_K_M.gguf",
    size: 1_404_711_296,
    sha256: "27ce7f9d9a69bf00353e8d69a17a4a79f070fad993a3e836ab76514589da8890",
};

/// tinyASR for Vietnamese, by Telegram, Apache-2.0. Packed with gzip, as all its files.
const TINY_VI: Asset = Asset {
    repository: "TelegramMessenger/TinyASR",
    revision: "e536ec4abc61625b162a37275b9bdb6b23c1cc5d",
    file: "models/vi.tzf.gz",
    size: 36_794_068,
    sha256: "57435cb0ccc03aabd571b15fe550dcb5474f7abc75d4e7f541aaa7d5cf6d25fe",
};
/// The same for English, Russian and Ukrainian.
const TINY_EN: Asset = Asset {
    file: "models/en-ru-uk.tzf.gz",
    size: 33_400_935,
    sha256: "5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53",
    ..TINY_VI
};
/// Silero VAD in the format that tinyASR reads, MIT.
const TINY_SILERO: Asset = Asset {
    file: "models/silero_vad.onnx.gz",
    size: 1_936_861,
    sha256: "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13",
    ..TINY_VI
};

/// Silero VAD, MIT.
const SILERO: Asset = Asset {
    repository: "ggml-org/whisper-vad",
    revision: "9ffd54a1e1ee413ddf265af9913beaf518d1639b",
    file: "ggml-silero-v6.2.0.bin",
    size: 885_098,
    sha256: "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987",
};

/// CunCAPU 1.1.0, CC BY-SA 4.0. Version 1.2.0 leaves out more full stops, on purpose. Measure
/// it on speech before changing to it.
const CUN_CAPU: Asset = Asset {
    repository: "cun-research/CunCAPU",
    revision: "0e62cdfd3302f2f81720dc39d3cd70e6d32c3b57",
    file: "cun-capu-max.onnx",
    size: 28_272_193,
    sha256: "065c76ba75a0cf7a7ef3f267e93f3f278ecec6af7cfd4e7b77ae19733b92672f",
};
const CUN_CAPU_WORDS: Asset = Asset {
    file: "vocab.json",
    size: 240_455,
    sha256: "e9bc783a336ec9396e20891bd877b1a35d41db51d8434b20f946117e5660de7f",
    ..CUN_CAPU
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_well_formed() {
        for asset in Model::ALL.into_iter().flat_map(|m| Parts::of(m).all()).chain([NANO_Q8]) {
            let hex =
                |s: &str, length| s.len() == length && s.chars().all(|c| c.is_ascii_hexdigit());
            assert!(hex(asset.sha256, 64) && hex(asset.revision, 40), "{asset:?}");
            assert!(asset.url("https://x").starts_with("https://x/"));
            assert!(!asset.name().contains('/'));
        }
        assert_eq!(SILERO.name(), "2aa269b7-ggml-silero-v6.2.0.bin");
        assert_eq!(TINY_VI.name(), "57435cb0-vi.tzf.gz");
    }
}
