use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use whelk_server::config::HubConfig;
use whelk_server::http::AppState;
use whelk_server::serve;
use whelk_server::session::SessionStore;
use whelk_server::{log, log_debug, log_error, log_info, log_warn};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("stack") {
        std::process::exit(whelk_server::stack::command(&args[1..]));
    }
    if args.first().map(String::as_str) == Some("pair") {
        std::process::exit(whelk_server::pair::command());
    }
    if args.first().map(String::as_str) == Some("credential") {
        std::process::exit(whelk_server::vault::credential_command(&args[1..]));
    }
    if args.first().map(String::as_str) == Some("plugin") {
        std::process::exit(whelk_server::plugin_admin::plugin_command(&args[1..]));
    }
    let level = log::resolve(&args, whelk_server::config::setting("LOG").as_deref());
    log::init(
        level,
        log::resolve_format(whelk_server::config::setting("LOG_FORMAT").as_deref()),
    );
    log::withhold_secret_settings(
        std::env::vars_os().filter_map(|(name, value)| {
            Some((name.into_string().ok()?, value.into_string().ok()?))
        }),
    );

    let unmigrated = whelk_server::config::unmigrated_names(
        std::env::vars_os().filter_map(|(name, _)| name.into_string().ok()),
    );
    if !unmigrated.is_empty() {
        log_error!("{}", whelk_server::config::unmigrated_refusal(&unmigrated));
        std::process::exit(1);
    }

    let location = whelk_server::stack::Location::from_env();
    let stack = match whelk_server::stack::load(&location) {
        Ok(stack) => stack,
        Err(problems) => {
            log_error!("{}", whelk_server::stack::refusal(&location.dir, &problems));
            std::process::exit(1);
        }
    };
    let resolved =
        whelk_server::stack::Resolved::new(&location, &stack, |name| std::env::var(name).ok());
    whelk_server::stack::apply(&resolved);
    log_info!("{}", resolved.summary());
    let configured_harnesses = stack
        .files
        .harnesses
        .clone()
        .map(|file| file.harnesses)
        .unwrap_or_default();
    whelk_server::acp::install_harnesses(configured_harnesses);
    whelk_server::stack::install(resolved);

    // Read before the scrub below: these names do not survive startup.
    let env_report = whelk_server::config::EnvReport::from_env();
    let legacy = env_report.legacy_names_in_use();
    if !legacy.is_empty() {
        log_warn!(
            "reading {} from the WHELK_DAEMON_ names. They still work. Rename each to its WHELK_SERVER_ name when convenient.",
            legacy.join(", ")
        );
    }

    let config = HubConfig::from_env();
    let oauth = whelk_server::oauth::provider::OAuthConfig::from_env();
    let relay = whelk_server::push::RelayConfig::from_env();
    let picker = whelk_server::oauth::picker::PickerConfig::from_env();
    let mut upstreams = whelk_server::upstream::UpstreamRegistry::from_env();
    let model_host = whelk_server::config::ModelHostConfig::from_env();
    let model_host_registered = whelk_server::model_host::register(&model_host, &mut upstreams);
    let host_pick =
        whelk_server::route_table::HostPick::from_env(&model_host, model_host_registered);
    let routes = whelk_server::route_table::RouteTable::from_env(&upstreams, host_pick.as_ref());

    let hooks = match whelk_server::hooks::HookSet::from_env() {
        Ok(hooks) => hooks,
        Err(why) => {
            log_error!("{why}");
            return Err(why.into());
        }
    };

    match whelk_server::model_timeouts::ModelTimeouts::from_env() {
        Ok(timeouts) => whelk_server::model_timeouts::install(timeouts),
        Err(why) => {
            log_error!("{why}");
            return Err(why.into());
        }
    }

    match whelk_server::redact::Redactor::from_env() {
        Ok(redactor) => whelk_server::redact::install(redactor),
        Err(why) => {
            log_error!("{why}");
            return Err(why.into());
        }
    }

    let persist_personal = match whelk_server::session_log::persist_personal_from_env() {
        Ok(on) => on,
        Err(why) => {
            log_error!("{why}");
            return Err(why.into());
        }
    };

    let rules = match whelk_server::rules::Ruleset::from_env() {
        Ok(rules) => rules,
        Err(why) => {
            log_error!("{why}");
            return Err(why.into());
        }
    };

    let brain = whelk_server::brain::configured();
    let ingress = whelk_server::ingress::Config::from_env();
    for name in whelk_server::oauth::provider::secret_env_names() {
        std::env::remove_var(name);
    }
    for name in whelk_server::upstream::UpstreamRegistry::secret_env_names() {
        std::env::remove_var(name);
    }
    whelk_connectors::cloudflare_search::install_token_from_env();
    for name in whelk_connectors::cloudflare_search::secret_env_names() {
        std::env::remove_var(name);
    }
    let offsite = whelk_server::backup::Offsite::from_env();
    let mail = match whelk_server::mail_relay::Relay::from_env() {
        Ok(mail) => mail,
        Err(why) => {
            log_error!("{why}");
            return Err(why.into());
        }
    };
    for suffix in whelk_server::mail_relay::SECRET_SETTINGS {
        std::env::remove_var(format!("WHELK_SERVER_{suffix}"));
        std::env::remove_var(format!("WHELK_DAEMON_{suffix}"));
    }
    for suffix in whelk_server::backup::SECRET_SETTINGS {
        std::env::remove_var(format!("WHELK_SERVER_{suffix}"));
        std::env::remove_var(format!("WHELK_DAEMON_{suffix}"));
    }
    let mcp_servers = whelk_server::named_mcp::NamedMcpServers::from_env();
    log::withhold(
        mcp_servers
            .bearer_env_names()
            .into_iter()
            .filter_map(|name| std::env::var(name).ok()),
    );

    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run(
            config,
            oauth,
            relay,
            picker,
            upstreams,
            routes,
            (model_host, model_host_registered),
            (rules, persist_personal),
            hooks,
            level,
            env_report,
            (mcp_servers, brain, ingress, offsite),
            mail,
        ))
}

