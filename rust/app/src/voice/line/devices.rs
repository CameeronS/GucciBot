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
            sound.chunks_mut(channels).zip(&one).for_each(|(all, sample)| all.fill(*sample));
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
    eprintln!("T3Bot couldn't open the microphone: {error}");
    match error.kind() {
        ErrorKind::DeviceNotAvailable => NO_MICROPHONE,
        ErrorKind::DeviceBusy => "Another app is using the microphone.",
        // "Access denied", which is what Windows says when its privacy settings keep apps from the microphone.
        _ if error.to_string().contains("os error -2147024891") => {
            "Windows doesn't let T3Bot use the microphone. Allow it in the microphone settings."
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
