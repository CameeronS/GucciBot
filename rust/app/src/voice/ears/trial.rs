//! Tries the real models, with sound that's only in memory. Needs a folder for the models, and downloads what
//! isn't there yet:
//! `GUCCIBOT_MODELS=/some/folder cargo test --release -p guccibot trial -- --ignored --nocapture --test-threads 1`
//! On a Mac, `--features sherpa` also tries the ears for Windows.

use std::{
    f32::consts::TAU,
    path::PathBuf,
    time::{Duration, Instant},
};

use super::*;
use crate::voice::{ENOUGH_VOICE, Sense, TurnDetector, Voice, speech, words};

type NewSense = Box<dyn Fn() -> Box<dyn Sense>>;

const SENTENCES: [&str; 5] = [
    "Yes.",
    "Tell the login thread to add tests.",
    "What is everyone working on right now?",
    "No, please don't do that.",
    "The dashboard is finished, and all of the tests have passed, so you can have a look whenever you want.",
];

fn folder() -> PathBuf {
    std::env::var_os("GUCCIBOT_MODELS").expect("GUCCIBOT_MODELS, a folder for the models").into()
}

fn all_ears() -> Vec<(&'static str, Arc<dyn Ears>)> {
    println!("before the ears, {}", memory());
    let start = Instant::now();
    let ears = load(&folder(), |_| {}).unwrap();
    println!("ears loaded in {:.1?}, {}", start.elapsed(), memory());
    vec![
        ("ears", ears),
        #[cfg(all(target_os = "macos", feature = "sherpa"))]
        ("ears for Windows", {
            let start = Instant::now();
            let parakeet = models::unpacked(&folder(), &models::parakeet(), &|_| {}).unwrap();
            let ears = sherpa::Sherpa::load(&parakeet, &models::silero(&folder()).unwrap()).unwrap();
            ears.transcribe(&[0.0; RATE]).unwrap();
            println!("ears for Windows loaded in {:.1?}, {}", start.elapsed(), memory());
            Arc::new(ears)
        }),
    ]
}

fn speech(voice: &Arc<dyn Voice>, text: &str, name: &str) -> Vec<f32> {
    let mut sound = vec![];
    let keep = &mut |part: &[f32]| {
        sound.extend(part);
        true
    };
    voice.speak(text, name, keep).unwrap();
    // Between the two nearest samples is close enough for speech.
    let step = voice.rate() as f32 / RATE as f32;
    let at = |at: f32| sound[at as usize] * (1.0 - at.fract()) + sound.get(at as usize + 1).unwrap_or(&0.0) * at.fract();
    (0..(sound.len() as f32 / step) as usize).map(|it| at(it as f32 * step)).collect()
}

#[cfg(not(windows))]
fn memory() -> String {
    let said = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output();
    let size = said.ok().and_then(|it| String::from_utf8_lossy(&it.stdout).trim().parse::<usize>().ok());
    size.map_or(String::new(), |it| format!("{} MB in memory by now", it / 1024))
}

#[cfg(windows)]
fn memory() -> String {
    let ask = format!("$it = Get-Process -Id {}; \"$($it.WorkingSet64) $($it.PeakWorkingSet64)\"", std::process::id());
    let said = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &ask]).output();
    let said = said.map(|it| String::from_utf8_lossy(&it.stdout).into_owned()).unwrap_or_default();
    let sizes: Vec<u64> = said.split_whitespace().filter_map(|it| it.parse().ok()).collect();
    match sizes[..] {
        [now, most] => format!("{} MB in memory by now, at most {} MB", now >> 20, most >> 20),
        _ => String::new(),
    }
}

/// How long the first sound takes, and all of it.
fn time(voice: &Arc<dyn Voice>, text: &str) -> (Duration, Duration) {
    let (start, mut first) = (Instant::now(), None);
    let listen = &mut |_: &[f32]| {
        first.get_or_insert(start.elapsed());
        true
    };
    voice.speak(text, "Harper", listen).unwrap();
    (first.unwrap(), start.elapsed())
}

