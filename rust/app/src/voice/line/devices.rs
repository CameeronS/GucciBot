//! The real microphone and speakers, through cpal.

use std::time::Duration;

use cpal::{
    ErrorKind, FromSample, SampleFormat, SizedSample, SupportedStreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};

/// Which device is in use, and at how many samples a second.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub rate: u32,
}

/// Fills one channel of sound at this rate, which starts to be heard after a moment.
pub type Fill = Box<dyn FnMut(&mut [f32], u32, Duration) + Send>;
/// Takes one channel of sound at this rate.
pub type Hear = Box<dyn FnMut(&[f32], u32) + Send>;
/// Says that a device stopped working.
pub type Lost = Box<dyn Fn() + Send>;

/// The current microphone and speakers. The tests have made-up ones.
pub trait Devices: Send + 'static {
    /// Keeps a device open until it's dropped.
    type Stream;
    fn speakers(&self) -> Result<Device, String>;
    fn microphone(&self) -> Result<Device, String>;
    fn open_speakers(&self, fill: Fill, lost: Lost) -> Result<(Device, Self::Stream), String>;
    fn open_microphone(&self, hear: Hear, lost: Lost) -> Result<(Device, Self::Stream), String>;
    /// Whether nobody has touched the computer for a while.
    fn is_user_away(&self) -> bool;
}

pub struct Real;

impl Devices for Real {
    type Stream = cpal::Stream;

    fn speakers(&self) -> Result<Device, String> {
        Ok(speakers()?.2)
    }

    fn microphone(&self) -> Result<Device, String> {
        Ok(microphone()?.2)
    }

    fn open_speakers(&self, mut fill: Fill, lost: Lost) -> Result<(Device, cpal::Stream), String> {
        let (speakers, config, device) = speakers()?;
        let (rate, channels) = (config.sample_rate(), config.channels() as usize);
        let mut one = vec![];
        let play = move |sound: &mut [f32], info: &cpal::OutputCallbackInfo| {
            one.resize(sound.len() / channels, 0.0);
            let times = info.timestamp();
            fill(&mut one, rate, times.playback.duration_since(times.callback));
            route_voice(sound, channels, &one);
        };
        let stream = speakers.build_output_stream(config.config(), play, tell(lost), None).map_err(no_speakers)?;
        stream.play().map_err(no_speakers)?;
        Ok((device, stream))
    }

    fn open_microphone(&self, hear: Hear, lost: Lost) -> Result<(Device, cpal::Stream), String> {
        let (microphone, config, device) = microphone()?;
        let stream = match config.sample_format() {
            SampleFormat::I16 => listen::<i16>(&microphone, config, hear, lost),
            SampleFormat::I32 => listen::<i32>(&microphone, config, hear, lost),
            _ => listen::<f32>(&microphone, config, hear, lost),
        };
        Ok((device, stream.map_err(no_microphone)?))
    }

    fn is_user_away(&self) -> bool {
        seconds_untouched() > 120.0
    }
}

/// How long ago someone last used the keyboard, the mouse or the like.
#[cfg(target_os = "macos")]
fn seconds_untouched() -> f64 {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(source: i32, kind: u32) -> f64;
    }
    const THIS_SESSION: i32 = 0;
    const ANY_INPUT: u32 = u32::MAX;
    unsafe { CGEventSourceSecondsSinceLastEventType(THIS_SESSION, ANY_INPUT) }
}

