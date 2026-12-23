//! Speaks sentences in order, starting each one while it's still being made.

use std::{
    cell::{Cell, RefCell},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex, Weak,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::Duration,
};

use guccibot_core::{speed::Speed, voices};
use tokio::time::sleep;

use super::Spoken;
use crate::{
    elevenlabs::{Credentials, ElevenLabs},
    voice::{
        Line, Voice,
        elevenlabs::{Stream, native},
        stretch::Stretch,
    },
};

pub struct Mouth {
    line: Arc<dyn Line>,
    elevenlabs: Option<Arc<ElevenLabs>>,
    names: Vec<String>,
    queue: Sender<Sentence>,
    progress: Arc<Mutex<Progress>>,
    voice: RefCell<String>,
    speed: Cell<Speed>,
    said: RefCell<Said>,
}

struct Sentence {
    number: usize,
    text: String,
    /// The voice from when it was queued, so another one only changes what comes after.
    /// Omitted for an ElevenLabs sample so it never previews the wrong voice.
    voice: Option<String>,
    /// Like the voice, from when it was queued.
    speed: Speed,
    /// Queuing speech must neither keep a discarded key alive nor authorize a later key to speak it.
    remote: Option<Weak<Credentials>>,
}

#[derive(Default)]
struct Progress {
    /// The sentences before this one have all their sound.
    made: usize,
    /// The sentences before this one may no longer make a sound.
    stopped: usize,
}

/// All the sentences there ever were, by number.
#[derive(Default)]
pub struct Said {
    sentences: Vec<String>,
    reply_start: usize,
}

impl Said {
    pub fn count(&self) -> usize {
        self.sentences.len()
    }

    pub fn add(&mut self, sentence: &str) {
        self.sentences.push(sentence.into());
    }

    pub fn start_reply(&mut self) {
        self.reply_start = self.count();
    }

    /// Those of the reply, when so many of all of them were heard.
    pub fn heard(&self, count: usize) -> String {
        self.sentences.get(self.reply_start..count.min(self.count())).map(|heard| heard.join(" ")).unwrap_or_default()
    }
}

impl Mouth {
    pub fn new(maker: Arc<dyn Voice>, line: Arc<dyn Line>, voice: &str, stream: Option<Stream>) -> Self {
        let elevenlabs = stream.as_ref().map(|stream| stream.settings.clone());
        let (queue, sentences) = channel();
        let progress = Arc::<Mutex<Progress>>::default();
        let (names, to_line, to_progress) = (maker.names(), line.clone(), progress.clone());
        thread::Builder::new()
            .name("mouth".into())
            .spawn(move || speak(sentences, &*maker, &*to_line, &to_progress, stream))
            .expect("a thread for the voice");
        let (voice, speed) = (RefCell::new(voice.into()), Cell::default());
        Self { line, elevenlabs, names, queue, progress, voice, speed, said: RefCell::default() }
    }

    /// For what's said from now on.
    pub fn set_voice(&self, name: &str) {
        if self.names.iter().any(|known| known == name) {
            self.voice.replace(name.into());
        }
    }

    /// The voice that sounds most like this one, among those it has.
    pub fn nearest(&self, name: &str) -> Option<&str> {
        voices::nearest(name, &self.names)
    }

    /// For what's said from now on, samples included.
    pub fn set_speed(&self, speed: Speed) {
        self.speed.set(speed);
    }

    pub fn say(&self, text: &str) {
        self.enqueue(text, Some(self.voice.borrow().clone()), self.remote());
    }

    /// Don't send private text to a speech provider or include it in a later interruption.
    pub fn say_private(&self, text: &str) {
        self.enqueue(text, Some(self.voice.borrow().clone()), None);
        self.said.borrow_mut().sentences.last_mut().unwrap().clear();
    }

    pub fn preview_local(&self, name: &str) {
        self.enqueue(&format!("Hi, I'm {name}."), Some(self.nearest(name).unwrap_or(name).into()), None);
    }

