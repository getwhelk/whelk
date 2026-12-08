use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;

use crate::composer::Composer;

pub fn dictation_button(composer: &Composer) -> gtk4::Button {
    let button = gtk4::Button::from_icon_name("audio-input-microphone-symbolic");
    button.set_tooltip_text(Some("Dictate on this device"));
    button.add_css_class("whelk-mic");

    let recording: Rc<RefCell<Option<whelk_speech::Recording>>> = Rc::new(RefCell::new(None));
    let composer = composer.clone();
    button.connect_clicked(move |button| {
        if let Some(active) = recording.borrow_mut().take() {
            button.remove_css_class("whelk-recording");
            transcribe(button, &composer, active.finish());
            return;
        }
        let model = std::env::var("WHELK_WHISPER_MODEL").unwrap_or_default();
        if model.is_empty() {
            button.set_tooltip_text(Some(
                "No speech model is set. Point WHELK_WHISPER_MODEL at a whisper .bin, then dictate.",
            ));
            return;
        }
        match whelk_speech::Recording::start() {
            Ok(active) => {
                *recording.borrow_mut() = Some(active);
                button.add_css_class("whelk-recording");
                button.set_tooltip_text(Some("Listening. Click to stop."));
            }
            Err(error) => button.set_tooltip_text(Some(&error.to_string())),
        }
    });
    button
}

fn transcribe(button: &gtk4::Button, composer: &Composer, samples: Vec<f32>) {
    let model = std::env::var("WHELK_WHISPER_MODEL").unwrap_or_default();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = whelk_speech::Transcriber::load(std::path::Path::new(&model))
            .map_err(|error| error.to_string())
            .and_then(|transcriber| {
                transcriber
                    .transcribe(&samples)
                    .map_err(|error| error.to_string())
            });
        let _ = sender.send(result);
    });

    button.set_sensitive(false);
    let button = button.clone();
    let composer = composer.clone();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || match receiver
        .try_recv()
    {
        Ok(result) => {
            button.set_sensitive(true);
            button.set_tooltip_text(Some("Dictate on this device"));
            if let Ok(text) = result {
                if !text.is_empty() {
                    insert(&composer, &text);
                }
            }
            gtk4::glib::ControlFlow::Break
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => gtk4::glib::ControlFlow::Continue,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            button.set_sensitive(true);
            gtk4::glib::ControlFlow::Break
        }
    });
}

fn insert(composer: &Composer, text: &str) {
    let mut current = composer.text();
    if !current.is_empty() && !current.ends_with(' ') {
        current.push(' ');
    }
    current.push_str(text);
    let offset = current.chars().count() as i32;
    composer.set_text(&current);
    composer.set_position(offset);
}

type Meeting = (whelk_speech::Recording, Option<whelk_speech::Recording>);

pub fn meeting_button(composer: &Composer) -> gtk4::Button {
    let button = gtk4::Button::from_icon_name("media-record-symbolic");
    button.set_tooltip_text(Some("Capture a meeting on this device"));
    button.add_css_class("whelk-meeting");

    let meeting: Rc<RefCell<Option<Meeting>>> = Rc::new(RefCell::new(None));
    let composer = composer.clone();
    button.connect_clicked(move |button| {
        if let Some((mic, system)) = meeting.borrow_mut().take() {
            button.remove_css_class("whelk-recording");
            let mic_samples = mic.finish();
            let system_samples = system.map(|recording| recording.finish());
            transcribe_meeting(button, &composer, mic_samples, system_samples);
            return;
        }
        let model = std::env::var("WHELK_WHISPER_MODEL").unwrap_or_default();
        if model.is_empty() {
            button.set_tooltip_text(Some(
                "No speech model is set. Point WHELK_WHISPER_MODEL at a whisper .bin, then capture.",
            ));
            return;
        }
        let mic = match whelk_speech::Recording::start() {
            Ok(recording) => recording,
            Err(error) => {
                button.set_tooltip_text(Some(&error.to_string()));
                return;
            }
        };
        let system = whelk_speech::input_devices()
            .into_iter()
            .find(|name| name.to_lowercase().contains("monitor"))
            .and_then(|name| whelk_speech::Recording::start_named(&name).ok());
        *meeting.borrow_mut() = Some((mic, system));
        button.add_css_class("whelk-recording");
        button.set_tooltip_text(Some("Capturing the meeting. Click to stop."));
    });
    button
}

fn transcribe_meeting(
    button: &gtk4::Button,
    composer: &Composer,
    mic_samples: Vec<f32>,
    system_samples: Option<Vec<f32>>,
) {
    let model = std::env::var("WHELK_WHISPER_MODEL").unwrap_or_default();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = whelk_speech::Transcriber::load(std::path::Path::new(&model))
            .map_err(|error| error.to_string())
            .and_then(|transcriber| {
                let me = transcriber
                    .transcribe(&mic_samples)
                    .map_err(|error| error.to_string())?;
                let others = match system_samples {
                    Some(samples) => transcriber
                        .transcribe(&samples)
                        .map_err(|error| error.to_string())?,
                    None => String::new(),
                };
                let mut segments = Vec::new();
                if !me.trim().is_empty() {
                    segments.push(whelk_core::meeting::MeetingSegment {
                        side: whelk_core::meeting::MeetingSide::Me,
                        text: me,
                        at_ms: 0,
                    });
                }
                if !others.trim().is_empty() {
                    segments.push(whelk_core::meeting::MeetingSegment {
                        side: whelk_core::meeting::MeetingSide::Others,
                        text: others,
                        at_ms: 1,
                    });
                }
                let transcript = whelk_core::meeting::render_meeting(segments);
                Ok(whelk_core::meeting::meeting_seed(None, transcript))
            });
        let _ = sender.send(result);
    });

    button.set_sensitive(false);
    let button = button.clone();
    let composer = composer.clone();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || match receiver
        .try_recv()
    {
        Ok(result) => {
            button.set_sensitive(true);
            button.set_tooltip_text(Some("Capture a meeting on this device"));
            if let Ok(seed) = result {
                if !seed.trim().is_empty() {
                    composer.set_text(&seed);
                }
            }
            gtk4::glib::ControlFlow::Break
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => gtk4::glib::ControlFlow::Continue,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            button.set_sensitive(true);
            gtk4::glib::ControlFlow::Break
        }
    });
}