#[allow(clippy::too_many_arguments)]
async fn run(
    config: HubConfig,
    oauth: whelk_server::oauth::provider::OAuthConfig,
    relay: Option<whelk_server::push::RelayConfig>,
    picker: Option<whelk_server::oauth::picker::PickerConfig>,
    upstreams: whelk_server::upstream::UpstreamRegistry,
    routes: whelk_server::route_table::RouteTable,
    (model_host, model_host_registered): (whelk_server::config::ModelHostConfig, bool),
    (rules, persist_personal): (whelk_server::rules::Ruleset, bool),
    hooks: whelk_server::hooks::HookSet,
    level: log::Level,
    env_report: whelk_server::config::EnvReport,
    (mcp_servers, brain, ingress, offsite): (
        whelk_server::named_mcp::NamedMcpServers,
        Option<(String, Option<String>)>,
        whelk_server::ingress::Config,
        whelk_server::backup::Offsite,
    ),
    mail: Option<whelk_server::mail_relay::Relay>,
) -> Result<(), Box<dyn std::error::Error>> {
    let bind = config.bind;
    // Every route needs the token, and a guessable one is no token. The site
    // has said "the server refuses to start without a token" since before
    // this was true; a loopback bind used to warn and carry on with the
    // built-in "dev-token", which was one stderr line and a public bearer.
    if config.using_insecure_token() {
        log_error!(
            "refusing to start with an insecure bearer token (blank or the built-in \"dev-token\"). Every request needs this token, so a guessable one lets anyone drive code execution on this machine. Set WHELK_SERVER_TOKEN to a secret (`openssl rand -hex 32`) and retry."
        );
        std::process::exit(1);
    }

    let turn_semaphore = Arc::new(Semaphore::new(config.max_concurrent_turns));
    let push_relay = relay;
    let push_devices = whelk_server::push::DeviceRegistry::from_env();
    let waker: whelk_server::session::Waker = std::sync::Arc::new(whelk_server::push::waker(
        push_devices.clone(),
        push_relay.clone(),
    ));

    let mut overlay = whelk_server::config::OverlayConfig::from_env();
    let overlay_key = resolve_overlay_key(&mut overlay);

    let sessions_dir = whelk_server::session_log::SessionLogDir::from_env();
    let retention = whelk_server::session_log::Retention::from_env();
    let products = whelk_server::products::Products::from_env();
    products.set_server_port(bind.port());
    for problem in &offsite.problems {
        log_warn!("off-host backup: {problem}");
    }
    products.set_offsite(offsite);
    let sessions = SessionStore::new()
        .with_tools(Arc::new(whelk_server::tool_review::ToolReview::open(
            whelk_server::tool_review::ToolReview::path_from_env(),
            &brought_mcp_names(&mcp_servers),
        )))
        .with_log_dir(sessions_dir.clone())
        .with_personal_persistence(persist_personal)
        .with_rules(rules)
        .with_audit(whelk_server::decision_audit::DecisionAudit::from_env())
        .with_hooks(hooks)
        .with_access(whelk_server::config::access_policy())
        .with_waker(Some(waker.clone()));
    let brain = Arc::new(whelk_server::brain::BrainHost::resolved(
        brain,
        products.clone(),
        sessions.access_policy(),
    ));
    let sessions = sessions
        .with_brain(Some(Arc::clone(&brain)))
        .with_grants(whelk_server::connector_grants::GrantStore::in_home());
    let state = Arc::new(AppState {
        config,
        sessions,
        turn_semaphore,
        token_store: whelk_server::oauth::store::TokenStore::new(),
        auth_flows: Arc::new(Semaphore::new(whelk_server::http::MAX_INFLIGHT_AUTH_FLOWS)),
        oauth,
        picker,
        gateway: whelk_server::config::GatewayConfig::from_env(),
        decision_audit: whelk_server::decision_audit::DecisionAudit::from_env(),
        gateway_pool: whelk_server::gateway_pool::GatewayPool::new(),
        plugin_manager: whelk_server::plugin_manager::PluginManager::new(),
        picked_files: whelk_server::oauth::picker::PickedFileStore::from_env(),
        push_devices,
        push_relay,
        proxy: {
            let ladder = whelk_server::route_table::Ladder::from_env(&upstreams);
            whelk_server::proxy::ProxyState::with_routes(upstreams, routes).with_ladder(ladder)
        },
        pick_tickets: whelk_server::oauth::picker::TicketStore::new(),
        overlay_peers: whelk_server::overlay::PeerRegistry::from_env(),
        overlay,
        overlay_device: std::sync::Arc::new(whelk_server::overlay::WgCommand),
        licensing: whelk_server::licensing::Licensing::open(whelk_server::licensing::state_path()),
        partner_rate: whelk_server::http::PartnerRate::default(),
        env_report,
        model_pulls: whelk_server::model_store::Pulls::default(),
        model_host: whelk_server::model_host::HostStatus::default(),
        sync_store: whelk_server::sync_store::SyncStore::from_env(),
        sync_links: whelk_server::sync_store::LinkRelay::default(),
        mcp_servers,
        enterprise: whelk_server::enterprise::Enterprise::default(),
        products,
        ingress: Arc::new(whelk_server::ingress::Ingress::open(ingress)),
        work_root: whelk_server::git_workspace::work_root(),
    });
    whelk_server::enterprise::start_from_env(&state);

    if state.overlay.enabled {
        if state.overlay.manage_interface {
            if let Some(key) = &overlay_key {
                match whelk_server::overlay::bring_up(
                    &state.overlay.interface,
                    key,
                    state.overlay.listen_port,
                ) {
                    Ok(iface) => log_info!(
                        "private network: interface {iface} is up on listen port {}",
                        state.overlay.listen_port
                    ),
                    Err(reason) => log_warn!(
                        "private network: could not bring up {}: {reason}. Peers will not connect until the interface is up.",
                        state.overlay.interface
                    ),
                }
            }
        }
        let peers = match state.overlay_peers.peers() {
            Ok(peers) => peers,
            Err(reason) => {
                log_warn!("private network roster: {reason}");
                Vec::new()
            }
        };
        match state
            .overlay_device
            .apply(&state.overlay.interface, &peers)
        {
            Ok(()) => log_info!(
                "private network on {}: {} peer(s) applied from the roster",
                state.overlay.interface,
                peers.len()
            ),
            Err(reason) => log_warn!(
                "the private network's roster holds {} peer(s) and {} would not take them: {reason}. Devices will report themselves on a network that drops their packets until this is fixed.",
                peers.len(),
                state.overlay.interface
            ),
        }
    }

    let restored = state
        .sessions
        .restore_hosted(Some(state.config.token.clone()));
    if !restored.is_empty() {
        log_info!(
            "{} hosted session(s) restored from {}",
            restored.len(),
            sessions_dir.root().display()
        );
    }
    let live: std::collections::HashSet<String> = restored
        .iter()
        .map(|(session, _, _)| session.id.clone())
        .collect();
    let swept = whelk_server::git_workspace::sweep(&state.work_root, &live);
    if swept > 0 {
        log_info!("removed {swept} clone(s) that no restored session owns");
    }
    log_info!("{}", whelk_tools::work_user_report());
    let in_use: std::collections::HashSet<std::path::PathBuf> = restored
        .iter()
        .map(|(session, _, _)| session.workspace_root())
        .collect();
    let released = whelk_tools::sweep_work_user(&in_use);
    if released > 0 {
        log_info!("removed the work user's access to {released} workspace(s) that no restored session uses");
    }
    tokio::spawn(async {
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        loop {
            tick.tick().await;
            log::flush_repeats();
        }
    });
    whelk_server::http::resume_restored(&state, restored);
    tokio::spawn(sweep_hosted_sessions(state.clone(), retention));

    tokio::spawn(refresh_pull(state.clone()));

    tokio::spawn(whelk_server::habits::run_scanner(state.clone()));

    if let Some(interval) = whelk_server::brief::interval_from_env() {
        log_info!(
            "the scheduled brief runs every {} s and wakes you when a session waits",
            interval.as_secs()
        );
        tokio::spawn(whelk_server::brief::run(
            state.clone(),
            interval,
            waker.clone(),
        ));
    }

    if model_host_registered {
        tokio::spawn(whelk_server::model_host::supervise(
            model_host,
            state.model_pulls.clone(),
            state.model_host.clone(),
        ));
    }

    let operator_embed = std::env::var("WHELK_EMBED_URL").ok();
    if let Some(embed_host) =
        whelk_server::config::default_embedding_host(operator_embed.as_deref())
    {
        let url = whelk_server::config::ModelHostConfig::embed_url_for(embed_host.port);
        std::env::set_var("WHELK_EMBED_URL", &url);
        std::env::set_var("WHELK_EMBED_MODEL", whelk_server::config::EMBED_MODEL);
        log_info!(
            "default embeddings serve on-perimeter at {url} with {}, so memory, doc_qa and notebooks work with no setup. Set WHELK_EMBED_URL to point at your own.",
            whelk_server::config::EMBED_MODEL
        );
        tokio::spawn(whelk_server::model_host::supervise(
            embed_host,
            state.model_pulls.clone(),
            whelk_server::model_host::HostStatus::default(),
        ));
    }

    let listener = TcpListener::bind(bind).await?;
    if let Some(relay) = mail {
        let at = std::net::SocketAddr::new(bind.ip(), relay.listen_port);
        let smtp = TcpListener::bind(at).await.map_err(|e| {
            log_error!("the mail relay could not listen on {at}: {e}. Free the port, or set WHELK_SERVER_MAIL_RELAY_PORT to another port.");
            e
        })?;
        state.products.set_mail_port(relay.listen_port);
        log_info!(
            "mail relay on smtp://{at}, through {}:{}",
            relay.upstream.host,
            relay.upstream.port
        );
        tokio::spawn(whelk_server::mail_relay::serve(
            smtp,
            state.products.clone(),
            Arc::new(relay.upstream),
        ));
    }
    let swept = state.products.sweep_partial_uploads();
    if swept > 0 {
        log_info!("removed {swept} partial LFS upload(s) left in the product mirrors");
    }
    let hosted = state.products.start_all();
    if hosted > 0 {
        log_info!(
            "{hosted} product(s) started from {}",
            whelk_server::products::default_root().display()
        );
    }
    let products = state.products.clone();
    state.ingress.clone().start(products.clone()).await;
    tokio::spawn(whelk_server::backup::retry_forever(products.clone()));
    tokio::spawn(ingest_brain(brain, state.clone()));
    log_info!("on http://{bind} (bearer auth on; loopback unless WHELK_SERVER_HOST is set)");
    log_debug!(
        "logging at {level:?}. Concurrent turns capped at {}. Gateway {}. Push relay {}.",
        state.config.max_concurrent_turns,
        if state.gateway.enabled { "on" } else { "off" },
        if state.push_relay.is_some() {
            "configured"
        } else {
            "absent"
        },
    );

    tokio::select! {
        _ = shutdown_signal() => {
            log_info!("shutting down");
        }
        _ = serve(state, listener) => {}
    }
    whelk_tools::jobs::stop_every_job();
    products.stop_all().await;

    Ok(())
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs() as i64)
        .unwrap_or(0)
}

