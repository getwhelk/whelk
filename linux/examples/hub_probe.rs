fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (base, session, token) = (args[1].clone(), args[2].clone(), args[3].clone());
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        whelk_server_client::subscribe(
            &base,
            Some(&token),
            None,
            &session,
            Some(whelk_core::session_tail::REPLAY_FROM_START),
            sender,
        );
    });
    let mut seen = 0;
    while let Ok(update) = receiver.recv_timeout(std::time::Duration::from_secs(10)) {
        match update {
            whelk_server_client::HubUpdate::Opened => println!("opened"),
            whelk_server_client::HubUpdate::Events(events) => {
                for (event, _seq) in &events {
                    seen += 1;
                    let kind = serde_json::from_str::<serde_json::Value>(event)
                        .ok()
                        .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(String::from))
                        .unwrap_or_else(|| "UNREADABLE".to_string());
                    println!("event {seen}: {kind}");
                }
                println!("  cursor now {:?}", events.last().and_then(|(_, seq)| *seq));
            }
            whelk_server_client::HubUpdate::Ended(end) => {
                println!(
                    "ended: {end:?}\n  reason={:?} underlying={:?}",
                    end.reason(),
                    end.underlying()
                );
                break;
            }
        }
    }
    println!("total events: {seen}");
}
