//! How natural the local voice sounds faster and slower. It speaks a few sentences with a low and a high voice at
//! the slowest, normal and fastest speeds, through the stretch the mouth uses, saves each clip and prints a table:
//!
//! ```sh
//! GUCCIBOT_MODELS=… GUCCIBOT_CLIPS=/tmp/clips cargo test -p guccibot speeds_with_the_real_voice -- --ignored --nocapture
//! ```
//!
//! Next to normal speed, each clip should last 1/speed as long, keep its pitch within 3 %, be no louder, and have
//! no more sudden jumps between samples, which is what clicks and broken waves sound like. The pitch is compared two
//! ways: the median over all voiced moments, and moment by moment against the same words at normal speed ("same").
//! Faster speech has fewer moments that clearly repeat themselves, so the first can move while the second doesn't.

use std::{
    env, fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use super::{speech, stretch::Stretch};

const TEXT: &str = "The quick brown fox jumps over the lazy dog. I checked the build, and every test passed this \
morning. Would you like me to start the next thread now?";

struct Clip {
    sound: Vec<f32>,
    /// How long the first part the voice made took to come out of the stretch.
    waited: Duration,
    stretching: Duration,
}

#[test]
#[ignore = "needs the real voice, which is a big download"]
fn speeds_with_the_real_voice() {
    let models = env::var_os("GUCCIBOT_MODELS").map_or_else(|| env::temp_dir().join("guccibot-models"), PathBuf::from);
    let clips = env::var_os("GUCCIBOT_CLIPS").map_or_else(|| env::temp_dir().join("guccibot-speed-clips"), PathBuf::from);
    fs::create_dir_all(&clips).unwrap();
    let voice = speech::load(&models, |_| ()).expect("the voice");
    let rate = voice.rate();
    println!("{rate} Hz. Clips in {}.", clips.display());
    println!(
        "{:<7} {:>5} {:>7} {:>6} {:>7} {:>6} {:>7} {:>7} {:>6} {:>8} {:>7} {:>6} {:>9} {:>6}",
        "voice",
        "speed",
        "seconds",
        "ratio",
        "f0 Hz",
        "f0 Δ%",
        "same Δ%",
        "same 3%",
        "peak",
        "clipped",
        "jumps",
        "Δ",
        "first ms",
        "RTF"
    );
    for name in ["Alfie", "Harper"] {
        // The voice says it differently each time, so every speed gets the same parts, the way they came.
        let mut parts = vec![];
        voice
            .speak(TEXT, name, &mut |part| {
                parts.push(part.to_vec());
                true
            })
            .unwrap();
        let first = parts.first().map_or(0, Vec::len) as f32 / rate as f32 * 1000.0;
        println!("{name}: {} parts from the voice, the first {first:.0} ms long.", parts.len());
        let normal = stretched(&parts, rate, 1.0);
        for speed in [0.7, 1.0, 1.5] {
            let clip = if speed == 1.0 { &normal } else { &stretched(&parts, rate, speed) };
            save(&clips.join(format!("{name}-{speed}.wav")), &clip.sound, rate);
            let seconds = clip.sound.len() as f32 / rate as f32;
            let (pitches, usual) = (pitches(&clip.sound, rate), pitches(&normal.sound, rate));
            let (f0, usual_f0) = (median(pitches.iter().flatten().copied()), median(usual.iter().flatten().copied()));
            // The same words at normal speed came `speed` times later.
            let same: Vec<f32> = pitches
                .iter()
                .enumerate()
                .filter_map(|(i, pitch)| Some(pitch.as_ref()? / usual.get((i as f32 * speed).round() as usize)?.as_ref()?))
                .collect();
            let close = same.iter().filter(|it| (*it - 1.0).abs() < 0.03).count() as f32 / same.len() as f32;
            let (jumps, usual_jumps) = (jumps(&clip.sound), jumps(&normal.sound));
            println!(
                "{name:<7} {speed:>5} {seconds:>7.2} {:>6.3} {f0:>7.1} {:>+6.1} {:>+7.1} {:>6.0}% {:>6.3} {:>8} {jumps:>7.3} {:>+5.1}% {:>9.1} {:>6.3}",
                normal.sound.len() as f32 / clip.sound.len() as f32,
                100.0 * (f0 / usual_f0 - 1.0),
                100.0 * (median(same.iter().copied()) - 1.0),
                100.0 * close,
                peak(&clip.sound),
                clip.sound.iter().filter(|it| it.abs() >= 0.999).count(),
                100.0 * (jumps / usual_jumps - 1.0),
                clip.waited.as_secs_f64() * 1000.0,
                clip.stretching.as_secs_f32() / seconds,
            );
        }
    }
}

/// Through the stretch as the mouth does it: part by part as they come, then the rest.
fn stretched(parts: &[Vec<f32>], rate: u32, speed: f32) -> Clip {
    let mut stretch = Stretch::new(speed, rate);
    let (mut sound, mut waited, mut stretching) = (vec![], None, Duration::ZERO);
    for part in parts {
        let start = Instant::now();
        let made = stretch.push(part);
        stretching += start.elapsed();
        // Until there's sound, it waits for more parts, which in the app take as long as the voice needs to make them.
        if !made.is_empty() {
            waited.get_or_insert(stretching);
        }
        sound.extend(made);
    }
    let waited = waited.unwrap_or(stretching);
    let start = Instant::now();
    sound.extend(stretch.finish());
    stretching += start.elapsed();
    Clip { sound, waited, stretching }
}

fn peak(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0, |peak, it| peak.max(it.abs()))
}

