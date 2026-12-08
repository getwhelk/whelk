fn main() {
    let base = std::env::args().nth(1).expect("base url");
    let token = std::env::args().nth(2);
    let session = whelk_server_client::create_session(
        &base,
        token.as_deref(),
        None,
        "~",
        "test-model",
        None,
        None,
        "session",
    )
    .expect("mint");
    println!("session {session}");

    let (updates, update_rx) = std::sync::mpsc::channel();
    let (written, written_rx) = std::sync::mpsc::channel();
    let (b, t, s) = (base.clone(), token.clone(), session.clone());
    std::thread::spawn(move || {
        whelk_server_client::session::drive(
            b,
            t,
            None,
            s,
            whelk_server_client::session::FRESH,
            updates,
            written_rx,
            || 0,
        );
    });

    std::thread::sleep(std::time::Duration::from_millis(400));
    let token = token.as_deref();
    whelk_server_client::send_turn(&base, token, None, &session, "check the system", &[], None)
        .expect("turn");

    let mut total = 0;
    while let Ok(update) = update_rx.recv_timeout(std::time::Duration::from_secs(6)) {
        match update {
            whelk_server_client::session::AgentUpdate::Write { events, cursor } => {
                total += events.len();
                for event in &events {
                    let kind = serde_json::from_str::<serde_json::Value>(event)
                        .ok()
                        .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(String::from))
                        .unwrap_or_else(|| "UNREADABLE".into());
                    println!("  {kind}");
                }
                println!("  -> flushed {} at cursor {cursor:?}", events.len());
                let _ = written.send(true);
            }
            whelk_server_client::session::AgentUpdate::Reconnecting {
                failures,
                after_millis,
            } => println!("reconnecting: try {} in {after_millis} ms", failures + 1),
            whelk_server_client::session::AgentUpdate::Connected => println!("connected again"),
            whelk_server_client::session::AgentUpdate::Stopped { transport, tail } => {
                println!("stopped: transport={transport:?} tail={tail:?}");
                break;
            }
        }
    }
    println!("total events written: {total}");
}