    /// Counts it like the others, but never says it.
    pub fn skip(&self, text: &str) {
        let said = &mut *self.said.borrow_mut();
        said.add(text);
        self.progress.lock().unwrap().stopped = said.count();
    }

    pub fn has_elevenlabs(&self) -> bool {
        self.remote().is_some()
    }

    pub fn preview_elevenlabs(&self) -> bool {
        let Some(remote) = self.remote() else { return false };
        self.enqueue("Hi there! I'm ready when you are.", None, Some(remote));
        true
    }

    fn remote(&self) -> Option<Weak<Credentials>> {
        self.elevenlabs.as_ref()?.active().map(|it| Arc::downgrade(&it))
    }

    fn enqueue(&self, text: &str, voice: Option<String>, remote: Option<Weak<Credentials>>) {
        let said = &mut *self.said.borrow_mut();
        let sentence = Sentence { number: said.count(), text: text.into(), voice, speed: self.speed.get(), remote };
        _ = self.queue.send(sentence);
        said.add(text);
    }

    /// Waits until everything queued has actually been heard.
    pub async fn finish(&self) {
        while self.is_making() || self.is_talking() {
            sleep(Duration::from_millis(50)).await;
        }
    }

    fn is_making(&self) -> bool {
        self.made() < self.count()
    }

    fn made(&self) -> usize {
        let progress = self.progress.lock().unwrap();
        progress.made.max(progress.stopped)
    }

    pub fn count(&self) -> usize {
        self.said.borrow().count()
    }

    /// How far it is with the sentences from this one on.
    pub fn since(&self, start: usize) -> Spoken {
        let so_far = |count: usize| count.saturating_sub(start);
        // In this order, as a sentence begins to play before it's made.
        let made = so_far(self.made());
        Spoken { got: so_far(self.count()), made, heard: so_far(self.reached()), is_talking: self.is_talking() }
    }

    /// The sentences before this one were heard, or are being said.
    fn reached(&self) -> usize {
        self.line.reached().map_or(0, |now| now + 1).min(self.count())
    }

    /// Whether it's talking or about to.
    pub fn is_talking(&self) -> bool {
        self.line.is_playing()
    }

    pub fn start_reply(&self) {
        self.said.borrow_mut().start_reply();
    }

    /// The sentences of this reply that were heard, including the one being said now.
    pub fn heard_of_reply(&self) -> String {
        self.said.borrow().heard(self.reached())
    }

    /// What it's saying now, with the sentences around it, to tell its own voice from someone else's.
    pub fn recent_words(&self) -> String {
        let said = self.said.borrow();
        let now = self.line.reached().unwrap_or(0);
        said.sentences.iter().take(now + 2).skip(now.saturating_sub(2)).map(String::as_str).collect::<Vec<_>>().join(" ")
    }

    /// Talks softly while it's unclear whether someone is cutting in.
    pub fn set_low(&self, is_low: bool) {
        self.line.set_low(is_low);
    }

    pub fn stop(&self) {
        // The sound is added under the same lock, so none of it comes after this.
        let mut progress = self.progress.lock().unwrap();
        progress.stopped = self.count();
        self.line.stop_playing();
    }
}