fn median(values: impl Iterator<Item = f32>) -> f32 {
    let mut values: Vec<f32> = values.collect();
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or_default()
}

/// The pitch of each moment, 40 ms long and 10 ms apart, when it's loud and clearly repeats itself.
fn pitches(sound: &[f32], rate: u32) -> Vec<Option<f32>> {
    let (size, hop) = (rate as usize / 25, rate as usize / 100);
    let (shortest, longest) = (rate as usize / 400, rate as usize / 60);
    let loud = peak(sound) * 0.05;
    let mut pitches = vec![];
    for start in (0..sound.len().saturating_sub(size + longest)).step_by(hop) {
        let frame = &sound[start..start + size + longest];
        if (frame[..size].iter().map(|it| it * it).sum::<f32>() / size as f32).sqrt() < loud {
            pitches.push(None);
            continue;
        }
        let likeness = |lag: usize| {
            let (mut together, mut a, mut b) = (0.0f32, 1e-9f32, 1e-9f32);
            for n in 0..size {
                let (x, y) = (frame[n], frame[n + lag]);
                (together, a, b) = (together + x * y, a + x * x, b + y * y);
            }
            together / (a * b).sqrt()
        };
        let scores: Vec<f32> = (shortest..=longest).map(likeness).collect();
        let top = scores.iter().copied().fold(f32::MIN, f32::max);
        if top < 0.8 {
            pitches.push(None);
            continue;
        }
        // The shortest lag that is nearly as good, so twice the period doesn't win.
        let found =
            (1..scores.len() - 1).find(|&i| scores[i] > 0.9 * top && scores[i] >= scores[i - 1] && scores[i] >= scores[i + 1]);
        pitches.push(found.map(|i| {
            let (left, middle, right) = (scores[i - 1], scores[i], scores[i + 1]);
            let shift = 0.5 * (left - right) / (left - 2.0 * middle + right);
            rate as f32 / ((shortest + i) as f32 + shift)
        }));
    }
    pitches
}

/// The biggest jumps from one sample to the next, against how loud it is: the 99.9th percentile over the RMS.
fn jumps(sound: &[f32]) -> f32 {
    let mut steps: Vec<f32> = sound.windows(2).map(|it| (it[1] - it[0]).abs()).collect();
    steps.sort_by(f32::total_cmp);
    let rms = (sound.iter().map(|it| it * it).sum::<f32>() / sound.len() as f32).sqrt();
    steps[steps.len() * 999 / 1000] / rms
}

/// 16-bit mono WAV.
fn save(file: &Path, sound: &[f32], rate: u32) {
    let data: Vec<u8> = sound.iter().flat_map(|it| ((it.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
    let mut wav = Vec::with_capacity(44 + data.len());
    wav.extend(b"RIFF");
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 2).to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    fs::write(file, wav).unwrap();
}
