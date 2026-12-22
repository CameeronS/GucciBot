//! One HTTP connection pool per speaking thread. The local voice needs no network or runtime.

use std::{sync::Arc, time::Duration};

use guccibot_core::speed::Speed;
use nanomp3_core::{Channels, DecodeError, Decoder, MAX_SAMPLES_PER_FRAME};
use reqwest::{Client, Response, header::CONTENT_TYPE, redirect::Policy};
use tokio::{
    runtime::{Builder, Runtime},
    time::sleep,
};

use crate::elevenlabs::{Credentials, ElevenLabs, Format};

const MP3_RATE: u32 = 44_100;
const PCM_RATE: u32 = 24_000;
const UNAVAILABLE: &str = "Couldn’t start the ElevenLabs network client. Restart GucciBot and try again.";
const TIMED_OUT: &str = "ElevenLabs took too long to respond. Retry, then select Test voice.";
const INTERRUPTED: &str = "ElevenLabs stopped sending audio.";
const INVALID: &str = "ElevenLabs returned invalid audio.";

/// How fast ElevenLabs itself makes the voice go: as close to `speed` as it can, from 0.7 to 1.2. Its own pace
/// sounds more natural than stretching what it made, so only the rest is left to `Stretch`.
pub fn native(speed: Speed) -> f64 {
    f64::from(speed).clamp(0.7, 1.2)
}

pub struct Stream {
    pub settings: Arc<ElevenLabs>,
    connection: Option<(Runtime, Client)>,
    endpoint: String,
}

impl Stream {
    pub fn new(settings: Arc<ElevenLabs>) -> Self {
        Self { settings, connection: None, endpoint: crate::stand_in::address("elevenlabs", "https://api.elevenlabs.io") }
    }

    #[cfg(test)]
    pub fn testing(settings: Arc<ElevenLabs>, endpoint: String) -> Self {
        Self { endpoint, ..Self::new(settings) }
    }

    /// Once the first samples are queued, replaying the sentence locally would repeat words.
    pub fn speak(
        &mut self, active: &Arc<Credentials>, text: &str, speed: Speed, wanted: impl Fn() -> bool,
        play: impl Fn(&[f32], u32) -> bool,
    ) -> bool {
        let current = || wanted() && self.settings.active().is_some_and(|it| Arc::ptr_eq(&it, active));
        if !current() {
            return false;
        }
        if self.connection.is_none() {
            let Ok(connection) = connect() else {
                self.settings.failed(active, UNAVAILABLE);
                return false;
            };
            self.connection = Some(connection);
        }
        let (runtime, client) = self.connection.as_ref().unwrap();
        let mut started = false;
        let result = runtime.block_on(async {
            let cancel = async {
                while current() {
                    sleep(Duration::from_millis(20)).await;
                }
            };
            tokio::select! {
                biased;
                _ = cancel => Ok(()),
                result = stream(client, &self.endpoint, active, text, speed, |samples, rate| {
                    if !current() {
                        return false;
                    }
                    started = true;
                    play(samples, rate)
                }) => result,
            }
        });
        if let Err(message) = result
            && current()
        {
            self.settings.failed(active, message);
        }
        started
    }
}

fn connect() -> Result<(Runtime, Client), ()> {
    let runtime = Builder::new_current_thread().enable_all().build().map_err(|_| ())?;
    let client = Client::builder()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(8))
        // A cold voice can take longer to send the first bytes than a warmed-up voice.
        .read_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|_| ())?;
    Ok((runtime, client))
}

