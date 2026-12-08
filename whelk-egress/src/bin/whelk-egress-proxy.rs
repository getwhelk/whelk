use std::net::SocketAddr;
use std::time::Duration;

use whelk_egress::egress_guard::HostPolicy;
use whelk_egress::egress_proxy;

fn main() {
    let port: u16 = std::env::var("WHELK_EGRESS_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(8080);
    let hosts: Vec<String> = std::env::var("WHELK_EGRESS_HOSTS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|host| !host.is_empty())
        .map(str::to_string)
        .collect();
    if hosts.is_empty() {
        eprintln!(
            "whelk-egress-proxy: set WHELK_EGRESS_HOSTS to the declared hosts. With none, the \
             proxy admits nothing."
        );
    }
    let policy = egress_proxy::declared_policy(HostPolicy::Declared(hosts));
    let bind = SocketAddr::from(([0, 0, 0, 0], port));
    let handle = match egress_proxy::start_on(bind, policy) {
        Ok(handle) => handle,
        Err(why) => {
            eprintln!("whelk-egress-proxy: could not bind {bind}: {why}");
            std::process::exit(1);
        }
    };
    eprintln!("whelk-egress-proxy: listening on {}", handle.addr());
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}
