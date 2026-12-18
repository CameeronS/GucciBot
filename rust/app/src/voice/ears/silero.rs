//! Silero's voice detection, written out because sherpa-onnx keeps its chances to itself and `TurnDetector` needs
//! them. It has the same weights as FluidAudio's on the Mac, and makes one chance out of eight the same way, so
//! what was tuned there is right here too.

use std::{fs, path::Path, sync::Arc};

use crate::voice::Sense;

/// What it looks at each time, after a little of what came before.
const WINDOW: usize = 512;
const CONTEXT: usize = 64;
const MEMORY: usize = 128;

/// Multiplies what comes in with its weights, which are sorted by what they belong to in the input: with that
/// the compiler can use the processor's wide instructions, also when it's told to keep the program small.
struct Layer {
    weights: Vec<f32>,
    bias: Vec<f32>,
}

pub struct Silero {
    spectrum: Layer,
    /// Each with how many numbers it takes per frame, and how many frames it moves on.
    encoder: [(Layer, usize, usize); 4],
    from_sound: Layer,
    from_memory: Layer,
    decide: Layer,
}

impl Silero {
    pub fn load(file: &Path) -> Option<Self> {
        let file = fs::read(file).ok()?;
        // Where it takes several frames, the file has those of each number together, and the input each frame.
        let layer = |weight: &str, bias: Vec<f32>, width: usize, frames: usize| {
            let (weights, all) = (numbers(&file, weight)?, width * frames);
            let of = |at: usize| weights.iter().skip(at % width * frames + at / width).step_by(all);
            Some(Layer { weights: (0..all).flat_map(of).copied().collect(), bias })
        };
        let encoder = |number: usize, width: usize, step: usize| {
            let name = |what| format!("model.encoder.{number}.reparam_conv.{what}");
            Some((layer(&name("weight"), numbers(&file, &name("bias"))?, width, 3)?, width, step))
        };
        let decoder = |weight: &str, bias: &str| {
            let name = |what| format!("model.decoder.{what}");
            layer(&name(weight), numbers(&file, &name(bias))?, MEMORY, 1)
        };
        Some(Self {
            spectrum: layer("model.stft.forward_basis_buffer", vec![0.0; 258], 256, 1)?,
            encoder: [encoder(0, 129, 1)?, encoder(1, 128, 2)?, encoder(2, 64, 2)?, encoder(3, 64, 1)?],
            from_sound: decoder("rnn.weight_ih", "rnn.bias_ih")?,
            from_memory: decoder("rnn.weight_hh", "rnn.bias_hh")?,
            decide: decoder("decoder.2.weight", "decoder.2.bias")?,
        })
    }
}

/// The numbers of one tensor. An ONNX file has them right after the tensor's name: the letter J, how many bytes
/// there are, with seven bits of that in each byte, and then the numbers.
fn numbers(file: &[u8], name: &str) -> Option<Vec<f32>> {
    let name = [name.as_bytes(), b"J"].concat();
    let mut at = file.windows(name.len()).position(|it| it == name)? + name.len();
    let mut length = 0;
    for shift in (0..).step_by(7) {
        let byte = *file.get(at)?;
        at += 1;
        length |= (byte as usize & 127) << shift;
        if byte < 128 {
            break;
        }
    }
    let numbers = file.get(at..at + length)?.as_chunks().0;
    Some(numbers.iter().map(|it| f32::from_le_bytes(*it)).collect())
}

impl Layer {
    fn apply(&self, input: &[f32]) -> Vec<f32> {
        let mut sums = self.bias.clone();
        for (it, weights) in input.iter().zip(self.weights.chunks_exact(sums.len())) {
            sums.iter_mut().zip(weights).for_each(|(sum, weight)| *sum += it * weight);
        }
        sums
    }
}

fn sigmoid(it: f32) -> f32 {
    1.0 / (1.0 + (-it).exp())
}

/// One stream of sound.
pub struct Stream {
    silero: Arc<Silero>,
    context: [f32; CONTEXT],
    hidden: Vec<f32>,
    cell: Vec<f32>,
}

impl Stream {
    pub fn new(silero: Arc<Silero>) -> Self {
        Self { silero, context: [0.0; CONTEXT], hidden: vec![0.0; MEMORY], cell: vec![0.0; MEMORY] }
    }

    fn look(&mut self, window: &[f32; WINDOW]) -> f32 {
        let silero = &self.silero;
        let mut sound = [&self.context, &window[..]].concat();
        self.context.copy_from_slice(&window[WINDOW - CONTEXT..]);
        // Mirrored at the end, so the last frame is whole.
        sound.extend_from_within(sound.len() - 1 - CONTEXT..sound.len() - 1);
        sound[CONTEXT + WINDOW..].reverse();

        let mut frames = vec![];
        for frame in sound.windows(256).step_by(128) {
            let waves = silero.spectrum.apply(frame);
            let (real, imaginary) = waves.split_at(129);
            frames.extend(real.iter().zip(imaginary).map(|(a, b)| a.hypot(*b)));
        }
        for (layer, width, step) in &silero.encoder {
            let padded = [&vec![0.0; *width], &frames[..], &vec![0.0; *width]].concat();
            let each = padded.windows(width * 3).step_by(width * step);
            frames = each.flat_map(|three| layer.apply(three)).map(|it| it.max(0.0)).collect();
        }
        let (sound, memory) = (silero.from_sound.apply(&frames), silero.from_memory.apply(&self.hidden));
        for at in 0..MEMORY {
            let [take, keep, new, show] = [0, 1, 2, 3].map(|gate| sound[gate * MEMORY + at] + memory[gate * MEMORY + at]);
            self.cell[at] = sigmoid(keep) * self.cell[at] + sigmoid(take) * new.tanh();
            self.hidden[at] = sigmoid(show) * self.cell[at].tanh();
        }
        let shown: Vec<f32> = self.hidden.iter().map(|it| it.max(0.0)).collect();
        sigmoid(silero.decide.apply(&shown)[0])
    }
}

impl Sense for Stream {
    /// How surely there's a voice in any of the windows.
    fn voice(&mut self, block: &[f32]) -> Option<f32> {
        Some(1.0 - block.as_chunks::<WINDOW>().0.iter().map(|window| 1.0 - self.look(window)).product::<f32>())
    }
}