#[cfg(windows)]
fn seconds_untouched() -> f64 {
    use windows_sys::Win32::{
        System::SystemInformation::GetTickCount,
        UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
    };
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // The count starts over every 49 days.
    let is_known = unsafe { GetLastInputInfo(&mut last) } != 0;
    if is_known { f64::from(unsafe { GetTickCount() }.wrapping_sub(last.dwTime)) / 1_000.0 } else { 0.0 }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn seconds_untouched() -> f64 {
    0.0
}

/// Keep speech centered in the front pair. Virtual surround headsets can advertise 7.1 even
/// with two physical speakers. Feeding the same voice into the effects and rear channels
/// makes their spatial processing mix delayed copies back into the front pair.
fn route_voice(output: &mut [f32], channels: usize, mono: &[f32]) {
    let front = channels.min(2);
    for (frame, &sample) in output.chunks_exact_mut(channels).zip(mono) {
        let (pair, surround) = frame.split_at_mut(front);
        pair.fill(sample);
        surround.fill(0.0);
    }
}

type Found = (cpal::Device, SupportedStreamConfig, Device);

fn speakers() -> Result<Found, String> {
    let speakers = cpal::default_host().default_output_device().ok_or("I can't find any speakers.")?;
    let config = speakers.default_output_config().map_err(no_speakers)?;
    Ok(found(speakers, config))
}

fn microphone() -> Result<Found, String> {
    let microphone = cpal::default_host().default_input_device().ok_or(NO_MICROPHONE)?;
    let config = microphone.default_input_config().map_err(no_microphone)?;
    Ok(found(microphone, config))
}

fn found(device: cpal::Device, config: SupportedStreamConfig) -> Found {
    let id = device.id().map(|it| it.to_string()).unwrap_or_default();
    let rate = config.sample_rate();
    (device, config, Device { id, rate })
}

fn listen<T: SizedSample>(
    microphone: &cpal::Device, config: SupportedStreamConfig, mut hear: Hear, lost: Lost,
) -> Result<cpal::Stream, cpal::Error>
where
    f32: FromSample<T>,
{
    let (rate, channels) = (config.sample_rate(), config.channels() as usize);
    let mut one = vec![];
    let listen = move |sound: &[T], _: &cpal::InputCallbackInfo| {
        one.clear();
        let middle = |all: &[T]| all.iter().map(|it| f32::from_sample_(*it)).sum::<f32>() / channels as f32;
        one.extend(sound.chunks(channels).map(middle));
        hear(&one, rate);
    };
    let stream = microphone.build_input_stream(config.config(), listen, tell(lost), None)?;
    stream.play()?;
    Ok(stream)
}

fn tell(lost: Lost) -> impl FnMut(cpal::Error) {
    move |error| {
        // These two are only hiccups.
        if !matches!(error.kind(), ErrorKind::Xrun | ErrorKind::RealtimeDenied) {
            lost();
        }
    }
}

const NO_MICROPHONE: &str = "I can't find a microphone.";

fn no_microphone(error: cpal::Error) -> String {
    log::warn!("GucciBot couldn't open the microphone: {error}");
    match error.kind() {
        ErrorKind::DeviceNotAvailable => NO_MICROPHONE,
        ErrorKind::DeviceBusy => "Another app is using the microphone.",
        // "Access denied", which is what Windows says when its privacy settings keep apps from the microphone.
        _ if error.to_string().contains("os error -2147024891") => {
            "Windows doesn't let GucciBot use the microphone. Allow it in the microphone settings."
        }
        _ => "I couldn't open the microphone.",
    }
    .into()
}

fn no_speakers(error: cpal::Error) -> String {
    format!("I couldn't open the speakers: {error}")
}

/// Asks to use the microphone, and says whether that's allowed. Only asks the first time.
#[cfg(target_os = "macos")]
pub async fn may_listen() -> bool {
    use objc2::{class, msg_send, runtime::Bool};
    use objc2_foundation::NSString;

    #[link(name = "AVFoundation", kind = "framework")]
    unsafe extern "C" {
        static AVMediaTypeAudio: &'static NSString;
    }
    let (answer, answered) = tokio::sync::oneshot::channel();
    let answer = std::cell::Cell::new(Some(answer));
    {
        let done = block2::RcBlock::new(move |is_allowed: Bool| {
            if let Some(answer) = answer.take() {
                _ = answer.send(is_allowed.as_bool());
            }
        });
        unsafe {
            let _: () =
                msg_send![class!(AVCaptureDevice), requestAccessForMediaType: AVMediaTypeAudio, completionHandler: &*done];
        }
    }
    answered.await.unwrap_or(false)
}

/// Windows doesn't ask for apps like this one. When its settings don't allow the microphone, `listen` says so.
#[cfg(not(target_os = "macos"))]
pub async fn may_listen() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_uses_only_the_front_pair_on_surround_outputs() {
        let voice = [0.0, -0.5, 0.125, 1.0, -1.0];
        for channels in [1, 2, 4, 6, 8] {
            let mut output = vec![f32::NAN; channels * voice.len()];
            route_voice(&mut output, channels, &voice);
            for (frame, sample) in output.chunks_exact(channels).zip(voice) {
                for (channel, &value) in frame.iter().enumerate() {
                    assert_eq!(value, if channel < 2 { sample } else { 0.0 });
                }
            }
        }
    }
}
