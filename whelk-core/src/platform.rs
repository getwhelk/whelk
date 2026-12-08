pub const NOT_ON_THIS_PLATFORM: &str = "Not on this platform";

pub const NOT_ON_THIS_PLATFORM_NOTE: &str =
    "These features need a capability this platform does not give an app. Whelk states them \
     here rather than hiding them, so the record reads the same on every client.";

pub const APP_ICON_TITLE: &str = "Tuck as the app icon";

pub struct PlatformExclusion {
    pub title: &'static str,
    pub reason: &'static str,
}

pub fn desktop_exclusions() -> Vec<PlatformExclusion> {
    vec![
        PlatformExclusion {
            title: "Wake push",
            reason: "A Work session is woken by a push from Apple or Android. That push needs a \
                     mobile push service this client cannot register with. Arm the session from a \
                     phone or a tablet to be woken away from the keyboard. Here a session runs \
                     while Whelk is open.",
        },
        PlatformExclusion {
            title: "On-device model tier",
            reason: "The on-device model is the one the operating system supplies, and this \
                     platform supplies none. Apple's model runs on iOS 26 and macOS 26, and \
                     Gemini Nano runs in the Google Play build of the Android app. Point this \
                     client at your Whelk Server, or at a runtime you run, for a local model.",
        },
        PlatformExclusion {
            title: "Scanning a pairing code",
            reason: "A phone reads a pairing QR with its camera. This client has no camera \
                     pipeline, so a pairing code is pasted here, or opened as a whelk://pair \
                     link. Making a code to share, and everything else pairing does, is the \
                     same on every client.",
        },
        PlatformExclusion {
            title: APP_ICON_TITLE,
            reason: "A phone or a tablet can swap the mark for Tuck on its home screen. A \
                     desktop gives an app no icon switch of its own, so the mark stays here.",
        },
    ]
}

pub const TERMINAL_LINKS: PlatformExclusion = PlatformExclusion {
    title: "whelk:// links",
    reason: "A terminal gets no link from the system, so a whelk:// link opens nothing here. \
             The links that open a new chat, a conversation or Settings work in the desktop \
             and phone apps.",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_gaps_are_named() {
        let titles: Vec<&str> = desktop_exclusions().iter().map(|it| it.title).collect();
        assert_eq!(
            titles,
            [
                "Wake push",
                "On-device model tier",
                "Scanning a pairing code",
                "Tuck as the app icon",
            ]
        );
    }

    #[test]
    fn the_on_device_gap_names_every_tier_the_os_supplies() {
        let reason = desktop_exclusions()
            .into_iter()
            .find(|it| it.title == "On-device model tier")
            .expect("the on-device gap is named")
            .reason;
        assert!(reason.contains("macOS 26"));
        assert!(reason.contains("Gemini Nano"));
        assert!(!reason.contains("only inside the Android app"));
        assert!(!NOT_ON_THIS_PLATFORM_NOTE.contains("only a phone"));
    }

    #[test]
    fn the_copy_reads_as_whelk_speaks() {
        let mut all = vec![
            NOT_ON_THIS_PLATFORM.to_string(),
            NOT_ON_THIS_PLATFORM_NOTE.to_string(),
        ];
        for exclusion in desktop_exclusions().into_iter().chain([TERMINAL_LINKS]) {
            all.push(exclusion.title.to_string());
            all.push(exclusion.reason.to_string());
            assert!(
                !exclusion.reason.is_empty(),
                "{} has no reason",
                exclusion.title
            );
        }
        for line in all {
            assert!(
                !line.contains('\u{2014}') && !line.contains('\u{2013}'),
                "no em or en dash in user copy: {line}"
            );
            let lowered = format!(" {} ", line.to_lowercase());
            for banned in [" we ", " we're ", " our ", " ours ", " us "] {
                assert!(
                    !lowered.contains(banned),
                    "the voice has no company subject: {line}"
                );
            }
        }
    }
}