fn speak(
    sentences: Receiver<Sentence>, maker: &dyn Voice, line: &dyn Line, progress: &Mutex<Progress>, mut stream: Option<Stream>,
) {
    let rate = maker.rate();
    for Sentence { number, text, voice, speed, remote } in sentences {
        let wanted = || number >= progress.lock().unwrap().stopped;
        // Each sentence is sped up or slowed down on its own, at the rate its first sound comes at. ElevenLabs
        // does as much of it as it can itself.
        let stretch = RefCell::new(None);
        let tempo = Cell::new(speed.get());
        let play = |sound: &[f32], rate| {
            let progress = progress.lock().unwrap();
            let is_wanted = number >= progress.stopped;
            if is_wanted {
                let mut stretch = stretch.borrow_mut();
                let (stretch, rate) = stretch.get_or_insert_with(|| (Stretch::new(tempo.get(), rate), rate));
                let sound = stretch.push(sound);
                if !sound.is_empty() {
                    line.play(&sound, *rate, number);
                }
            }
            is_wanted
        };
        let say = || {
            if let Some(stream) = &mut stream
                && let Some(active) = remote.and_then(|it| it.upgrade())
            {
                tempo.set((f64::from(speed) / native(speed)) as f32);
                if stream.speak(&active, &text, speed, wanted, play) {
                    return Ok(());
                }
                tempo.set(speed.get());
            }
            if let Some(voice) = voice
                && wanted()
            {
                maker.speak(&text, &voice, &mut |sound| play(sound, rate))?;
            }
            Ok::<_, String>(())
        };
        // Whatever goes wrong here must not keep anyone waiting for the rest.
        match catch_unwind(AssertUnwindSafe(say)) {
            Ok(Ok(())) => {}
            Ok(Err(error)) => log::warn!("GucciBot could not speak: {error}"),
            Err(_) => log::warn!("GucciBot's voice broke down."),
        }
        let progress = &mut *progress.lock().unwrap();
        if let Some((mut stretch, rate)) = stretch.into_inner()
            && number >= progress.stopped
        {
            let rest = stretch.finish();
            if !rest.is_empty() {
                line.play(&rest, rate, number);
            }
        }
        progress.made = number + 1;
    }
}

#[cfg(test)]
mod elevenlabs {
    use std::{convert::Infallible, sync::Arc, time::Duration};

    use axum::{
        Json, Router,
        body::Body,
        http::{HeaderMap, Uri},
        response::{IntoResponse, Response},
        routing::post,
    };
    use tokio::{
        net::TcpListener,
        sync::{
            mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
            oneshot,
        },
        time::timeout,
    };

    use guccibot_core::speed::Speed;

    use super::{Mouth, Mutex, Voice};
    use crate::{
        elevenlabs::{ElevenLabs, Format, Model, Playback},
        voice::{Heard, Line, elevenlabs::Stream},
    };

    #[derive(Default)]
    struct Local(Mutex<Vec<(String, String)>>);

    impl Voice for Local {
        fn names(&self) -> Vec<String> {
            vec!["Harper".into()]
        }
        fn rate(&self) -> u32 {
            16_000
        }
        fn speak(&self, text: &str, name: &str, sound: &mut dyn FnMut(&[f32]) -> bool) -> Result<(), String> {
            self.0.lock().unwrap().push((text.to_owned(), name.to_owned()));
            sound(&[1.0]);
            Ok(())
        }
    }

    type Piece = (usize, u32, Vec<f32>);
    struct Speakers(UnboundedSender<Piece>);

    impl Line for Speakers {
        fn listen(&self, _: bool, _: Heard) -> Result<Vec<f32>, String> {
            unreachable!()
        }
        fn stop_listening(&self) {}
        fn stand_by(&self, _: bool) {}
        fn play(&self, sound: &[f32], rate: u32, sentence: usize) {
            _ = self.0.send((sentence, rate, sound.to_vec()));
        }
        fn stop_playing(&self) {}
        fn set_low(&self, _: bool) {}
        fn is_playing(&self) -> bool {
            false
        }
        fn reached(&self) -> Option<usize> {
            None
        }
    }

    struct Talk {
        mouth: Mouth,
        settings: Arc<ElevenLabs>,
        local: Arc<Local>,
        requests: UnboundedReceiver<(serde_json::Value, oneshot::Sender<Response>)>,
        pieces: UnboundedReceiver<Piece>,
    }

    impl Talk {
        async fn new() -> Self {
            Self::with(Playback { format: Format::Pcm, ..Default::default() }).await
        }

