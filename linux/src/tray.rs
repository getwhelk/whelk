use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    NewConversation,
    QuickChat,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayStatus {
    Registered,
    NoWatcher,
    Unavailable(String),
}

impl std::fmt::Display for TrayStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Registered => f.write_str("Whelk is in the tray."),
            Self::NoWatcher => f.write_str(
                "This desktop does not run a tray, so Whelk is not in one. Nothing else changes.",
            ),
            Self::Unavailable(why) => write!(
                f,
                "Whelk could not reach the session bus, so it is not in the tray ({why})."
            ),
        }
    }
}

const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";

const ICON: &str = "app.whelk.Whelk";

struct Item {
    commands: std::sync::mpsc::Sender<TrayCommand>,
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        "whelk"
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        "Whelk"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ICON
    }

    #[zbus(property)]
    fn menu(&self) -> zbus::zvariant::ObjectPath<'_> {
        zbus::zvariant::ObjectPath::from_static_str_unchecked(MENU_PATH)
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    fn activate(&self, _x: i32, _y: i32) {
        let _ = self.commands.send(TrayCommand::Show);
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {
        let _ = self.commands.send(TrayCommand::NewConversation);
    }

    fn scroll(&self, _delta: i32, _orientation: &str) {}
}

struct Menu {
    commands: std::sync::mpsc::Sender<TrayCommand>,
}

const ENTRIES: [(i32, &str, TrayCommand); 4] = [
    (1, "Show Whelk", TrayCommand::Show),
    (2, "Quick chat", TrayCommand::QuickChat),
    (3, "New chat", TrayCommand::NewConversation),
    (4, "Quit", TrayCommand::Quit),
];

type LayoutItem = (
    i32,
    std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
    Vec<zbus::zvariant::OwnedValue>,
);

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    fn get_layout(&self, _parent: i32, _depth: i32, _properties: Vec<String>) -> (u32, LayoutItem) {
        let children: Vec<zbus::zvariant::OwnedValue> = ENTRIES
            .iter()
            .filter_map(|(id, label, _)| {
                let mut properties = std::collections::HashMap::new();
                properties.insert("label".to_string(), string_value(label)?);
                properties.insert("enabled".to_string(), bool_value(true)?);
                properties.insert("visible".to_string(), bool_value(true)?);
                owned_struct((*id, properties, Vec::new()))
            })
            .collect();
        let mut root = std::collections::HashMap::new();
        if let Some(display) = string_value("submenu") {
            root.insert("children-display".to_string(), display);
        }
        (1, (0, root, children))
    }

    fn event(&self, id: i32, event: &str, _data: zbus::zvariant::Value<'_>, _timestamp: u32) {
        if event != "clicked" {
            return;
        }
        if let Some((_, _, command)) = ENTRIES.iter().find(|(entry, _, _)| *entry == id) {
            let _ = self.commands.send(*command);
        }
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }
}

fn string_value(text: &str) -> Option<zbus::zvariant::OwnedValue> {
    zbus::zvariant::Value::from(text.to_string())
        .try_to_owned()
        .ok()
}

fn bool_value(value: bool) -> Option<zbus::zvariant::OwnedValue> {
    zbus::zvariant::Value::from(value).try_to_owned().ok()
}

fn owned_struct(item: LayoutItem) -> Option<zbus::zvariant::OwnedValue> {
    let (id, properties, children) = item;
    let structure = zbus::zvariant::StructureBuilder::new()
        .add_field(id)
        .add_field(properties)
        .add_field(children)
        .build()
        .ok()?;
    zbus::zvariant::Value::from(structure).try_to_owned().ok()
}