async fn ingest_brain(brain: Arc<whelk_server::brain::BrainHost>, state: Arc<AppState>) {
    use whelk_server::brain::Feed;
    let (feeds, warnings) = Feed::parse(whelk_server::config::setting("BRAIN_SOURCES").as_deref());
    for warning in warnings {
        log_warn!("{warning}");
    }
    if feeds.is_empty() {
        return;
    }
    let global = whelk_server::config::setting("BRAIN_INGEST_SECS")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|secs| *secs >= 60)
        .unwrap_or(3600);
    let cursors = Arc::new(whelk_server::brain::Cursors::at(
        whelk_server::brain::Cursors::default_path(),
    ));
    // github and files ingest raw on the global interval; each connector feed
    // is summarized on its own interval.
    let (connector_feeds, sync_feeds): (Vec<Feed>, Vec<Feed>) = feeds
        .into_iter()
        .partition(|feed| matches!(feed, Feed::Connector { .. }));
    let sync_feeds = Arc::new(sync_feeds);
    let base = connector_feeds
        .iter()
        .filter_map(Feed::every)
        .chain(std::iter::once(global))
        .min()
        .unwrap_or(global)
        .max(60);
    loop {
        if let Some(current) = brain.current() {
            if !sync_feeds.is_empty() {
                let (feeds, cursors, sync_brain) = (
                    Arc::clone(&sync_feeds),
                    Arc::clone(&cursors),
                    Arc::clone(&current),
                );
                let report = tokio::task::spawn_blocking(move || {
                    whelk_server::brain::ingest_once(
                        &sync_brain,
                        &feeds,
                        &whelk_connectors::GhConnector::new(),
                        &cursors,
                    )
                })
                .await;
                match report {
                    Ok(lines) => log_info!("org brain ingest: {}", lines.join("; ")),
                    Err(why) => log_warn!("org brain ingest stopped: {why}"),
                }
            }
            for feed in &connector_feeds {
                let key = feed.key();
                let interval = feed.every().unwrap_or(global) as i64;
                if now_secs() - cursors.last_run(&key) < interval {
                    continue;
                }
                let connector = whelk_server::connectors::google_workspace_connector();
                match whelk_server::brain::ingest_connector_feed(
                    &current,
                    &state.proxy,
                    feed,
                    &connector,
                    &cursors,
                )
                .await
                {
                    Ok(count) => {
                        log_info!("org brain connector ingest: {key} wrote {count} digest(s)")
                    }
                    Err(why) => log_warn!("org brain connector ingest ({key}): {why}"),
                }
                let _ = cursors.note_run(&key, now_secs());
            }
        }
        tokio::time::sleep(std::time::Duration::from_secs(base)).await;
    }
}