        async fn with(playback: Playback) -> Self {
            let (send, requests) = unbounded_channel();
            let serve = move |uri: Uri, headers: HeaderMap, Json(body): Json<serde_json::Value>| async move {
                let expected = match playback.format {
                    Format::Pcm => "pcm_24000",
                    Format::Mp3 => "mp3_44100_128",
                };
                assert_eq!(uri.to_string(), format!("/v1/text-to-speech/custom/stream?output_format={expected}"));
                assert_eq!(headers["xi-api-key"], "dummy");
                assert_eq!(
                    body["model_id"],
                    match playback.model {
                        Model::Flash => "eleven_flash_v2_5",
                        Model::Multilingual => "eleven_multilingual_v2",
                        Model::V3 => "eleven_v3",
                    }
                );
                let (reply, response) = oneshot::channel();
                send.send((body, reply)).unwrap();
                response.await.unwrap()
            };
            let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = format!("http://{}", socket.local_addr().unwrap());
            tokio::spawn(async move { axum::serve(socket, Router::new().route("/{*path}", post(serve))).await.unwrap() });

            let settings = ElevenLabs::testing("dummy", "custom", playback);
            let stream = Stream::testing(settings.clone(), endpoint);
            let local = Arc::new(Local::default());
            let (send, pieces) = unbounded_channel();
            let mouth = Mouth::new(local.clone(), Arc::new(Speakers(send)), "Harper", Some(stream));
            Self { mouth, settings, local, requests, pieces }
        }

        async fn reply(&mut self, expected: &str, response: impl IntoResponse) -> serde_json::Value {
            let (body, reply) = timeout(Duration::from_secs(3), self.requests.recv()).await.unwrap().unwrap();
            assert_eq!(body["text"], expected);
            reply.send(response.into_response()).unwrap();
            body
        }

        async fn streaming(&mut self, expected: &str) -> UnboundedSender<Vec<u8>> {
            let (send, receive) = unbounded_channel();
            let chunks = futures_util::stream::unfold(receive, |mut receive| async {
                receive.recv().await.map(|chunk| (Ok::<_, Infallible>(chunk), receive))
            });
            let mime = match self.settings.active().unwrap().playback.format {
                Format::Mp3 => "audio/mpeg",
                Format::Pcm => "audio/pcm",
            };
            self.reply(expected, ([("content-type", mime)], Body::from_stream(chunks))).await;
            send
        }

        async fn piece(&mut self) -> Piece {
            timeout(Duration::from_secs(2), self.pieces.recv()).await.unwrap().unwrap()
        }
    }

    // 180 ms of synthetic 1 kHz (left) and 14 kHz (right) tones encoded by LAME at 128 kbps.
    const TONES: &[u8] = include_bytes!("tests/tones.mp3");

    #[tokio::test]
    async fn web_audio_streams_before_eof_and_preserves_both_channels_and_highs() {
        let mut talk = Talk::with(Playback::default()).await;
        assert!(talk.mouth.preview_elevenlabs());
        let audio = talk.streaming("Hi there! I'm ready when you are.").await;
        audio.send(b"ID3\x04\x00\x00\x00\x00\x00\x00".to_vec()).unwrap();
        for bytes in TONES[..1251].chunks(79) {
            audio.send(bytes.to_vec()).unwrap();
        }
        let (sentence, rate, mut rendered) = talk.piece().await;
        assert_eq!((sentence, rate, rendered.len()), (0, 44_100, 1152));
        for bytes in TONES[1251..].chunks(133) {
            audio.send(bytes.to_vec()).unwrap();
        }
        drop(audio);
        timeout(Duration::from_secs(2), talk.mouth.finish()).await.unwrap();
        while let Ok((sentence, rate, frame)) = talk.pieces.try_recv() {
            assert_eq!((sentence, rate), (0, 44_100));
            rendered.extend(frame);
        }
        assert!(talk.settings.active().is_some());
        assert_eq!(rendered.len(), 8 * 1152);
        let middle = &rendered[2304..][..4410];
        for hz in [1000.0, 14_000.0] {
            let (mut sin, mut cos) = (0., 0.);
            for (i, &sample) in middle.iter().enumerate() {
                let angle = std::f64::consts::TAU * hz * i as f64 / 44_100.;
                sin += sample as f64 * angle.sin();
                cos += sample as f64 * angle.cos();
            }
            let amplitude = 2. * sin.hypot(cos) / middle.len() as f64;
            assert!((0.12..0.20).contains(&amplitude), "{hz} Hz: {amplitude}");
        }
    }

