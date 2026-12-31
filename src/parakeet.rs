//! Parakeet, a Japanese-only speech model by NVIDIA, tuned for conversation by
//! DeNA (CC BY 4.0). It makes about a third of Whisper small's mistakes on read
//! speech, half on television, and runs several times faster on a processor.
use crate::mel::{Mel, BANDS};
use anyhow::{ensure, Context, Result};
use ort::{session::Session, value::Tensor};
use std::path::Path;

pub(crate) struct Parakeet {
    session: Session,
    mel: Mel,
    pieces: Vec<String>,
}

impl Parakeet {
    /// `None` when the model is not installed.
    pub(crate) fn open(dir: &Path, threads: usize) -> Option<Result<Self>> {
        let folder = dir.join("parakeet");
        let model = folder.join("model.int8.onnx");
        let runtime = ["", "../translator"]
            .iter()
            .map(|d| dir.join(d).join("onnxruntime-1.20.1.dll"))
            .find(|p| p.is_file())?;
        model.is_file().then(|| {
            ort::init_from(runtime.to_string_lossy()).with_telemetry(false).commit()?;
            let session = Session::builder()?
                .with_intra_threads(threads)?
                // Waiting threads must sleep, not spin: a game may need the processor.
                .with_config_entry("session.intra_op.allow_spinning", "0")?
                .commit_from_file(&model)?;
            let pieces = pieces(&std::fs::read_to_string(folder.join("tokens.txt"))?)?;
            Ok(Self { session, mel: Mel::new(), pieces })
        })
    }

    pub(crate) fn decode(&self, samples: &[f32]) -> Result<String> {
        let (features, frames) = self.mel.features(samples);
        let audio = Tensor::from_array(([1, BANDS, frames], features))?;
        let length = Tensor::from_array(([1], vec![frames as i64]))?;
        let out = self.session.run(ort::inputs![audio, length]?)?;
        let (shape, scores) = out[0].try_extract_raw_tensor::<f32>()?;
        let width = *shape.last().context("No scores")? as usize;
        ensure!(width == self.pieces.len(), "Speech model and word list don't match");
        Ok(join(&self.pieces, scores.chunks_exact(width)))
    }
}

fn pieces(list: &str) -> Result<Vec<String>> {
    let pieces: Vec<String> = list
        .lines()
        .enumerate()
        .map(|(i, line)| {
            let (piece, id) = line.rsplit_once(' ').context("Bad word list")?;
            ensure!(id.parse() == Ok(i), "Word list is out of order");
            Ok(piece.to_owned())
        })
        .collect::<Result<_>>()?;
    ensure!(pieces.last().is_some_and(|p| p == "<blk>"), "Word list has no blank");
    Ok(pieces)
}

/// Take the best piece for each step, then drop repeats and blanks.
fn join<'a>(pieces: &[String], steps: impl Iterator<Item = &'a [f32]>) -> String {
    let (mut text, mut last) = (String::new(), usize::MAX);
    for scores in steps {
        let best = (0..scores.len()).max_by(|&a, &b| scores[a].total_cmp(&scores[b])).unwrap_or(0);
        if best != last && best + 1 != pieces.len() && pieces[best] != "<unk>" {
            text += &pieces[best];
        }
        last = best;
    }
    text.replace('▁', " ").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeats_and_blanks_are_dropped() {
        let list = pieces("<unk> 0\n▁ 1\nは 2\nい 3\n<blk> 4\n").unwrap();
        let step = |i: usize| (0..5).map(|k| (k == i) as i32 as f32).collect::<Vec<_>>();
        let steps: Vec<_> = [1, 2, 2, 4, 2, 0, 3, 3, 4].map(step).into();
        assert_eq!(join(&list, steps.iter().map(Vec::as_slice)), "ははい");
        assert!(pieces("a 1\n<blk> 0").is_err());
        assert!(pieces("a 0\nb 1").is_err());
    }
}