#[cfg(unix)]
async fn shutdown_signal() {
    use tokio::signal::unix::{signal, SignalKind};
    match signal(SignalKind::terminate()) {
        Ok(mut terminate) => {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = terminate.recv() => {}
            }
        }
        Err(_) => {
            let _ = tokio::signal::ctrl_c().await;
        }
    }
}

#[cfg(not(unix))]
async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}

const PULL_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const PULL_FIRST_DELAY: Duration = Duration::from_secs(30);

fn resolve_overlay_key(overlay: &mut whelk_server::config::OverlayConfig) -> Option<String> {
    if !overlay.enabled || !overlay.manage_interface {
        return None;
    }
    let path = whelk_server::overlay::server_key_path();
    let key = match whelk_server::overlay::ensure_server_key(&path) {
        Ok(key) => key,
        Err(reason) => {
            log_warn!(
                "private network: could not prepare the server key: {reason}. The network stays off."
            );
            overlay.enabled = false;
            return None;
        }
    };
    match whelk_core::overlay_public_key_for(key.clone()) {
        Ok(public) => {
            overlay.public_key = public;
            Some(key)
        }
        Err(reason) => {
            log_warn!(
                "private network: the minted key did not derive a public key: {reason:?}. The network stays off."
            );
            overlay.enabled = false;
            None
        }
    }
}