pub fn install() -> (std::sync::mpsc::Receiver<TrayCommand>, TrayHandle) {
    let (sender, receiver) = std::sync::mpsc::channel();
    let status = Arc::new(std::sync::Mutex::new(TrayStatus::Unavailable(
        "not started".to_string(),
    )));
    let running = Arc::new(AtomicBool::new(true));

    let worker = {
        let (sender, status, running) = (sender.clone(), status.clone(), running.clone());
        std::thread::spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    *status.lock().expect("status") = TrayStatus::Unavailable(error.to_string());
                    return;
                }
            };
            runtime.block_on(async move {
                let outcome = serve(sender, running).await;
                *status.lock().expect("status") = outcome;
            });
        })
    };

    (
        receiver,
        TrayHandle {
            status,
            running,
            worker: Some(worker),
        },
    )
}

async fn serve(
    commands: std::sync::mpsc::Sender<TrayCommand>,
    running: Arc<AtomicBool>,
) -> TrayStatus {
    let connection = match zbus::connection::Builder::session() {
        Ok(builder) => match builder
            .serve_at(
                ITEM_PATH,
                Item {
                    commands: commands.clone(),
                },
            )
            .and_then(|builder| builder.serve_at(MENU_PATH, Menu { commands }))
        {
            Ok(builder) => match builder.build().await {
                Ok(connection) => connection,
                Err(error) => return TrayStatus::Unavailable(error.to_string()),
            },
            Err(error) => return TrayStatus::Unavailable(error.to_string()),
        },
        Err(error) => return TrayStatus::Unavailable(error.to_string()),
    };

    let name = connection.unique_name().map(|name| name.to_string());
    let Some(name) = name else {
        return TrayStatus::Unavailable("the bus gave this process no name".to_string());
    };

    let registered = zbus::Proxy::new(
        &connection,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
    )
    .await;
    let status = match registered {
        Ok(watcher) => match watcher
            .call_method("RegisterStatusNotifierItem", &(name.as_str()))
            .await
        {
            Ok(_) => TrayStatus::Registered,
            Err(_) => TrayStatus::NoWatcher,
        },
        Err(_) => TrayStatus::NoWatcher,
    };

    while running.load(Ordering::Relaxed) {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    drop(connection);
    status
}

pub struct TrayHandle {
    status: Arc<std::sync::Mutex<TrayStatus>>,
    running: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl TrayHandle {
    pub fn status(&self) -> TrayStatus {
        self.status.lock().expect("status").clone()
    }
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_can_always_quit() {
        assert_eq!(ENTRIES.last().expect("entries").2, TrayCommand::Quit);
        assert!(ENTRIES.iter().any(|(_, label, _)| *label == "Quit"));
    }

    #[test]
    fn the_menu_offers_a_quick_chat() {
        assert!(ENTRIES
            .iter()
            .any(|(_, _, command)| *command == TrayCommand::QuickChat));
    }

    #[test]
    fn the_quick_chat_comes_before_starting_a_new_conversation() {
        let position = |wanted: TrayCommand| {
            ENTRIES
                .iter()
                .position(|(_, _, command)| *command == wanted)
                .expect("the entry")
        };
        assert!(position(TrayCommand::QuickChat) < position(TrayCommand::NewConversation));
    }

    #[test]
    fn every_entry_has_its_own_id() {
        let mut ids: Vec<i32> = ENTRIES.iter().map(|(id, _, _)| *id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), ENTRIES.len());
        assert!(!ids.contains(&0), "0 is the root, which is not an entry");
    }

    #[test]
    fn a_desktop_with_no_tray_is_not_told_it_is_broken() {
        let sentence = TrayStatus::NoWatcher.to_string();
        assert!(sentence.contains("Nothing else changes"), "{sentence}");
        assert!(
            !sentence.contains("failed") && !sentence.contains("error"),
            "a desktop that runs no tray is a choice, not a fault: {sentence}"
        );
    }

    #[test]
    fn the_icon_is_a_themed_name() {
        assert!(!ICON.contains('/'), "a path does not survive a sandbox");
        assert_eq!(ICON, "app.whelk.Whelk", "the installed application id");
    }
}
