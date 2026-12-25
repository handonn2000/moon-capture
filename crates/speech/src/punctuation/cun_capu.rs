//! CunCAPU, a small network that reads the text and predicts punctuation for Vietnamese.
//! <https://huggingface.co/cun-research/CunCAPU>, CC BY-SA 4.0.

use std::{collections::HashMap, fs, path::Path, sync::Arc};

use blake2::{Blake2b, Digest, digest::consts::U8};
use serde::Deserialize;
use tract_onnx::prelude::tract_ndarray::{Array2, Array3};
use tract_onnx::prelude::*;

use super::Punctuation;
use crate::engine::EngineError;

/// Words that the network reads at once.
const WINDOW: usize = 512;
/// Words on each side that are read for context only.
const SIDE: usize = 128;
/// Letters of a word that the network looks at.
const LETTERS: usize = 16;

/// The words and letters that the network knows, from `vocab.json`.
#[derive(Deserialize)]
struct Vocabulary {
    #[serde(rename = "syll")]
    syllables: HashMap<String, i64>,
    #[serde(rename = "chars")]
    letters: HashMap<String, i64>,
    /// Unknown words share this many numbers after the known ones.
    hash_buckets: u64,
}

/// The network and its vocabulary.
pub struct CunCapu {
    model: Arc<TypedRunnableModel>,
    inputs: Vec<String>,
    vocabulary: Vocabulary,
    last: i64,
}

/// What the network reads for one window.
struct Input {
    words: Array2<i64>,
    letters: Array3<i64>,
    letter_mask: Array3<f32>,
    shapes: Array3<f32>,
    mask: Array3<f32>,
}

impl CunCapu {
    /// Loads `cun-capu-max.onnx` and its `vocab.json`.
    ///
    /// # Errors
    ///
    /// Fails if a file is missing or not what we expect.
    pub fn load(model: &Path, vocabulary: &Path) -> Result<Self, EngineError> {
        let text = fs::read(vocabulary).map_err(EngineError::new)?;
        let vocabulary: Vocabulary = serde_json::from_slice(&text).map_err(EngineError::new)?;
        let last = vocabulary.syllables.values().copied().max().unwrap_or(0);
        let (model, inputs) = network(model).map_err(|e| EngineError::new(format!("{e:#}")))?;
        Ok(Self { model, inputs, vocabulary, last })
    }

    fn input(&self, words: &[String]) -> Input {
        let mut input = Input {
            words: Array2::zeros((1, WINDOW)),
            letters: Array3::zeros((1, WINDOW, LETTERS)),
            letter_mask: Array3::zeros((1, WINDOW, LETTERS)),
            shapes: Array3::zeros((1, WINDOW, 4)),
            mask: Array3::zeros((1, WINDOW, 1)),
        };
        for (i, word) in words.iter().enumerate() {
            let lower = word.to_lowercase();
            input.words[[0, i]] = self.number(&lower);
            for (k, letter) in lower.chars().take(LETTERS).enumerate() {
                let known = self.vocabulary.letters.get(letter.encode_utf8(&mut [0; 4]) as &str);
                input.letters[[0, i, k]] = known.copied().unwrap_or(0);
                input.letter_mask[[0, i, k]] = 1.0;
            }
            for (k, on) in shape(word).into_iter().enumerate() {
                input.shapes[[0, i, k]] = f32::from(u8::from(on));
            }
            input.mask[[0, i, 0]] = 1.0;
        }
        input
    }

    /// Known words have a number, others get one from their hash.
    fn number(&self, word: &str) -> i64 {
        self.vocabulary.syllables.get(word).copied().unwrap_or_else(|| {
            let hash: [u8; 8] = Blake2b::<U8>::digest(word.as_bytes()).into();
            let bucket = u64::from_le_bytes(hash) % self.vocabulary.hash_buckets.max(1);
            self.last + 1 + i64::try_from(bucket).unwrap_or(0)
        })
    }

    /// Scores for up to [`WINDOW`] words.
    fn window(&self, words: &[String]) -> TractResult<Vec<[f32; 6]>> {
        let input = self.input(words);
        let tensors = self.inputs.iter().map(|name| -> TValue {
            match name.as_str() {
                "syll_ids" => input.words.clone().into_tensor().into(),
                "char_ids" => input.letters.clone().into_tensor().into(),
                "char_mask" => input.letter_mask.clone().into_tensor().into(),
                "feats" => input.shapes.clone().into_tensor().into(),
                _ => input.mask.clone().into_tensor().into(),
            }
        });
        let outputs = self.model.run(tensors.collect())?;
        let marks = outputs.iter().find(|t| t.shape().last() == Some(&6));
        let marks = marks.ok_or_else(|| TractError::msg("no output for punctuation"))?;
        let marks = marks.to_plain_array_view::<f32>()?;
        Ok((0..words.len()).map(|i| std::array::from_fn(|k| marks[[0, i, k]])).collect())
    }
}

impl Punctuation for CunCapu {
    fn scores(&self, words: &[String]) -> Result<Vec<[f32; 6]>, EngineError> {
        let mut scores = Vec::with_capacity(words.len());
        let mut from = 0;
        while scores.len() < words.len() {
            let to = (from + WINDOW).min(words.len());
            let window = self.window(&words[from..to]);
            let window = window.map_err(|e| EngineError::new(format!("{e:#}")))?;
            // The last words have no context on their right, so the next window repeats them.
            let end = if to == words.len() { to } else { to - SIDE };
            scores.extend_from_slice(&window[scores.len() - from..end - from]);
            from += WINDOW - 2 * SIDE;
        }
        Ok(scores)
    }
}

/// Digits, signs, a capital at the start, only capitals.
fn shape(word: &str) -> [bool; 4] {
    let upper = word.chars().any(char::is_uppercase);
    let lower = word.chars().any(char::is_lowercase);
    let first = word.chars().next().is_some_and(char::is_uppercase);
    let title = first && !word.chars().skip(1).any(char::is_uppercase);
    let digit = word.chars().any(char::is_numeric);
    let sign = word.chars().any(|c| !c.is_alphanumeric());
    [digit, sign, title, upper && !lower]
}

fn network(path: &Path) -> TractResult<(Arc<TypedRunnableModel>, Vec<String>)> {
    let mut model = tract_onnx::onnx().model_for_path(path)?;
    let inputs: Vec<String> =
        model.input_outlets()?.iter().map(|o| model.node(o.node).name.clone()).collect();
    for (i, name) in inputs.iter().enumerate() {
        let fact: InferenceFact = match name.as_str() {
            "syll_ids" => i64::fact([1, WINDOW]).into(),
            "char_ids" => i64::fact([1, WINDOW, LETTERS]).into(),
            "char_mask" => f32::fact([1, WINDOW, LETTERS]).into(),
            "feats" => f32::fact([1, WINDOW, 4]).into(),
            _ => f32::fact([1, WINDOW, 1]).into(),
        };
        model = model.with_input_fact(i, fact)?;
    }
    Ok((model.into_optimized()?.into_runnable()?, inputs))
}
