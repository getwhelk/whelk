pub const TARGET_RATE: u32 = 16_000;

#[derive(Debug)]
pub enum SpeechError {
    NoModel(String),
    ModelLoad(String),
    NoInput(String),
    Capture(String),
    Transcribe(String),
}

impl std::fmt::Display for SpeechError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpeechError::NoModel(m)
            | SpeechError::ModelLoad(m)
            | SpeechError::NoInput(m)
            | SpeechError::Capture(m)
            | SpeechError::Transcribe(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for SpeechError {}

pub fn resample_to_target(samples: &[f32], source_rate: u32) -> Vec<f32> {
    if source_rate == TARGET_RATE || samples.is_empty() {
        return samples.to_vec();
    }
    let ratio = TARGET_RATE as f64 / source_rate as f64;
    let out_len = ((samples.len() as f64) * ratio).round() as usize;
    let mut out = Vec::with_capacity(out_len);
    for index in 0..out_len {
        let position = index as f64 / ratio;
        let left = position.floor() as usize;
        let right = (left + 1).min(samples.len() - 1);
        let fraction = (position - left as f64) as f32;
        out.push(samples[left] * (1.0 - fraction) + samples[right] * fraction);
    }
    out
}

#[cfg(feature = "audio")]
mod audio {
    use super::{resample_to_target, SpeechError};
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

    pub struct Transcriber {
        context: WhisperContext,
    }

    impl Transcriber {
        pub fn load(model_path: &Path) -> Result<Self, SpeechError> {
            if !model_path.exists() {
                return Err(SpeechError::NoModel(format!(
                    "No speech model at {}. Set a whisper model file (a .bin) in settings, then try again.",
                    model_path.display()
                )));
            }
            let path = model_path.to_str().ok_or_else(|| {
                SpeechError::NoModel(format!(
                    "The speech model path {} is not valid text. Move the model to a plain path.",
                    model_path.display()
                ))
            })?;
            let context = WhisperContext::new_with_params(path, WhisperContextParameters::default())
                .map_err(|error| {
                    SpeechError::ModelLoad(format!(
                        "Whelk could not open the speech model at {path}. Check it is a whisper .bin: {error}"
                    ))
                })?;
            Ok(Self { context })
        }

        pub fn transcribe(&self, samples: &[f32]) -> Result<String, SpeechError> {
            let mut state = self.context.create_state().map_err(|error| {
                SpeechError::Transcribe(format!("The speech engine did not start: {error}"))
            })?;
            let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
            params.set_print_progress(false);
            params.set_print_special(false);
            params.set_print_realtime(false);
            params.set_print_timestamps(false);
            state.full(params, samples).map_err(|error| {
                SpeechError::Transcribe(format!(
                    "The speech engine failed to read the audio: {error}"
                ))
            })?;
            let segments = state.full_n_segments();
            let mut text = String::new();
            for index in 0..segments {
                if let Some(segment) = state.get_segment(index) {
                    if let Ok(piece) = segment.to_str_lossy() {
                        text.push_str(&piece);
                    }
                }
            }
            Ok(text.trim().to_string())
        }
    }

    pub struct Recording {
        stream: cpal::Stream,
        buffer: Arc<Mutex<Vec<f32>>>,
        source_rate: u32,
        channels: u16,
    }

    pub fn input_devices() -> Vec<String> {
        let host = cpal::default_host();
        let Ok(devices) = host.input_devices() else {
            return Vec::new();
        };
        devices.map(|device| device.to_string()).collect()
    }

    impl Recording {
        pub fn start() -> Result<Self, SpeechError> {
            let host = cpal::default_host();
            let device = host.default_input_device().ok_or_else(|| {
                SpeechError::NoInput(
                    "No microphone is available. Connect one, then try again.".to_string(),
                )
            })?;
            Self::start_on(device)
        }

        pub fn start_named(name: &str) -> Result<Self, SpeechError> {
            let host = cpal::default_host();
            let device = host
                .input_devices()
                .ok()
                .and_then(|mut devices| devices.find(|device| device.to_string() == name))
                .ok_or_else(|| {
                    SpeechError::NoInput(format!(
                        "No audio input named {name}. Choose one that Whelk lists, then try again."
                    ))
                })?;
            Self::start_on(device)
        }

        fn start_on(device: cpal::Device) -> Result<Self, SpeechError> {
            let config = device.default_input_config().map_err(|error| {
                SpeechError::Capture(format!("Whelk could not read the input's format: {error}"))
            })?;
            let source_rate = config.sample_rate();
            let channels = config.channels();
            let buffer = Arc::new(Mutex::new(Vec::<f32>::new()));
            let sink = Arc::clone(&buffer);
            let on_error = |error| eprintln!("microphone error: {error}");
            let stream = match config.sample_format() {
                cpal::SampleFormat::F32 => device.build_input_stream(
                    config.config(),
                    move |data: &[f32], _| append_mono(&sink, data, channels),
                    on_error,
                    None,
                ),
                cpal::SampleFormat::I16 => device.build_input_stream(
                    config.config(),
                    move |data: &[i16], _| {
                        let floats: Vec<f32> =
                            data.iter().map(|s| *s as f32 / i16::MAX as f32).collect();
                        append_mono(&sink, &floats, channels);
                    },
                    on_error,
                    None,
                ),
                other => {
                    return Err(SpeechError::Capture(format!(
                        "This microphone speaks a format Whelk does not read yet ({other:?})."
                    )))
                }
            }
            .map_err(|error| {
                SpeechError::Capture(format!("Whelk could not open the microphone: {error}"))
            })?;
            stream.play().map_err(|error| {
                SpeechError::Capture(format!("Whelk could not start the microphone: {error}"))
            })?;
            Ok(Self {
                stream,
                buffer,
                source_rate,
                channels,
            })
        }

        pub fn finish(self) -> Vec<f32> {
            drop(self.stream);
            let captured = self.buffer.lock().map(|b| b.clone()).unwrap_or_default();
            let _ = self.channels;
            resample_to_target(&captured, self.source_rate)
        }
    }

    fn append_mono(sink: &Arc<Mutex<Vec<f32>>>, data: &[f32], channels: u16) {
        let channels = channels.max(1) as usize;
        if let Ok(mut buffer) = sink.lock() {
            for frame in data.chunks(channels) {
                let sum: f32 = frame.iter().copied().sum();
                buffer.push(sum / channels as f32);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_missing_model_is_refused_with_an_actionable_message() {
            let Err(error) = Transcriber::load(Path::new("/no/such/model.bin")) else {
                panic!("a missing model must be refused");
            };
            let message = error.to_string();
            assert!(message.contains("Set a whisper model"), "{message}");
        }
    }
}

#[cfg(feature = "audio")]
pub use audio::{input_devices, Recording, Transcriber};

#[cfg(not(feature = "audio"))]
mod stub {
    use super::SpeechError;
    use std::path::Path;

    const NO_SPEECH: &str =
        "This build has no speech support. Use the terminal client for voice input.";

    pub struct Transcriber;

    impl Transcriber {
        pub fn load(_model_path: &Path) -> Result<Self, SpeechError> {
            Err(SpeechError::ModelLoad(NO_SPEECH.to_string()))
        }

        pub fn transcribe(&self, _samples: &[f32]) -> Result<String, SpeechError> {
            Err(SpeechError::Transcribe(NO_SPEECH.to_string()))
        }
    }

    pub struct Recording;

    impl Recording {
        pub fn start() -> Result<Self, SpeechError> {
            Err(SpeechError::NoInput(NO_SPEECH.to_string()))
        }

        pub fn start_named(_name: &str) -> Result<Self, SpeechError> {
            Err(SpeechError::NoInput(NO_SPEECH.to_string()))
        }

        pub fn finish(self) -> Vec<f32> {
            Vec::new()
        }
    }

    pub fn input_devices() -> Vec<String> {
        Vec::new()
    }
}

#[cfg(not(feature = "audio"))]
pub use stub::{input_devices, Recording, Transcriber};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampling_the_target_rate_is_a_passthrough() {
        let samples = vec![0.1, 0.2, 0.3, 0.4];
        assert_eq!(resample_to_target(&samples, TARGET_RATE), samples);
    }

    #[test]
    fn resampling_halves_the_count_when_the_rate_doubles() {
        let samples: Vec<f32> = (0..32).map(|i| i as f32).collect();
        let out = resample_to_target(&samples, TARGET_RATE * 2);
        assert_eq!(out.len(), 16);
        assert!((out[0] - 0.0).abs() < 1e-6);
    }

    #[test]
    fn resampling_empty_audio_stays_empty() {
        assert!(resample_to_target(&[], 44_100).is_empty());
    }
}

#[cfg(all(test, not(feature = "audio")))]
mod stub_tests {
    use super::{input_devices, Recording, SpeechError, Transcriber};
    use std::path::Path;

    #[test]
    fn the_no_audio_stub_refuses_with_an_actionable_error() {
        let Err(load) = Transcriber::load(Path::new("whatever.bin")) else {
            panic!("the no-audio stub must refuse to load a model");
        };
        assert!(matches!(load, SpeechError::ModelLoad(_)), "{load}");
        assert!(load.to_string().contains("no speech support"), "{load}");

        let Err(recording) = Recording::start() else {
            panic!("the no-audio stub must refuse to record");
        };
        assert!(matches!(recording, SpeechError::NoInput(_)), "{recording}");
        assert!(
            recording.to_string().contains("no speech support"),
            "{recording}"
        );

        assert!(input_devices().is_empty(), "the stub lists no input device");
    }
}