    #[tokio::test]
    async fn replies_use_the_selected_model_and_dont_replay_broken_streams() {
        for model in [Model::Multilingual, Model::V3] {
            let mut talk = Talk::with(Playback { model, format: Format::Mp3 }).await;
            talk.mouth.say("Hello.");
            talk.reply("Hello.", TONES[..TONES.len() - 10].to_vec()).await;
            let (sentence, rate, _) = talk.piece().await;
            assert_eq!((sentence, rate), (0, 44_100));
            timeout(Duration::from_secs(2), talk.mouth.finish()).await.unwrap();
            assert!(talk.settings.active().is_none());
            assert!(talk.local.0.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn a_mono_mp3_can_be_interrupted_without_poisoning_the_next_sentence() {
        let mut talk = Talk::with(Playback::default()).await;
        // MPEG-1 Layer III, 128 kbps, 44.1 kHz, mono, no padding, silent side information.
        let mut frame = vec![0u8; 417];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0xc0]);
        talk.mouth.say("First.");
        let held_open = talk.streaming("First.").await;
        held_open.send(frame.repeat(3)).unwrap();
        assert_eq!(talk.piece().await, (0, 44_100, vec![0.; 1152]));
        talk.mouth.stop();
        talk.mouth.say("Next.");
        talk.reply("Next.", frame.repeat(2)).await;
        for _ in 0..2 {
            assert_eq!(talk.piece().await, (1, 44_100, vec![0.; 1152]));
        }
        timeout(Duration::from_secs(2), talk.mouth.finish()).await.unwrap();
        assert!(talk.settings.active().is_some());
        assert!(talk.local.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn invalid_mp3_never_reaches_the_speakers() {
        let mut talk = Talk::with(Playback::default()).await;
        talk.mouth.say("Hello.");
        talk.reply("Hello.", vec![0x7fu8; 20_000]).await;
        assert_eq!(talk.piece().await, (0, 16_000, vec![1.0]));
        assert!(talk.settings.active().is_none());
    }

    #[tokio::test]
    async fn samples_only_use_the_voice_being_tested() {
        let mut talk = Talk::new().await;
        talk.mouth.preview_local("Harper");
        assert_eq!(talk.piece().await, (0, 16_000, vec![1.0]));
        assert!(talk.requests.is_empty());
        assert!(talk.mouth.preview_elevenlabs());
        talk.reply("Hi there! I'm ready when you are.", vec![0u8, 32]).await;
        assert_eq!(talk.piece().await, (1, 24_000, vec![0.25]));
        assert!(talk.mouth.preview_elevenlabs());
        talk.reply("Hi there! I'm ready when you are.", axum::http::StatusCode::UNAUTHORIZED).await;
        timeout(Duration::from_secs(2), talk.mouth.finish()).await.unwrap();
        assert!(!talk.mouth.preview_elevenlabs());
        assert!(talk.pieces.is_empty());
        assert_eq!(talk.local.0.lock().unwrap().len(), 1);
    }

    /// ElevenLabs goes as fast as it can itself, and the rest is stretched without changing the voice.
    #[tokio::test]
    async fn faster_and_slower_speech_asks_elevenlabs_for_its_own_pace_first() {
        let mut talk = Talk::new().await;
        // Half a second of sound, in 16-bit samples.
        let sound = [0u8, 32].repeat(12_000);
        for (speed, native, length) in [(1.0, None, 12_000), (0.85, Some(0.85), 12_000), (1.5, Some(1.2), 9_600)]
            .map(|(speed, native, length)| (Speed::try_from(speed).unwrap(), native, length))
        {
            talk.mouth.set_speed(speed);
            talk.mouth.say("Hello.");
            let body = talk.reply("Hello.", sound.clone()).await;
            assert_eq!(body.get("voice_settings"), native.map(|native| serde_json::json!({"speed": native})).as_ref());
            timeout(Duration::from_secs(2), talk.mouth.finish()).await.unwrap();
            let mut heard = vec![];
            while let Ok((_, rate, piece)) = talk.pieces.try_recv() {
                assert_eq!(rate, 24_000);
                heard.extend(piece);
            }
            assert_eq!(heard.len(), length, "{speed:?}");
            // The very end fades into the silence after it.
            assert!(heard[..length * 9 / 10].iter().all(|it| (it - 0.25).abs() < 1e-4), "{speed:?}");
        }
        talk.mouth.set_speed(Speed::try_from(0.7).unwrap());
        talk.mouth.preview_local("Harper");
        timeout(Duration::from_secs(2), talk.mouth.finish()).await.unwrap();
        assert_eq!(talk.local.0.lock().unwrap().as_slice(), [("Hi, I'm Harper.".into(), "Harper".into())]);
    }

    #[tokio::test]
    async fn plays_before_eof_across_split_samples_in_sentence_order() {
        let mut talk = Talk::new().await;
        talk.mouth.say("First.");
        talk.mouth.say("Second.");
        let audio = talk.streaming("First.").await;
        audio.send(vec![0, 128, 0]).unwrap();
        assert_eq!(talk.piece().await, (0, 24_000, vec![-1.0]));
        audio.send(vec![64]).unwrap();
        drop(audio);
        assert_eq!(talk.piece().await, (0, 24_000, vec![0.5]));
        talk.reply("Second.", vec![0u8, 32]).await;
        assert_eq!(talk.piece().await, (1, 24_000, vec![0.25]));
        talk.mouth.finish().await;
        assert!(talk.local.0.lock().unwrap().as_slice().is_empty());
    }

    #[tokio::test]
    async fn stop_interrupts_a_stalled_stream_and_skips_queued_speech() {
        let mut talk = Talk::new().await;
        talk.mouth.say("First.");
        talk.mouth.say("Skip.");
        let _stalled = talk.streaming("First.").await;
        talk.mouth.stop();
        talk.mouth.say("Next.");
        talk.reply("Next.", vec![0u8, 32]).await;
        assert_eq!(talk.piece().await, (2, 24_000, vec![0.25]));
        assert!(talk.settings.active().is_some());
    }

    #[tokio::test]
    async fn disabling_mid_request_keeps_queued_and_future_speech_local() {
        let mut talk = Talk::new().await;
        talk.mouth.say("First.");
        talk.mouth.say("Second.");
        let _stalled = talk.streaming("First.").await;
        let old = talk.settings.active().unwrap();
        talk.settings.failed(&old, "Test failure");
        talk.mouth.say("Third.");
        timeout(Duration::from_secs(2), talk.mouth.finish()).await.unwrap();
        assert!(talk.requests.is_empty());
        for number in 0..3 {
            assert_eq!(talk.piece().await, (number, 16_000, vec![1.0]));
        }
    }

    #[tokio::test]
    async fn failing_before_audio_retries_locally_and_disables_queued_requests() {
        let mut talk = Talk::new().await;
        talk.mouth.say("First.");
        talk.mouth.say("Second.");
        talk.reply("First.", (axum::http::StatusCode::UNAUTHORIZED, "private")).await;
        timeout(Duration::from_secs(2), talk.mouth.finish()).await.unwrap();
        assert!(talk.settings.active().is_none());
        assert!(talk.requests.is_empty());
        assert_eq!(
            talk.local.0.lock().unwrap().as_slice(),
            [("First.".into(), "Harper".into()), ("Second.".into(), "Harper".into())]
        );
    }
}
