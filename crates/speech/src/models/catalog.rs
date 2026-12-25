//! Every file that can be downloaded, with its exact content.

use mooncapture_core::settings::Model;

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
        format!("{}-{}", &self.sha256[..8], self.file)
    }
}

/// The files that one model needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Parts {
    pub(super) recognizer: Asset,
    pub(super) detector: Asset,
    pub(super) punctuation: Asset,
    pub(super) vocabulary: Asset,
}

impl Parts {
    pub(super) fn of(model: Model) -> Self {
        let recognizer = match model {
            // The larger file is faster with Metal, the smaller one on a processor.
            Model::Compact if cfg!(target_os = "macos") => NANO_Q8,
            Model::Compact => NANO_Q4,
            Model::Accurate => LARGE_Q4,
        };
        Self { recognizer, detector: SILERO, punctuation: CUN_CAPU, vocabulary: CUN_CAPU_WORDS }
    }

    pub(super) fn all(self) -> [Asset; 4] {
        [self.recognizer, self.detector, self.punctuation, self.vocabulary]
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
    }
}