async fn stream(
    client: &Client, endpoint: &str, active: &Credentials, text: &str, speed: Speed, mut play: impl FnMut(&[f32], u32) -> bool,
) -> Result<(), &'static str> {
    let voice = &active.voice_id;
    let format = match active.playback.format {
        Format::Mp3 => format!("mp3_{MP3_RATE}_128"),
        Format::Pcm => format!("pcm_{PCM_RATE}"),
    };
    let url = format!("{endpoint}/v1/text-to-speech/{voice}/stream?output_format={format}");
    let mut body = serde_json::json!({"model_id": active.playback.model, "text": text});
    // Left out at normal speed, so the voice's own settings are all that count.
    if speed != Speed::NORMAL {
        body["voice_settings"] = serde_json::json!({"speed": native(speed)});
    }
    let mut response = client
        .post(url)
        .header("xi-api-key", active.key.clone())
        .header(CONTENT_TYPE, "application/json")
        .body(body.to_string())
        .send()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                TIMED_OUT
            } else if error.is_connect() {
                "Couldn’t connect to api.elevenlabs.io. Check your network or proxy, then retry."
            } else {
                "The ElevenLabs request failed before a response arrived. Retry, then select Test voice."
            }
        })?;
    match response.status().as_u16() {
        200 => {}
        401 | 403 => return Err("Check your ElevenLabs API key and permissions."),
        404 => return Err("Check your ElevenLabs voice ID."),
        400 | 422 => return Err("Check your ElevenLabs voice ID or try another model."),
        408 | 504 => return Err(TIMED_OUT),
        429 => return Err("ElevenLabs reached a usage limit."),
        500..=599 => return Err("ElevenLabs is temporarily unavailable. Try again in a moment."),
        _ => return Err("ElevenLabs could not make speech."),
    }
    let kind = response.headers().get(CONTENT_TYPE).and_then(|it| it.to_str().ok()).unwrap_or_default();
    let mime = kind.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    match (active.playback.format, mime.as_str()) {
        (Format::Mp3, "audio/mpeg" | "audio/mp3" | "audio/x-mp3" | "application/octet-stream") => {
            return mp3(response, |samples| play(samples, MP3_RATE)).await;
        }
        (Format::Pcm, "audio/pcm" | "audio/x-pcm" | "audio/raw" | "application/octet-stream" | "audio/l16") => {}
        _ => return Err(INVALID),
    }

    // HTTP chunk boundaries can split a little-endian 16-bit sample.
    let mut bytes = Vec::new();
    let mut samples = Vec::new();
    let mut heard = false;
    while let Some(chunk) = response.chunk().await.map_err(read_error)? {
        bytes.extend_from_slice(&chunk);
        samples.clear();
        samples.extend(bytes.as_chunks().0.iter().map(|&pair| i16::from_le_bytes(pair) as f32 / 32768.0));
        bytes.drain(..samples.len() * 2);
        if !samples.is_empty() {
            heard = true;
            if !play(&samples, PCM_RATE) {
                return Ok(());
            }
        }
    }
    if heard && bytes.is_empty() { Ok(()) } else { Err(INVALID) }
}

fn read_error(error: reqwest::Error) -> &'static str {
    if error.is_timeout() { TIMED_OUT } else { INTERRUPTED }
}

async fn mp3(mut response: Response, mut play: impl FnMut(&[f32]) -> bool) -> Result<(), &'static str> {
    // The decoder loses its history if fed a partial frame. Keep enough bytes for even
    // the largest 44.1 kHz Layer III frame, its padding byte and the next sync header.
    const LOOKAHEAD: usize = 144 * 320_000 / MP3_RATE as usize + 1 + 4;
    let mut decoder = Box::new(Decoder::new());
    let mut pcm = [0.0f32; MAX_SAMPLES_PER_FRAME];
    let mut bytes = Vec::new();
    let mut heard = false;
    loop {
        let chunk = response.chunk().await.map_err(read_error)?;
        let eof = chunk.is_none();
        if let Some(chunk) = chunk {
            bytes.extend_from_slice(&chunk);
        }
        let mut pending = &bytes[..];
        while !pending.is_empty() && (eof || pending.len() >= LOOKAHEAD) {
            let (used, frame) = decoder.decode(pending, &mut pcm);
            let info = match frame {
                Ok(info) if info.sample_rate == MP3_RATE && info.layer == 3 && used > 0 => info,
                // A leading ID3 tag can span more than one network chunk.
                Err(DecodeError::NoFrame) if !heard && !eof && pending.len() < 16_384 => break,
                _ => return Err(INVALID),
            };
            pending = &pending[used..];
            if info.channels == Channels::Stereo {
                for i in 0..info.samples_produced {
                    pcm[i] = (pcm[i * 2] + pcm[i * 2 + 1]) * 0.5;
                }
            }
            if info.samples_produced > 0 {
                heard = true;
                if !play(&pcm[..info.samples_produced]) {
                    return Ok(());
                }
            }
        }
        if eof {
            return if heard { Ok(()) } else { Err(INVALID) };
        }
        bytes.drain(..bytes.len() - pending.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn waiting_for_the_first_audio_is_distinct_from_rejected_credentials() {
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", socket.local_addr().unwrap());
        let client = Client::builder().no_proxy().read_timeout(Duration::from_millis(100)).build().unwrap();
        let active = ElevenLabs::testing("dummy", "sample", Default::default()).active().unwrap();
        let result = stream(&client, &endpoint, &active, "Test", Speed::NORMAL, |_, _| panic!("unexpected audio")).await;
        assert_eq!(result, Err(TIMED_OUT));
    }
}