#[test]
#[ignore]
fn hears_what_the_voice_says() {
    let start = Instant::now();
    let voice = speech::load(&folder(), |_| {}).unwrap();
    println!("voice loaded in {:.1?}, {}", start.elapsed(), memory());
    assert!(voice.names().iter().eq(guccibot_core::voices::all().collect::<std::collections::BTreeSet<_>>()));
    let all = all_ears();
    let plain = |text: &str| text.to_lowercase().replace(|it: char| !it.is_alphanumeric() && it != ' ', "");
    for text in SENTENCES {
        let mut times: Vec<_> = (0..9).map(|_| time(&voice, text)).collect();
        times.sort();
        println!("\n{text}\n  first sound after {:.1?}, all after {:.1?}", times[4].0, times[4].1);
        let sound = speech(&voice, text, "Harper");
        for (name, ears) in &all {
            let start = Instant::now();
            let heard = words(ears, &sound).unwrap();
            println!("  {name}: {heard} ({:.1} s in {:.1?})", sound.len() as f32 / RATE as f32, start.elapsed());
            assert_eq!(plain(&heard), plain(text), "{name}");
        }
    }
}

#[test]
#[ignore]
fn hears_minutes_at_once() {
    let voice = speech::load(&folder(), |_| {}).unwrap();
    let sound = SENTENCES.map(|text| speech(&voice, text, "Harper")).concat().repeat(20);
    for (name, ears) in all_ears() {
        let start = Instant::now();
        let count = words(&ears, &sound).unwrap().split_whitespace().count();
        println!("{name}: {count} words in {} s, after {:.1?}, {}", sound.len() / RATE, start.elapsed(), memory());
        assert!(count.abs_diff(SENTENCES.join(" ").split(' ').count() * 20) < 20, "{name}");
    }
}

/// Starts as someone who updates GucciBot does, with the Parakeet that Windows had before and not the new one. They
/// hear with the old one at once and all through the download, then with the new one, and the old one is gone.
#[cfg(windows)]
#[test]
#[ignore]
fn moves_to_the_new_parakeet() {
    let (models, old) = (folder(), folder().join(models::OLD_PARAKEET));
    assert!(old.exists() && !models::is_ready(&models, &models::parakeet()), "GUCCIBOT_MODELS needs only the old Parakeet");
    let voice = speech::load(&models, |_| {}).unwrap();
    let sound = speech(&voice, SENTENCES[1], "Harper");
    println!("before the ears, {}", memory());
    let start = Instant::now();
    let ears = load(&models, |_| panic!("nobody waits for the new Parakeet")).unwrap();
    println!("ears loaded in {:.1?}, {}", start.elapsed(), memory());
    let hear = || {
        let at = Instant::now();
        let heard = words(&ears, &sound).unwrap();
        println!("  at {:4} s: {heard} (in {:.1?}), {}", start.elapsed().as_secs(), at.elapsed(), memory());
        heard
    };
    while old.exists() {
        assert!(!hear().is_empty());
        assert!(start.elapsed() < Duration::from_secs(30 * 60), "still on the old Parakeet");
        std::thread::sleep(Duration::from_secs(5));
    }
    println!("moved over after {:.1?}", start.elapsed());
    assert!(models::is_ready(&models, &models::parakeet()));
    for _ in 0..3 {
        assert_eq!(hear(), "Tell the login thread to add tests.");
    }
}

