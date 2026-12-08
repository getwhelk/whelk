use gtk4::prelude::*;
use std::time::{Duration, Instant};

pub const DOMAIN: &str = "whelk-speed";

fn milliseconds(spent: Duration) -> f64 {
    spent.as_secs_f64() * 1e3
}

pub fn note_first_frame(window: &impl IsA<gtk4::Widget>, launched: Instant) {
    window.add_tick_callback(move |_, _| {
        gtk4::glib::g_debug!(
            DOMAIN,
            "launch to first frame: {:.1} ms",
            milliseconds(launched.elapsed())
        );
        gtk4::glib::ControlFlow::Break
    });
}

pub fn note_transcript_render(opened: bool, spent: Duration) {
    let interval = if opened {
        "open conversation"
    } else {
        "transcript wake"
    };
    gtk4::glib::g_debug!(DOMAIN, "{}: {:.2} ms", interval, milliseconds(spent));
}
