use std::os::fd::{AsRawFd, OwnedFd};
use std::path::PathBuf;
use std::rc::Rc;

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gtk4::prelude::*;
use gtk4::{gdk, glib};
use libadwaita as adw;
use libadwaita::prelude::MessageDialogExt;

/// Opens the camera and lets the person take one photo. On a capture, it writes
/// a JPEG to a temporary file and calls `on_capture` with the path. The caller
/// turns that path into an attachment, the same path a file or a photo takes.
pub fn present_camera(window: &adw::ApplicationWindow, on_capture: Rc<dyn Fn(PathBuf)>) {
    let window = window.clone();
    let (sender, receiver) = tokio::sync::oneshot::channel::<Result<OwnedFd, String>>();

    std::thread::spawn(move || {
        let outcome = camera_pipe_wire_remote();
        let _ = sender.send(outcome);
    });

    glib::spawn_future_local(async move {
        match receiver.await {
            Ok(Ok(fd)) => start_preview(&window, fd, on_capture),
            Ok(Err(reason)) => report(&window, &reason),
            Err(_) => report(&window, "The camera did not answer. Try again."),
        }
    });
}

fn camera_pipe_wire_remote() -> Result<OwnedFd, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("The camera runtime did not start: {error}"))?;
    runtime.block_on(async {
        let camera = ashpd::desktop::camera::Camera::new()
            .await
            .map_err(|error| format!("The camera portal is not reachable: {error}"))?;
        if !camera
            .is_present()
            .await
            .map_err(|error| format!("The camera portal did not answer: {error}"))?
        {
            return Err(
                "This device has no camera. Attach a photo from a file instead.".to_string(),
            );
        }
        camera
            .request_access()
            .await
            .map_err(|error| format!("Camera access was refused: {error}"))?;
        camera
            .open_pipe_wire_remote()
            .await
            .map_err(|error| format!("The camera stream did not open: {error}"))
    })
}

fn start_preview(window: &adw::ApplicationWindow, fd: OwnedFd, on_capture: Rc<dyn Fn(PathBuf)>) {
    let built = build_pipeline(fd);
    let Ok(parts) = built else {
        report(window, &built.err().unwrap_or_default());
        return;
    };

    let dialog = gtk4::Window::builder()
        .transient_for(window)
        .modal(true)
        .title("Take Photo")
        .default_width(560)
        .default_height(520)
        .build();

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let picture = gtk4::Picture::for_paintable(&parts.paintable);
    picture.set_vexpand(true);
    picture.set_hexpand(true);
    layout.append(&picture);

    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    actions.set_halign(gtk4::Align::Center);
    actions.set_margin_top(12);
    actions.set_margin_bottom(12);
    let cancel = gtk4::Button::with_label("Cancel");
    let capture = gtk4::Button::with_label("Capture");
    capture.add_css_class("suggested-action");
    actions.append(&cancel);
    actions.append(&capture);
    layout.append(&actions);
    dialog.set_child(Some(&layout));

    let pipeline = parts.pipeline.clone();
    pipeline.set_state(gst::State::Playing).ok();

    {
        let dialog = dialog.clone();
        cancel.connect_clicked(move |_| dialog.close());
    }

    {
        let dialog = dialog.clone();
        let appsink = parts.appsink.clone();
        capture.connect_clicked(move |_| {
            if let Some(path) = grab_jpeg(&appsink) {
                on_capture(path);
            }
            dialog.close();
        });
    }

    {
        let pipeline = pipeline.clone();
        let fd_keep = Rc::new(parts.fd);
        dialog.connect_close_request(move |_| {
            pipeline.set_state(gst::State::Null).ok();
            let _ = &fd_keep;
            glib::Propagation::Proceed
        });
    }

    dialog.present();
}

struct Pipeline {
    pipeline: gst::Pipeline,
    appsink: gst_app::AppSink,
    paintable: gdk::Paintable,
    fd: OwnedFd,
}

fn build_pipeline(fd: OwnedFd) -> Result<Pipeline, String> {
    gst::init().map_err(|error| format!("The media stack did not start: {error}"))?;
    let _ = gstgtk4::plugin_register_static();

    let make = |name: &str| {
        gst::ElementFactory::make(name)
            .build()
            .map_err(|_| format!("The camera needs the {name} plugin, which is not installed."))
    };

    let pipeline = gst::Pipeline::new();
    let src = gst::ElementFactory::make("pipewiresrc")
        .property("fd", fd.as_raw_fd())
        .build()
        .map_err(|_| {
            "The camera needs the pipewiresrc plugin, which is not installed.".to_string()
        })?;
    let convert = make("videoconvert")?;
    let tee = make("tee")?;

    let preview_queue = make("queue")?;
    let sink = make("gtk4paintablesink")?;
    let paintable: gdk::Paintable = sink.property("paintable");

    let capture_queue = make("queue")?;
    let capture_convert = make("videoconvert")?;
    let encoder = make("jpegenc")?;
    let appsink = gst_app::AppSink::builder()
        .max_buffers(1)
        .drop(true)
        .build();

    pipeline
        .add_many([
            &src,
            &convert,
            &tee,
            &preview_queue,
            &sink,
            &capture_queue,
            &capture_convert,
            &encoder,
            appsink.upcast_ref(),
        ])
        .map_err(|_| "The camera pipeline could not be assembled.".to_string())?;

    gst::Element::link_many([&src, &convert, &tee])
        .map_err(|_| "The camera pipeline could not be linked.".to_string())?;
    gst::Element::link_many([&preview_queue, &sink])
        .map_err(|_| "The camera preview could not be linked.".to_string())?;
    gst::Element::link_many([
        &capture_queue,
        &capture_convert,
        &encoder,
        appsink.upcast_ref(),
    ])
    .map_err(|_| "The camera capture could not be linked.".to_string())?;

    tee.link_pads(None, &preview_queue, Some("sink"))
        .map_err(|_| "The camera preview branch could not be linked.".to_string())?;
    tee.link_pads(None, &capture_queue, Some("sink"))
        .map_err(|_| "The camera capture branch could not be linked.".to_string())?;

    Ok(Pipeline {
        pipeline,
        appsink,
        paintable,
        fd,
    })
}

fn grab_jpeg(appsink: &gst_app::AppSink) -> Option<PathBuf> {
    let sample = appsink
        .try_pull_sample(gst::ClockTime::from_mseconds(1500))
        .or_else(|| appsink.try_pull_preroll(gst::ClockTime::from_mseconds(1500)))?;
    let buffer = sample.buffer()?;
    let map = buffer.map_readable().ok()?;
    let directory = std::env::temp_dir().join(format!("whelk-linux-camera-{}", std::process::id()));
    std::fs::create_dir_all(&directory).ok()?;
    let path = directory.join(format!("photo-{}.jpg", glib::real_time()));
    std::fs::write(&path, map.as_slice()).ok()?;
    Some(path)
}

fn report(window: &adw::ApplicationWindow, message: &str) {
    let dialog = adw::MessageDialog::new(Some(window), Some("Camera"), Some(message));
    dialog.add_response("ok", "OK");
    dialog.present();
}