#[test]
#[ignore]
fn knows_voices_from_other_sounds() {
    let voice = speech::load(&folder(), |_| {}).unwrap();
    let mut senses: Vec<(&str, NewSense)> = vec![];
    let ears = load(&folder(), |_| {}).unwrap();
    senses.push(("ears", Box::new(move || ears.sense())));
    if cfg!(target_os = "macos") {
        let silero = Arc::new(silero::Silero::load(&models::silero(&folder()).unwrap()).unwrap());
        senses.push(("silero", Box::new(move || Box::new(silero::Stream::new(silero.clone())))));
    }
    let mut sounds: Vec<(String, bool, Vec<f32>)> = vec![];
    for name in ["Harper", "Easton", "Pippa", "Hugh", "Grub the Ogre"] {
        for text in ["No.", "Yes.", "Stop!", SENTENCES[1]] {
            let sound = speech(&voice, text, name);
            let soft = sound.iter().zip(noise()).map(|(it, noise)| it * 0.1 + noise * 0.001).collect();
            sounds.push((format!("{name}: {text}"), true, sound));
            sounds.push((format!("{name}, softly: {text}"), true, soft));
        }
    }
    sounds.extend(other_sounds().into_iter().map(|(name, sound)| (name.into(), false, sound)));
    for (name, is_voice, sound) in &sounds {
        let scores: Vec<f32> = senses.iter().map(|(_, sense)| score(sense(), sound)).collect();
        println!("{name:60} {}", scores.iter().map(|it| format!("{it:7.3}")).collect::<String>());
        for ((sense, _), score) in senses.iter().zip(scores) {
            assert_eq!(score >= ENOUGH_VOICE, *is_voice, "{sense}: {name}");
        }
    }
    let sound: Vec<f32> = sounds.into_iter().flat_map(|(.., sound)| sound).collect();
    let chances = |sense: &dyn Fn() -> Box<dyn Sense>| -> Vec<f32> {
        let (mut sense, start) = (sense(), Instant::now());
        let chances: Vec<f32> = sound.as_chunks::<BLOCK>().0.iter().map(|block| sense.voice(block).unwrap()).collect();
        println!("{:.2?} a block", start.elapsed() / chances.len() as u32);
        chances
    };
    let all: Vec<_> = senses.iter().map(|(_, sense)| chances(sense)).collect();
    let apart = all[0].iter().zip(all.last().unwrap()).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    println!("{} blocks in a row, at most {apart:.3} apart", all[0].len());
}

/// What `words` compares with `ENOUGH_VOICE`, over all of the sound.
fn score(sense: Box<dyn Sense>, sound: &[f32]) -> f32 {
    let mut turns = TurnDetector::new(sense);
    turns.push(sound);
    turns.push(&[0.0; BLOCK]);
    while turns.next().is_some() {}
    turns.voice
}

/// The same noise every time, from -1 to 1.
fn noise() -> impl Iterator<Item = f32> {
    let next = |seed: &u32| Some(seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223));
    std::iter::successors(Some(1u32), next).map(|it| it as f32 / u32::MAX as f32 * 2.0 - 1.0)
}

fn other_sounds() -> Vec<(&'static str, Vec<f32>)> {
    let seconds = |count: f32| 0..(count * RATE as f32) as usize;
    let time = |at: usize| at as f32 / RATE as f32;
    // Starts over every so many seconds, and dies down at this rate.
    let bursts = |at: usize, every: f32, fade: f32| (-(time(at) % every) * fade).exp();
    let with = |length: f32, sound: &dyn Fn(usize, f32) -> f32| {
        seconds(length).zip(noise()).map(|(at, noise)| sound(at, noise)).collect()
    };
    // Air through a throat: noise that rings at two pitches.
    let mut cough: Vec<f32> = with(0.5, &|at, noise| noise * bursts(at, 0.5, 14.0));
    for (pitch, width) in [(600.0, 0.97), (1_600.0, 0.96)] {
        let turn = 2.0 * width * (TAU * pitch / RATE as f32).cos();
        let (mut last, mut before) = (0.0, 0.0);
        for it in &mut cough {
            (last, before) = (*it + turn * last - width * width * before, last);
            *it = last * 0.12;
        }
    }
    vec![
        ("nothing", with(3.0, &|_, _| 0.0)),
        ("a quiet room", with(3.0, &|_, noise| noise * 0.001)),
        ("a loud room", with(3.0, &|_, noise| noise * 0.02)),
        ("a hum", with(3.0, &|at, noise| (TAU * 100.0 * time(at)).sin() * 0.05 + noise * 0.002)),
        ("clicks", with(2.0, &|at, noise| noise * bursts(at, 0.5, 900.0))),
        ("typing", with(3.0, &|at, noise| noise * bursts(at, 0.13, 250.0) * 0.4)),
        ("a thump", with(1.0, &|at, _| (TAU * 70.0 * time(at)).sin() * bursts(at, 1.0, 12.0) * 0.8)),
        ("a cough", cough),
    ]
}