async fn refresh_pull(state: Arc<AppState>) {
    let account_url = whelk_server::config::account_url();
    tokio::time::sleep(PULL_FIRST_DELAY).await;
    loop {
        pull_once(&state, &account_url).await;
        tokio::time::sleep(PULL_INTERVAL).await;
    }
}

async fn pull_once(state: &Arc<AppState>, account_url: &str) {
    let Some(pull_token) = state.licensing.pull_token() else {
        return;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let Some(fetched) = whelk_server::pull::fetch_license(account_url, &pull_token).await else {
        return;
    };
    let current = state.licensing.license_token();
    let Some(token) =
        whelk_server::licensing::newer_license(current.as_deref(), &fetched, now, |t, n| {
            whelk_core::seat::verify_org_license(t, n).is_ok()
        })
    else {
        return;
    };
    match state.licensing.store_license(&token, None, now) {
        Ok(()) => log_info!(
            "pulled a renewed org license and stored it for the Enterprise module-load gate"
        ),
        Err(err) => log_warn!("a pulled license was refused: {err}"),
    }
}

async fn sweep_hosted_sessions(
    state: Arc<AppState>,
    retention: whelk_server::session_log::Retention,
) {
    loop {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let removed = state.sessions.sweep_retention(retention, now);
        if !removed.is_empty() {
            log_info!(
                "{} pulled session log(s) past retention removed",
                removed.len()
            );
        }
        let managed = whelk_server::managed_policy::in_force()
            .and_then(|policy| whelk_core::policy::policy_retention_cutoff_ms(policy, now))
            .map(|cutoff| state.sessions.prune_past_window(cutoff))
            .unwrap_or_default();
        for id in &managed {
            state
                .enterprise
                .session_audit("session_end", id, Some("managed-retention"));
        }
        if !managed.is_empty() {
            log_info!(
                "{} session(s) past the retention window of the managed policy removed",
                managed.len()
            );
        }
        tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
    }
}

fn brought_mcp_names(named: &whelk_server::named_mcp::NamedMcpServers) -> Vec<String> {
    let remote = whelk_connectors::remote_mcp::RemoteMcpConnector::configured()
        .into_iter()
        .map(|(id, _)| id);
    let stdio = whelk_connectors::mcp::McpConnector::configured_stdio()
        .into_iter()
        .map(|(id, _, _)| id);
    named
        .names()
        .into_iter()
        .chain(remote)
        .chain(stdio)
        .collect()
}
