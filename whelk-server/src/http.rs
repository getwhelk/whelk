use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::{Method, Request, Response, StatusCode};
use tokio::sync::Semaphore;
use tokio_stream::wrappers::ReceiverStream;
use tokio_stream::StreamExt;

use crate::approval::PolicyExt;
use crate::config::HubConfig;
use crate::lock::LockRecover;
use crate::model::{run_scheduler, run_worker};
use crate::session::{LoggedEvent, PermissionReply, Session, SessionStore, MAX_CONCURRENT_LOOPS};

pub struct AppState {
    pub config: HubConfig,
    pub sessions: SessionStore,
    pub turn_semaphore: Arc<Semaphore>,
    pub token_store: crate::oauth::store::TokenStore,
    pub auth_flows: Arc<Semaphore>,
    pub oauth: crate::oauth::provider::OAuthConfig,
    pub picker: Option<crate::oauth::picker::PickerConfig>,
    pub gateway: crate::config::GatewayConfig,
    pub decision_audit: crate::decision_audit::DecisionAudit,
    pub gateway_pool: crate::gateway_pool::GatewayPool,
    pub plugin_manager: crate::plugin_manager::PluginManager,
    pub picked_files: crate::oauth::picker::PickedFileStore,
    pub push_devices: crate::push::DeviceRegistry,
    pub push_relay: Option<crate::push::RelayConfig>,
    pub proxy: crate::proxy::ProxyState,
    pub pick_tickets: crate::oauth::picker::TicketStore,
    pub overlay_peers: crate::overlay::PeerRegistry,
    pub overlay: crate::config::OverlayConfig,
    pub overlay_device: Arc<dyn crate::overlay::WireGuardDevice>,
    pub licensing: crate::licensing::Licensing,
    pub partner_rate: PartnerRate,
    /// What the environment said at startup. `/config` answers from this
    /// rather than from the environment, which no longer holds the secret
    /// names by the time anybody asks.
    pub env_report: crate::config::EnvReport,
    pub model_pulls: crate::model_store::Pulls,
    pub model_host: crate::model_host::HostStatus,
    pub sync_store: crate::sync_store::SyncStore,
    pub sync_links: crate::sync_store::LinkRelay,
    pub mcp_servers: crate::named_mcp::NamedMcpServers,
    pub enterprise: crate::enterprise::Enterprise,
    pub products: crate::products::Products,
    pub ingress: Arc<crate::ingress::Ingress>,
    pub work_root: std::path::PathBuf,
}

#[derive(Default)]
pub struct PartnerRate {
    windows: std::sync::Mutex<std::collections::HashMap<(String, i64), (i64, u32)>>,
}

impl PartnerRate {
    pub fn allow(&self, partner: &str, iat_key: i64, limit: u32, now: i64) -> bool {
        let minute = now / 60;
        let mut w = self.windows.lock_recover();
        w.retain(|_, (at, _)| *at >= minute - 1);
        if limit == 0 {
            return true;
        }
        let entry = w
            .entry((partner.to_string(), iat_key))
            .or_insert((minute, 0));
        if entry.0 != minute {
            *entry = (minute, 0);
        }
        if entry.1 >= limit {
            return false;
        }
        entry.1 += 1;
        true
    }
}

fn partner_rate_limited(scope: &whelk_core::seat::PartnerScope) -> Response<ResponseBody> {
    json(
        StatusCode::TOO_MANY_REQUESTS,
        serde_json::json!({
            "error": {
                "message": format!(
                    "This partner credential allows {} calls a minute.",
                    scope.rate_per_min
                ),
                "type": "rate_limit_error",
            }
        }),
    )
}

pub const MAX_INFLIGHT_AUTH_FLOWS: usize = 4;

const MAX_LOOP_ITERATIONS: u64 = 1000;

const PROTOCOL: u32 = 1;

const MIN_SCHEDULE_INTERVAL_SECS: u64 = 10;
const MAX_SCHEDULE_INTERVAL_SECS: u64 = 86_400;

const MCP_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

pub(crate) type ResponseBody = BoxBody<Bytes, std::io::Error>;

pub async fn handle(
    state: Arc<AppState>,
    req: Request<Incoming>,
) -> Result<Response<ResponseBody>, Infallible> {
    let facts = crate::request_log::start(req.method().as_str(), loggable_path(req.uri().path()));
    let Ok(response) = crate::request_log::scope(facts.clone(), route(state, req)).await;
    let status = response.status().as_u16();
    let (parts, body) = response.into_parts();
    Ok(Response::from_parts(
        parts,
        crate::request_log::Logged::new(body, facts, status).boxed(),
    ))
}

/// The local address a connection arrived on, set by the accept loop. A server
/// bound to `0.0.0.0` learns which interface it was reached on only here.
#[derive(Debug, Clone, Copy)]
pub struct ReachedOn(pub SocketAddr);

fn reached_on(req: &Request<Incoming>, bind: SocketAddr) -> SocketAddr {
    req.extensions()
        .get::<ReachedOn>()
        .map(|it| it.0)
        .unwrap_or(bind)
}

async fn route(
    state: Arc<AppState>,
    req: Request<Incoming>,
) -> Result<Response<ResponseBody>, Infallible> {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let query = req.uri().query().map(str::to_string);
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let reached = reached_on(&req, state.config.bind);

    if method == Method::GET && parts == ["admin"] {
        // Before the bearer, a server with the page off says what a server with
        // discovery off says: nothing, not even that it is Whelk.
        return Ok(if crate::admin::enabled() {
            html(&crate::admin::page())
        } else {
            json(
                StatusCode::NOT_FOUND,
                serde_json::json!({ "error": "not found" }),
            )
        });
    }

    if method == Method::GET && parts == [".well-known", "whelk"] {
        return Ok(if discovery_enabled() {
            discovery()
        } else {
            json(
                StatusCode::NOT_FOUND,
                serde_json::json!({ "error": "not found" }),
            )
        });
    }

    if parts == ["healthz"] {
        if !healthz_enabled() {
            return Ok(json(
                StatusCode::NOT_FOUND,
                serde_json::json!({ "error": "not found" }),
            ));
        }
        if method != Method::GET {
            return Ok(json(
                StatusCode::METHOD_NOT_ALLOWED,
                serde_json::json!({ "error": "only GET is supported here" }),
            ));
        }
        return Ok(json(StatusCode::OK, serde_json::json!({ "status": "ok" })));
    }

    if let ["products", name, "git", rest @ ..] = parts.as_slice() {
        crate::request_log::note(|record| record.caller = format!("product:{name}"));
        return Ok(crate::git_mirror::serve(&state.products, req, name, rest).await);
    }

    if let ["products", name, "backups", rest @ ..] = parts.as_slice() {
        crate::request_log::note(|record| record.caller = format!("product:{name}"));
        return Ok(crate::backup::serve_product(&state.products, req, name, rest).await);
    }
    if let ["backups", "paired", rest @ ..] = parts.as_slice() {
        crate::request_log::note(|record| record.caller = "backup-peer".to_string());
        return Ok(crate::backup::serve_paired(&state.products, req, rest).await);
    }

    if let ["products", name, "push", rest @ ..] = parts.as_slice() {
        crate::request_log::note(|record| record.caller = format!("product:{name}"));
        return Ok(product_push(&state, req, name, rest).await);
    }

    if let ["products", name, "runs", rest @ ..] = parts.as_slice() {
        crate::request_log::note(|record| record.caller = format!("product:{name}"));
        return Ok(product_runs(&state, req, name, rest, query.as_deref()).await);
    }

    let is_operator = authorized(&req, &state.config.token);
    let member_token_present = !is_operator
        && bearer(&req).is_some_and(|token| {
            constant_time_eq(
                token.as_bytes(),
                member_token(&state.config.token).as_bytes(),
            )
        });
    let seat_subject = if is_operator || member_token_present {
        None
    } else {
        bearer(&req).and_then(|token| state.licensing.seat_subject(token, now_unix()))
    };
    if parts == ["ready"] {
        if method != Method::GET {
            return Ok(json(
                StatusCode::METHOD_NOT_ALLOWED,
                serde_json::json!({ "error": "only GET is supported here" }),
            ));
        }
        // The client reads this before the first message to show green, "model
        // still loading", or "refused: <fix>". The server is reachable because
        // the request arrived; auth says whether the credential is accepted;
        // the model host is withheld until the caller authenticates.
        let authed = is_operator || member_token_present || seat_subject.is_some();
        let model_host = authed.then(|| state.model_host.report());
        return Ok(json(
            StatusCode::OK,
            serde_json::json!({
                "reachable": true,
                "auth": authed,
                "model_host": model_host,
            }),
        ));
    }

    let may_sign_on = !is_operator && !member_token_present;
    if parts.first() == Some(&crate::enterprise::ROUTE_PREFIX) {
        let subject = match (seat_subject, bearer(&req)) {
            (None, Some(credential)) if may_sign_on => enterprise_subject(&state, credential).await,
            (subject, _) => subject,
        };
        let caller = serde_json::json!({ "operator": is_operator, "subject": subject });
        return Ok(state.enterprise.forward(req, caller).await);
    }
    let product_inference = !is_operator
        && parts.first() == Some(&"v1")
        && bearer(&req).is_some_and(|token| state.products.admits(token));
    let mut member_ok = product_inference
        || (is_member_route(&method, &parts) && (member_token_present || seat_subject.is_some()));
    let mut session_scope: Option<SessionScope> = if is_operator {
        Some(SessionScope::All)
    } else {
        seat_subject.clone().map(SessionScope::Seat)
    };
    let mut partner_scope: Option<whelk_core::seat::PartnerScope> = None;
    if !is_operator && !member_ok {
        let is_pick_post = method == Method::POST
            && parts.len() == 3
            && parts[0] == "connectors"
            && parts[2] == "picked";
        let redeemed = is_pick_post
            && bearer(&req)
                .map(|token| {
                    state.pick_tickets.redeem(
                        token,
                        parts[1],
                        now_unix(),
                        crate::oauth::picker::TicketPurpose::Pick,
                    )
                })
                .unwrap_or(false);
        let is_auth_page = method == Method::GET
            && parts.len() == 3
            && parts[0] == "connectors"
            && parts[2] == "auth";
        let redeemed = redeemed
            || (is_auth_page
                && query_parameter(query.as_deref(), "ticket")
                    .map(|token| {
                        state.pick_tickets.redeem(
                            &token,
                            parts[1],
                            now_unix(),
                            crate::oauth::picker::TicketPurpose::Auth,
                        )
                    })
                    .unwrap_or(false));
        let is_seat_accept = method == Method::POST && parts == ["seat", "accept"];
        let is_grant_renewal = method == Method::POST && parts == ["partner", "grant", "renew"];
        if !is_seat_accept && !is_grant_renewal && !redeemed {
            partner_scope = bearer(&req)
                .filter(|_| partner_route_allowed(&parts))
                .and_then(|token| {
                    let scope = state.licensing.check_partner_grant(token, now_unix()).ok();
                    partner_scope_for(scope, &parts)
                });
            if let Some(scope) = &partner_scope {
                if !state.partner_rate.allow(
                    &scope.partner,
                    scope.iat,
                    scope.rate_per_min,
                    now_unix(),
                ) {
                    return Ok(partner_rate_limited(scope));
                }
            }
            let signed_on = match (partner_scope.is_none() && may_sign_on, bearer(&req)) {
                (true, Some(credential)) => enterprise_subject(&state, credential).await,
                _ => None,
            };
            if let Some(subject) = signed_on.filter(|_| is_member_route(&method, &parts)) {
                session_scope = Some(SessionScope::Seat(subject));
                member_ok = true;
            }
            if partner_scope.is_none() && !member_ok {
                return Ok(json(
                    StatusCode::UNAUTHORIZED,
                    serde_json::json!({
                        "error": "the bearer token this request carried is not this server's. Pair the app with this server again, or check WHELK_SERVER_TOKEN in server.env."
                    }),
                ));
            }
        }
    }

    let caller = match (&partner_scope, &session_scope) {
        (Some(scope), _) => format!("partner:{}", scope.partner),
        _ if is_operator => "operator".to_string(),
        (_, Some(SessionScope::Seat(subject))) => format!("seat:{subject}"),
        _ if product_inference => "product".to_string(),
        _ if member_ok => "member".to_string(),
        _ => "anonymous".to_string(),
    };
    crate::request_log::note(|record| record.caller = caller);

    if parts.first() == Some(&"tools") {
        return Ok(crate::tool_routes::serve(&state, &method, &parts[1..], req).await);
    }

    if parts.first() == Some(&"admin") {
        match (&method, &parts[1..]) {
            (&Method::GET, ["models"]) => return Ok(admin_models(&state)),
            (&Method::POST, ["models", "pull"]) => return Ok(admin_model_pull(&state, req).await),
            (&Method::DELETE, ["models", repo @ ..]) if !repo.is_empty() => {
                return Ok(admin_model_remove(&state, repo));
            }
            _ => {}
        }
        if !crate::admin::enabled() {
            return Ok(json(
                StatusCode::NOT_FOUND,
                serde_json::json!({
                    "error": "this server is not configured to serve a settings page. Set WHELK_ADMIN_ENABLED=1 to turn it on."
                }),
            ));
        }
        return Ok(match (&method, &parts[1..]) {
            (&Method::GET, ["settings"]) => json(StatusCode::OK, crate::admin::state(&reached)),
            (&Method::POST, ["settings"]) => write_settings(&state, req).await,
            (&Method::POST, ["qr"]) => admin_qr(req).await,
            (&Method::GET, ["pair"]) => admin_pair(&state, &reached),
            (&Method::GET, ["update"]) => json(StatusCode::OK, crate::update_check::report().await),
            (&Method::GET, ["connectors"]) => admin_connectors(&state, &reached),
            (&Method::GET, ["connectors", "browser", "detect"]) => {
                json(StatusCode::OK, crate::connector_setup::browser_report())
            }
            (&Method::POST, ["connectors", "github", "token"]) => admin_github_token(req).await,
            (&Method::GET, ["connectors", "github", "ssh-key"]) => admin_github_ssh_key(),
            (&Method::POST, ["connectors", "github", "ssh-key"]) => {
                admin_github_ssh_key_upload(req).await
            }
            (&Method::GET, ["connectors", "memory", "entries"]) => admin_memory_entries(),
            (&Method::DELETE, ["connectors", "memory", "entries", id]) => admin_memory_forget(id),
            (&Method::GET, ["connectors", "brain", "episodes"]) => admin_brain_episodes(&state),
            (&Method::DELETE, ["connectors", "brain", "episodes", uuid]) => {
                admin_brain_forget(&state, uuid)
            }
            (&Method::GET, ["connectors", "style-profile"]) => admin_style_profile(),
            (&Method::POST, ["connectors", "style-profile"]) => admin_style_profile_edit(req).await,
            (&Method::POST, ["connectors", "style-profile", "rebuild"]) => {
                admin_style_profile_rebuild(&state).await
            }
            (&Method::DELETE, ["connectors", "style-profile"]) => admin_style_profile_delete(),
            (&Method::GET, ["agent", "instructions"]) => admin_agent_instructions(),
            (&Method::POST, ["agent", "instructions"]) => admin_set_agent_instructions(req).await,
            (&Method::POST, ["connectors", id, "check"]) => {
                admin_connector_check(id.to_string(), req).await
            }
            (&Method::GET, ["mcp", "servers"]) => {
                json(StatusCode::OK, state.mcp_servers.admin_listing())
            }
            (&Method::POST, ["mcp", "servers"]) => admin_mcp_add(req).await,
            (&Method::DELETE, ["mcp", "servers", id]) => admin_mcp_remove(id),
            (&Method::GET, ["products"]) => json(StatusCode::OK, state.products.report()),
            (&Method::POST, ["products"]) => admin_product_add(&state, req).await,
            (&Method::DELETE, ["products", name]) => admin_product_remove(&state, name).await,
            (&Method::GET, ["products", name, "log"]) => admin_product_log(&state, name),
            (&Method::POST, ["products", name, "secrets", key]) => {
                admin_product_secret_set(&state, name, key, req).await
            }
            (&Method::DELETE, ["products", name, "secrets", key]) => {
                admin_product_secret_remove(&state, name, key).await
            }
            (&Method::POST, ["tools", "sources"]) => {
                crate::tool_routes::add_source(&state, req).await
            }
            (&Method::DELETE, ["tools", "sources", id]) => {
                crate::tool_routes::remove_source(&state, id).await
            }
            (&Method::GET, ["ingress"]) => json(StatusCode::OK, state.ingress.report()),
            (&Method::POST, ["ingress"]) => admin_ingress_add(&state, req).await,
            (&Method::DELETE, ["ingress", host]) => match state.ingress.remove(host) {
                Ok(()) => json(StatusCode::OK, serde_json::json!({ "removed": host })),
                Err(why) => product_refusal(why),
            },
            (&Method::GET, ["products", name, "backups"]) => {
                crate::backup::admin_list(&state.products, name)
            }
            (&Method::POST, ["products", name, "restore"]) => match read_json(req).await {
                Ok(body) => crate::backup::admin_restore(&state.products, name, &body).await,
                Err(refusal) => refusal.response(),
            },
            (&Method::GET, ["backups"]) => crate::backup::admin_report(&state.products),
            (&Method::POST, ["backups", "pair"]) => match read_json(req).await {
                Ok(body) => crate::backup::admin_pair(&state.products, &body),
                Err(refusal) => refusal.response(),
            },
            _ => json(
                StatusCode::NOT_FOUND,
                serde_json::json!({ "error": "no such settings route" }),
            ),
        });
    }

    if parts.first() == Some(&"v1") {
        if !state.proxy.enabled() {
            return Ok(json(
                StatusCode::NOT_FOUND,
                serde_json::json!({
                    "error": {
                        "message": "this server routes no inference. Set WHELK_MODEL_HOST_MODEL to serve a model on this server, or set WHELK_UPSTREAMS and WHELK_UPSTREAM_<NAME>_URL to point it at a runtime that you run.",
                        "type": "invalid_request_error",
                    }
                }),
            ));
        }
        return Ok(match (&method, &parts[1..]) {
            (&Method::GET, ["models"]) => crate::proxy::models(&state.proxy, partner_scope).await,
            (&Method::GET, ["models", id @ ..]) if !id.is_empty() => {
                crate::proxy::model(&state.proxy, &id.join("/"), partner_scope).await
            }
            (&Method::POST, ["chat", "completions"]) => {
                crate::proxy::completion(&state.proxy, "/chat/completions", req, partner_scope)
                    .await
            }
            (&Method::POST, ["messages"]) => {
                crate::proxy::messages(&state.proxy, req, partner_scope).await
            }
            (&Method::GET, ["chat", "turns", turn]) => {
                crate::proxy::resume(&state.proxy, turn, query.as_deref(), bearer(&req)).await
            }
            (&Method::DELETE, ["chat", "turns", turn]) => {
                crate::proxy::cancel(&state.proxy, turn, bearer(&req))
            }
            (&Method::POST, ["embeddings"]) => {
                crate::proxy::completion(&state.proxy, "/embeddings", req, partner_scope).await
            }
            (&Method::POST, ["images", "generations"]) => {
                crate::proxy::completion(&state.proxy, "/images/generations", req, partner_scope)
                    .await
            }
            _ => json(
                StatusCode::NOT_FOUND,
                serde_json::json!({
                    "error": {
                        "message": "this server proxies /v1/models, /v1/chat/completions, /v1/messages, /v1/embeddings and /v1/images/generations.",
                        "type": "invalid_request_error",
                    }
                }),
            ),
        });
    }

    if method == Method::POST && parts == ["session"] {
        let Some(scope) = &session_scope else {
            return Ok(seat_required());
        };
        let created_by = scope.subject().map(str::to_string);
        return Ok(create_session(&state, req, created_by).await);
    }
    if parts.first() == Some(&"agents") {
        if session_scope.is_none() {
            return Ok(seat_required());
        }
        return Ok(match (&method, &parts[1..]) {
            (&Method::GET, []) => agents_list(),
            (&Method::POST, []) => agent_create(req).await,
            (&Method::GET, [id]) => agent_read(id),
            (&Method::PUT, [id]) => agent_update(id, req).await,
            (&Method::DELETE, [id]) => agent_forget(id),
            (&Method::POST, [id, "conversation"]) => agent_conversation(&state, id).await,
            (&Method::GET, [id, "memory"]) => agent_memory(id),
            (&Method::POST, [id, "memory"]) => agent_memory_add(id, req).await,
            (&Method::PUT, [id, "memory", entry]) => agent_memory_edit(id, entry, req).await,
            (&Method::DELETE, [id, "memory", entry]) => agent_memory_forget(id, entry),
            (&Method::GET, [id, "habits"]) => agent_habits(id),
            (&Method::POST, [id, "habits"]) => agent_habit_create(id, req).await,
            (&Method::DELETE, [id, "habits", habit]) => agent_habit_forget(id, habit),
            (&Method::POST, [id, "habits", habit, "pause"]) => {
                agent_habit_pause(id, habit, req).await
            }
            (&Method::POST, [id, "habits", habit, "run"]) => agent_habit_run(&state, id, habit),
            _ => json(
                StatusCode::NOT_FOUND,
                serde_json::json!({ "error": "no such agent route" }),
            ),
        });
    }
    if method == Method::POST && parts == ["session", "dsh"] {
        let Some(scope) = &session_scope else {
            return Ok(seat_required());
        };
        let created_by = scope.subject().map(str::to_string);
        return Ok(create_acp_session(&state, req, created_by, crate::acp::DSH).await);
    }
    if method == Method::POST && parts.len() == 3 && parts[0] == "session" && parts[1] == "acp" {
        let Some(scope) = &session_scope else {
            return Ok(seat_required());
        };
        let created_by = scope.subject().map(str::to_string);
        return Ok(create_acp_session(&state, req, created_by, parts[2]).await);
    }
    if method == Method::POST && parts == ["replay"] {
        let Some(scope) = &session_scope else {
            return Ok(seat_required());
        };
        let created_by = scope.subject().map(str::to_string);
        return Ok(replay(&state, req, created_by).await);
    }
    if method == Method::POST && parts == ["session", "import"] {
        let Some(scope) = &session_scope else {
            return Ok(seat_required());
        };
        let created_by = scope.subject().map(str::to_string);
        return Ok(import_session(&state, req, created_by).await);
    }
    if method == Method::POST && parts == ["playbook"] {
        let Some(scope) = &session_scope else {
            return Ok(seat_required());
        };
        let created_by = scope.subject().map(str::to_string);
        return Ok(create_playbook_run(&state, req, created_by).await);
    }
    if method == Method::GET && parts == ["events"] {
        let Some(scope) = &session_scope else {
            return Ok(seat_required());
        };
        let last_event_id = req
            .headers()
            .get("last-event-id")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<i64>().ok());
        return Ok(events(&state, query.as_deref(), scope, last_event_id));
    }
    if parts.first() == Some(&"watch") {
        if session_scope.is_none() {
            return Ok(seat_required());
        }
        if method != Method::GET {
            return Ok(json(
                StatusCode::METHOD_NOT_ALLOWED,
                serde_json::json!({ "error": "a shared session is read-only: only GET is supported here" }),
            ));
        }
        let last_event_id = req
            .headers()
            .get("last-event-id")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<i64>().ok());
        return Ok(match parts.as_slice() {
            ["watch", share] => watch_summary(&state, share).await,
            ["watch", share, "events"] => {
                watch_events(&state, share, query.as_deref(), last_event_id)
            }
            _ => no_shared_session(),
        });
    }
    if parts.first() == Some(&"license") {
        return Ok(match (&method, &parts[1..]) {
            (&Method::POST, []) => license_store(&state, req).await,
            _ => json(
                StatusCode::NOT_FOUND,
                serde_json::json!({
                    "error": "this server stores a signed org license blob with POST /license for the Enterprise module-load gate. The paid license summary, seats and renewal are served under /enterprise/* by the Enterprise module."
                }),
            ),
        });
    }
    if parts.first() == Some(&"roster") {
        return Ok(match (&method, &parts[1..]) {
            (&Method::GET, []) => roster_list(&state),
            (&Method::POST, ["invite"]) => roster_invite(&state, req).await,
            (&Method::DELETE, [sub]) => roster_remove(&state, &percent_decode(sub)),
            _ => json(
                StatusCode::NOT_FOUND,
                serde_json::json!({ "error": "no such roster route" }),
            ),
        });
    }
    if parts.first() == Some(&"seat") {
        return Ok(match (&method, &parts[1..]) {
            (&Method::POST, ["accept"]) => seat_accept(&state, req).await,
            (&Method::POST, ["renew"]) => seat_renew(
                &state,
                session_scope
                    .as_ref()
                    .and_then(|s| s.subject().map(str::to_string)),
            ),
            _ => json(
                StatusCode::NOT_FOUND,
                serde_json::json!({ "error": "no such seat route" }),
            ),
        });
    }
    if parts.first() == Some(&"partner") {
        return Ok(match (&method, &parts[1..]) {
            (&Method::POST, ["grant"]) => handle_partner_grant(&state, req).await,
            (&Method::POST, ["grant", "renew"]) => handle_partner_renewal(&state, &req),
            (&Method::GET, ["grants"]) => renewable_partner_grants(&state),
            (&Method::DELETE, ["grants", id]) => revoke_partner_grant(&state, id),
            _ => json(
                StatusCode::NOT_FOUND,
                serde_json::json!({ "error": "no such partner route" }),
            ),
        });
    }
    if method == Method::GET && parts == ["connectors"] {
        let registry = crate::connectors::catalog_registry(std::path::PathBuf::from("."));
        let connectors: Vec<serde_json::Value> = crate::connectors::catalog()
            .iter()
            .map(|c| {
                serde_json::json!({
                    "id": c.id,
                    "display_name": c.display_name,
                    "badged": badged_as_built(&registry, c.id).unwrap_or(c.badged),
                    "egress": crate::connectors::egress_as_built(&registry, c.id).to_wire(),
                    "enabled": false,
                    "cost_micros": worst_cost_micros(&registry, c.id),
                })
            })
            .map(|row| with_access(row, &state.sessions.grants()))
            .collect();
        return Ok(json(
            StatusCode::OK,
            serde_json::json!({ "connectors": connectors }),
        ));
    }
    if method == Method::GET && parts == ["workspaces"] {
        return Ok(json(StatusCode::OK, list_workspaces(&state)));
    }
    if method == Method::GET && parts == ["connectors", "brought"] {
        return Ok(list_brought_connectors(&state));
    }
    if method == Method::GET && parts == ["plugins", "catalog"] {
        return Ok(plugins_catalog(&state));
    }
    if method == Method::GET && parts.len() == 3 && parts[0] == "plugins" && parts[1] == "catalog" {
        return Ok(plugins_catalog_detail(parts[2]));
    }
    if method == Method::POST && parts == ["plugins", "install"] {
        if !is_operator {
            return Ok(json(
                StatusCode::FORBIDDEN,
                serde_json::json!({ "error": "installing a plugin is an operator action." }),
            ));
        }
        return Ok(plugins_install(&state, req).await);
    }
    if method == Method::POST && parts == ["plugins", "uninstall"] {
        if !is_operator {
            return Ok(json(
                StatusCode::FORBIDDEN,
                serde_json::json!({ "error": "removing a plugin is an operator action." }),
            ));
        }
        return Ok(plugins_uninstall(&state, req).await);
    }
    if method == Method::GET
        && parts.len() == 4
        && parts[0] == "connectors"
        && parts[2] == "auth"
        && parts[3] == "where"
    {
        return Ok(connector_auth_target(&state, parts[1]));
    }
    if parts.len() == 3 && parts[0] == "connectors" {
        let id = parts[1].to_string();
        match (&method, parts[2]) {
            (&Method::GET, "auth") => return Ok(start_connector_auth(&state, id)),
            (&Method::GET, "picker") => {
                let state = state.clone();
                return Ok(run_blocking(move || connector_picker_page(&state, id)).await);
            }
            (&Method::GET, "picked") => {
                let store = state.picked_files.clone();
                return Ok(run_blocking(move || list_picked_files(&store, &id)).await);
            }
            (&Method::POST, "picked") => {
                return Ok(record_picked_files(&state, id, req).await);
            }
            (&Method::POST, "access") => {
                return Ok(set_connector_access(&state, id, req).await);
            }
            (&Method::POST, "disconnect") => {
                let store = state.token_store.clone();
                let oauth = state.oauth.clone();
                return Ok(run_blocking(move || disconnect_connector(&store, id, &oauth)).await);
            }
            _ => {}
        }
    }
    if parts.len() >= 2 && parts[0] == "net" && parts[1] == "peers" {
        return Ok(overlay_route(&state, &method, &parts, req).await);
    }
    if parts.first() == Some(&"sync") {
        return Ok(sync_routes(&state, &method, &parts, query.as_deref(), req).await);
    }

    if parts == ["push", "devices"] {
        if method != Method::GET {
            return Ok(json(
                StatusCode::METHOD_NOT_ALLOWED,
                serde_json::json!({ "error": "only GET is supported here" }),
            ));
        }
        let state = state.clone();
        return Ok(run_blocking(move || {
            json(
                StatusCode::OK,
                serde_json::json!({ "devices": state.push_devices.devices() }),
            )
        })
        .await);
    }

    if parts.len() == 2 && parts[0] == "push" {
        if method != Method::POST {
            return Ok(json(
                StatusCode::METHOD_NOT_ALLOWED,
                serde_json::json!({ "error": "only POST is supported here" }),
            ));
        }
        return Ok(match parts[1] {
            "register" => push_register(&state, req).await,
            "unregister" => push_unregister(&state, req).await,
            _ => json(
                StatusCode::NOT_FOUND,
                serde_json::json!({ "error": "no such push route" }),
            ),
        });
    }

    if parts == ["sessions"] {
        if method != Method::GET {
            return Ok(json(
                StatusCode::METHOD_NOT_ALLOWED,
                serde_json::json!({ "error": "only GET is supported here" }),
            ));
        }
        let Some(scope) = session_scope.clone() else {
            return Ok(seat_required());
        };
        let state = state.clone();
        return Ok(run_blocking(move || {
            let mut sessions = state.sessions.summaries();
            sessions.retain(|summary| scope.may_reach(&summary.created_by));
            json(StatusCode::OK, serde_json::json!({ "sessions": sessions }))
        })
        .await);
    }

    if parts == ["metrics"] {
        if method != Method::GET {
            return Ok(json(
                StatusCode::METHOD_NOT_ALLOWED,
                serde_json::json!({ "error": "only GET is supported here" }),
            ));
        }
        let Some(scope) = session_scope.clone() else {
            return Ok(seat_required());
        };
        if !crate::trace::enabled() {
            return Ok(json(
                StatusCode::NOT_FOUND,
                serde_json::json!({
                    "error": "developer traces are off. Set WHELK_SERVER_DEV_TRACES on to serve metrics."
                }),
            ));
        }
        let state = state.clone();
        return Ok(run_blocking(move || {
            let traces: Vec<crate::trace::DevTrace> = state
                .sessions
                .summaries()
                .into_iter()
                .filter(|summary| scope.may_reach(&summary.created_by))
                .filter_map(|summary| state.sessions.get(&summary.session_id))
                .map(|session| crate::trace::fold(&session.id, &session.log_snapshot()))
                .collect();
            let metrics = crate::trace::metrics(&traces);
            json(
                StatusCode::OK,
                serde_json::to_value(metrics).unwrap_or_else(|_| serde_json::json!({})),
            )
        })
        .await);
    }

    if parts == ["config"] {
        if method != Method::GET {
            return Ok(json(
                StatusCode::METHOD_NOT_ALLOWED,
                serde_json::json!({ "error": "only GET is supported here" }),
            ));
        }
        let mut resolved = crate::config::resolved(
            &state.config,
            &state.gateway,
            &state.env_report,
            state.licensing.pull_token().is_some(),
        );
        resolved["model_host"] = serde_json::json!(state.model_host.report());
        return Ok(json(StatusCode::OK, resolved));
    }

    if parts == ["stack"] {
        if method != Method::GET {
            return Ok(json(
                StatusCode::METHOD_NOT_ALLOWED,
                serde_json::json!({ "error": "only GET is supported here" }),
            ));
        }
        return Ok(json(StatusCode::OK, crate::stack::report()));
    }

    if parts == ["away"] {
        if method != Method::GET {
            return Ok(json(
                StatusCode::METHOD_NOT_ALLOWED,
                serde_json::json!({ "error": "only GET is supported here" }),
            ));
        }
        let Some(scope) = session_scope.clone() else {
            return Ok(seat_required());
        };
        let since: i64 = query_parameter(query.as_deref(), "since")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let state = state.clone();
        return Ok(run_blocking(move || {
            let subject = scope.subject().map(str::to_string);
            let brain = resolved_brain(&state);
            let viewer = brain
                .as_ref()
                .map(|brain| brain.policy().access_for(subject.as_deref()))
                .unwrap_or_default();
            json(
                StatusCode::OK,
                crate::away::away(
                    &state.sessions,
                    brain.as_deref(),
                    &viewer,
                    subject.as_deref(),
                    since,
                ),
            )
        })
        .await);
    }

    if parts == ["digest"] {
        if method != Method::GET {
            return Ok(json(
                StatusCode::METHOD_NOT_ALLOWED,
                serde_json::json!({ "error": "only GET is supported here" }),
            ));
        }
        let state = state.clone();
        return Ok(run_blocking(move || {
            json(
                StatusCode::OK,
                serde_json::to_value(crate::digest::digest(state.sessions.digests()))
                    .unwrap_or_else(|_| serde_json::json!({})),
            )
        })
        .await);
    }

    if parts == ["app"] {
        if method != Method::GET {
            return Ok(json(
                StatusCode::METHOD_NOT_ALLOWED,
                serde_json::json!({ "error": "only GET is supported here" }),
            ));
        }
        let report = state.model_host.report();
        let root = &state.model_pulls.config.root;
        let models_bytes: u64 = crate::model_store::list(root)
            .iter()
            .map(crate::model_store::Manifest::total_bytes)
            .sum();
        let mut app = serde_json::json!({
            "name": "whelk-hub",
            "version": env!("CARGO_PKG_VERSION"),
            "protocol": PROTOCOL,
            "channel": crate::config::setting("CHANNEL").unwrap_or_else(|| "live".to_string()),
            "model_ready": report.model.is_some() && report.state != "refused",
            "disk": {
                "models_bytes": models_bytes,
                "free_bytes": crate::model_store::free_bytes(root),
                "budget_bytes": state.model_pulls.config.budget_bytes,
            },
        });
        if let Some(model) = &report.model {
            app["model"] = serde_json::json!(model);
        }
        if let Some(gap) = report.gap() {
            app["model_gap"] = serde_json::json!(gap);
        }
        if let Some(device_key) = state.licensing.ensure_device_public_key() {
            app["device_public_key"] = serde_json::json!(device_key);
        }
        return Ok(json(StatusCode::OK, app));
    }

    if parts == ["vitals"] {
        if method != Method::GET {
            return Ok(json(
                StatusCode::METHOD_NOT_ALLOWED,
                serde_json::json!({ "error": "only GET is supported here" }),
            ));
        }
        let (live, looping) = state.sessions.counts();
        return Ok(run_blocking(move || {
            json(
                StatusCode::OK,
                serde_json::to_value(crate::vitals::read(live, looping))
                    .unwrap_or_else(|_| serde_json::json!({})),
            )
        })
        .await);
    }

    if parts == ["mcp", "servers"] {
        if method != Method::GET {
            return Ok(json(
                StatusCode::METHOD_NOT_ALLOWED,
                serde_json::json!({ "error": "only GET is supported here" }),
            ));
        }
        let Some(scope) = &session_scope else {
            return Ok(seat_required());
        };
        let for_seat = matches!(scope, SessionScope::Seat(_));
        return Ok(json(StatusCode::OK, state.mcp_servers.listing(for_seat)));
    }

    if parts == ["skills"] {
        if method != Method::GET {
            return Ok(json(
                StatusCode::METHOD_NOT_ALLOWED,
                serde_json::json!({ "error": "only GET is supported here" }),
            ));
        }
        if session_scope.is_none() {
            return Ok(seat_required());
        }
        let state = state.clone();
        return Ok(run_blocking(move || {
            let store = crate::skills::SkillStore::open(state.gateway.skills_dir.clone());
            json(StatusCode::OK, crate::skills::list_result(&store))
        })
        .await);
    }

    if parts == ["mcp"] {
        if !state.gateway.enabled {
            return Ok(json(
                StatusCode::NOT_FOUND,
                serde_json::json!({
                    "error": "the MCP gateway is off. Set WHELK_GATEWAY_ENABLED=1 to turn it on."
                }),
            ));
        }
        return Ok(match method {
            Method::POST => {
                let caller = session_scope
                    .as_ref()
                    .and_then(SessionScope::subject)
                    .map(str::to_string);
                mcp_gateway(&state, req, caller).await
            }
            _ => json(
                StatusCode::METHOD_NOT_ALLOWED,
                serde_json::json!({ "error": "only POST is supported on /mcp" }),
            ),
        });
    }
    if parts.len() == 2 && parts[0] == "session" {
        let id = parts[1];
        let Some(scope) = &session_scope else {
            return Ok(seat_required());
        };
        let reachable = state
            .sessions
            .get(id)
            .filter(|session| scope.may_reach(&session.created_by));
        match method {
            Method::GET => {
                let Some(session) = reachable else {
                    return Ok(json(
                        StatusCode::NOT_FOUND,
                        serde_json::json!({ "error": "no such session" }),
                    ));
                };
                return Ok(run_blocking(move || {
                    json(
                        StatusCode::OK,
                        serde_json::to_value(session.summary())
                            .unwrap_or_else(|_| serde_json::json!({})),
                    )
                })
                .await);
            }
            Method::DELETE => {
                let torn_down = reachable.is_some() && state.sessions.remove(id);
                if torn_down {
                    state
                        .enterprise
                        .session_audit("session_end", id, scope.subject());
                }
                return Ok(json(
                    StatusCode::OK,
                    serde_json::json!({ "torn_down": torn_down }),
                ));
            }
            _ => {
                return Ok(json(
                    StatusCode::METHOD_NOT_ALLOWED,
                    serde_json::json!({ "error": "only GET and DELETE are supported here" }),
                ))
            }
        }
    }

    if parts.len() >= 3 && parts[0] == "session" {
        let id = parts[1];
        let sub = parts[2];
        let arg = parts.get(3).copied();
        let Some(scope) = &session_scope else {
            return Ok(seat_required());
        };
        let Some(session) = state.sessions.get(id) else {
            return Ok(json(
                StatusCode::NOT_FOUND,
                serde_json::json!({ "error": "no such session" }),
            ));
        };
        if !scope.may_reach(&session.created_by) {
            return Ok(json(
                StatusCode::NOT_FOUND,
                serde_json::json!({ "error": "no such session" }),
            ));
        }
        match (&method, sub, arg) {
            (&Method::GET, "trace", None) => {
                let trace = crate::trace::fold(&session.id, &session.log_snapshot());
                return Ok(json(
                    StatusCode::OK,
                    serde_json::to_value(trace).unwrap_or_else(|_| serde_json::json!({})),
                ));
            }
            (&Method::POST, "message", None) => return Ok(message(&state, session, req).await),
            (&Method::POST, "share", None) => return Ok(share_session(&session)),
            (&Method::DELETE, "share", None) => {
                return Ok(json(
                    StatusCode::OK,
                    serde_json::json!({ "revoked": session.unshare() }),
                ));
            }
            (&Method::POST, "council", None) => {
                return Ok(council_turn(&state, session, req).await);
            }
            (&Method::GET, "council", Some("seats")) => {
                return Ok(council_seats(&state).await);
            }
            (&Method::POST, "model", None) => return Ok(set_session_model(&session, req).await),
            (&Method::POST, "abort", None) => {
                session.aborted.store(true, Ordering::SeqCst);
                session.reject_pending_permissions();
                return Ok(json(StatusCode::OK, serde_json::json!({ "ok": true })));
            }
            (&Method::POST, "mentions", None) => {
                let Ok(body) = read_json(req).await else {
                    return Ok(json(
                        StatusCode::BAD_REQUEST,
                        serde_json::json!({ "error": "the body was not JSON" }),
                    ));
                };
                let Some(mention) = body.get("mention").and_then(|v| v.as_str()) else {
                    return Ok(json(
                        StatusCode::BAD_REQUEST,
                        serde_json::json!({ "error": "mention is required" }),
                    ));
                };
                let message_id = body
                    .get("message_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let mention = mention.to_string();
                let workspace = session.workspace_root();
                let session = session.clone();
                return Ok(run_blocking(move || {
                    match crate::mention::resolve(&workspace, &message_id, &mention) {
                        Ok(snapshot) => json(
                            StatusCode::OK,
                            serde_json::to_value(session.stamp_snapshot(snapshot))
                                .unwrap_or_else(|_| serde_json::json!({})),
                        ),
                        Err(why) => json(
                            StatusCode::UNPROCESSABLE_ENTITY,
                            serde_json::json!({ "error": why.to_string() }),
                        ),
                    }
                })
                .await);
            }
            (&Method::GET, "mentions", None) => {
                let prefix = query_parameter(query.as_deref(), "prefix").unwrap_or_default();
                let workspace = session.workspace_root();
                return Ok(run_blocking(move || {
                    json(StatusCode::OK, {
                        let found = crate::mention::candidates(&workspace, &prefix);
                        serde_json::json!({
                            "candidates": found.names,
                            "total": found.total,
                        })
                    })
                })
                .await);
            }
            (&Method::GET, "diff", None) => {
                let workspace = session.workspace_root();
                return Ok(run_blocking(move || {
                    match whelk_tools::working_tree_diff(&workspace) {
                        Ok(diff) => json(StatusCode::OK, serde_json::json!({ "diff": diff })),
                        Err(reason) => json(
                            StatusCode::OK,
                            serde_json::json!({ "diff": "", "reason": reason }),
                        ),
                    }
                })
                .await);
            }
            (&Method::GET, "changes", None) => {
                let workspace = session.workspace_root();
                return Ok(run_blocking(move || {
                    json(
                        StatusCode::OK,
                        serde_json::to_value(crate::changes::change_set(&workspace))
                            .unwrap_or_default(),
                    )
                })
                .await);
            }
            (&Method::GET, "changes", Some("refs")) => {
                let workspace = session.workspace_root();
                return Ok(
                    run_blocking(move || match crate::changes::list_refs(&workspace) {
                        Ok(refs) => json(StatusCode::OK, refs),
                        Err(why) => json(
                            StatusCode::UNPROCESSABLE_ENTITY,
                            serde_json::json!({ "error": why }),
                        ),
                    })
                    .await,
                );
            }
            (&Method::GET, "changes", Some("diff")) => {
                let path = query_parameter(query.as_deref(), "path").unwrap_or_default();
                let workspace = session.workspace_root();
                return Ok(run_blocking(move || {
                    match crate::changes::file_diff(&workspace, &path) {
                        Ok(diff) => json(StatusCode::OK, diff),
                        Err(why) => json(
                            StatusCode::UNPROCESSABLE_ENTITY,
                            serde_json::json!({ "error": why }),
                        ),
                    }
                })
                .await);
            }
            (
                &Method::POST,
                "changes",
                Some(
                    action @ ("stage" | "unstage" | "commit" | "pr" | "accept-hunk" | "reject-hunk"
                    | "switch-ref" | "create-ref" | "init"),
                ),
            ) => {
                let Ok(body) = read_json(req).await else {
                    return Ok(json(
                        StatusCode::BAD_REQUEST,
                        serde_json::json!({ "error": "the body was not JSON" }),
                    ));
                };
                let (status, answer) = match action {
                    "stage" => crate::changes::stage(&session, &body, true).await,
                    "unstage" => crate::changes::stage(&session, &body, false).await,
                    "commit" => crate::changes::commit(&session, &body).await,
                    "accept-hunk" => crate::changes::accept_hunk(&session, &body).await,
                    "reject-hunk" => crate::changes::reject_hunk(&session, &body).await,
                    "switch-ref" => crate::changes::switch_ref(&session, &body).await,
                    "create-ref" => crate::changes::create_ref(&session, &body).await,
                    "init" => crate::changes::init(&session, &body).await,
                    "update" => crate::changes::update(&session, &body).await,
                    _ => crate::changes::open_pr(&session, &body).await,
                };
                return Ok(json(status, answer));
            }
            (&Method::GET, "checkpoints", None) => {
                return Ok(json(
                    StatusCode::OK,
                    serde_json::json!({ "checkpoints": session.checkpoints() }),
                ));
            }
            (&Method::POST, "rewind", None) => {
                let Ok(body) = read_json(req).await else {
                    return Ok(json(
                        StatusCode::BAD_REQUEST,
                        serde_json::json!({ "error": "the body was not JSON" }),
                    ));
                };
                let index = body.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let session = session.clone();
                return Ok(
                    run_blocking(move || match session.rewind_to_checkpoint(index) {
                        Ok(()) => json(StatusCode::OK, serde_json::json!({ "ok": true })),
                        Err(why) => json(
                            StatusCode::UNPROCESSABLE_ENTITY,
                            serde_json::json!({ "error": why }),
                        ),
                    })
                    .await,
                );
            }
            (&Method::POST, "permissions", Some(req_id)) => {
                let request_id = req_id.to_string();
                return Ok(respond_permission(&state, session, request_id, req).await);
            }
            (&Method::GET, "connectors", None) => {
                let store = state.token_store.clone();
                let oauth = state.oauth.clone();
                let grants = state.sessions.grants();
                let session = session.clone();
                return Ok(run_blocking(move || {
                    list_connectors(&session, &store, &oauth, &grants)
                })
                .await);
            }
            (&Method::POST, "connectors", Some(connector_id)) => {
                let connector_id = connector_id.to_string();
                return Ok(set_connector(&state, session, connector_id, req).await);
            }
            (&Method::GET, "loop", None) => return Ok(loop_status(&session)),
            (&Method::POST, "loop", None) => return Ok(start_loop(&state, session, req).await),
            (&Method::POST, "loop", Some("stop")) => {
                if session.loop_driving() {
                    session.aborted.store(true, Ordering::SeqCst);
                    session.reject_pending_permissions();
                }
                let stopped = session.stop_loop();
                return Ok(json(
                    StatusCode::OK,
                    serde_json::json!({ "stopped": stopped }),
                ));
            }
            (&Method::GET, "schedule", None) => return Ok(schedule_status(&session)),
            (&Method::POST, "schedule", None) => {
                return Ok(create_schedule(&state, session, req).await)
            }
            (&Method::POST, "verdict", None) => {
                let Ok(body) = read_json(req).await else {
                    return Ok(json(
                        StatusCode::BAD_REQUEST,
                        serde_json::json!({ "error": "the body was not JSON" }),
                    ));
                };
                let Some(message_id) = body.get("message_id").and_then(|v| v.as_str()) else {
                    return Ok(json(
                        StatusCode::BAD_REQUEST,
                        serde_json::json!({ "error": "`message_id` is required: the answer being judged" }),
                    ));
                };
                let Some(verdict) = body
                    .get("verdict")
                    .and_then(|v| v.as_str())
                    .and_then(whelk_core::event::VerdictKind::parse)
                else {
                    return Ok(json(
                        StatusCode::BAD_REQUEST,
                        serde_json::json!({ "error": "`verdict` must be accept, reject or corrected" }),
                    ));
                };
                let correction = body
                    .get("correction")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                if verdict == whelk_core::event::VerdictKind::Corrected
                    && correction
                        .as_deref()
                        .map(str::trim)
                        .unwrap_or("")
                        .is_empty()
                {
                    return Ok(json(
                        StatusCode::BAD_REQUEST,
                        serde_json::json!({ "error": "a corrected verdict carries the `correction`" }),
                    ));
                }
                let approver = scope
                    .subject()
                    .map(str::to_string)
                    .or_else(|| Some("operator".to_string()));
                let taken = session.judge(
                    approver,
                    whelk_core::event::MessageId::from(message_id),
                    body.get("tool_call_id")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    verdict,
                    correction,
                    body.get("prompt")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                );
                if !taken {
                    return Ok(json(
                        StatusCode::NOT_FOUND,
                        serde_json::json!({ "error": "this session's log holds no such message or tool call" }),
                    ));
                }
                // Record the verdict against the org brain facts this session
                // recalled, so recall ranks a fact that led to an approval
                // higher and one that led to a rejection lower (WHK-1763). An
                // accept or a corrected answer is a good outcome; a reject is a
                // bad one.
                let good = matches!(
                    verdict,
                    whelk_core::event::VerdictKind::Accept
                        | whelk_core::event::VerdictKind::Corrected
                );
                let recalled = crate::brain::recalled_facts(&session.log_snapshot());
                if !recalled.is_empty() {
                    tokio::task::spawn_blocking(move || {
                        let scores = crate::brain::OutcomeScores::at(
                            crate::brain::OutcomeScores::default_path(),
                        );
                        let _ = scores.record(&recalled, good);
                    });
                }
                return Ok(json(StatusCode::OK, serde_json::json!({ "ok": true })));
            }
            (&Method::GET, "dataset", None) => {
                return Ok(run_blocking(move || {
                    let dataset = session.dataset();
                    let full = Full::new(Bytes::from(dataset.to_jsonl()))
                        .map_err(|never| match never {})
                        .boxed();
                    Response::builder()
                        .status(StatusCode::OK)
                        .header(hyper::header::CONTENT_TYPE, "application/jsonl")
                        .header(hyper::header::CACHE_CONTROL, "no-store")
                        .body(full)
                        .expect("a valid dataset response")
                })
                .await);
            }
            (&Method::GET, "export", None) => {
                let redact: Vec<String> = query_parameter(query.as_deref(), "redact")
                    .unwrap_or_default()
                    .split(',')
                    .map(|f| f.trim().to_string())
                    .filter(|f| !f.is_empty())
                    .collect();
                let from = Some(state.config.bind.to_string());
                return Ok(run_blocking(move || {
                    let archive = session.archive(from, &redact);
                    json(
                        StatusCode::OK,
                        serde_json::to_value(&archive).unwrap_or_else(|_| serde_json::json!({})),
                    )
                })
                .await);
            }
            (&Method::POST, "ack", None) => {
                let Ok(body) = read_json(req).await else {
                    return Ok(json(
                        StatusCode::BAD_REQUEST,
                        serde_json::json!({ "error": "the body was not JSON" }),
                    ));
                };
                let Some(seq) = body.get("seq").and_then(|v| v.as_i64()) else {
                    return Ok(json(
                        StatusCode::BAD_REQUEST,
                        serde_json::json!({ "error": "`seq` is required: the last position this client holds" }),
                    ));
                };
                session.ack(seq);
                return Ok(json(
                    StatusCode::OK,
                    serde_json::json!({ "ok": true, "acked_seq": session.acked_seq(), "hosted": session.is_hosted() }),
                ));
            }
            (&Method::DELETE, "schedule", None) => {
                let cancelled = session.clear_schedule();
                if cancelled {
                    session.mark_hosted();
                }
                return Ok(json(
                    StatusCode::OK,
                    serde_json::json!({ "cancelled": cancelled }),
                ));
            }
            _ => {}
        }
    }

    Ok(json(
        StatusCode::NOT_FOUND,
        serde_json::json!({ "error": "not found" }),
    ))
}

async fn run_blocking<F>(f: F) -> Response<ResponseBody>
where
    F: FnOnce() -> Response<ResponseBody> + Send + 'static,
{
    match tokio::task::spawn_blocking(f).await {
        Ok(resp) => resp,
        Err(_) => json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "error": "a server task stopped unexpectedly. Try again, and read the server log if it happens again" }),
        ),
    }
}

async fn mcp_gateway(
    state: &Arc<AppState>,
    req: Request<Incoming>,
    caller: Option<String>,
) -> Response<ResponseBody> {
    let Ok(message) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "jsonrpc": "2.0", "id": null,
                "error": { "code": -32700, "message": "parse error: invalid JSON" }
            }),
        );
    };
    let method = message
        .get("method")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    let work_enabled = state.gateway.work;
    if work_enabled && method == "tools/call" {
        if let Some(name) = message
            .pointer("/params/name")
            .and_then(serde_json::Value::as_str)
        {
            if crate::gateway_work::is_work_tool(name) {
                let id = message
                    .get("id")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                let args = message
                    .pointer("/params/arguments")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!({}));
                let result = crate::gateway_work::call(state, caller.as_deref(), name, &args);
                return json(
                    StatusCode::OK,
                    serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                );
            }
        }
    }
    let enabled = state.gateway.connectors.clone();
    let workspace = state.gateway.workspace.clone();
    let live = gateway_live_connectors(state).await;
    let tools = state.gateway.tools.clone();
    let skills = crate::skills::SkillStore::open(state.gateway.skills_dir.clone());
    let audit = state.decision_audit.clone();
    let enterprise = state.enterprise.clone();
    let rules = crate::rules::RuleEngine::new(state.sessions.rules());
    let hooks = state.sessions.hooks();

    let workspace_label = workspace.to_string_lossy().into_owned();
    let mut registry = crate::connectors::registry_for(&enabled, workspace);
    for connector in live {
        if let Err(why) = registry.register(connector) {
            crate::log_error!("mcp-gateway will not serve a connector twice: {why}");
        }
    }
    state.sessions.grants().restrict(&mut registry);

    if let Some(brain) = resolved_brain(state) {
        let viewer = brain.policy().access_for(caller.as_deref());
        let clearance = brain.policy().clearance(caller.as_deref());
        let connector = crate::brain::BrainConnector {
            brain,
            viewer,
            seat: caller.clone(),
            agent: crate::mcp_gateway::GATEWAY_SESSION_ID.to_string(),
            mark: Arc::new(move || clearance.clone()),
            reads_only: true,
        };
        if let Err(why) = registry.register(Arc::new(connector)) {
            crate::log_error!("the org brain was not advertised on the gateway: {why}");
        }
    }

    let outcome =
        crate::mcp_gateway::gate(&rules, &hooks, &registry, &workspace_label, &message).await;

    run_blocking(move || {
        let mut response = match &outcome.refusal {
            Some(refusal) => Some(refusal.clone()),
            None => crate::mcp_gateway::handle_rpc(&registry, tools.as_ref(), &skills, &message),
        };
        if work_enabled && method == "tools/list" {
            if let Some(list) = response
                .as_mut()
                .and_then(|resp| resp.pointer_mut("/result/tools"))
                .and_then(|tools| tools.as_array_mut())
            {
                list.extend(crate::gateway_work::work_tools());
            }
        }
        match response {
            Some(response) => {
                let caller = caller.as_deref();
                if let Some(event) = audit_gateway_call(&message, &response, caller) {
                    enterprise.event("audit", event);
                }
                audit.record(&registry, &message, &response, caller, &outcome.decision);
                json(StatusCode::OK, response)
            }
            None => accepted(),
        }
    })
    .await
}

async fn gateway_live_connectors(
    state: &Arc<AppState>,
) -> Vec<Arc<dyn whelk_connectors::Connector>> {
    state.gateway_pool.reap();

    let mut live = Vec::new();
    for id in &state.gateway.connectors {
        let Some(spec) = crate::connectors::mcp_spec(id) else {
            continue;
        };
        let result = state
            .gateway_pool
            .ensure(id, || {
                spawn_mcp_connector(&state.token_store, id, &spec, &state.gateway.workspace)
            })
            .await;
        match result {
            Ok(connector) => live.push(connector),
            Err(failure) => {
                crate::log_error!("mcp-gateway can't serve `{id}`: {}", failure.message)
            }
        }
    }

    for (id, endpoint) in whelk_connectors::remote_mcp::RemoteMcpConnector::configured() {
        register_brought(
            state,
            &mut live,
            &id,
            "WHELK_MCP_SERVERS",
            &format!("at `{endpoint}`"),
            || async {
                whelk_connectors::remote_mcp::RemoteMcpConnector::connect(&id, &endpoint)
                    .await
                    .map(|c| Arc::new(c) as Arc<dyn whelk_connectors::Connector>)
            },
        )
        .await;
    }

    let sandbox_workspace = state.gateway.workspace.clone();
    for (id, program, args) in whelk_connectors::mcp::McpConnector::configured_stdio() {
        let egress = whelk_connectors::mcp::McpConnector::egress_for(&id);
        let workspace = sandbox_workspace.clone();
        register_brought(
            state,
            &mut live,
            &id,
            "WHELK_MCP_STDIO_SERVERS",
            &format!("(`{program}`)"),
            || async {
                let mut command = whelk_connectors::mcp::McpConnector::sandboxed(
                    &program,
                    &args,
                    &workspace,
                    egress,
                    carried_environment(),
                )?;
                command.kill_on_drop(true);
                match tokio::time::timeout(
                    MCP_CONNECT_TIMEOUT,
                    whelk_connectors::mcp::McpConnector::connect(&id, true, command),
                )
                .await
                {
                    Ok(result) => {
                        result.map(|c| Arc::new(c) as Arc<dyn whelk_connectors::Connector>)
                    }
                    Err(_) => Err(whelk_connectors::ConnectorError::Failed(format!(
                        "it did not complete the MCP handshake within {} seconds",
                        MCP_CONNECT_TIMEOUT.as_secs()
                    ))),
                }
            },
        )
        .await;
    }
    live
}

fn placement_wire(placement: &whelk_core::plugin::Placement) -> &'static str {
    use whelk_core::plugin::{Placement, SandboxMode};
    match placement {
        Placement::InProcess => "in_process",
        Placement::Sandboxed {
            mode: SandboxMode::BroughtInWhelkSandbox,
        } => "sandboxed_in_whelk_sandbox",
        Placement::Sandboxed {
            mode: SandboxMode::BrowserDriver,
        } => "sandboxed_browser_driver",
        Placement::Container => "container",
        Placement::Remote => "remote",
    }
}

pub(crate) async fn install_manifest_connectors(
    session: &Arc<Session>,
    manager: &crate::plugin_manager::PluginManager,
) {
    let manifests = crate::plugin_install::installed_manifests();
    if manifests.is_empty() {
        return;
    }
    let approvals = crate::plugin_approvals::ApprovalStore::from_env();
    let secrets = crate::plugin_secrets::PluginSecretStore::new();
    let _guard = session.connect_lock().lock().await;
    let mut installed_ids: Vec<String> = Vec::new();
    for installed in manifests {
        let id = installed.manifest.id.clone();
        let live_ids: Vec<&str> = installed_ids.iter().map(String::as_str).collect();
        if let Err(why) = brought_id_is_usable(&id, &live_ids, "WHELK_MCP_MANIFESTS") {
            crate::log_error!("plugin `{id}` was not installed: {why}");
            continue;
        }
        if let Some(why) =
            crate::plugin_approvals::approval_refusal(&approvals, &installed.manifest)
        {
            crate::log_error!("{why}");
            continue;
        }
        let resolved =
            match crate::plugin_secrets::resolve_auth(&installed.manifest, |plugin_id, env| {
                secrets.get(plugin_id, env).map_err(|e| e.to_string())
            }) {
                Ok(resolved) => resolved,
                Err(why) => {
                    crate::log_error!("plugin `{id}` did not start: {why}");
                    continue;
                }
            };
        if !resolved.withhold.is_empty() {
            crate::log::withhold(resolved.withhold.clone());
        }
        let boundary = installed
            .manifest
            .boundary
            .unwrap_or_else(|| whelk_core::plugin::PluginBoundary::of(&installed.manifest));
        let mut env = carried_environment();
        env.extend(resolved.env);
        let tier = installed.tier.wire().to_string();
        let prepared = match manager
            .ensure_available(&installed, &session.workspace_root(), env, resolved.bearer)
            .await
        {
            Ok(prepared) => prepared,
            Err(why) => {
                crate::log_error!("plugin `{id}` did not start: {why}");
                continue;
            }
        };
        crate::log_info!(
            "plugin `{id}` is live at the {tier} tier on the {} boundary",
            boundary.wire()
        );
        let live: Vec<String> = prepared
            .connector
            .tools()
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        if let Err(why) = whelk_core::plugin::reconcile(&installed.manifest.tools, &live) {
            crate::log_error!(
                "plugin `{id}` serves a different tool set than its signed manifest, so it was \
                 not installed: {why:?}"
            );
            continue;
        }
        session.set_live_connector(&id, prepared.connector);
        session.set_live_tier(&id, Some(tier));
        if let Some(proxy) = prepared.proxy {
            session.set_plugin_proxy(&id, proxy);
        }
        installed_ids.push(id);
    }
}

async fn register_brought<F, Fut>(
    state: &Arc<AppState>,
    live: &mut Vec<Arc<dyn whelk_connectors::Connector>>,
    id: &str,
    variable: &str,
    where_from: &str,
    spawn: F,
) where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<
        Output = Result<Arc<dyn whelk_connectors::Connector>, whelk_connectors::ConnectorError>,
    >,
{
    let live_ids: Vec<&str> = live.iter().map(|c| c.id()).collect();
    if let Err(why) = brought_id_is_usable(id, &live_ids, variable) {
        crate::log_error!("mcp-gateway won't serve the configured server `{id}`: {why}");
        return;
    }
    match state.gateway_pool.ensure(id, spawn).await {
        Ok(connector) => live.push(
            state
                .sessions
                .tools()
                .wrap(crate::tool_review::KIND_MCP, connector),
        ),
        Err(failure) => {
            crate::log_error!("mcp-gateway can't serve `{id}` {where_from}: {failure}")
        }
    }
}

fn brought_id_is_usable(id: &str, live_ids: &[&str], variable: &str) -> Result<(), String> {
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(
            "an id may use only letters, digits, underscore and hyphen. A dot would break its tool names, which are routed by splitting on the first one."
                .to_string(),
        );
    }
    if crate::connectors::catalog().iter().any(|e| e.id == id) {
        return Err(format!(
            "that id is a built-in connector. Rename it in {variable}."
        ));
    }
    if live_ids.contains(&id) {
        return Err(format!(
            "that id is already serving on this gateway, so this entry would never start. Rename it in {variable}."
        ));
    }
    Ok(())
}

const BROWSER_ENVIRONMENT: &[&str] = &[
    "PATH",
    "HOME",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "USER",
    "LOGNAME",
    "SHELL",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
];

fn browser_environment(vars: impl Iterator<Item = (String, String)>) -> Vec<(String, String)> {
    vars.filter(|(name, _)| BROWSER_ENVIRONMENT.contains(&name.as_str()))
        .collect()
}

fn carried_environment() -> Vec<(String, String)> {
    carried_from(std::env::vars())
}

fn carried_from(vars: impl Iterator<Item = (String, String)>) -> Vec<(String, String)> {
    vars.filter(|(name, _)| !crate::settings::withheld_from_children(name))
        .collect()
}

/// One line per gateway call: who (the seat's subject, or the operator), which
/// tool, a digest of the arguments so two calls can be told apart without the
/// arguments themselves reaching the log, and how it ended.
fn audit_gateway_call(
    message: &serde_json::Value,
    response: &serde_json::Value,
    caller: Option<&str>,
) -> Option<serde_json::Value> {
    if message.get("method").and_then(serde_json::Value::as_str) != Some("tools/call") {
        return None;
    }
    let params = message.get("params");
    let name = params
        .and_then(|p| p.get("name"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("?");
    let args = params
        .and_then(|p| p.get("arguments"))
        .map(serde_json::Value::to_string)
        .unwrap_or_default();
    let digest = crate::decision_audit::args_digest(&args);
    let caller = caller.unwrap_or("operator");
    let failed =
        response.get("error").is_some() || response["result"]["isError"].as_bool().unwrap_or(false);
    let outcome = if failed { "error" } else { "ok" };
    if failed {
        crate::log_warn!("mcp-gateway tools/call {name} by {caller} args#{digest} -> {outcome}");
    } else {
        crate::log_info!("mcp-gateway tools/call {name} by {caller} args#{digest} -> {outcome}");
    }
    Some(serde_json::json!({
        "source": "mcp-gateway",
        "tool": name,
        "caller": caller,
        "args_digest": digest,
        "outcome": outcome,
    }))
}

async fn enterprise_subject(state: &AppState, credential: &str) -> Option<String> {
    state
        .enterprise
        .sign_on(credential)
        .await
        .filter(|subject| !subject.is_empty())
}

fn accepted() -> Response<ResponseBody> {
    let body = Full::new(Bytes::new())
        .map_err(|never| match never {})
        .boxed();
    Response::builder()
        .status(StatusCode::ACCEPTED)
        .body(body)
        .expect("valid empty response")
}

fn authorized(req: &Request<Incoming>, token: &str) -> bool {
    bearer(req)
        .map(|presented| constant_time_eq(presented.as_bytes(), token.as_bytes()))
        .unwrap_or(false)
}

fn member_token(admin_token: &str) -> String {
    let mut input = admin_token.as_bytes().to_vec();
    input.extend_from_slice(b"|whelk-seat-member-v1");
    let digest = ring::digest::digest(&ring::digest::SHA256, &input);
    digest
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn is_member_route(method: &Method, parts: &[&str]) -> bool {
    matches!(
        (method, parts),
        (&Method::GET, ["events"])
            | (_, ["watch", ..])
            | (&Method::GET, ["app"])
            | (&Method::GET, ["sessions"])
            | (&Method::GET, ["away"])
            | (&Method::GET, ["metrics"])
            | (&Method::POST, ["mcp"])
            | (&Method::GET, ["mcp", "servers"])
            | (&Method::POST, ["push", "register"])
            | (&Method::POST, ["push", "unregister"])
            | (&Method::GET, ["connectors"])
            | (&Method::GET, ["connectors", "brought"])
            | (&Method::GET, ["connectors", _, "auth", ..])
            | (&Method::POST, ["seat", "renew"])
            | (_, ["session", ..])
            | (_, ["v1", ..])
            | (_, ["net", "peers", ..])
            | (_, ["sync", ..])
    )
}

fn bearer(req: &Request<Incoming>) -> Option<&str> {
    req.headers()
        .get(hyper::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
}

#[derive(Clone)]
enum SessionScope {
    All,
    Seat(String),
}

impl SessionScope {
    fn subject(&self) -> Option<&str> {
        match self {
            SessionScope::All => None,
            SessionScope::Seat(sub) => Some(sub),
        }
    }

    fn may_reach(&self, created_by: &Option<String>) -> bool {
        match self {
            SessionScope::All => true,
            SessionScope::Seat(sub) => created_by.as_deref() == Some(sub.as_str()),
        }
    }
}

fn seat_required() -> Response<ResponseBody> {
    json(
        StatusCode::FORBIDDEN,
        serde_json::json!({
            "error": "a session needs a seat lease or the server token. Accept a seat and present its lease, or use the server token."
        }),
    )
}

fn partner_route_allowed(parts: &[&str]) -> bool {
    matches!(parts.first(), Some(&"v1"))
}

fn partner_scope_for(
    scope: Option<whelk_core::seat::PartnerScope>,
    parts: &[&str],
) -> Option<whelk_core::seat::PartnerScope> {
    scope.filter(|_| partner_route_allowed(parts))
}

fn discovery_enabled() -> bool {
    discovery_enabled_from(std::env::var("WHELK_DISCOVERY").ok())
}

fn discovery_enabled_from(value: Option<String>) -> bool {
    match value {
        Some(v) => !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "no" | "off"
        ),
        None => true,
    }
}

fn healthz_enabled() -> bool {
    healthz_enabled_from(std::env::var("WHELK_HEALTHZ").ok())
}

fn healthz_enabled_from(value: Option<String>) -> bool {
    crate::config::flag_is_on(value.as_deref())
}

fn discovery() -> Response<ResponseBody> {
    json(
        StatusCode::OK,
        serde_json::json!({
            "whelk": "server",
            "discovery": 1,
            "auth": { "scheme": "bearer", "credential": "partner-grant" },
        }),
    )
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn split_authority(authority: &str, default_port: u16) -> (String, u16) {
    let authority = authority.split(['/', '?', '#']).next().unwrap_or(authority);
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        match rest.split_once(']') {
            Some((host, tail)) => (
                host,
                tail.strip_prefix(':')
                    .and_then(|p| p.parse::<u16>().ok())
                    .unwrap_or(default_port),
            ),
            None => (rest, default_port),
        }
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, port.parse::<u16>().unwrap_or(default_port)),
            None => (authority, default_port),
        }
    };
    (host.to_ascii_lowercase(), port)
}

fn endpoint_path(after_scheme: &str) -> &str {
    let without_query = after_scheme
        .split(['?', '#'])
        .next()
        .unwrap_or(after_scheme);
    match without_query.find('/') {
        Some(index) => &without_query[index..],
        None => "",
    }
}

fn endpoint_names_this_server(
    endpoint: &str,
    bind: &std::net::SocketAddr,
    host_header: Option<&str>,
) -> bool {
    let default_port = if endpoint.starts_with("https://") {
        443
    } else {
        80
    };
    let after_scheme = endpoint.split("://").nth(1).unwrap_or(endpoint);

    let path = endpoint_path(after_scheme);
    if !(path.is_empty() || path == "/" || path == "/v1" || path.starts_with("/v1/")) {
        return false;
    }

    let (host, port) = split_authority(after_scheme, default_port);

    if let Some(header) = host_header {
        let (header_host, header_port) = split_authority(header, default_port);
        if host == header_host && port == header_port {
            return true;
        }
    }

    port == bind.port()
        && (host == "localhost"
            || host == bind.ip().to_string().to_ascii_lowercase()
            || host
                .parse::<std::net::IpAddr>()
                .map(|ip| ip.is_loopback())
                .unwrap_or(false))
}

struct CancelOnDrop(Arc<std::sync::atomic::AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

fn refuse_workspace(workspace: &str) -> Option<Response<ResponseBody>> {
    if workspace.trim().is_empty() {
        return None;
    }
    let resolved_workspace = crate::session::expand_workspace(workspace.trim());
    if !resolved_workspace.is_absolute() || !resolved_workspace.is_dir() {
        return Some(json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": format!(
                    "workspace \"{}\" is not a directory on this machine. Name an existing absolute path the agent may read and write.",
                    resolved_workspace.display()
                )
            }),
        ));
    }
    crate::session::workspace_refusal(&resolved_workspace)
        .map(|why| json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why })))
}

async fn create_session(
    state: &Arc<AppState>,
    req: Request<Incoming>,
    created_by: Option<String>,
) -> Response<ResponseBody> {
    let caller = created_by.clone();
    let host_header = req
        .headers()
        .get(hyper::header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let timezone = req
        .headers()
        .get("x-whelk-timezone")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let tz_offset = req
        .headers()
        .get("x-whelk-tz-offset-min")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<i64>().ok());
    let units = req
        .headers()
        .get("x-whelk-units")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let body = match read_json(req).await {
        Ok(body) => body,
        Err(refused) => return refused.response(),
    };
    let request = match crate::session_limits::parse_session_request(&body) {
        Ok(request) => request,
        Err(why) => return json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why })),
    };
    let crate::session_limits::SessionRequest {
        workspace,
        git,
        clone_grant,
        model,
        model_endpoint,
        system_prompt,
        policy,
        mcp,
        mcp_servers,
        mcp_tools,
        skills,
        egress,
        max_tool_rounds,
        workspace_scripts,
        local_network,
        platform,
        agent,
    } = request;
    if let Err(why) =
        crate::session_limits::refuse_unavailable_macos(platform, state.products.mac_availability())
    {
        return json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({ "error": why }),
        );
    }
    let named = match state
        .mcp_servers
        .resolve(&mcp_servers, created_by.is_some())
    {
        Ok(named) => named,
        Err(crate::named_mcp::Refusal::BadRequest(why)) => {
            return json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why }))
        }
        Err(crate::named_mcp::Refusal::Forbidden(why)) => {
            return json(StatusCode::FORBIDDEN, serde_json::json!({ "error": why }))
        }
    };
    if let Some(grant) = mcp
        .as_ref()
        .filter(|grant| mcp_servers.contains(&grant.name))
    {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": format!(
                "`mcp.name` `{}` is also named in `mcp_servers`, so two servers would answer for \
                 one set of tools. Give the grant another name.",
                grant.name
            ) }),
        );
    }
    let granted = |name: &str| {
        mcp_servers.iter().any(|server| server == name)
            || mcp.as_ref().is_some_and(|grant| grant.name == name)
    };
    let ungranted: Vec<String> = mcp_tools
        .keys()
        .filter(|name| !granted(name))
        .map(|name| format!("`{name}`"))
        .collect();
    if !ungranted.is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": format!(
                "`mcp_tools` names {}, which this request does not grant. Name a server from \
                 `mcp_servers` or the `mcp.name` of the grant.",
                ungranted.join(", ")
            ) }),
        );
    }
    if local_network && !whelk_tools::loopback_supported() {
        return json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({ "error":
                "this server's kernel is too old for the seccomp notification listener, so it \
                 cannot open loopback alone without opening every socket. Update the kernel, or \
                 omit local_network to run with the network denied."
            }),
        );
    }
    if git.is_some() && !workspace.trim().is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": "send workspace or git, not both: workspace names a directory on this machine, and git asks the server to clone one."
            }),
        );
    }
    if git.is_none() {
        if let Some(refused) = refuse_workspace(&workspace) {
            return refused;
        }
    }

    let (model_endpoint, model_token) = if model_endpoint.is_empty()
        || endpoint_names_this_server(&model_endpoint, &state.config.bind, host_header.as_deref())
    {
        if !state.proxy.enabled() {
            return json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({
                    "error": "this server has no upstreams of its own, so it cannot route inference. Set WHELK_UPSTREAMS, or point the session at a model server other than this one."
                }),
            );
        }
        (
            format!("http://{}/v1", state.config.bind),
            Some(state.config.token.clone()),
        )
    } else {
        (model_endpoint, None)
    };

    if model.is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "this server has no model set for the agent, so it cannot arm a conversation. Choose a model for the server in its settings." }),
        );
    }

    let policy = match policy.as_deref() {
        None => crate::approval::ApprovalPolicy::standing(),
        Some(wire) => match crate::approval::ApprovalPolicy::parse(wire) {
            Some(policy) => policy,
            None => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({ "error": crate::approval::ApprovalPolicy::refusal(wire) }),
                )
            }
        },
    };

    let work_hosts = match crate::session_limits::parse_work_egress(
        &std::env::var("WHELK_SERVER_WORK_EGRESS").unwrap_or_default(),
    ) {
        Ok(hosts) => hosts,
        Err(why) => {
            crate::log_warn!(
                "WHELK_SERVER_WORK_EGRESS names a host or alias this server cannot use, so it \
                 adds no egress to any Work session: {why}"
            );
            Vec::new()
        }
    };
    let egress_hosts = crate::session_limits::merge_egress(egress, work_hosts);
    let want_egress_proxy = whelk_tools::named_host_egress_supported();
    if !want_egress_proxy && !egress_hosts.is_empty() {
        return json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({ "error":
                "this server's kernel is too old for the seccomp notification listener, \
                 so it cannot hold egress to named hosts without opening every socket. \
                 Update the kernel, or omit egress_allowlist to run with egress denied."
            }),
        );
    }
    let egress = if want_egress_proxy {
        let session_slot: crate::session::EgressSessionSlot = Arc::new(std::sync::OnceLock::new());
        let started = if clone_grant.is_some() {
            // A remote coding run is unattended and confined: a host off the
            // allowlist is refused at the proxy, never turned into an ask.
            crate::session_limits::SessionEgress::start(egress_hosts)
        } else {
            let hosts = Arc::new(std::sync::Mutex::new(egress_hosts));
            let ask = crate::session::egress_ask(session_slot.clone(), hosts.clone());
            crate::session_limits::SessionEgress::start_asking(hosts, ask)
        };
        match started {
            Ok(egress) => Some((egress, session_slot)),
            Err(why) => {
                return json(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    serde_json::json!({ "error": why }),
                )
            }
        }
    } else {
        None
    };
    let limit = |name: &str, connected: crate::session_limits::SessionMcp| match mcp_tools.get(name)
    {
        Some(tools) => connected.limited_to(tools),
        None => Ok(connected),
    };
    let grant = match &mcp {
        Some(grant) => match crate::session_limits::SessionMcp::connect(
            grant,
            state.mcp_servers.head_timeout(),
        )
        .await
        {
            Ok(connected) => match limit(&grant.name, connected) {
                Ok(limited) => Some(limited),
                Err(why) => {
                    return json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why }))
                }
            },
            Err(why) => return json(StatusCode::BAD_GATEWAY, serde_json::json!({ "error": why })),
        },
        None => None,
    };
    let mut joined = tokio::task::JoinSet::new();
    for server in named {
        let server = server.clone();
        let head_timeout = state.mcp_servers.head_timeout();
        let review = state.sessions.tools();
        joined.spawn(async move {
            crate::named_mcp::connect(&server, head_timeout, &review)
                .await
                .map(|connector| (server.name, connector))
        });
    }
    let mut named_connectors = Vec::new();
    while let Some(result) = joined.join_next().await {
        match result {
            Ok(Ok((name, connected))) => match limit(&name, connected) {
                Ok(limited) => named_connectors.push((
                    name,
                    Arc::new(limited) as Arc<dyn whelk_connectors::Connector>,
                )),
                Err(why) => {
                    return json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why }))
                }
            },
            Ok(Err(why)) => {
                return json(StatusCode::BAD_GATEWAY, serde_json::json!({ "error": why }))
            }
            Err(_) => {
                return json(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    serde_json::json!({ "error": "an MCP server's connection stopped before it finished. Try the request again." }),
                )
            }
        }
    }
    let mut limits = serde_json::Map::new();
    if let Some((egress, _)) = &egress {
        limits.insert(
            "egress_allowlist".into(),
            serde_json::json!(egress
                .hosts_snapshot()
                .iter()
                .map(crate::session_limits::EgressHost::wire)
                .collect::<Vec<_>>()),
        );
    }
    if let Some(grant) = &mcp {
        limits.insert(
            "mcp".into(),
            serde_json::json!({ "name": grant.name, "expires_in_secs": grant.ttl.as_secs() }),
        );
    }
    if !mcp_servers.is_empty() {
        limits.insert("mcp_servers".into(), serde_json::json!(mcp_servers));
    }
    if !mcp_tools.is_empty() {
        limits.insert("mcp_tools".into(), serde_json::json!(mcp_tools));
    }
    if !skills.is_empty() {
        limits.insert("skills".into(), serde_json::json!(skills));
    }

    if clone_grant.is_some() && git.is_none() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "`clone` needs `git`: the token authenticates the repository that `git.remote` names." }),
        );
    }
    let clone_token = clone_grant.as_ref().map(|grant| grant.token.clone());
    if let Some(token) = clone_token.clone() {
        crate::log::withhold([token]);
    }
    let (workspace, owned) = match &git {
        Some(source) => {
            let source = source.clone();
            let root = state.work_root.clone();
            let token = clone_token.clone();
            let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let _cancel_on_drop = CancelOnDrop(Arc::clone(&cancelled));
            match tokio::task::spawn_blocking(move || {
                crate::git_workspace::prepare(&source, &root, token.as_deref(), &cancelled)
            })
            .await
            {
                Ok(Ok(dir)) => (dir.display().to_string(), Some(dir)),
                Ok(Err(why)) => {
                    return json(StatusCode::BAD_GATEWAY, serde_json::json!({ "error": why }))
                }
                Err(_) => {
                    return json(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        serde_json::json!({ "error": "the clone stopped before it finished. Try the request again." }),
                    )
                }
            }
        }
        None => (workspace.trim().to_string(), None),
    };
    if let (Some(dir), Some(source)) = (&owned, &git) {
        limits.insert(
            "workspace".into(),
            serde_json::json!(dir.display().to_string()),
        );
        limits.insert("branch".into(), serde_json::json!(source.branch));
    }
    if let Some(grant) = &clone_grant {
        limits.insert(
            "clone".into(),
            serde_json::json!({ "expires_in_secs": grant.ttl.as_secs() }),
        );
    }

    let (session, inbox) = state.sessions.create_owned(
        created_by,
        workspace,
        model_endpoint,
        model_token,
        model,
        system_prompt,
    );
    session.set_agent(agent.as_deref().unwrap_or(crate::agents::DEFAULT_ID));
    session.set_platform(platform);
    session.set_policy(policy);
    for id in crate::connectors::default_session_connectors() {
        session.set_connector_enabled(&id, true);
    }
    if let Some(zone) = timezone {
        session.set_timezone(zone, tz_offset.unwrap_or(0));
    }
    // The client resolves its device measurement system and any override to a
    // concrete value, so the header is "metric" or "imperial", never "system".
    if units.is_some() {
        let system = whelk_core::unit_system::unit_system_from_wire(units);
        if system != whelk_core::unit_system::UnitSystem::System {
            session.set_unit_system(system);
        }
    }
    session.set_child_host(state);
    if let Some(dir) = owned {
        crate::git_workspace::mark(&dir, &session.id);
        session.set_owned_workspace(dir);
    }
    if let Some(rounds) = max_tool_rounds {
        session.set_tool_rounds(rounds);
    }
    session.set_workspace_scripts(workspace_scripts);
    session.set_local_network(local_network);
    session.set_work_scope(
        parse_scope(&body, "allowed_tools"),
        parse_scope(&body, "allowed_connectors"),
    );
    {
        let store = crate::skills::SkillStore::open(state.gateway.skills_dir.clone());
        let allowlist = (!skills.is_empty()).then_some(skills.as_slice());
        session.set_skills_block(crate::skills::session_block(&store, allowlist));
    }
    state.sessions.keep_if_persisting(&session);
    if let Some((egress, session_slot)) = egress {
        let _ = session_slot.set(Arc::downgrade(&session));
        session.set_egress(egress);
    }
    if let (Some(grant), Some(name)) = (grant, mcp.as_ref().map(|g| g.name.clone())) {
        session.set_live_connector(&name, std::sync::Arc::new(grant));
    }
    for (name, connector) in named_connectors {
        session.set_live_connector(&name, connector);
    }
    warm_a_local_model(state, &session);
    tokio::spawn(run_worker(
        session.clone(),
        inbox,
        state.turn_semaphore.clone(),
        state.plugin_manager.clone(),
    ));
    state
        .enterprise
        .session_audit("session_start", &session.id, caller.as_deref());
    let mut answer = serde_json::Map::new();
    answer.insert("session_id".into(), serde_json::json!(session.id));
    answer.extend(limits);
    json(StatusCode::OK, serde_json::Value::Object(answer))
}

fn warm_a_local_model(state: &Arc<AppState>, session: &Arc<Session>) {
    let Some(held) = session.begin_warm_up() else {
        return;
    };
    let state = state.clone();
    let session = session.clone();
    tokio::spawn(async move {
        if serves_locally(&state, &session).await {
            crate::model::warm_up(&session).await;
        }
        drop(held);
    });
}

async fn serves_locally(state: &AppState, session: &Session) -> bool {
    if session.model_endpoint == format!("http://{}/v1", state.config.bind) {
        return state.proxy.serves_locally(&session.model()).await;
    }
    crate::upstream::default_exposure(&session.model_endpoint) == crate::upstream::Exposure::Local
}

#[allow(clippy::too_many_arguments)]
async fn start_playbook_run(
    state: &Arc<AppState>,
    manifest: whelk_core::playbook::PlaybookManifest,
    workspace: String,
    model_endpoint: String,
    model_token: Option<String>,
    model: String,
    inputs: std::collections::HashMap<String, String>,
    policy: crate::approval::ApprovalPolicy,
    max_iterations: u32,
    spend_cap_micros: u64,
    created_by: Option<String>,
) -> Result<Arc<Session>, whelk_core::plugin::ManifestRefusal> {
    let scope = crate::playbook_run::collapse_scope(&manifest)?;
    let system_prompt = manifest.system_prompt.clone();
    let (session, _inbox) = state.sessions.create_owned(
        created_by,
        workspace,
        model_endpoint,
        model_token,
        model,
        system_prompt,
    );
    session.set_policy(policy);
    session.mark_playbook_run();
    let driver = session.clone();
    let semaphore = state.turn_semaphore.clone();
    let plugin_manager = state.plugin_manager.clone();
    tokio::spawn(async move {
        crate::playbook_run::run_playbook(
            manifest,
            driver,
            scope,
            inputs,
            semaphore,
            max_iterations,
            spend_cap_micros,
            plugin_manager,
        )
        .await;
    });
    Ok(session)
}

pub type Restored = (
    Arc<Session>,
    tokio::sync::mpsc::Receiver<crate::session::InboxMsg>,
    Option<crate::session::ScheduleSpec>,
);

fn drive_acp_session(
    session: Arc<Session>,
    inbox: tokio::sync::mpsc::Receiver<crate::session::InboxMsg>,
    spec: crate::acp::DshSpawn,
) {
    tokio::spawn(async move {
        if let Err(err) = crate::acp::drive(session.clone(), inbox, spec).await {
            session.emit(whelk_core::event::SessionEvent::Error(
                whelk_core::event::SessionError {
                    code: whelk_core::event::ErrorCode::Server,
                    message: err.to_string(),
                    underlying: None,
                    message_id: None,
                    retry_after: None,
                    message_key: None,
                    message_args: None,
                },
            ));
            session.emit(whelk_core::event::SessionEvent::Done);
        }
    });
}

fn resume_acp_session(
    session: Arc<Session>,
    inbox: tokio::sync::mpsc::Receiver<crate::session::InboxMsg>,
    harness: &str,
) {
    match crate::acp::harness_spec(harness) {
        Ok(Some(spec)) => drive_acp_session(session, inbox, spec),
        _ => {
            session.emit(whelk_core::event::SessionEvent::Error(
                whelk_core::event::SessionError {
                    code: whelk_core::event::ErrorCode::Server,
                    message: format!(
                        "this server no longer runs the \"{harness}\" harness, so its session cannot resume. Configure the harness again, then arm a new session."
                    ),
                    underlying: None,
                    message_id: None,
                    retry_after: None,
                    message_key: None,
                    message_args: None,
                },
            ));
        }
    }
}

pub fn resume_restored(state: &Arc<AppState>, restored: Vec<Restored>) {
    for (session, inbox, schedule) in restored {
        session.set_child_host(state);
        if let Some(harness) = session.harness() {
            resume_acp_session(session, inbox, &harness);
            continue;
        }
        tokio::spawn(run_worker(
            session.clone(),
            inbox,
            state.turn_semaphore.clone(),
            state.plugin_manager.clone(),
        ));
        let Some(spec) = schedule else {
            continue;
        };
        let Some(cancel) = session.set_schedule(spec.clone()) else {
            continue;
        };
        if spec.playbook.is_some() {
            tokio::spawn(run_playbook_scheduler(state.clone(), session, spec, cancel));
        } else {
            tokio::spawn(run_scheduler(session, spec, cancel));
        }
    }
}

pub async fn run_playbook_scheduler(
    state: Arc<AppState>,
    holder: Arc<Session>,
    spec: crate::session::ScheduleSpec,
    cancel: Arc<tokio::sync::Notify>,
) {
    let Some(playbook) = spec.playbook.clone() else {
        holder.discard_schedule(&cancel);
        return;
    };
    let mut last_run: Option<Arc<Session>> = None;
    loop {
        tokio::select! {
            biased;
            _ = cancel.notified() => break,
            _ = tokio::time::sleep(spec.interval) => {
                holder.touch();
                if last_run.as_ref().is_some_and(|run| run.is_looping()) {
                    continue;
                }
                let workspace = crate::session::expand_workspace(&playbook.workspace);
                let Some(manifest) = crate::playbook_run::resolve_playbook(&playbook.id, Some(&workspace)) else {
                    continue;
                };
                match start_playbook_run(
                    &state,
                    manifest,
                    playbook.workspace.clone(),
                    holder.model_endpoint.clone(),
                    holder.model_token.clone(),
                    playbook.model.clone(),
                    playbook.inputs.clone(),
                    holder.policy(),
                    spec.max_iterations,
                    spec.spend_cap_micros,
                    holder.created_by.clone(),
                )
                .await
                {
                    Ok(run) => last_run = Some(run),
                    Err(refusal) => {
                        crate::log_error!(
                            "scheduled playbook `{}` will not run: {}",
                            playbook.id,
                            crate::playbook_run::refusal_reason(&refusal)
                        );
                    }
                }
            }
        }
    }
    holder.discard_schedule(&cancel);
}

fn playbook_inputs(body: &serde_json::Value) -> std::collections::HashMap<String, String> {
    body.get("inputs")
        .and_then(|v| v.as_object())
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

fn missing_required_inputs(
    manifest: &whelk_core::playbook::PlaybookManifest,
    inputs: &std::collections::HashMap<String, String>,
) -> Vec<String> {
    manifest
        .inputs
        .iter()
        .filter(|input| input.required && !inputs.contains_key(&input.name))
        .map(|input| input.name.clone())
        .collect()
}

async fn create_playbook_run(
    state: &Arc<AppState>,
    req: Request<Incoming>,
    created_by: Option<String>,
) -> Response<ResponseBody> {
    let host_header = req
        .headers()
        .get(hyper::header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let body = match read_json(req).await {
        Ok(body) => body,
        Err(refused) => return refused.response(),
    };
    let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
    if id.is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": "`id` is required: the stable id of a playbook this server has installed (WHELK_PLAYBOOKS) or one under the workspace's .whelk/playbooks."
            }),
        );
    }
    let workspace = body
        .get("workspace")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if workspace.is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": "workspace is required: name the directory on this machine that the playbook may read and write."
            }),
        );
    }
    let resolved_workspace = crate::session::expand_workspace(&workspace);
    if !resolved_workspace.is_absolute() || !resolved_workspace.is_dir() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": format!(
                    "workspace \"{}\" is not a directory on this machine. Name an existing absolute path.",
                    resolved_workspace.display()
                )
            }),
        );
    }
    if let Some(why) = crate::session::workspace_refusal(&resolved_workspace) {
        return json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why }));
    }

    if state.sessions.active_loop_count() >= MAX_CONCURRENT_LOOPS {
        return json(
            StatusCode::TOO_MANY_REQUESTS,
            serde_json::json!({
                "error": format!("too many loops and schedules run now (the limit is {MAX_CONCURRENT_LOOPS}). Stop one, then try again.")
            }),
        );
    }

    let Some(manifest) = crate::playbook_run::resolve_playbook(id, Some(&resolved_workspace))
    else {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({
                "error": format!(
                    "no playbook `{id}` verified for a run. It must be installed (WHELK_PLAYBOOKS) or under the workspace's .whelk/playbooks, and it must be signed. An unsigned or altered manifest never runs. Check the server log for the reason."
                )
            }),
        );
    };

    let inputs = playbook_inputs(&body);
    let missing = missing_required_inputs(&manifest, &inputs);
    if !missing.is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": format!("playbook `{id}` requires inputs not given: {}", missing.join(", "))
            }),
        );
    }

    let request_model = body
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let model_endpoint = body
        .get("model_endpoint")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let (model_endpoint, model_token) = if model_endpoint.is_empty()
        || endpoint_names_this_server(&model_endpoint, &state.config.bind, host_header.as_deref())
    {
        if !state.proxy.enabled() {
            return json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({
                    "error": "this server has no upstreams of its own, so it cannot route inference. Set WHELK_UPSTREAMS, or name a model_endpoint."
                }),
            );
        }
        (
            format!("http://{}/v1", state.config.bind),
            Some(state.config.token.clone()),
        )
    } else {
        (model_endpoint, None)
    };
    if request_model.is_empty() && manifest.model_id.is_none() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": "model is required: the playbook declares no model_id, so name one."
            }),
        );
    }
    let model = if request_model.is_empty() {
        manifest.model_id.clone().unwrap_or_default()
    } else {
        request_model
    };

    let policy = match body.get("policy").and_then(|v| v.as_str()) {
        None => crate::approval::ApprovalPolicy::standing(),
        Some(wire) => match crate::approval::ApprovalPolicy::parse(wire) {
            Some(policy) => policy,
            None => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({ "error": crate::approval::ApprovalPolicy::refusal(wire) }),
                )
            }
        },
    };
    let max_iterations = match body.get("max_iterations") {
        None | Some(serde_json::Value::Null) => 1u32,
        Some(v) => match v.as_u64().filter(|n| (1..=MAX_LOOP_ITERATIONS).contains(n)) {
            Some(n) => n as u32,
            None => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({
                        "error": format!("`max_iterations` is required and must be 1..={MAX_LOOP_ITERATIONS}")
                    }),
                )
            }
        },
    };
    let spend_cap_micros = match body.get("max_spend_micros") {
        None | Some(serde_json::Value::Null) => 0,
        Some(v) => match v.as_u64() {
            Some(n) => n,
            None => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({
                        "error": "`max_spend_micros` must be a whole number of micro-units, and 0 (the default) means no paid calls"
                    }),
                )
            }
        },
    };

    if !matches!(
        body.get("interval_secs"),
        None | Some(serde_json::Value::Null)
    ) {
        let min_interval = std::env::var("WHELK_MIN_SCHEDULE_INTERVAL_SECS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|n| *n >= 1)
            .unwrap_or(MIN_SCHEDULE_INTERVAL_SECS);
        let Some(interval_secs) = body
            .get("interval_secs")
            .and_then(|v| v.as_u64())
            .filter(|n| (min_interval..=MAX_SCHEDULE_INTERVAL_SECS).contains(n))
        else {
            return json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({
                    "error": format!(
                        "`interval_secs` is required and must be {min_interval}..={MAX_SCHEDULE_INTERVAL_SECS}"
                    )
                }),
            );
        };
        let (holder, _inbox) = state.sessions.create_owned(
            created_by,
            workspace.clone(),
            model_endpoint,
            model_token,
            model.clone(),
            None,
        );
        holder.set_policy(policy);
        let spec = crate::session::ScheduleSpec {
            interval: std::time::Duration::from_secs(interval_secs),
            prompt: String::new(),
            max_iterations,
            done_marker: None,
            allowed_tools: None,
            allowed_connectors: None,
            spend_cap_micros,
            playbook: Some(crate::session::PlaybookSchedule {
                id: id.to_string(),
                workspace,
                model,
                inputs,
            }),
        };
        let Some(cancel) = holder.set_schedule(spec.clone()) else {
            return json(
                StatusCode::CONFLICT,
                serde_json::json!({
                    "error": "a schedule is already active. Cancel it first with DELETE /session/<id>/schedule."
                }),
            );
        };
        holder.mark_hosted();
        let schedule_session_id = holder.id.clone();
        tokio::spawn(run_playbook_scheduler(state.clone(), holder, spec, cancel));
        return json(
            StatusCode::OK,
            serde_json::json!({
                "ok": true,
                "schedule_session_id": schedule_session_id,
                "interval_secs": interval_secs,
            }),
        );
    }

    match start_playbook_run(
        state,
        manifest,
        workspace,
        model_endpoint,
        model_token,
        model,
        inputs,
        policy,
        max_iterations,
        spend_cap_micros,
        created_by,
    )
    .await
    {
        Ok(session) => json(
            StatusCode::OK,
            serde_json::json!({ "session_id": session.id }),
        ),
        Err(refusal) => json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({
                "error": format!(
                    "playbook `{id}` cannot run: {}",
                    crate::playbook_run::refusal_reason(&refusal)
                )
            }),
        ),
    }
}

async fn create_acp_session(
    state: &Arc<AppState>,
    req: Request<Incoming>,
    created_by: Option<String>,
    harness: &str,
) -> Response<ResponseBody> {
    let spec = match crate::acp::harness_spec(harness) {
        Ok(Some(spec)) => spec,
        Ok(None) => {
            let known = crate::acp::harness_names();
            let have = if known.is_empty() {
                "This server drives no ACP harness. Add one in harnesses.json in the stack directory, or set WHELK_ACP_DSH_COMMAND for the dsh harness.".to_string()
            } else {
                format!("This server drives these harnesses: {}.", known.join(", "))
            };
            return json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({
                    "error": format!("no ACP harness named \"{harness}\" is configured on this server. {have}")
                }),
            );
        }
        Err(why) => {
            return json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({ "error": why.to_string() }),
            );
        }
    };
    let body = match read_json(req).await {
        Ok(body) => body,
        Err(refused) => return refused.response(),
    };
    if let Err(why) = crate::session_limits::refuse_unknown_keys(
        &body,
        &crate::session_limits::DSH_SESSION_KEYS,
        "POST /session/dsh",
    ) {
        return json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why }));
    }
    let workspace = body
        .get("workspace")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if workspace.is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": "workspace is required: name the directory on this machine that the dsh harness may read and write."
            }),
        );
    }
    let resolved_workspace = crate::session::expand_workspace(&workspace);
    if !resolved_workspace.is_absolute() || !resolved_workspace.is_dir() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": format!(
                    "workspace \"{}\" is not a directory on this machine. Name an existing absolute path the dsh harness may read and write.",
                    resolved_workspace.display()
                )
            }),
        );
    }
    if let Some(why) = crate::session::workspace_refusal(&resolved_workspace) {
        return json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why }));
    }
    let system_prompt = body
        .get("system_prompt")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let policy = match body.get("policy").and_then(|v| v.as_str()) {
        None => crate::approval::ApprovalPolicy::Writes,
        Some(wire) => match crate::approval::ApprovalPolicy::parse(wire) {
            Some(
                policy @ (crate::approval::ApprovalPolicy::EveryAction
                | crate::approval::ApprovalPolicy::Writes),
            ) => policy,
            Some(_) => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({
                        "error": "the dsh path derives its facts from the harness's advisory metadata, so it cannot enforce the leaves_workspace or network_only rungs. Only every_action and writes are offered on this path."
                    }),
                )
            }
            None => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({
                        "error": "policy is not one the dsh path accepts. Send every_action or writes, or omit it for writes; leaves_workspace and network_only cannot be enforced from the harness's advisory metadata."
                    }),
                )
            }
        },
    };

    let (session, inbox) = state.sessions.create_owned(
        created_by,
        workspace,
        String::new(),
        None,
        String::new(),
        system_prompt,
    );
    session.set_policy(policy);
    session.set_harness(harness);
    drive_acp_session(session.clone(), inbox, spec);
    json(
        StatusCode::OK,
        serde_json::json!({ "session_id": session.id }),
    )
}

struct DisconnectReaper {
    session: Arc<Session>,
}

impl Drop for DisconnectReaper {
    fn drop(&mut self) {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let session = self.session.clone();
            handle.spawn(async move {
                tokio::time::sleep(crate::session::REAP_GRACE).await;
                session.reap_if_orphaned_and_parked();
            });
        }
    }
}

/// How often an idle stream says something, so a client can tell a quiet
/// server from a dead connection. A client that hears nothing for three of
/// these treats the tail as dropped and reconnects from its cursor.
pub const KEEPALIVE_EVERY: std::time::Duration = std::time::Duration::from_secs(15);

fn events(
    state: &Arc<AppState>,
    query: Option<&str>,
    scope: &SessionScope,
    last_event_id: Option<i64>,
) -> Response<ResponseBody> {
    let params = parse_query(query);
    let Some(session_id) = params
        .iter()
        .find(|(k, _)| k == "session")
        .map(|(_, v)| v.clone())
    else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "session query param required" }),
        );
    };
    let Some(session) = state.sessions.get(&session_id) else {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": "no such session" }),
        );
    };
    if !scope.may_reach(&session.created_by) {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": "no such session" }),
        );
    }
    // A reconnecting SSE client sends Last-Event-ID; the query is for a client
    // that opens the stream by hand. The header wins when both are present.
    let since = last_event_id.or_else(|| since_param(&params));

    let (replay, live_rx) = session.subscribe(since);
    let reaper = DisconnectReaper {
        session: session.clone(),
    };
    event_stream(replay, live_rx, reaper)
}

fn since_param(params: &[(String, String)]) -> Option<i64> {
    params
        .iter()
        .find(|(k, _)| k == "since")
        .and_then(|(_, v)| v.parse::<i64>().ok())
}

fn event_stream<K: Send + Sync + 'static>(
    replay: Vec<LoggedEvent>,
    live_rx: tokio::sync::mpsc::Receiver<LoggedEvent>,
    keep: K,
) -> Response<ResponseBody> {
    let stream = tokio_stream::iter(replay)
        .chain(ReceiverStream::new(live_rx))
        .map(move |logged: LoggedEvent| {
            let _keep = &keep;
            let json = serde_json::to_string(&logged.event).unwrap_or_else(|_| "{}".to_string());
            let frame = format!("id: {}\ndata: {}\n\n", logged.seq, json);
            Ok::<_, std::io::Error>(Frame::data(Bytes::from(frame)))
        });
    let stream = with_keepalive(stream, KEEPALIVE_EVERY);
    Response::builder()
        .status(StatusCode::OK)
        .header(hyper::header::CONTENT_TYPE, "text/event-stream")
        .header(hyper::header::CACHE_CONTROL, "no-cache")
        .body(StreamBody::new(stream).boxed())
        .expect("valid SSE response")
}

fn share_session(session: &Session) -> Response<ResponseBody> {
    match session.share() {
        Some(share) => json(StatusCode::OK, serde_json::json!({ "share": share })),
        None => json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({
                "error": "the server could not make a share link because its random source failed. Try again."
            }),
        ),
    }
}

fn no_shared_session() -> Response<ResponseBody> {
    json(
        StatusCode::NOT_FOUND,
        serde_json::json!({
            "error": "no session is shared under this link. The owner may have stopped sharing it."
        }),
    )
}

async fn watch_summary(state: &Arc<AppState>, share: &str) -> Response<ResponseBody> {
    let Some(session) = state.sessions.by_share(share) else {
        return no_shared_session();
    };
    run_blocking(move || {
        let mut summary = session.summary();
        summary.created_by = None;
        json(
            StatusCode::OK,
            serde_json::to_value(summary).unwrap_or_else(|_| serde_json::json!({})),
        )
    })
    .await
}

fn watch_events(
    state: &Arc<AppState>,
    share: &str,
    query: Option<&str>,
    last_event_id: Option<i64>,
) -> Response<ResponseBody> {
    let Some(session) = state.sessions.by_share(share) else {
        return no_shared_session();
    };
    let since = last_event_id.or_else(|| since_param(&parse_query(query)));
    let Some((replay, live_rx)) = session.watch(share, since) else {
        return no_shared_session();
    };
    event_stream(replay, live_rx, ())
}

fn with_keepalive<S>(
    stream: S,
    every: std::time::Duration,
) -> impl tokio_stream::Stream<Item = Result<Frame<Bytes>, std::io::Error>>
where
    S: tokio_stream::Stream<Item = Result<Frame<Bytes>, std::io::Error>>,
{
    let ticks = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    tokio_stream::StreamExt::timeout_repeating(stream, ticks).map(|item| match item {
        Ok(frame) => frame,
        Err(_idle) => Ok(Frame::data(Bytes::from_static(b": keepalive\n\n"))),
    })
}

fn parse_playbook_command(text: &str) -> Option<String> {
    let id = text.strip_prefix("/playbook ")?.trim();
    if id.is_empty() || id.split_whitespace().count() != 1 {
        None
    } else {
        Some(id.to_string())
    }
}

fn note_playbook_started(session: &Arc<Session>, id: &str, run_id: &str) {
    let message_id: whelk_core::event::MessageId = session.next_assistant_id().into();
    session.emit(whelk_core::event::SessionEvent::MessageStart(
        whelk_core::event::MessageStart {
            message_id: message_id.clone(),
            role: whelk_core::event::Role::Assistant,
            model: Some(session.model()),
            server: None,
            supersedes: None,
            access: None,
        },
    ));
    session.emit(whelk_core::event::SessionEvent::MessageDelta(
        whelk_core::event::MessageDelta {
            message_id: message_id.clone(),
            channel: whelk_core::event::Channel::Text,
            text: format!("Started playbook `{id}` as run session {run_id}."),
            output_tokens: None,
        },
    ));
    session.emit(whelk_core::event::SessionEvent::MessageEnd(
        whelk_core::event::MessageEnd {
            message_id,
            stop_reason: whelk_core::event::StopReason::Natural,
            usage: None,
        },
    ));
}

async fn start_playbook_from_chat(
    state: &Arc<AppState>,
    session: &Arc<Session>,
    id: &str,
) -> Response<ResponseBody> {
    let Some(manifest) = crate::playbook_run::resolve_playbook(id, Some(&session.workspace_root()))
    else {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({
                "error": format!("no playbook `{id}` verified for a run. It must be installed and signed. Check the server log for the reason.")
            }),
        );
    };
    let inputs = std::collections::HashMap::new();
    let missing = missing_required_inputs(&manifest, &inputs);
    if !missing.is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": format!("playbook `{id}` needs inputs a chat command cannot carry ({}). Start it with POST /playbook.", missing.join(", "))
            }),
        );
    }
    if state.sessions.active_loop_count() >= MAX_CONCURRENT_LOOPS {
        return json(
            StatusCode::TOO_MANY_REQUESTS,
            serde_json::json!({
                "error": format!("too many loops and schedules run now (the limit is {MAX_CONCURRENT_LOOPS}). Stop one, then try again.")
            }),
        );
    }
    let model = manifest.model_id.clone().unwrap_or_else(|| session.model());
    match start_playbook_run(
        state,
        manifest,
        session.workspace.clone(),
        session.model_endpoint.clone(),
        session.model_token.clone(),
        model,
        inputs,
        session.policy(),
        1,
        0,
        session.created_by.clone(),
    )
    .await
    {
        Ok(run) => {
            note_playbook_started(session, id, &run.id);
            json(
                StatusCode::OK,
                serde_json::json!({ "ok": true, "playbook_session_id": run.id }),
            )
        }
        Err(refusal) => json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({
                "error": format!("playbook `{id}` cannot run: {}", crate::playbook_run::refusal_reason(&refusal))
            }),
        ),
    }
}

fn turn_images(body: &serde_json::Value) -> Option<Vec<String>> {
    match body.get("images") {
        None | Some(serde_json::Value::Null) => Some(Vec::new()),
        Some(serde_json::Value::Array(urls)) => urls
            .iter()
            .map(|url| {
                url.as_str()
                    .filter(|url| crate::inbox_log::data_url_parts(url).is_some())
                    .map(str::to_string)
            })
            .collect(),
        Some(_) => None,
    }
}

async fn set_session_model(session: &Session, req: Request<Incoming>) -> Response<ResponseBody> {
    let body = match read_json(req).await {
        Ok(body) => body,
        Err(refused) => return refused.response(),
    };
    let Some(model) = body
        .get("model")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|model| !model.is_empty())
    else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "`model` is required: the id of a model that the session's endpoint serves." }),
        );
    };
    if session.is_playbook_run() || session.model_endpoint.is_empty() {
        return json(
            StatusCode::CONFLICT,
            serde_json::json!({
                "error": "this session's model is fixed: a playbook run takes its model from the manifest, and a dsh harness chooses its own. Arm a new session to use a different model."
            }),
        );
    }
    session.set_model(model.to_string());
    json(
        StatusCode::OK,
        serde_json::json!({ "ok": true, "model": model }),
    )
}

const MAX_PROMPT_MESSAGE_ID: usize = 128;

fn prompt_message_id(body: &serde_json::Value) -> Option<String> {
    body.get("message_id")
        .and_then(|v| v.as_str())
        .filter(|id| {
            !id.is_empty()
                && id.len() <= MAX_PROMPT_MESSAGE_ID
                && id.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':')
                })
        })
        .map(str::to_string)
}

async fn message(
    state: &Arc<AppState>,
    session: Arc<Session>,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    let body = match read_json_capped(req, MAX_TURN_BODY_BYTES).await {
        Ok(body) => body,
        Err(refused) => return refused.response(),
    };
    let text = body
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let Some(images) = turn_images(&body) else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": "`images` must be a list of data:image/<type>;base64 URLs. Send each picture as one such URL."
            }),
        );
    };

    if session.is_playbook_run() {
        return json(
            StatusCode::CONFLICT,
            serde_json::json!({
                "error": "this session is a playbook run and takes no turns. Its steps are fixed by the manifest; start a new chat session to talk to a model."
            }),
        );
    }

    if let Some(id) = parse_playbook_command(&text) {
        return start_playbook_from_chat(state, &session, &id).await;
    }

    let queue_id = body
        .get("queue_id")
        .and_then(|v| v.as_str())
        .filter(|id| !id.is_empty())
        .map(str::to_string);
    if queue_id
        .as_deref()
        .is_some_and(|id| !session.claim_follow_up(id))
    {
        return json(StatusCode::OK, serde_json::json!({ "ok": true }));
    }
    let withheld =
        !images.is_empty() && crate::model::accepts_images(&session).await == Some(false);
    let prompt = crate::session::Prompt {
        text,
        images: if withheld { Vec::new() } else { images },
        message_id: prompt_message_id(&body),
    };
    let queued = match queue_id {
        Some(queue_id) => session.enqueue_follow_up(prompt, queue_id),
        None => session.enqueue_prompt(prompt),
    };
    if queued {
        session.emit(whelk_core::event::SessionEvent::TurnAccepted(
            whelk_core::event::TurnAccepted {
                model: Some(session.model()),
            },
        ));
        json(
            StatusCode::OK,
            serde_json::json!({ "ok": true, "images_withheld": withheld }),
        )
    } else {
        json(
            StatusCode::SERVICE_UNAVAILABLE,
            serde_json::json!({
                "error": format!(
                    "the session is shutting down, or its inbox already holds {} turns nobody has read. Wait for the loop to drain, or stop it.",
                    crate::session::INBOX_CAP
                )
            }),
        )
    }
}

/// The maximum answer the council asks each seat for, in tokens. One value for
/// every seat; a seat that wants a different budget is a later refinement.
const COUNCIL_SEAT_MAX_TOKENS: u64 = 1024;

/// An `Oracle` backed by the gateway: it asks each seat's configured upstream
/// through `proxy::ask_seat`, which carries the model timeouts (WHK-608).
struct ProxyOracle {
    state: Arc<AppState>,
}

impl crate::council::Oracle for ProxyOracle {
    fn ask(
        &self,
        server: String,
        model: String,
        messages: Vec<crate::council::ChatMsg>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send>> {
        let state = self.state.clone();
        Box::pin(async move {
            let borrowed: Vec<(&str, &str)> = messages
                .iter()
                .map(|message| (message.role, message.content.as_str()))
                .collect();
            crate::proxy::ask_seat(
                &state.proxy,
                &server,
                &model,
                &borrowed,
                COUNCIL_SEAT_MAX_TOKENS,
            )
            .await
        })
    }
}

/// The seats a client can pick for a council (WHK-608): every configured
/// upstream, its exposure, and the models it serves. The picker shows the
/// cost and the perimeter crossing before the council runs.
async fn council_seats(state: &Arc<AppState>) -> Response<ResponseBody> {
    let catalog = state.proxy.catalog().await;
    let seats: Vec<serde_json::Value> = state
        .proxy
        .registry
        .iter()
        .map(|upstream| {
            serde_json::json!({
                "server": upstream.name,
                "exposure": upstream.exposure.wire(),
                "models": catalog.get(&upstream.name).cloned().unwrap_or_default(),
            })
        })
        .collect();
    json(StatusCode::OK, serde_json::json!({ "seats": seats }))
}

/// Start a council on a session: fan one prompt to the picked seats, stream
/// each as a column, review, and synthesize (WHK-608). The council runs in the
/// background and emits its stages into the session tail, the same log every
/// client reads.
async fn council_turn(
    state: &Arc<AppState>,
    session: Arc<Session>,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    let body = match read_json_capped(req, MAX_TURN_BODY_BYTES).await {
        Ok(body) => body,
        Err(refused) => return refused.response(),
    };
    let prompt = body
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if prompt.is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "`text` is required" }),
        );
    }
    let Some(raw_seats) = body.get("seats").and_then(|v| v.as_array()) else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "`seats` must be a list of { server, model }" }),
        );
    };
    let mut seats = Vec::with_capacity(raw_seats.len());
    for raw in raw_seats {
        let (Some(server), Some(model)) = (
            raw.get("server").and_then(|v| v.as_str()),
            raw.get("model").and_then(|v| v.as_str()),
        ) else {
            return json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({ "error": "each seat needs a server and a model" }),
            );
        };
        let exposure = state
            .proxy
            .registry
            .by_name(server)
            .map(|upstream| upstream.exposure.wire().to_string());
        seats.push(crate::council::Seat {
            server: server.to_string(),
            model: model.to_string(),
            exposure,
        });
    }
    if seats.is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "a council needs at least one seat" }),
        );
    }
    let review = body
        .get("review")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let chairman = body
        .get("chairman")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .filter(|name| seats.iter().any(|seat| &seat.server == name));
    let plan = crate::council::CouncilPlan {
        council_id: session.next_assistant_id(),
        seats,
        review,
        chairman,
        prompt,
    };
    let oracle = Arc::new(ProxyOracle {
        state: state.clone(),
    });
    let runner = session.clone();
    tokio::spawn(async move {
        let next_id = || runner.next_assistant_id().into();
        let emit = |event| runner.emit(event);
        crate::council::run_council(&plan, oracle, next_id, emit).await;
    });
    json(StatusCode::OK, serde_json::json!({ "ok": true }))
}

async fn start_loop(
    state: &AppState,
    session: Arc<Session>,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    let body = match read_json(req).await {
        Ok(body) => body,
        Err(refused) => return refused.response(),
    };
    if !session.loop_status().active
        && !session.has_schedule()
        && state.sessions.active_loop_count() >= MAX_CONCURRENT_LOOPS
    {
        return json(
            StatusCode::TOO_MANY_REQUESTS,
            serde_json::json!({
                "error": format!("too many loops and schedules run now (the limit is {MAX_CONCURRENT_LOOPS}). Stop one, then try again.")
            }),
        );
    }
    let prompt = body
        .get("prompt")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if prompt.trim().is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "`prompt` is required" }),
        );
    }
    let Some(max_iterations) = body
        .get("max_iterations")
        .and_then(|v| v.as_u64())
        .filter(|n| (1..=MAX_LOOP_ITERATIONS).contains(n))
        .map(|n| n as u32)
    else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": format!(
                    "`max_iterations` is required and must be 1..={MAX_LOOP_ITERATIONS}"
                )
            }),
        );
    };
    let done_marker = body
        .get("done_marker")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let allowed_tools = parse_scope(&body, "allowed_tools");
    let allowed_connectors = parse_scope(&body, "allowed_connectors");

    let spend_cap_micros = match body.get("max_spend_micros") {
        None | Some(serde_json::Value::Null) => 0,
        Some(v) => match v.as_u64() {
            Some(n) => n,
            None => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({
                        "error": "`max_spend_micros` must be a whole number of micro-units, and 0 (the default) means no paid calls"
                    }),
                )
            }
        },
    };

    let max_tokens = match body.get("max_tokens") {
        None | Some(serde_json::Value::Null) => None,
        Some(v) => match v.as_u64().filter(|n| *n > 0) {
            Some(n) => Some(n),
            None => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({
                        "error": "`max_tokens` must be a whole number of tokens above 0. Omit it for no token budget."
                    }),
                )
            }
        },
    };
    session.set_token_budget(max_tokens);

    if !session.start_loop(
        prompt,
        max_iterations,
        done_marker,
        allowed_tools,
        allowed_connectors,
        spend_cap_micros,
    ) {
        return json(
            StatusCode::CONFLICT,
            serde_json::json!({
                "error": "a loop is already active on this session. Stop it first with POST /session/<id>/loop/stop."
            }),
        );
    }
    if session.enqueue_loop_start() {
        session.mark_hosted();
        json(
            StatusCode::OK,
            serde_json::json!({ "ok": true, "max_iterations": max_iterations }),
        )
    } else {
        session.stop_loop();
        json(
            StatusCode::SERVICE_UNAVAILABLE,
            serde_json::json!({
                "error": format!(
                    "the session is shutting down, or its inbox already holds {} turns nobody has read. Wait for the loop to drain, or stop it.",
                    crate::session::INBOX_CAP
                )
            }),
        )
    }
}

async fn replay(
    state: &AppState,
    req: Request<Incoming>,
    created_by: Option<String>,
) -> Response<ResponseBody> {
    let body = match read_json(req).await {
        Ok(body) => body,
        Err(refused) => return refused.response(),
    };
    let Some(archive_value) = body.get("archive") else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "`archive` is required: the session archive to replay" }),
        );
    };
    let archive =
        match whelk_core::session_archive::decode_session_archive(&archive_value.to_string()) {
            Ok(archive) => archive,
            Err(why) => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({ "error": why.to_string() }),
                )
            }
        };
    let Some(model) = body
        .get("model")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(str::to_string)
    else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "`model` is required: the candidate to replay against" }),
        );
    };
    let script = whelk_core::replay::script_from_archive(&archive);
    if script.is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "this archive holds no prompt with an answer to replay" }),
        );
    }
    let endpoint_of =
        |named: Option<&serde_json::Value>| -> Result<(String, Option<String>), String> {
            let named = named
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|e| !e.is_empty())
                .map(str::to_string);
            match named {
                Some(endpoint)
                    if !endpoint_names_this_server(&endpoint, &state.config.bind, None) =>
                {
                    Ok((endpoint, None))
                }
                _ => {
                    if !state.proxy.enabled() {
                        return Err("this server has no upstreams of its own, so a replay has nothing to run on. Set WHELK_UPSTREAMS, or name a `model_endpoint`.".to_string());
                    }
                    Ok((
                        format!("http://{}/v1", state.config.bind),
                        Some(state.config.token.clone()),
                    ))
                }
            }
        };
    let (model_endpoint, model_token) = match endpoint_of(body.get("model_endpoint")) {
        Ok(pair) => pair,
        Err(why) => return json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why })),
    };
    let judge: Option<(String, String, Option<String>)> = match body.get("judge") {
        None | Some(serde_json::Value::Null) => None,
        Some(judge) => {
            let Some(judge_model) = judge
                .get("model")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|m| !m.is_empty())
            else {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({ "error": "`judge.model` is required when a judge is named" }),
                );
            };
            match endpoint_of(judge.get("model_endpoint")) {
                Ok((endpoint, token)) => Some((judge_model.to_string(), endpoint, token)),
                Err(why) => {
                    return json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why }))
                }
            }
        }
    };
    let workspace = {
        let resolved = crate::session::expand_workspace(&archive.session.workspace);
        if resolved.is_dir() {
            if let Some(why) = crate::session::workspace_refusal(&resolved) {
                return json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why }));
            }
            archive.session.workspace.clone()
        } else {
            std::env::temp_dir().display().to_string()
        }
    };
    let (candidate, candidate_inbox) = state.sessions.create_owned(
        created_by.clone(),
        workspace.clone(),
        model_endpoint,
        model_token,
        model.clone(),
        archive.session.system_prompt.clone(),
    );
    drop(candidate_inbox);
    let judge_session = judge.as_ref().map(|(judge_model, endpoint, token)| {
        let (session, inbox) = state.sessions.create_owned(
            created_by.clone(),
            workspace.clone(),
            endpoint.clone(),
            token.clone(),
            judge_model.clone(),
            None,
        );
        drop(inbox);
        session.set_replay(Some(crate::session::ReplayState {
            recorded: std::collections::HashMap::new(),
            no_tools: true,
        }));
        session
    });

    let mut outcomes = Vec::with_capacity(script.len());
    for turn in &script {
        let mut recorded: std::collections::HashMap<String, std::collections::VecDeque<String>> =
            std::collections::HashMap::new();
        for tool in &turn.tools {
            recorded
                .entry(tool.name.clone())
                .or_default()
                .push_back(tool.result.clone());
        }
        candidate.set_replay(Some(crate::session::ReplayState {
            recorded,
            no_tools: false,
        }));
        let since = candidate.next_seq();
        candidate.push_user(turn.prompt.clone());
        crate::model::run_turn(candidate.clone(), &state.turn_semaphore).await;
        let answer = answer_since(&candidate, since);
        let judged = match &judge_session {
            Some(judge) => {
                let since = judge.next_seq();
                judge.push_user(whelk_core::replay::judge_prompt(
                    &turn.prompt,
                    &turn.reference,
                    &answer.text,
                ));
                crate::model::run_turn(judge.clone(), &state.turn_semaphore).await;
                whelk_core::replay::judge_verdict(&answer_since(judge, since).text)
            }
            None => None,
        };
        let human = whelk_core::replay::human_target(turn)
            .map(|target| whelk_core::replay::exact_match(target, &answer.text));
        outcomes.push(whelk_core::replay::TurnOutcome {
            prompt: turn.prompt.clone(),
            reference: turn.reference.clone(),
            exact: whelk_core::replay::exact_match(&turn.reference, &answer.text),
            candidate: answer.text,
            judged,
            human,
            prompt_tokens: answer.prompt_tokens,
            completion_tokens: answer.completion_tokens,
            latency_ms: answer.latency_ms,
            ttft_ms: answer.ttft_ms,
            errored: answer.errored,
        });
    }
    candidate.set_replay(None);
    let candidate_archive = candidate.archive(None, &[]);
    state.sessions.remove(&candidate.id);
    if let Some(judge) = &judge_session {
        state.sessions.remove(&judge.id);
    }
    let task = crate::route_table::virtual_task(&archive.session.model)
        .map(|task| task.wire().to_string())
        .unwrap_or_else(|| "general".to_string());
    let mut report = whelk_core::replay::report(
        &task,
        &model,
        judge
            .as_ref()
            .map(|(judge_model, _, _)| judge_model.as_str()),
        outcomes,
    );
    report.reference_rollbacks = whelk_core::replay::rollbacks_in(&archive);
    report.candidate_rollbacks = whelk_core::replay::rollbacks_in(&candidate_archive);
    json(
        StatusCode::OK,
        serde_json::json!({
            "report": report,
            "candidate": candidate_archive,
            "replayed_from": archive.session.id,
        }),
    )
}

struct ReplayAnswer {
    text: String,
    prompt_tokens: i64,
    completion_tokens: i64,
    latency_ms: Option<i64>,
    ttft_ms: Option<i64>,
    errored: bool,
}

fn answer_since(session: &Session, since: crate::session::Seq) -> ReplayAnswer {
    use whelk_core::event::{Channel, Role, SessionEvent};
    let mut answer = ReplayAnswer {
        text: String::new(),
        prompt_tokens: 0,
        completion_tokens: 0,
        latency_ms: None,
        ttft_ms: None,
        errored: false,
    };
    let mut current: Option<whelk_core::event::MessageId> = None;
    let mut started_at: Option<i64> = None;
    let mut first_byte_at: Option<i64> = None;
    for logged in session.log_since(since) {
        match &logged.event {
            SessionEvent::MessageStart(start) if start.role == Role::Assistant => {
                current = Some(start.message_id.clone());
                answer.text.clear();
                answer.errored = false;
                started_at = Some(logged.at);
                first_byte_at = None;
            }
            SessionEvent::MessageDelta(delta)
                if delta.channel == Channel::Text
                    && current.as_ref() == Some(&delta.message_id) =>
            {
                if first_byte_at.is_none() {
                    first_byte_at = Some(logged.at);
                }
                answer.text.push_str(&delta.text);
            }
            SessionEvent::MessageEnd(end) if current.as_ref() == Some(&end.message_id) => {
                if let Some(usage) = &end.usage {
                    answer.prompt_tokens += usage.prompt_tokens.unwrap_or(0);
                    answer.completion_tokens += usage.completion_tokens.unwrap_or(0);
                }
                answer.latency_ms = started_at.map(|start| logged.at - start);
                answer.ttft_ms = started_at
                    .zip(first_byte_at)
                    .map(|(start, first)| first - start);
            }
            SessionEvent::Error(_) => answer.errored = true,
            _ => {}
        }
    }
    answer
}

async fn import_session(
    state: &AppState,
    req: Request<Incoming>,
    created_by: Option<String>,
) -> Response<ResponseBody> {
    let body = match read_json(req).await {
        Ok(body) => body,
        Err(refused) => return refused.response(),
    };
    let Some(archive_value) = body.get("archive") else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "`archive` is required: the session archive to import" }),
        );
    };
    let archive =
        match whelk_core::session_archive::decode_session_archive(&archive_value.to_string()) {
            Ok(archive) => archive,
            Err(why) => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({ "error": why.to_string() }),
                )
            }
        };
    let workspace = body
        .get("workspace")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| archive.session.workspace.clone());
    let resolved = crate::session::expand_workspace(&workspace);
    if !resolved.is_dir() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": format!(
                    "the workspace {workspace} is not a directory on this server. Name one with `workspace` to import here."
                )
            }),
        );
    }
    if let Some(why) = crate::session::workspace_refusal(&resolved) {
        return json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why }));
    }
    let named_endpoint = body
        .get("model_endpoint")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(str::to_string);
    let (model_endpoint, model_token) = match named_endpoint {
        Some(endpoint) if !endpoint_names_this_server(&endpoint, &state.config.bind, None) => {
            (endpoint, None)
        }
        _ => {
            if !state.proxy.enabled() {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({
                        "error": "this server has no upstreams of its own, so an imported session has nothing to run on. Set WHELK_UPSTREAMS, or name a `model_endpoint`."
                    }),
                );
            }
            (
                format!("http://{}/v1", state.config.bind),
                Some(state.config.token.clone()),
            )
        }
    };
    let policy = crate::approval::ApprovalPolicy::parse(&archive.session.policy)
        .unwrap_or_else(crate::approval::ApprovalPolicy::standing);
    let (session, inbox) = state.sessions.create_owned(
        created_by,
        workspace,
        model_endpoint,
        model_token,
        archive.session.model.clone(),
        archive.session.system_prompt.clone(),
    );
    session.set_policy(policy);
    session.adopt_archive(&archive);
    tokio::spawn(run_worker(
        session.clone(),
        inbox,
        state.turn_semaphore.clone(),
        state.plugin_manager.clone(),
    ));
    json(
        StatusCode::OK,
        serde_json::json!({
            "session_id": session.id,
            "events": archive.events.len(),
            "imported_from": archive.session.id,
        }),
    )
}

fn loop_status(session: &Session) -> Response<ResponseBody> {
    let s = session.loop_status();
    json(
        StatusCode::OK,
        serde_json::json!({
            "active": s.active,
            "remaining": s.remaining,
            "total": s.total,
            "allowed_tools": s.allowed_tools,
            "allowed_connectors": s.allowed_connectors,
            "stuck_for": s.stuck_for,
            "tripped_tools": s.tripped_tools,
            "last_exit": s.last_exit,
            "spent_micros": s.spent_micros,
            "spend_cap_micros": s.spend_cap_micros,
            "loop_spent_micros": s.loop_spent_micros,
            "rule_flags": s.rule_flags,
            "hooks_run": s.hooks_run,
            "iterations": s.iterations,
            "tokens_used": s.tokens_used,
            "prompt_tokens": s.prompt_tokens,
            "completion_tokens": s.completion_tokens,
        }),
    )
}

fn parse_scope(body: &serde_json::Value, key: &str) -> Option<std::collections::HashSet<String>> {
    body.get(key).and_then(|v| v.as_array()).map(|arr| {
        arr.iter()
            .filter_map(|v| v.as_str())
            .map(str::to_string)
            .collect::<std::collections::HashSet<String>>()
    })
}

async fn create_schedule(
    state: &AppState,
    session: Arc<Session>,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    let body = match read_json(req).await {
        Ok(body) => body,
        Err(refused) => return refused.response(),
    };
    if !session.loop_status().active
        && !session.has_schedule()
        && state.sessions.active_loop_count() >= MAX_CONCURRENT_LOOPS
    {
        return json(
            StatusCode::TOO_MANY_REQUESTS,
            serde_json::json!({
                "error": format!("too many loops and schedules run now (the limit is {MAX_CONCURRENT_LOOPS}). Stop one, then try again.")
            }),
        );
    }
    let min_interval = std::env::var("WHELK_MIN_SCHEDULE_INTERVAL_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|n| *n >= 1)
        .unwrap_or(MIN_SCHEDULE_INTERVAL_SECS);
    let Some(interval_secs) = body
        .get("interval_secs")
        .and_then(|v| v.as_u64())
        .filter(|n| (min_interval..=MAX_SCHEDULE_INTERVAL_SECS).contains(n))
    else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": format!(
                    "`interval_secs` is required and must be {min_interval}..={MAX_SCHEDULE_INTERVAL_SECS}"
                )
            }),
        );
    };
    let prompt = body
        .get("prompt")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if prompt.trim().is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "`prompt` is required" }),
        );
    }
    let max_iterations = match body.get("max_iterations") {
        None => 1,
        Some(v) => match v.as_u64().filter(|n| (1..=MAX_LOOP_ITERATIONS).contains(n)) {
            Some(n) => n as u32,
            None => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({
                        "error": format!("`max_iterations` must be 1..={MAX_LOOP_ITERATIONS}")
                    }),
                )
            }
        },
    };
    let done_marker = body
        .get("done_marker")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let allowed_tools = parse_scope(&body, "allowed_tools");
    let allowed_connectors = parse_scope(&body, "allowed_connectors");

    let spend_cap_micros = match body.get("max_spend_micros") {
        None | Some(serde_json::Value::Null) => 0,
        Some(v) => match v.as_u64() {
            Some(n) => n,
            None => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({
                        "error": "`max_spend_micros` must be a whole number of micro-units, and 0 (the default) means no paid calls"
                    }),
                )
            }
        },
    };
    let spec = crate::session::ScheduleSpec {
        spend_cap_micros,
        interval: std::time::Duration::from_secs(interval_secs),
        prompt,
        max_iterations,
        done_marker,
        allowed_tools,
        allowed_connectors,
        playbook: None,
    };
    let Some(cancel) = session.set_schedule(spec.clone()) else {
        return json(
            StatusCode::CONFLICT,
            serde_json::json!({
                "error": "a schedule is already active. Cancel it first with DELETE /session/<id>/schedule."
            }),
        );
    };
    session.mark_hosted();
    tokio::spawn(run_scheduler(session, spec, cancel));
    json(
        StatusCode::OK,
        serde_json::json!({ "ok": true, "interval_secs": interval_secs }),
    )
}

fn schedule_status(session: &Session) -> Response<ResponseBody> {
    match session.schedule_spec() {
        Some(spec) => {
            let sort = |set: &std::collections::HashSet<String>| {
                let mut v: Vec<String> = set.iter().cloned().collect();
                v.sort();
                v
            };
            json(
                StatusCode::OK,
                serde_json::json!({
                    "active": true,
                    "interval_secs": spec.interval.as_secs(),
                    "max_iterations": spec.max_iterations,
                    "allowed_tools": spec.allowed_tools.as_ref().map(&sort),
                    "allowed_connectors": spec.allowed_connectors.as_ref().map(&sort),
                }),
            )
        }
        None => json(StatusCode::OK, serde_json::json!({ "active": false })),
    }
}

async fn respond_permission(
    state: &AppState,
    session: Arc<Session>,
    request_id: String,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    let body = match read_json(req).await {
        Ok(body) => body,
        Err(refused) => return refused.response(),
    };
    let (reply, decision) = match body.get("option_id").and_then(|v| v.as_str()) {
        Some("once") => (PermissionReply::Once, "once"),
        Some("always") => (PermissionReply::Always, "always"),
        Some("always_kind") => (PermissionReply::AlwaysKind, "always_kind"),
        _ => (PermissionReply::Reject, "reject"),
    };
    let resolved = session.resolve_permission(&request_id, reply);
    state.enterprise.event(
        "policy",
        serde_json::json!({
            "session": session.id,
            "request": request_id,
            "decision": decision,
            "resolved": resolved,
        }),
    );
    if resolved {
        json(StatusCode::OK, serde_json::json!({ "ok": true }))
    } else {
        json(
            StatusCode::OK,
            serde_json::json!({ "ok": true, "already_resolved": true }),
        )
    }
}

fn list_workspaces(state: &Arc<AppState>) -> serde_json::Value {
    let recents = state
        .sessions
        .summaries()
        .into_iter()
        .map(|summary| summary.workspace)
        .collect();
    workspace_rows(crate::config::setting("WORKSPACE"), recents)
}

fn workspace_rows(configured: Option<String>, recents: Vec<String>) -> serde_json::Value {
    let mut workspaces: Vec<serde_json::Value> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Some(configured) = configured {
        if seen.insert(configured.clone()) {
            workspaces.push(serde_json::json!({ "path": configured, "source": "configured" }));
        }
    }
    for recent in recents {
        if seen.insert(recent.clone()) {
            workspaces.push(serde_json::json!({ "path": recent, "source": "recent" }));
        }
    }
    serde_json::json!({ "workspaces": workspaces })
}

fn catalog_rows(_state: &Arc<AppState>) -> Vec<serde_json::Value> {
    let roots = crate::plugin_install::roots();
    let approvals = crate::plugin_approvals::ApprovalStore::from_env();
    let installs = crate::plugin_catalog::CatalogStore::from_env();
    crate::plugin_catalog::catalog()
        .into_iter()
        .map(|listing| {
            let tier = whelk_core::plugin::verify_manifest(
                &listing.manifest,
                &roots,
                &whelk_core::signature::Ed25519Verifier,
            )
            .unwrap_or(whelk_core::plugin::ConnectorTier::Unsigned);
            let state = whelk_core::catalog::ListingState {
                installed: installs.is_installed(listing.id()),
                enabled: installs.is_enabled(listing.id()),
                approved: approvals
                    .approved(&whelk_core::plugin::manifest_fingerprint(&listing.manifest)),
            };
            whelk_core::catalog::catalog_listing_row(&listing, tier, state)
        })
        .collect()
}

fn plugins_catalog(state: &Arc<AppState>) -> Response<ResponseBody> {
    json(
        StatusCode::OK,
        serde_json::json!({ "plugins": catalog_rows(state) }),
    )
}

fn plugins_catalog_detail(id: &str) -> Response<ResponseBody> {
    match crate::plugin_catalog::listing(id) {
        Some(listing) => json(
            StatusCode::OK,
            serde_json::json!({
                "id": listing.id(),
                "manifest": listing.manifest,
                "summary": listing.summary,
                "description": listing.description,
                "category": listing.category,
                "publisher": listing.publisher,
                "homepage": listing.homepage,
                "license": listing.license.wire(),
            }),
        ),
        None => json(
            StatusCode::NOT_FOUND,
            serde_json::json!({
                "error": format!("no plugin `{id}` is in this server's catalog.")
            }),
        ),
    }
}

async fn plugins_install(state: &Arc<AppState>, req: Request<Incoming>) -> Response<ResponseBody> {
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send JSON: {\"id\": \"...\"}." }),
        );
    };
    let id = body["id"].as_str().unwrap_or_default().trim().to_string();
    if id.is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "`id` is required: the plugin id to install." }),
        );
    }
    let Some(listing) = crate::plugin_catalog::listing(&id) else {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": format!("no plugin `{id}` is in this server's catalog.") }),
        );
    };
    if listing.license.needs_enterprise_license()
        && !matches!(
            state.enterprise.status(),
            crate::enterprise::Status::Running
        )
    {
        return json(
            StatusCode::PAYMENT_REQUIRED,
            serde_json::json!({
                "error": format!(
                    "plugin `{id}` needs the Enterprise module, which is not loaded on this server."
                )
            }),
        );
    }
    let roots = crate::plugin_install::roots();
    let Some(installed) = crate::plugin_install::verify_one(
        &whelk_core::plugin::encode_manifest(&listing.manifest),
        &roots,
    ) else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": format!("plugin `{id}` did not verify, so it was not installed.")
            }),
        );
    };
    let approvals = crate::plugin_approvals::ApprovalStore::from_env();
    if let Err(why) = approvals.approve(&installed) {
        return json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "error": why }),
        );
    }
    let installs = crate::plugin_catalog::CatalogStore::from_env();
    if let Err(why) = installs.install(&id) {
        return json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "error": why }),
        );
    }
    json(
        StatusCode::OK,
        serde_json::json!({ "installed": true, "plugins": catalog_rows(state) }),
    )
}

async fn plugins_uninstall(
    state: &Arc<AppState>,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send JSON: {\"id\": \"...\"}." }),
        );
    };
    let id = body["id"].as_str().unwrap_or_default().trim().to_string();
    if id.is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "`id` is required: the plugin id to remove." }),
        );
    }
    let installs = crate::plugin_catalog::CatalogStore::from_env();
    if let Err(why) = installs.uninstall(&id) {
        return json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "error": why }),
        );
    }
    json(
        StatusCode::OK,
        serde_json::json!({ "installed": false, "plugins": catalog_rows(state) }),
    )
}

fn list_brought_connectors(state: &Arc<AppState>) -> Response<ResponseBody> {
    let mut brought = brought_connector_rows(
        whelk_connectors::remote_mcp::RemoteMcpConnector::configured(),
        whelk_connectors::mcp::McpConnector::configured_stdio(),
    );
    brought.extend(manifest_connector_rows(
        crate::plugin_install::installed_manifests(),
    ));
    json(
        StatusCode::OK,
        serde_json::json!({
            "gateway_enabled": state.gateway.enabled,
            "brought": brought,
        }),
    )
}

fn brought_connector_rows(
    remote: Vec<(String, String)>,
    stdio: Vec<(String, String, Vec<String>)>,
) -> Vec<serde_json::Value> {
    let mut rows: Vec<serde_json::Value> = Vec::new();
    let mut served: Vec<String> = Vec::new();
    for (id, endpoint) in remote {
        let reaches = whelk_connectors::egress_guard::parse_http_url(&endpoint)
            .map(|target| target.host)
            .ok();
        let boundary = whelk_core::plugin::PluginBoundary::remote(&endpoint).wire();
        let refusal = refusal_for(&id, &served, "WHELK_MCP_SERVERS");
        rows.push(serde_json::json!({
            "id": id,
            "transport": "remote",
            "reaches": reaches,
            "verified": false,
            "served": refusal.is_none(),
            "refusal": refusal.clone(),
            "boundary": boundary,
        }));
        if refusal.is_none() {
            served.push(id);
        }
    }
    for (id, program, _args) in stdio {
        let network = matches!(
            whelk_connectors::mcp::McpConnector::egress_for(&id),
            whelk_connectors::mcp::Egress::Allowed
        );
        let boundary = whelk_core::plugin::PluginBoundary::stdio(network).wire();
        let refusal = refusal_for(&id, &served, "WHELK_MCP_STDIO_SERVERS");
        rows.push(serde_json::json!({
            "id": id,
            "transport": "stdio",
            "reaches": serde_json::Value::Null,
            "program": program,
            "verified": false,
            "served": refusal.is_none(),
            "refusal": refusal.clone(),
            "boundary": boundary,
        }));
        if refusal.is_none() {
            served.push(id);
        }
    }
    rows
}

fn manifest_connector_rows(
    manifests: Vec<crate::plugin_install::InstalledManifest>,
) -> Vec<serde_json::Value> {
    let mut rows: Vec<serde_json::Value> = Vec::new();
    let mut served: Vec<String> = Vec::new();
    for installed in manifests {
        let id = installed.manifest.id.clone();
        let tier = installed.tier.wire();
        let (transport, reaches, program) = match &installed.manifest.transport {
            whelk_core::plugin::Transport::Remote { url } => (
                "remote",
                whelk_connectors::egress_guard::parse_http_url(url)
                    .map(|target| serde_json::Value::String(target.host))
                    .unwrap_or(serde_json::Value::Null),
                serde_json::Value::Null,
            ),
            whelk_core::plugin::Transport::Stdio { command, .. } => (
                "stdio",
                serde_json::Value::Null,
                serde_json::Value::String(command.clone()),
            ),
            whelk_core::plugin::Transport::HttpService { container_port, .. } => (
                "http_service",
                serde_json::Value::Null,
                serde_json::Value::String(format!("port {container_port}")),
            ),
            whelk_core::plugin::Transport::InProcess => (
                "in_process",
                serde_json::Value::Null,
                serde_json::Value::Null,
            ),
        };
        let boundary = whelk_core::plugin::PluginBoundary::of(&installed.manifest).wire();
        let placement = placement_wire(&installed.placement);
        let egress = installed
            .egress
            .to_wire()
            .unwrap_or(serde_json::Value::Null);
        let refusal = refusal_for(&id, &served, "WHELK_MCP_MANIFESTS");
        rows.push(serde_json::json!({
            "id": id,
            "transport": transport,
            "reaches": reaches,
            "program": program,
            "tier": tier,
            "verified": tier == "verified",
            "served": refusal.is_none(),
            "refusal": refusal.clone(),
            "boundary": boundary,
            "placement": placement,
            "egress": egress,
        }));
        if refusal.is_none() {
            served.push(id);
        }
    }
    rows
}

fn refusal_for(id: &str, served: &[String], variable: &str) -> Option<String> {
    let live: Vec<&str> = served.iter().map(String::as_str).collect();
    brought_id_is_usable(id, &live, variable).err()
}

fn list_connectors(
    session: &Session,
    token_store: &crate::oauth::store::TokenStore,
    oauth: &crate::oauth::provider::OAuthConfig,
    grants: &crate::connector_grants::GrantStore,
) -> Response<ResponseBody> {
    let enabled = session.enabled_connectors();
    let registry = session.connector_registry();
    let every = crate::connectors::catalog_registry(session.workspace_root());
    let connectors: Vec<serde_json::Value> = crate::connectors::catalog()
        .iter()
        .map(|c| {
            serde_json::json!({
                "id": c.id,
                "display_name": c.display_name,
                "badged": badged_as_built(&registry, c.id).unwrap_or(c.badged),
                "egress": crate::connectors::egress_as_built(&every, c.id).to_wire(),
                "enabled": enabled.iter().any(|e| e == c.id),
                "auth": connector_auth_state(c.id, token_store, oauth),
                "cost_micros": worst_cost_micros(&registry, c.id),
            })
        })
        .map(|row| with_access(row, grants))
        .collect();
    json(
        StatusCode::OK,
        serde_json::json!({ "connectors": connectors }),
    )
}

/// Whether the connector as built badges its answers, which for memory,
/// doc_qa and notebooks depends on where WHELK_EMBED_URL points. The catalog's
/// static flag is what a connector says of itself before it is configured.
fn badged_as_built(
    registry: &whelk_connectors::ConnectorRegistry,
    connector_id: &str,
) -> Option<bool> {
    registry
        .source_for(&format!("{connector_id}.any"))
        .map(|source| source.badged)
}

fn worst_cost_micros(
    registry: &whelk_connectors::ConnectorRegistry,
    connector_id: &str,
) -> Option<u64> {
    let prefix = format!("{connector_id}.");
    let mut worst: Option<u64> = None;
    for tool in registry.advertised_tools() {
        if !tool.name.starts_with(&prefix) {
            continue;
        }
        if let Some(cost) = tool.cost_micros {
            worst = Some(worst.map_or(cost, |best: u64| best.max(cost)));
        }
    }
    worst
}

/// Whether this machine's `gh` is signed in, asked at most once a minute: the
/// connector list is read on every arm sheet, and `gh auth status` is a
/// process.
fn gh_is_signed_in() -> bool {
    use crate::lock::LockRecover;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static LAST: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut last = LAST.lock_recover();
    if let Some((asked, answer)) = *last {
        if asked.elapsed() < Duration::from_secs(60) {
            return answer;
        }
    }
    let answer = whelk_connectors::child_env::command("gh")
        .args(["auth", "status"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    *last = Some((Instant::now(), answer));
    answer
}

fn with_access(
    mut row: serde_json::Value,
    grants: &crate::connector_grants::GrantStore,
) -> serde_json::Value {
    let id = row["id"].as_str().unwrap_or_default().to_string();
    if crate::connector_grants::offers_a_grant(&id) {
        row["access"] = grants.access(&id).as_str().into();
    }
    row
}

async fn set_connector_access(
    state: &Arc<AppState>,
    connector_id: String,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    if !crate::connector_grants::offers_a_grant(&connector_id) {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": format!("`{connector_id}` signs in to nothing, so it has no access to choose.") }),
        );
    }
    let access = read_json(req).await.ok().and_then(|body| {
        body["access"]
            .as_str()
            .and_then(crate::connector_grants::Access::parse)
    });
    let Some(access) = access else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send {\"access\": \"read\"} or {\"access\": \"write\"}." }),
        );
    };
    let grants = state.sessions.grants();
    run_blocking(move || match grants.set(&connector_id, access) {
        Ok(()) => json(
            StatusCode::OK,
            serde_json::json!({ "id": connector_id, "access": access.as_str() }),
        ),
        Err(why) => json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "error": why }),
        ),
    })
    .await
}

fn connector_auth_state(
    id: &str,
    token_store: &crate::oauth::store::TokenStore,
    oauth: &crate::oauth::provider::OAuthConfig,
) -> &'static str {
    if id == "github" {
        return if gh_is_signed_in() {
            "connected"
        } else {
            "needs_auth"
        };
    }
    if crate::oauth::provider::is_known(id) {
        if oauth.provider(id).is_none() {
            return "needs_setup";
        }
        match token_store.get(id) {
            Ok(Some(_)) => "connected",
            Ok(None) => "needs_auth",
            Err(_) => "error",
        }
    } else {
        "not_required"
    }
}

async fn set_connector(
    state: &Arc<AppState>,
    session: Arc<Session>,
    connector_id: String,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    if !crate::connectors::is_known(&connector_id) {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": "no such connector" }),
        );
    }
    let body = match read_json(req).await {
        Ok(body) => body,
        Err(refused) => return refused.response(),
    };
    let Some(enabled) = body.get("enabled").and_then(|v| v.as_bool()) else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "body must be {\"enabled\": bool}" }),
        );
    };

    let _connect_guard = session.connect_lock().lock().await;

    if enabled {
        if let Some(spec) = crate::connectors::mcp_spec(&connector_id) {
            session.reap_dead_connectors();
            if !session.has_live_connector(&connector_id) {
                match spawn_mcp_connector(
                    &state.token_store,
                    &connector_id,
                    &spec,
                    &session.workspace_root(),
                )
                .await
                {
                    Ok(conn) => session.set_live_connector(&connector_id, conn),
                    Err(failure) => return json(failure.status, failure.body()),
                }
            }
        }
        session.set_connector_enabled(&connector_id, true);
    } else {
        session.set_connector_enabled(&connector_id, false);
        session.remove_live_connector(&connector_id);
    }

    json(
        StatusCode::OK,
        serde_json::json!({ "id": connector_id, "enabled": enabled }),
    )
}

pub struct McpSpawnError {
    pub status: StatusCode,
    pub message: String,
}

impl McpSpawnError {
    fn body(&self) -> serde_json::Value {
        serde_json::json!({ "error": self.message })
    }
}

async fn spawn_mcp_connector(
    token_store: &crate::oauth::store::TokenStore,
    connector_id: &str,
    spec: &crate::connectors::McpSpec,
    workspace: &std::path::Path,
) -> Result<Arc<dyn whelk_connectors::Connector>, McpSpawnError> {
    if let Some(why) = spec.broken {
        return Err(McpSpawnError {
            status: StatusCode::NOT_IMPLEMENTED,
            message: why.to_string(),
        });
    }
    let badged = crate::connectors::catalog()
        .iter()
        .find(|c| c.id == connector_id)
        .map(|c| c.badged)
        .unwrap_or(true);
    let args: Vec<String> = spec.args.iter().map(|it| it.to_string()).collect();
    let mut env = match spec.confinement {
        crate::connectors::Confinement::Sandboxed => carried_environment(),
        crate::connectors::Confinement::BrowserDriver => browser_environment(std::env::vars()),
    };
    env.extend(
        spec.env
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string())),
    );
    if !spec.token_env.is_empty() {
        let store = token_store.clone();
        let id = connector_id.to_string();
        let token = match tokio::task::spawn_blocking(move || store.get(&id)).await {
            Ok(Ok(Some(token))) => token,
            Ok(Ok(None)) => {
                return Err(McpSpawnError {
                    status: StatusCode::BAD_REQUEST,
                    message: format!(
                        "connect `{connector_id}` first with GET /connectors/{connector_id}/auth."
                    ),
                })
            }
            Ok(Err(e)) => {
                return Err(McpSpawnError {
                    status: StatusCode::INTERNAL_SERVER_ERROR,
                    message: e.to_string(),
                })
            }
            Err(_) => {
                return Err(McpSpawnError {
                    status: StatusCode::INTERNAL_SERVER_ERROR,
                    message: "keychain task failed unexpectedly".to_string(),
                })
            }
        };
        env.push((spec.token_env.to_string(), token.access_token.clone()));
    }
    let command = match spec.confinement {
        crate::connectors::Confinement::Sandboxed => {
            whelk_connectors::mcp::McpConnector::sandboxed(
                spec.program,
                &args,
                workspace,
                whelk_connectors::mcp::Egress::Allowed,
                env,
            )
        }
        crate::connectors::Confinement::BrowserDriver => {
            whelk_connectors::mcp::McpConnector::browser_driver(spec.program, &args, workspace, env)
        }
    };
    let mut command = command.map_err(|why| McpSpawnError {
        status: StatusCode::BAD_GATEWAY,
        message: format!("couldn't start the {connector_id} MCP server: {why}"),
    })?;
    command.kill_on_drop(true);
    let free = match spec.confinement {
        crate::connectors::Confinement::BrowserDriver => whelk_connectors::mcp::FreeReads::Named(
            spec.free_tools
                .iter()
                .map(|name| name.to_string())
                .collect(),
        ),
        crate::connectors::Confinement::Sandboxed => whelk_connectors::mcp::FreeReads::Hinted,
    };
    let connect = whelk_connectors::McpConnector::connect_with(
        connector_id.to_string(),
        badged,
        command,
        &free,
    );
    match tokio::time::timeout(MCP_CONNECT_TIMEOUT, connect).await {
        Ok(Ok(conn)) => Ok(Arc::new(conn)),
        Err(_elapsed) => Err(McpSpawnError {
            status: StatusCode::BAD_GATEWAY,
            message: format!(
                "the {connector_id} MCP server did not start in {}s. Check that `{}` \
                 is installed and that this server can reach it.",
                MCP_CONNECT_TIMEOUT.as_secs(),
                spec.program
            ),
        }),
        Ok(Err(e)) => Err(McpSpawnError {
            status: StatusCode::BAD_GATEWAY,
            message: format!("couldn't start the {connector_id} MCP server: {e}"),
        }),
    }
}

fn connector_auth_target(state: &Arc<AppState>, connector_id: &str) -> Response<ResponseBody> {
    let Some(config) = state.oauth.provider(connector_id) else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": format!(
                    "connector `{connector_id}` isn't configured for OAuth on this server \
                     (no known provider, or WHELK_OAUTH_{}_CLIENT_ID unset)",
                    connector_id.to_uppercase()
                )
            }),
        );
    };
    let ticket = state.pick_tickets.issue(
        connector_id,
        crate::oauth::pkce::random_token(),
        now_unix(),
        crate::oauth::picker::TicketPurpose::Auth,
    );
    json(
        StatusCode::OK,
        serde_json::json!({
            "connector_id": config.connector_id,
            "auth_path": format!("/connectors/{connector_id}/auth?ticket={}", ticket.token),
            "ticket_expires_in": crate::oauth::picker::TICKET_TTL_SECONDS,
            "must_open_on_hub": true,
            "redirect_port": state.oauth.redirect_port(connector_id),
        }),
    )
}

fn start_connector_auth(state: &Arc<AppState>, connector_id: String) -> Response<ResponseBody> {
    use crate::oauth::{flow, pkce};

    let Some(config) = state.oauth.provider(&connector_id) else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": format!(
                    "connector `{connector_id}` isn't configured for OAuth on this server \
                     (no known provider, or WHELK_OAUTH_{}_CLIENT_ID unset)",
                    connector_id.to_uppercase()
                )
            }),
        );
    };

    let Ok(flow_permit) = state.auth_flows.clone().try_acquire_owned() else {
        return json(
            StatusCode::TOO_MANY_REQUESTS,
            serde_json::json!({
                "error": "too many connector auth flows are open. Finish one, or \
                          wait for one to end, then try again."
            }),
        );
    };

    let fixed_port = state.oauth.redirect_port(&connector_id);
    let bind_addr = format!("127.0.0.1:{}", fixed_port.unwrap_or(0));
    let listener = match std::net::TcpListener::bind(&bind_addr) {
        Ok(l) => l,
        Err(e) => {
            return json(
                StatusCode::INTERNAL_SERVER_ERROR,
                serde_json::json!({
                    "error": format!(
                        "couldn't bind the loopback redirect on {bind_addr}: {e}\
                         {}",
                        if fixed_port.is_some() {
                            ". Another auth flow can hold this fixed port. Finish it, then try again."
                        } else {
                            ""
                        }
                    )
                }),
            )
        }
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");

    let pkce = pkce::Pkce::generate();
    let csrf_state = pkce::random_token();
    let authorize_url = flow::authorize_url(&config, &redirect_uri, &pkce.challenge, &csrf_state);
    let page = auth_page(&config.connector_id, &authorize_url);

    let token_store = state.token_store.clone();
    let verifier = pkce.verifier;
    let callback_timeout = state.oauth.callback_timeout();
    tokio::task::spawn_blocking(move || {
        let _flow_permit = flow_permit;
        match flow::wait_for_callback(&listener, &csrf_state, callback_timeout)
            .and_then(|code| flow::exchange_code(&config, &redirect_uri, &code, &verifier))
        {
            Ok(token) => {
                if let Err(e) = token_store.set(&config.connector_id, &token) {
                    crate::log_error!("oauth: storing {} token failed: {e}", config.connector_id);
                }
            }
            Err(e) => crate::log_error!("oauth: {} flow failed: {e}", config.connector_id),
        }
    });

    html(&page)
}

fn connector_picker_page(state: &Arc<AppState>, connector_id: String) -> Response<ResponseBody> {
    use crate::oauth::picker;

    if connector_id != "google_drive" {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": format!(
                    "`{connector_id}` has no Picker flow. The Picker gives Google Drive \
                     access to each file, and other connectors do not use one."
                )
            }),
        );
    }
    let Some(config) = state.picker.clone() else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": "the Picker isn't configured on this server. Set \
                          WHELK_GOOGLE_PICKER_API_KEY (a browser API key) and \
                          WHELK_GOOGLE_PICKER_APP_ID (your Cloud project number)"
            }),
        );
    };
    let Some(provider) = state.oauth.provider(&connector_id) else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": "Google Drive isn't configured for OAuth on this server \
                          (WHELK_OAUTH_GOOGLE_DRIVE_CLIENT_ID unset)"
            }),
        );
    };
    let token = match state.token_store.get(&connector_id) {
        Ok(Some(token)) => token,
        Ok(None) => {
            return json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({
                    "error": "connect Google Drive first with GET /connectors/google_drive/auth."
                }),
            )
        }
        Err(e) => {
            return json(
                StatusCode::INTERNAL_SERVER_ERROR,
                serde_json::json!({ "error": format!("reading the stored token failed: {e}") }),
            )
        }
    };

    let ticket = state.pick_tickets.issue(
        &connector_id,
        crate::oauth::pkce::random_token(),
        now_unix(),
        crate::oauth::picker::TicketPurpose::Pick,
    );
    let page = picker::picker_page(
        &connector_id,
        &token.access_token,
        &config,
        &provider.client_id,
        &ticket.token,
    );
    html_no_store(&page)
}

fn list_picked_files(
    store: &crate::oauth::picker::PickedFileStore,
    connector_id: &str,
) -> Response<ResponseBody> {
    match store.list(connector_id) {
        Ok(files) => json(
            StatusCode::OK,
            serde_json::json!({ "connector": connector_id, "files": files }),
        ),
        Err(e) => json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "error": format!("reading picked files failed: {e}") }),
        ),
    }
}

async fn record_picked_files(
    state: &Arc<AppState>,
    connector_id: String,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "expected a JSON body: {\"files\": [...]}" }),
        );
    };
    let files: Vec<crate::oauth::picker::PickedFile> = match body.get("files") {
        Some(value) => match serde_json::from_value(value.clone()) {
            Ok(files) => files,
            Err(e) => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({ "error": format!("`files` isn't a list of files: {e}") }),
                )
            }
        },
        None => {
            return json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({ "error": "expected `files`" }),
            )
        }
    };

    let store = state.picked_files.clone();
    let now = now_unix();
    run_blocking(move || match store.record(&connector_id, &files, now) {
        Ok(stored) => json(
            StatusCode::OK,
            serde_json::json!({ "ok": true, "recorded": stored }),
        ),
        Err(e) => json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "error": format!("recording the picks failed: {e}") }),
        ),
    })
    .await
}

fn licensing_error(err: crate::licensing::LicensingError) -> Response<ResponseBody> {
    json(
        StatusCode::BAD_REQUEST,
        serde_json::json!({ "error": err.to_string() }),
    )
}

async fn license_store(state: &Arc<AppState>, req: Request<Incoming>) -> Response<ResponseBody> {
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send the signed org license blob as `license`" }),
        );
    };
    let license = body
        .get("license")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let pull_token = body
        .get("pull_token")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .filter(|value| !value.trim().is_empty());
    match state
        .licensing
        .store_license(license, pull_token, now_unix())
    {
        Ok(()) => json(StatusCode::OK, serde_json::json!({ "stored": true })),
        Err(err) => licensing_error(err),
    }
}

fn roster_list(state: &Arc<AppState>) -> Response<ResponseBody> {
    json(
        StatusCode::OK,
        serde_json::json!({ "roster": state.licensing.roster() }),
    )
}

/// `POST /roster/invite`, with an optional `{ "sub" }`: an invite that names
/// its subject can be redeemed only as that subject (RD-845). With no body,
/// or none, the invite is open to whoever holds the code, as before.
async fn roster_invite(state: &Arc<AppState>, req: Request<Incoming>) -> Response<ResponseBody> {
    let body = read_json(req).await.unwrap_or(serde_json::Value::Null);
    let for_sub = body
        .get("sub")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|it| !it.is_empty());
    let override_url = body
        .get("url")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|it| !it.is_empty());
    match state.licensing.create_invite_for(now_unix(), for_sub) {
        Ok(code) => {
            let (link, host_problem) = match crate::pair::seat_link(&code, None, override_url) {
                Ok(link) => (Some(link), None),
                Err(problem) => (None, Some(problem)),
            };
            json(
                StatusCode::OK,
                serde_json::json!({
                    "code": code,
                    "sub": for_sub,
                    "link": link,
                    "host_problem": host_problem,
                }),
            )
        }
        Err(err) => licensing_error(err),
    }
}

fn roster_remove(state: &Arc<AppState>, sub: &str) -> Response<ResponseBody> {
    match state.licensing.remove(sub) {
        Ok(true) => {
            state.enterprise.roster_changed(&state.licensing.roster());
            json(StatusCode::OK, serde_json::json!({ "removed": sub }))
        }
        Ok(false) => json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": "that seat is not on the roster" }),
        ),
        Err(err) => licensing_error(err),
    }
}

async fn seat_accept(state: &Arc<AppState>, req: Request<Incoming>) -> Response<ResponseBody> {
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send an invite code and a subject" }),
        );
    };
    let code = body
        .get("code")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let sub = body.get("sub").and_then(|v| v.as_str()).unwrap_or_default();
    match state.licensing.accept_invite(code, sub, now_unix()) {
        Ok(lease) => {
            state.enterprise.roster_changed(&state.licensing.roster());
            json(StatusCode::OK, serde_json::json!({ "lease": lease }))
        }
        Err(why) => {
            // The wire says one thing for every reason, so an invite code is not
            // an oracle for how full the team is; the operator's log says which.
            crate::log_info!("an invite was refused: {why}");
            json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({ "error": "that invite is not open on this server." }),
            )
        }
    }
}

fn seat_renew(state: &Arc<AppState>, sub: Option<String>) -> Response<ResponseBody> {
    let Some(sub) = sub else {
        return json(
            StatusCode::FORBIDDEN,
            serde_json::json!({
                "error": "renewing a seat needs its own lease. Present the seat lease, not the server token."
            }),
        );
    };
    match state.licensing.renew(&sub, now_unix()) {
        Ok(lease) => {
            state.enterprise.roster_changed(&state.licensing.roster());
            json(StatusCode::OK, serde_json::json!({ "lease": lease }))
        }
        Err(err) => licensing_error(err),
    }
}

async fn handle_partner_grant(
    state: &Arc<AppState>,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    let body = match read_json(req).await {
        Ok(body) => body,
        Err(refused) => return refused.response(),
    };
    let partner = body
        .get("partner")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if partner.is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "partner is required" }),
        );
    }
    let allowed_models: Vec<String> = body
        .get("allowed_models")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    for model in &allowed_models {
        match model.split_once('/') {
            Some((prefix, rest))
                if !prefix.is_empty()
                    && !rest.is_empty()
                    && prefix != crate::route_table::VIRTUAL_PREFIX => {}
            _ => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({
                        "error": format!(
                            "each model must be a concrete <upstream>/<model> id the way GET /v1/models prints it, not a bare name or a virtual {}/<task> route. \"{model}\" cannot be granted, because a partner can never call it.",
                            crate::route_table::VIRTUAL_PREFIX
                        )
                    }),
                );
            }
        }
    }
    let rate_per_min: u32 = match body.get("rate_per_min") {
        None | Some(serde_json::Value::Null) => 0,
        Some(value) => match value.as_u64().and_then(|n| u32::try_from(n).ok()) {
            Some(rate) => rate,
            None => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({ "error": "rate_per_min must be a whole number that fits in 32 bits. 0 means no limit." }),
                )
            }
        },
    };
    let expires_seconds = match body.get("expires_seconds") {
        None | Some(serde_json::Value::Null) => 86_400,
        Some(value) => match value.as_i64() {
            Some(seconds) => seconds,
            None => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({ "error": "expires_seconds must be a whole number of seconds." }),
                )
            }
        },
    };
    if expires_seconds <= 0 {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "expires_seconds must be a positive number of seconds." }),
        );
    }
    let renewable = match body.get("renewable") {
        None | Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::Bool(renewable)) => *renewable,
        Some(_) => {
            return json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({ "error": "renewable must be true or false." }),
            )
        }
    };
    if expires_seconds > crate::licensing::MAX_PARTNER_GRANT_SECONDS {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": format!(
                    "expires_seconds must be {} (30 days) or less. A grant that is not renewable cannot be recalled before it expires, so a short life is the mitigation. For a longer integration, issue a renewable grant.",
                    crate::licensing::MAX_PARTNER_GRANT_SECONDS
                )
            }),
        );
    }
    match state.licensing.mint_partner_grant(
        &partner,
        allowed_models,
        rate_per_min,
        expires_seconds,
        renewable,
        now_unix(),
    ) {
        Ok(minted) => json(StatusCode::CREATED, minted_grant(&minted)),
        Err(err) => licensing_error(err),
    }
}

fn minted_grant(minted: &crate::licensing::MintedGrant) -> serde_json::Value {
    let mut answer = serde_json::json!({
        "grant": minted.grant,
        "expires_at": minted.expires_at,
        "renewable": minted.renewable_id.is_some(),
    });
    if let Some(id) = &minted.renewable_id {
        answer["id"] = serde_json::json!(id);
    }
    answer
}

fn handle_partner_renewal(
    state: &Arc<AppState>,
    req: &Request<Incoming>,
) -> Response<ResponseBody> {
    let Some(grant) = bearer(req) else {
        return json(
            StatusCode::UNAUTHORIZED,
            serde_json::json!({
                "error": "this request carried no partner grant. Send the grant to renew as Authorization: Bearer <grant>.",
                "reason": "unknown",
            }),
        );
    };
    match state.licensing.renew_partner_grant(grant, now_unix()) {
        Ok(minted) => json(
            StatusCode::OK,
            serde_json::json!({ "grant": minted.grant, "expires_at": minted.expires_at }),
        ),
        Err(refusal) => {
            let status = match refusal {
                crate::licensing::PartnerRefusal::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
                _ => StatusCode::UNAUTHORIZED,
            };
            json(
                status,
                serde_json::json!({ "error": refusal.to_string(), "reason": refusal.reason() }),
            )
        }
    }
}

fn renewable_partner_grants(state: &Arc<AppState>) -> Response<ResponseBody> {
    let grants: Vec<serde_json::Value> = state
        .licensing
        .renewable_partner_grants(now_unix())
        .into_iter()
        .map(|chain| {
            serde_json::json!({
                "id": chain.id,
                "partner": chain.partner,
                "allowed_models": chain.allowed_models,
                "expires_at": chain.exp,
            })
        })
        .collect();
    json(StatusCode::OK, serde_json::json!({ "grants": grants }))
}

fn revoke_partner_grant(state: &Arc<AppState>, id: &str) -> Response<ResponseBody> {
    match state.licensing.revoke_partner_grant(id, now_unix()) {
        Ok(true) => json(StatusCode::OK, serde_json::json!({ "revoked": id })),
        Ok(false) => json(
            StatusCode::NOT_FOUND,
            serde_json::json!({
                "error": "no renewable partner grant with that id is live on this server. GET /partner/grants lists the ones that are."
            }),
        ),
        Err(err) => licensing_error(err),
    }
}

pub(crate) fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn disconnect_connector(
    token_store: &crate::oauth::store::TokenStore,
    connector_id: String,
    oauth: &crate::oauth::provider::OAuthConfig,
) -> Response<ResponseBody> {
    let revocation = revoke_connector_token(token_store, &connector_id, oauth);

    match token_store.delete(&connector_id) {
        Ok(()) => {
            let mut body = serde_json::json!({
                "id": connector_id,
                "auth": connector_auth_state(&connector_id, token_store, oauth),
                "revocation": revocation.tag(),
            });
            if let Some(detail) = revocation.detail() {
                body["revocation_error"] = serde_json::json!(detail);
            }
            json(StatusCode::OK, body)
        }
        Err(e) => json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "error": e.to_string() }),
        ),
    }
}

fn revoke_connector_token(
    token_store: &crate::oauth::store::TokenStore,
    connector_id: &str,
    oauth: &crate::oauth::provider::OAuthConfig,
) -> crate::oauth::revoke::Outcome {
    use crate::oauth::revoke::Outcome;

    let token = match token_store.get(connector_id) {
        Ok(Some(token)) => token,
        Ok(None) => return Outcome::Unsupported,
        Err(e) => return Outcome::Failed(format!("couldn't read the stored token: {e}")),
    };
    match oauth.provider(connector_id) {
        Some(config) => crate::oauth::revoke::revoke(&config, &token),
        None => Outcome::Unsupported,
    }
}

fn auth_page(connector_id: &str, authorize_url: &str) -> String {
    format!(
        "<!doctype html><meta charset=utf-8>\
         <meta http-equiv=refresh content=\"0; url={authorize_url}\">\
         <title>Connect {connector_id}</title>\
         <body style=\"font-family:-apple-system,sans-serif;max-width:32rem;margin:4rem auto;text-align:center\">\
         <h1>Connect {connector_id}</h1>\
         <p>This page opens the sign-in page. If nothing happens,\
         <a href=\"{authorize_url}\">continue here</a>.</p></body>"
    )
}

fn html(body: &str) -> Response<ResponseBody> {
    let full = Full::new(Bytes::from(body.to_string()))
        .map_err(|never| match never {})
        .boxed();
    Response::builder()
        .status(StatusCode::OK)
        .header(hyper::header::CONTENT_TYPE, "text/html; charset=utf-8")
        .body(full)
        .expect("valid HTML response")
}

fn admin_models(state: &AppState) -> Response<ResponseBody> {
    json(
        StatusCode::OK,
        serde_json::json!({
            "root": state.model_pulls.config.root.display().to_string(),
            "models": crate::model_store::list(&state.model_pulls.config.root),
            "pulls": state.model_pulls.statuses(),
            "host": state.model_host.report(),
            "certified": crate::certified::report(crate::certified::detected()),
        }),
    )
}

fn admin_model_remove(state: &AppState, repo: &[&str]) -> Response<ResponseBody> {
    let repo = repo
        .iter()
        .map(|part| percent_decode(part))
        .collect::<Vec<_>>()
        .join("/");
    match crate::model_store::remove(&state.model_pulls.config.root, &repo) {
        Ok(true) => admin_models(state),
        Ok(false) => json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": format!("`{repo}` is not pulled on this server.") }),
        ),
        Err(why) => json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why })),
    }
}

fn memory_for_agent(id: &str) -> Option<whelk_connectors::MemoryConnector> {
    crate::agents::get(id)
        .map(|agent| whelk_connectors::MemoryConnector::at(crate::agents::memory_path(&agent.id)))
}

fn agent_memory(id: &str) -> Response<ResponseBody> {
    let Some(memory) = memory_for_agent(id) else {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": format!("no agent has the id {id:?}.") }),
        );
    };
    match memory.entries() {
        Ok(entries) => json(StatusCode::OK, serde_json::json!({ "entries": entries })),
        Err(why) => json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "error": why.to_string() }),
        ),
    }
}

async fn agent_memory_add(id: &str, req: Request<Incoming>) -> Response<ResponseBody> {
    let Some(memory) = memory_for_agent(id) else {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": format!("no agent has the id {id:?}.") }),
        );
    };
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send {\"text\": \"...\"}" }),
        );
    };
    let text = body.get("text").and_then(|v| v.as_str()).unwrap_or("");
    let tags: Vec<String> = body
        .get("tags")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|t| t.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let parent = body.get("parent").and_then(|v| v.as_u64());
    match memory.add(text, tags, parent) {
        Ok(entry) => json(StatusCode::OK, serde_json::json!(entry)),
        Err(why) => json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({ "error": why.to_string() }),
        ),
    }
}

async fn agent_memory_edit(
    id: &str,
    entry: &str,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    let Some(memory) = memory_for_agent(id) else {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": format!("no agent has the id {id:?}.") }),
        );
    };
    let Ok(entry) = entry.parse::<u64>() else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "the memory id must be a number." }),
        );
    };
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send {\"text\": \"...\"}" }),
        );
    };
    let text = body.get("text").and_then(|v| v.as_str()).unwrap_or("");
    match memory.edit(entry, text) {
        Ok(entry) => json(StatusCode::OK, serde_json::json!(entry)),
        Err(why) => json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({ "error": why.to_string() }),
        ),
    }
}

fn agent_memory_forget(id: &str, entry: &str) -> Response<ResponseBody> {
    let Some(memory) = memory_for_agent(id) else {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": format!("no agent has the id {id:?}.") }),
        );
    };
    let Ok(entry) = entry.parse::<u64>() else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "the memory id must be a number." }),
        );
    };
    match memory.forget_cascade(entry) {
        Ok(removed) if removed.is_empty() => json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": format!("no memory with id {entry} for this agent.") }),
        ),
        Ok(removed) => json(StatusCode::OK, serde_json::json!({ "removed": removed })),
        Err(why) => json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "error": why.to_string() }),
        ),
    }
}

fn admin_memory_entries() -> Response<ResponseBody> {
    match whelk_connectors::MemoryConnector::from_env().entries() {
        Ok(entries) => json(StatusCode::OK, serde_json::json!({ "entries": entries })),
        Err(why) => json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "error": why.to_string() }),
        ),
    }
}

fn admin_memory_forget(id: &str) -> Response<ResponseBody> {
    let Ok(id) = id.parse::<u64>() else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "the memory id must be a number." }),
        );
    };
    match whelk_connectors::MemoryConnector::from_env().forget_cascade(id) {
        Ok(removed) if removed.is_empty() => json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": format!("no memory with id {id} on this server.") }),
        ),
        Ok(removed) => json(StatusCode::OK, serde_json::json!({ "removed": removed })),
        Err(why) => json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "error": why.to_string() }),
        ),
    }
}

fn admin_agent_instructions() -> Response<ResponseBody> {
    json(
        StatusCode::OK,
        serde_json::json!({ "instructions": crate::agents::default_agent().soul }),
    )
}

async fn admin_set_agent_instructions(req: Request<Incoming>) -> Response<ResponseBody> {
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send {\"instructions\": \"...\"}" }),
        );
    };
    let text = body
        .get("instructions")
        .and_then(|value| value.as_str())
        .unwrap_or("");
    let mut agent = crate::agents::default_agent();
    agent.soul = text.to_string();
    match crate::agents::update(&agent) {
        Ok(()) => json(
            StatusCode::OK,
            serde_json::json!({ "instructions": crate::agents::default_agent().soul }),
        ),
        Err(why) => json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({ "error": why }),
        ),
    }
}

pub(crate) fn ensure_agent_conversation(
    state: &Arc<AppState>,
    agent: &crate::agents::Agent,
) -> Result<Arc<crate::session::Session>, String> {
    let owner = crate::agents::conversation_owner(&agent.id);
    if let Some(existing) = state.sessions.find_by_owner(&owner) {
        return Ok(existing);
    }
    let Some(model) = state.model_host.report().model.filter(|m| !m.is_empty()) else {
        return Err(
            "this server has no model set, so it cannot open the agent's conversation.".to_string(),
        );
    };
    let model_endpoint = format!("http://{}/v1", state.config.bind);
    let workspace = agent
        .workspaces
        .first()
        .cloned()
        .unwrap_or_else(|| state.gateway.workspace.to_string_lossy().into_owned());
    let (session, inbox) = state.sessions.create_owned(
        Some(owner),
        workspace,
        model_endpoint,
        Some(state.config.token.clone()),
        model,
        None,
    );
    session.set_agent(&agent.id);
    match agent
        .rung
        .as_deref()
        .and_then(crate::approval::ApprovalPolicy::parse)
    {
        Some(rung) => session.set_policy(rung),
        None => session.set_policy(crate::approval::ApprovalPolicy::standing()),
    }
    for id in crate::connectors::default_session_connectors() {
        session.set_connector_enabled(&id, true);
    }
    state.sessions.keep_if_persisting(&session);
    tokio::spawn(crate::model::run_worker(
        session.clone(),
        inbox,
        state.turn_semaphore.clone(),
        state.plugin_manager.clone(),
    ));
    Ok(session)
}

async fn agent_conversation(state: &Arc<AppState>, id: &str) -> Response<ResponseBody> {
    let Some(agent) = crate::agents::get(id) else {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": format!("no agent has the id {id:?}.") }),
        );
    };
    match ensure_agent_conversation(state, &agent) {
        Ok(session) => json(
            StatusCode::OK,
            serde_json::json!({ "session_id": session.id }),
        ),
        Err(why) => json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({ "error": why }),
        ),
    }
}

fn agent_habits(id: &str) -> Response<ResponseBody> {
    if crate::agents::get(id).is_none() {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": format!("no agent has the id {id:?}.") }),
        );
    }
    json(
        StatusCode::OK,
        serde_json::json!({ "habits": crate::habits::list(id) }),
    )
}

async fn agent_habit_create(id: &str, req: Request<Incoming>) -> Response<ResponseBody> {
    if crate::agents::get(id).is_none() {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": format!("no agent has the id {id:?}.") }),
        );
    }
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send {\"prompt\": \"...\", \"cadence\": {\"every\": \"daily\", \"minute_of_day\": 480}}" }),
        );
    };
    let prompt = body.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
    let offset = body
        .get("offset_minutes")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let cadence: crate::habits::Cadence = match body.get("cadence").cloned() {
        Some(value) => match serde_json::from_value(value) {
            Ok(cadence) => cadence,
            Err(why) => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({ "error": format!("the cadence is not one this server knows: {why}. Send {{\"every\": \"hourly|daily|weekdays|weekly\", ...}}.") }),
                )
            }
        },
        None => {
            return json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({ "error": "send a cadence, for example {\"every\": \"daily\", \"minute_of_day\": 480}." }),
            )
        }
    };
    match crate::habits::create(id, prompt, cadence, offset) {
        Ok(habit) => json(StatusCode::OK, serde_json::json!(habit)),
        Err(why) => json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({ "error": why }),
        ),
    }
}

fn agent_habit_forget(id: &str, habit: &str) -> Response<ResponseBody> {
    match crate::habits::forget(id, habit) {
        Ok(()) => json(StatusCode::OK, serde_json::json!({ "forgot": habit })),
        Err(why) => json(StatusCode::NOT_FOUND, serde_json::json!({ "error": why })),
    }
}

async fn agent_habit_pause(
    id: &str,
    habit: &str,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    let paused = match read_json(req).await {
        Ok(body) => body.get("paused").and_then(|v| v.as_bool()).unwrap_or(true),
        Err(_) => true,
    };
    match crate::habits::set_paused(id, habit, paused) {
        Ok(habit) => json(StatusCode::OK, serde_json::json!(habit)),
        Err(why) => json(StatusCode::NOT_FOUND, serde_json::json!({ "error": why })),
    }
}

fn agent_habit_run(state: &Arc<AppState>, id: &str, habit_id: &str) -> Response<ResponseBody> {
    let Some(agent) = crate::agents::get(id) else {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": format!("no agent has the id {id:?}.") }),
        );
    };
    let Some(habit) = crate::habits::list(id)
        .into_iter()
        .find(|h| h.id == habit_id)
    else {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": format!("no habit has the id {habit_id:?}.") }),
        );
    };
    let running = habit.id.clone();
    let state = state.clone();
    let agent_id = agent.id.clone();
    let habit_id = habit.id.clone();
    tokio::spawn(async move {
        let outcome = crate::habits::fire(&state, &agent, &habit).await;
        crate::habits::record_run(
            &agent_id,
            &habit_id,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or_default(),
            outcome,
        );
    });
    json(
        StatusCode::ACCEPTED,
        serde_json::json!({ "running": running }),
    )
}

fn agents_list() -> Response<ResponseBody> {
    json(
        StatusCode::OK,
        serde_json::json!({ "agents": crate::agents::list() }),
    )
}

fn agent_read(id: &str) -> Response<ResponseBody> {
    match crate::agents::get(id) {
        Some(agent) => json(StatusCode::OK, serde_json::json!(agent)),
        None => json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": format!("no agent has the id {id:?}.") }),
        ),
    }
}

async fn agent_create(req: Request<Incoming>) -> Response<ResponseBody> {
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send {\"name\": \"...\", \"mascot\": \"...\", \"soul\": \"...\"}" }),
        );
    };
    let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let mascot = body.get("mascot").and_then(|v| v.as_str()).unwrap_or("");
    let soul = body.get("soul").and_then(|v| v.as_str()).unwrap_or("");
    match crate::agents::create(name, mascot, soul) {
        Ok(agent) => json(StatusCode::OK, serde_json::json!(agent)),
        Err(why) => json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({ "error": why }),
        ),
    }
}

async fn agent_update(id: &str, req: Request<Incoming>) -> Response<ResponseBody> {
    let Some(mut agent) = crate::agents::get(id) else {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": format!("no agent has the id {id:?}.") }),
        );
    };
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send the fields to change" }),
        );
    };
    if let Some(name) = body.get("name").and_then(|v| v.as_str()) {
        agent.name = name.to_string();
    }
    if let Some(mascot) = body.get("mascot").and_then(|v| v.as_str()) {
        agent.mascot = mascot.to_string();
    }
    if let Some(soul) = body.get("soul").and_then(|v| v.as_str()) {
        agent.soul = soul.to_string();
    }
    if let Some(route) = body.get("route") {
        agent.route = route.as_str().map(|s| s.to_string());
    }
    if let Some(rung) = body.get("rung") {
        agent.rung = rung.as_str().map(|s| s.to_string());
    }
    if let Some(workspaces) = body.get("workspaces").and_then(|v| v.as_array()) {
        agent.workspaces = workspaces
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect();
    }
    match crate::agents::update(&agent) {
        Ok(()) => json(
            StatusCode::OK,
            serde_json::json!(crate::agents::get(id).unwrap_or(agent)),
        ),
        Err(why) => json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({ "error": why }),
        ),
    }
}

fn agent_forget(id: &str) -> Response<ResponseBody> {
    match crate::agents::forget(id) {
        Ok(()) => json(StatusCode::OK, serde_json::json!({ "forgot": id })),
        Err(why) => json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({ "error": why }),
        ),
    }
}

fn resolved_brain(state: &AppState) -> Option<Arc<crate::brain::Brain>> {
    let policy = Arc::new(crate::config::access_policy());
    crate::brain::BrainHost::resolved(crate::brain::configured(), state.products.clone(), policy)
        .current()
}

fn admin_brain_episodes(state: &AppState) -> Response<ResponseBody> {
    let Some(brain) = resolved_brain(state) else {
        return json(StatusCode::OK, serde_json::json!({ "episodes": [] }));
    };
    let viewer = brain.policy().operator_access();
    match brain.episodes(&viewer, 200) {
        Ok(episodes) => json(StatusCode::OK, serde_json::json!({ "episodes": episodes })),
        Err(why) => json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "error": why }),
        ),
    }
}

fn admin_brain_forget(state: &AppState, uuid: &str) -> Response<ResponseBody> {
    let Some(brain) = resolved_brain(state) else {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": "no org brain is configured on this server." }),
        );
    };
    let viewer = brain.policy().operator_access();
    match brain.forget(uuid, &viewer) {
        Ok(message) => json(StatusCode::OK, serde_json::json!({ "message": message })),
        Err(why) => json(StatusCode::NOT_FOUND, serde_json::json!({ "error": why })),
    }
}

fn style_profile_enabled() -> bool {
    crate::config::flag_is_on(crate::config::setting("STYLE_PROFILE").as_deref())
}

fn style_profile_store() -> crate::brain::StyleProfile {
    crate::brain::StyleProfile::at(crate::brain::StyleProfile::default_path())
}

fn admin_style_profile() -> Response<ResponseBody> {
    let enabled = style_profile_enabled();
    match style_profile_store().read() {
        Some(profile) => json(
            StatusCode::OK,
            serde_json::json!({
                "enabled": enabled,
                "profile": profile.profile,
                "built_at": profile.built_at,
                "sample_size": profile.sample_size,
                "edited": profile.edited,
            }),
        ),
        None => json(StatusCode::OK, serde_json::json!({ "enabled": enabled })),
    }
}

async fn admin_style_profile_edit(req: Request<Incoming>) -> Response<ResponseBody> {
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send {\"profile\": \"the style guidance\"}" }),
        );
    };
    let profile = body
        .get("profile")
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    if profile.is_empty() {
        return json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({
                "error": "the profile cannot be empty. Write the style guidance, or delete the profile instead."
            }),
        );
    }
    let store = style_profile_store();
    let sample_size = store.read().map(|p| p.sample_size).unwrap_or(0);
    let stored = crate::brain::StoredProfile {
        profile,
        built_at: whelk_core::brain::rfc3339_utc(now_unix()),
        sample_size,
        edited: true,
    };
    match store.write(&stored) {
        Ok(()) => json(
            StatusCode::OK,
            serde_json::json!({
                "profile": stored.profile,
                "built_at": stored.built_at,
                "sample_size": stored.sample_size,
                "edited": true,
            }),
        ),
        Err(why) => json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "error": why }),
        ),
    }
}

async fn admin_style_profile_rebuild(state: &AppState) -> Response<ResponseBody> {
    if !style_profile_enabled() {
        return json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({
                "error": "the writing-style profile is off. Set WHELK_SERVER_STYLE_PROFILE=1 to turn it on."
            }),
        );
    }
    let connector = crate::connectors::google_workspace_connector();
    let store = style_profile_store();
    match crate::brain::build_style_profile(&state.proxy, &connector, &store).await {
        Ok(count) => json(StatusCode::OK, serde_json::json!({ "built": count })),
        Err(why) => json(
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::json!({ "error": why }),
        ),
    }
}

fn admin_style_profile_delete() -> Response<ResponseBody> {
    match style_profile_store().delete() {
        Ok(()) => json(StatusCode::OK, serde_json::json!({ "deleted": true })),
        Err(why) => json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "error": why }),
        ),
    }
}

async fn admin_model_pull(state: &AppState, req: Request<Incoming>) -> Response<ResponseBody> {
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send {\"repo\": \"owner/name\"}, and a \"revision\" if not main" }),
        );
    };
    let repo = body
        .get("repo")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let revision = body
        .get("revision")
        .and_then(|v| v.as_str())
        .filter(|r| !r.is_empty())
        .unwrap_or("main");
    let quant = body
        .get("quant")
        .and_then(|v| v.as_str())
        .filter(|q| !q.is_empty());
    let (repo, repo_quant) = crate::certified::split_quant(repo);
    let quant = quant.or(repo_quant.as_deref());
    match state.model_pulls.start(&repo, revision, quant) {
        Ok(job) => json(
            StatusCode::ACCEPTED,
            serde_json::json!({ "job": job, "status": "/admin/models" }),
        ),
        Err(why) => json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why })),
    }
}

fn admin_connectors(state: &AppState, reached: &SocketAddr) -> Response<ResponseBody> {
    let settings = crate::admin::state(reached)["settings"].clone();
    json(
        StatusCode::OK,
        crate::connector_setup::descriptors(
            &settings,
            gh_is_signed_in(),
            &state.oauth,
            &state.token_store,
            crate::connector_setup::node_present(),
        ),
    )
}

async fn admin_github_token(req: Request<Incoming>) -> Response<ResponseBody> {
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send JSON: {\"token\": \"...\"}." }),
        );
    };
    let token = body["token"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string();
    if token.is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "`token` is required: a GitHub fine-grained token." }),
        );
    }
    run_blocking(move || match gh_login_with_token(&token) {
        Ok(()) => json(StatusCode::OK, serde_json::json!({ "connected": true })),
        Err(why) => json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why })),
    })
    .await
}

fn gh_login_with_token(token: &str) -> Result<(), String> {
    use std::io::Write;
    let mut child = whelk_connectors::child_env::command("gh")
        .args(["auth", "login", "--hostname", "github.com", "--with-token"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|why| {
            format!("The gh CLI could not run ({why}). Install gh on the server, then try again.")
        })?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(token.as_bytes())
            .map_err(|why| format!("The token could not be handed to gh: {why}."))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|why| format!("gh stopped before it answered: {why}."))?;
    if output.status.success() {
        return Ok(());
    }
    let detail = String::from_utf8_lossy(&output.stderr);
    let detail = detail.trim();
    Err(if detail.is_empty() {
        "GitHub refused the token. Check that it is a fine-grained token with Contents and Pull requests permissions.".to_string()
    } else {
        format!("GitHub refused the token: {detail}")
    })
}

fn admin_github_ssh_key() -> Response<ResponseBody> {
    match crate::ssh_key::public_key() {
        Ok(key) => json(StatusCode::OK, serde_json::json!({ "public_key": key })),
        Err(why) => json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "error": format!("the server could not make its SSH key: {why}") }),
        ),
    }
}

async fn admin_github_ssh_key_upload(req: Request<Incoming>) -> Response<ResponseBody> {
    let body = read_json(req).await.unwrap_or(serde_json::Value::Null);
    let title = body["title"]
        .as_str()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or("whelk-server")
        .to_string();
    run_blocking(move || {
        let key = match crate::ssh_key::public_key() {
            Ok(key) => key,
            Err(why) => {
                return json(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    serde_json::json!({
                        "error": format!("the server could not make its SSH key: {why}")
                    }),
                )
            }
        };
        match gh_upload_ssh_key(&title, &key) {
            Ok(()) => json(StatusCode::OK, serde_json::json!({ "uploaded": true })),
            Err(why) => json(
                StatusCode::BAD_GATEWAY,
                serde_json::json!({ "error": why, "public_key": key }),
            ),
        }
    })
    .await
}

fn gh_upload_ssh_key(title: &str, key: &str) -> Result<(), String> {
    let output = whelk_connectors::child_env::command("gh")
        .args(["api", "-X", "POST", "/user/keys", "-f"])
        .arg(format!("title={title}"))
        .arg("-f")
        .arg(format!("key={key}"))
        .output()
        .map_err(|why| {
            format!(
                "The gh CLI could not run ({why}). Install gh and link the GitHub connector, or add the key by hand."
            )
        })?;
    if output.status.success() {
        return Ok(());
    }
    let detail = String::from_utf8_lossy(&output.stderr);
    let detail = detail.trim();
    Err(if detail.is_empty() {
        "GitHub refused the SSH key. Link the GitHub connector, or add the key by hand.".to_string()
    } else {
        format!("GitHub refused the SSH key: {detail}")
    })
}

async fn admin_connector_check(id: String, req: Request<Incoming>) -> Response<ResponseBody> {
    let body = read_json(req).await.unwrap_or(serde_json::Value::Null);
    let field = |name: &str| {
        body.get(name)
            .and_then(|value| value.as_str())
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };
    match id.as_str() {
        "web_search" => {
            let provider = field("WHELK_WEB_SEARCH_PROVIDER").unwrap_or_default();
            if provider == "cloudflare" {
                let (Some(account), Some(token)) = (
                    field("WHELK_CLOUDFLARE_WEBSEARCH_ACCOUNT"),
                    field("WHELK_CLOUDFLARE_WEBSEARCH_TOKEN"),
                ) else {
                    return json(
                        StatusCode::BAD_REQUEST,
                        serde_json::json!({ "error": "Enter the Cloudflare account id and API token first." }),
                    );
                };
                let gateway = field("WHELK_CLOUDFLARE_WEBSEARCH_GATEWAY");
                let backend = field("WHELK_CLOUDFLARE_WEBSEARCH_BACKEND");
                return run_blocking(move || {
                    let search = whelk_connectors::CloudflareSearch::from_parts(
                        &account,
                        &token,
                        gateway.as_deref(),
                        backend.as_deref(),
                    );
                    check_result(search.search_hits("whelk"))
                })
                .await;
            }
            let Some(url) = field("WHELK_SEARXNG_URL") else {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({ "error": "Enter the SearXNG URL first." }),
                );
            };
            run_blocking(move || {
                let search = whelk_connectors::SearxngConnector::new(Some(url));
                check_result(search.search_hits("whelk"))
            })
            .await
        }
        "notion" => {
            run_blocking(|| match crate::connectors::notion_check() {
                Ok(detail) => json(
                    StatusCode::OK,
                    serde_json::json!({ "ok": true, "detail": detail }),
                ),
                Err(detail) => json(
                    StatusCode::OK,
                    serde_json::json!({ "ok": false, "detail": detail }),
                ),
            })
            .await
        }
        "slack" => {
            run_blocking(|| match crate::connectors::slack_check() {
                Ok(detail) => json(
                    StatusCode::OK,
                    serde_json::json!({ "ok": true, "detail": detail }),
                ),
                Err(detail) => json(
                    StatusCode::OK,
                    serde_json::json!({ "ok": false, "detail": detail }),
                ),
            })
            .await
        }
        "teams" => {
            run_blocking(|| match crate::connectors::teams_check() {
                Ok(detail) => json(
                    StatusCode::OK,
                    serde_json::json!({ "ok": true, "detail": detail }),
                ),
                Err(detail) => json(
                    StatusCode::OK,
                    serde_json::json!({ "ok": false, "detail": detail }),
                ),
            })
            .await
        }
        "outlook" => {
            run_blocking(|| match crate::connectors::outlook_check() {
                Ok(detail) => json(
                    StatusCode::OK,
                    serde_json::json!({ "ok": true, "detail": detail }),
                ),
                Err(detail) => json(
                    StatusCode::OK,
                    serde_json::json!({ "ok": false, "detail": detail }),
                ),
            })
            .await
        }
        "sharepoint" => {
            run_blocking(|| match crate::connectors::sharepoint_check() {
                Ok(detail) => json(
                    StatusCode::OK,
                    serde_json::json!({ "ok": true, "detail": detail }),
                ),
                Err(detail) => json(
                    StatusCode::OK,
                    serde_json::json!({ "ok": false, "detail": detail }),
                ),
            })
            .await
        }
        "google_drive" => {
            if crate::connector_setup::node_present() {
                json(
                    StatusCode::OK,
                    serde_json::json!({ "ok": true, "detail": "Node is on this server, so the connector can run its MCP server." }),
                )
            } else {
                json(
                    StatusCode::OK,
                    serde_json::json!({ "ok": false, "detail": "Node is not on this server. The connector runs its MCP server with npx, so install Node." }),
                )
            }
        }
        other => json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": format!("`{other}` has no check.") }),
        ),
    }
}

fn check_result(
    hits: Result<Vec<whelk_connectors::searxng::SearchHit>, whelk_connectors::ConnectorError>,
) -> Response<ResponseBody> {
    match hits {
        Ok(hits) => json(
            StatusCode::OK,
            serde_json::json!({
                "ok": true,
                "detail": format!("Web search answered with {} results.", hits.len()),
            }),
        ),
        Err(why) => json(
            StatusCode::OK,
            serde_json::json!({ "ok": false, "detail": why.to_string() }),
        ),
    }
}

async fn admin_mcp_add(req: Request<Incoming>) -> Response<ResponseBody> {
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send JSON: {\"id\", \"url\", \"bearer\" (optional), \"seats\" (optional)}." }),
        );
    };
    let id = body["id"].as_str().unwrap_or_default().trim().to_string();
    let url = body["url"].as_str().unwrap_or_default().trim().to_string();
    let bearer = body["bearer"]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let seats = body["seats"].as_bool().unwrap_or(false);
    if id.is_empty() || url.is_empty() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "`id` and `url` are required." }),
        );
    }
    let Ok(target) = url.parse::<hyper::Uri>() else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": format!("`{url}` is not a URL.") }),
        );
    };
    let Some(host) = target.host().map(str::to_string) else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "the URL has no host." }),
        );
    };
    let port = target.port_u16().unwrap_or(match target.scheme_str() {
        Some("http") => 80,
        _ => 443,
    });
    if let Err(why) = whelk_connectors::egress_guard::operator_addrs_async(&host, port).await {
        return json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why }));
    }
    let current = crate::config::setting(crate::named_mcp::SERVERS_SETTING).unwrap_or_default();
    let (new_raw, bearer_var) =
        match crate::named_mcp::with_entry(&current, &id, &url, seats, bearer.is_some()) {
            Ok(pair) => pair,
            Err(why) => return json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why })),
        };
    let mut changes = std::collections::BTreeMap::new();
    changes.insert(
        format!("WHELK_SERVER_{}", crate::named_mcp::SERVERS_SETTING),
        new_raw,
    );
    if let (Some(variable), Some(secret)) = (&bearer_var, &bearer) {
        changes.insert(variable.clone(), secret.clone());
    }
    let allowed = bearer_var.clone();
    match crate::settings::write_allowing(&changes, |name| allowed.as_deref() == Some(name)) {
        Ok(path) => json(
            StatusCode::OK,
            serde_json::json!({
                "id": id,
                "file": path.display().to_string(),
                "restart_required": true,
            }),
        ),
        Err(why) => {
            let status = match why {
                crate::settings::SettingsError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
                crate::settings::SettingsError::NoFile => StatusCode::CONFLICT,
                _ => StatusCode::BAD_REQUEST,
            };
            json(status, serde_json::json!({ "error": why.to_string() }))
        }
    }
}

fn admin_mcp_remove(id: &str) -> Response<ResponseBody> {
    let current = crate::config::setting(crate::named_mcp::SERVERS_SETTING).unwrap_or_default();
    let (new_raw, bearer_var) = crate::named_mcp::without_entry(&current, id);
    let mut changes = std::collections::BTreeMap::new();
    changes.insert(
        format!("WHELK_SERVER_{}", crate::named_mcp::SERVERS_SETTING),
        new_raw,
    );
    if let Some(variable) = &bearer_var {
        changes.insert(variable.clone(), String::new());
    }
    let allowed = bearer_var.clone();
    match crate::settings::write_allowing(&changes, |name| allowed.as_deref() == Some(name)) {
        Ok(path) => json(
            StatusCode::OK,
            serde_json::json!({
                "id": id,
                "file": path.display().to_string(),
                "restart_required": true,
            }),
        ),
        Err(why) => {
            let status = match why {
                crate::settings::SettingsError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
                crate::settings::SettingsError::NoFile => StatusCode::CONFLICT,
                _ => StatusCode::BAD_REQUEST,
            };
            json(status, serde_json::json!({ "error": why.to_string() }))
        }
    }
}

async fn admin_product_add(state: &AppState, req: Request<Incoming>) -> Response<ResponseBody> {
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send the product manifest as one JSON object: {\"name\", \"service\": {\"image\", ...}}, with the optional fields \"mirror\", \"backup\" and \"lanes\"." }),
        );
    };
    let manifest = match crate::products::Manifest::parse(&body.to_string()) {
        Ok(manifest) => manifest,
        Err(why) => return json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why })),
    };
    match state.products.add(manifest).await {
        Ok(report) => json(
            StatusCode::CREATED,
            serde_json::json!({ "product": report }),
        ),
        Err(why) => product_refusal(why),
    }
}

async fn admin_product_remove(state: &AppState, name: &str) -> Response<ResponseBody> {
    match state.products.remove(name).await {
        Ok(()) => json(
            StatusCode::OK,
            serde_json::json!({ "removed": name, "volumes": "kept" }),
        ),
        Err(why) => product_refusal(why),
    }
}

fn admin_product_log(state: &AppState, name: &str) -> Response<ResponseBody> {
    match state.products.log_tail(name, 200) {
        Ok(log) => json(
            StatusCode::OK,
            serde_json::json!({ "name": name, "log": log }),
        ),
        Err(why) => product_refusal(why),
    }
}

async fn admin_product_secret_set(
    state: &AppState,
    name: &str,
    key: &str,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    let value = read_json(req).await.ok().and_then(|body| {
        body.get("value")
            .and_then(serde_json::Value::as_str)
            .map(String::from)
    });
    let Some(value) = value else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send the secret as JSON: {\"value\": \"...\"}." }),
        );
    };
    match state.products.set_secret(name, key, &value).await {
        Ok(secrets) => json(
            StatusCode::OK,
            serde_json::json!({ "name": name, "secrets": secrets }),
        ),
        Err(why) => product_refusal(why),
    }
}

async fn admin_product_secret_remove(
    state: &AppState,
    name: &str,
    key: &str,
) -> Response<ResponseBody> {
    match state.products.remove_secret(name, key).await {
        Ok(secrets) => json(
            StatusCode::OK,
            serde_json::json!({ "name": name, "secrets": secrets }),
        ),
        Err(why) => product_refusal(why),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct IngressRequest {
    host: String,
    product: String,
    port: String,
}

async fn admin_ingress_add(state: &AppState, req: Request<Incoming>) -> Response<ResponseBody> {
    let Some(asked) = read_json(req)
        .await
        .ok()
        .and_then(|body| serde_json::from_value::<IngressRequest>(body).ok())
    else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send { host, product, port } as JSON." }),
        );
    };
    let route = crate::ingress::Route {
        product: asked.product,
        port: asked.port,
    };
    match state.ingress.add(&asked.host, route, &state.products) {
        Ok(()) => json(
            StatusCode::CREATED,
            serde_json::json!({ "host": asked.host, "url": state.ingress.url(&asked.host) }),
        ),
        Err(why) => product_refusal(why),
    }
}

async fn product_push(
    state: &AppState,
    req: Request<Incoming>,
    name: &str,
    rest: &[&str],
) -> Response<ResponseBody> {
    let Some(grant) = bearer(&req).and_then(|token| state.products.push_admits(name, token)) else {
        return json(
            StatusCode::UNAUTHORIZED,
            serde_json::json!({ "error": "this route takes the product's own token, WHELK_SERVER_TOKEN in the product's environment, and the product must declare push in its manifest." }),
        );
    };
    let (status, body) = match (req.method().clone(), rest) {
        (Method::POST, []) => match read_json(req).await {
            Ok(body) => crate::push_relay::relay(&grant, body).await,
            Err(refusal) => return refusal.response(),
        },
        (Method::GET, ["vapid"]) => match crate::push_relay::vapid_key(&grant) {
            Ok(key) => (
                StatusCode::OK,
                serde_json::json!({ "public_key": crate::push_relay::vapid_public(&key) }),
            ),
            Err(failure) => failure.answer(),
        },
        _ => (
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": "the push routes are POST /products/<name>/push and GET /products/<name>/push/vapid." }),
        ),
    };
    json(status, body)
}

async fn product_runs(
    state: &AppState,
    req: Request<Incoming>,
    name: &str,
    rest: &[&str],
    query: Option<&str>,
) -> Response<ResponseBody> {
    if !bearer(&req).is_some_and(|token| state.products.ci_admits(name, token)) {
        return json(
            StatusCode::UNAUTHORIZED,
            serde_json::json!({
                "error": "this route takes the product's own token, WHELK_SERVER_TOKEN in the product's environment, and the product must declare a lane in its manifest."
            }),
        );
    }
    let products = &state.products;
    let method = req.method().clone();
    let answer = match (&method, rest) {
        (&Method::POST, []) => {
            let request = read_json(req)
                .await
                .ok()
                .and_then(|body| serde_json::from_value(body).ok());
            let Some(request) = request else {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({ "error": "send the run as JSON: {\"lane\", \"repo\", \"sha\", \"command\": [...]}, with no other field." }),
                );
            };
            products
                .start_run(name, request)
                .await
                .map(|run| (StatusCode::ACCEPTED, serde_json::json!({ "run": run })))
        }
        (&Method::GET, []) => products
            .runs(name)
            .map(|runs| (StatusCode::OK, serde_json::json!({ "runs": runs }))),
        (&Method::GET, [id]) => products
            .run(name, id)
            .map(|run| (StatusCode::OK, serde_json::json!({ "run": run }))),
        (&Method::GET, [id, "log"]) => {
            let from = query_parameter(query, "from")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            return match products.run_output(name, id, from) {
                Ok(output) => run_output(output),
                Err(why) => product_refusal(why),
            };
        }
        (&Method::GET, [id, "artifacts"]) => {
            return match products.run_artifacts(name, id) {
                Ok(path) => artifacts_file(path).await,
                Err(why) => product_refusal(why),
            };
        }
        (&Method::POST, [id, "cancel"]) => products
            .cancel_run(name, id)
            .map(|run| (StatusCode::ACCEPTED, serde_json::json!({ "run": run }))),
        _ => {
            return json(
                StatusCode::NOT_FOUND,
                serde_json::json!({ "error": "no such run route. The routes are POST and GET /products/<name>/runs, GET /products/<name>/runs/<id>, GET /products/<name>/runs/<id>/log, GET /products/<name>/runs/<id>/artifacts and POST /products/<name>/runs/<id>/cancel." }),
            )
        }
    };
    match answer {
        Ok((status, body)) => json(status, body),
        Err(why) => product_refusal(why),
    }
}

async fn artifacts_file(path: std::path::PathBuf) -> Response<ResponseBody> {
    use tokio::io::AsyncReadExt;
    let Ok(mut file) = tokio::fs::File::open(&path).await else {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": "the artifacts of this run were removed. Start the run again." }),
        );
    };
    let length = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let (send, receive) = tokio::sync::mpsc::channel::<Result<Frame<Bytes>, std::io::Error>>(4);
    tokio::spawn(async move {
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let frame = match file.read(&mut buffer).await {
                Ok(0) => break,
                Ok(read) => Ok(Frame::data(Bytes::copy_from_slice(&buffer[..read]))),
                Err(e) => Err(e),
            };
            if send.send(frame).await.is_err() {
                break;
            }
        }
    });
    Response::builder()
        .status(StatusCode::OK)
        .header(hyper::header::CONTENT_TYPE, "application/x-tar")
        .header(hyper::header::CONTENT_LENGTH, length.to_string())
        .body(StreamBody::new(ReceiverStream::new(receive)).boxed())
        .expect("valid artifacts response")
}

fn run_output(output: crate::product_runs::Output) -> Response<ResponseBody> {
    let body = Full::new(Bytes::from(output.bytes))
        .map_err(|never| match never {})
        .boxed();
    Response::builder()
        .status(StatusCode::OK)
        .header(hyper::header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header("x-whelk-log-next", output.next.to_string())
        .header("x-whelk-run-state", output.state.as_str())
        .body(body)
        .expect("valid run output response")
}

fn product_status(why: &crate::products::ProductError) -> StatusCode {
    use crate::products::ProductError;
    match why {
        ProductError::Invalid(_) => StatusCode::BAD_REQUEST,
        ProductError::Conflict(_) => StatusCode::CONFLICT,
        ProductError::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
        ProductError::NotFound(_) => StatusCode::NOT_FOUND,
        ProductError::Busy(_) => StatusCode::TOO_MANY_REQUESTS,
        ProductError::Fault(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

fn product_refusal(why: crate::products::ProductError) -> Response<ResponseBody> {
    json(
        product_status(&why),
        serde_json::json!({ "error": why.to_string() }),
    )
}

async fn admin_qr(req: Request<Incoming>) -> Response<ResponseBody> {
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "send the data to encode" }),
        );
    };
    let data = body
        .get("data")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    if data.is_empty() || data.len() > 4096 {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "that is not a QR-sized string" }),
        );
    }
    match crate::admin::qr_svg(data) {
        Some(svg) => {
            let full = Full::new(Bytes::from(svg))
                .map_err(|never| match never {})
                .boxed();
            Response::builder()
                .status(StatusCode::OK)
                .header(hyper::header::CONTENT_TYPE, "image/svg+xml")
                .header(hyper::header::CACHE_CONTROL, "no-store")
                .body(full)
                .expect("valid SVG response")
        }
        None => json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "could not render a QR for that" }),
        ),
    }
}

fn admin_pair(state: &AppState, reached: &std::net::SocketAddr) -> Response<ResponseBody> {
    let workspace = crate::config::setting("WORKSPACE");
    let addr = if state.config.bind.ip().is_unspecified() {
        *reached
    } else {
        state.config.bind
    };
    let device_key = state.licensing.ensure_device_public_key();
    match crate::pair::pairing_url(addr, Some(&state.config.token), workspace, device_key) {
        Ok(url) => {
            let qr = crate::admin::qr_svg(&url);
            let insecure = !reached.ip().is_loopback();
            json(
                StatusCode::OK,
                serde_json::json!({ "url": url, "qr": qr, "insecure": insecure }),
            )
        }
        Err(why) => json(StatusCode::OK, serde_json::json!({ "error": why })),
    }
}

fn html_no_store(body: &str) -> Response<ResponseBody> {
    let full = Full::new(Bytes::from(body.to_string()))
        .map_err(|never| match never {})
        .boxed();
    Response::builder()
        .status(StatusCode::OK)
        .header(hyper::header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(hyper::header::CACHE_CONTROL, "no-store")
        .body(full)
        .expect("valid HTML response")
}

async fn write_settings(state: &Arc<AppState>, req: Request<Incoming>) -> Response<ResponseBody> {
    let reached = reached_on(&req, state.config.bind);
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "the body has to be JSON." }),
        );
    };
    let changes = match crate::admin::changes_from(&body) {
        Ok(changes) => changes,
        Err(why) => return json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why })),
    };
    match crate::settings::write(&changes) {
        Ok(path) => json(
            StatusCode::OK,
            serde_json::json!({
                "file": path.display().to_string(),
                "restart_required": true,
                "settings": crate::admin::state(&reached)["settings"],
            }),
        ),
        Err(why) => {
            let status = match why {
                crate::settings::SettingsError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
                crate::settings::SettingsError::NoFile => StatusCode::CONFLICT,
                _ => StatusCode::BAD_REQUEST,
            };
            json(status, serde_json::json!({ "error": why.to_string() }))
        }
    }
}

pub(crate) fn json(status: StatusCode, value: serde_json::Value) -> Response<ResponseBody> {
    if status.as_u16() >= 400 {
        crate::request_log::note_error(&value);
    }
    let body = Full::new(Bytes::from(value.to_string()))
        .map_err(|never| match never {})
        .boxed();
    Response::builder()
        .status(status)
        .header(hyper::header::CONTENT_TYPE, "application/json")
        .body(body)
        .expect("valid JSON response")
}

const MAX_BODY_BYTES: usize = 1024 * 1024;
const MAX_TURN_BODY_BYTES: usize = 32 * 1024 * 1024;

/// Why a body was not read: over the cap, or not JSON. The two answer with
/// different statuses, because a long pasted prompt is not a JSON bug.
pub(crate) enum BodyRefusal {
    TooLarge(usize),
    Invalid,
}

impl BodyRefusal {
    pub(crate) fn response(self) -> Response<ResponseBody> {
        match self {
            BodyRefusal::TooLarge(cap) => json(
                StatusCode::PAYLOAD_TOO_LARGE,
                serde_json::json!({
                    "error": format!(
                        "the request body is over {} KiB, this server's cap. Send less in one request: a long prompt across more than one turn, and a file through the session's workspace rather than the body.",
                        cap / 1024
                    )
                }),
            ),
            BodyRefusal::Invalid => json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({ "error": "invalid JSON body" }),
            ),
        }
    }
}

pub(crate) async fn read_json(req: Request<Incoming>) -> Result<serde_json::Value, BodyRefusal> {
    read_json_capped(req, MAX_BODY_BYTES).await
}

async fn read_json_capped(
    req: Request<Incoming>,
    cap: usize,
) -> Result<serde_json::Value, BodyRefusal> {
    let declared = req
        .headers()
        .get(hyper::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<usize>().ok());
    let mut body = req.into_body();
    if let Some(len) = declared.filter(|len| *len > cap) {
        if len <= cap + DRAIN_CAP_BYTES {
            drain(&mut body, 0).await;
        }
        return Err(BodyRefusal::TooLarge(cap));
    }
    let mut bytes = Vec::new();
    loop {
        match body.frame().await {
            None => break,
            Some(Err(_)) => return Err(BodyRefusal::Invalid),
            Some(Ok(frame)) => {
                if let Some(data) = frame.data_ref() {
                    if bytes.len() + data.len() > cap {
                        drain(&mut body, bytes.len() + data.len()).await;
                        return Err(BodyRefusal::TooLarge(cap));
                    }
                    bytes.extend_from_slice(data);
                }
            }
        }
    }
    if bytes.is_empty() {
        return Ok(serde_json::json!({}));
    }
    serde_json::from_slice(&bytes).map_err(|_| BodyRefusal::Invalid)
}

const DRAIN_CAP_BYTES: usize = 4 * MAX_BODY_BYTES;
const DRAIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

async fn drain(body: &mut Incoming, already: usize) {
    let discard = async {
        let mut seen = already;
        while let Some(Ok(frame)) = body.frame().await {
            seen += frame.data_ref().map_or(0, |data| data.len());
            if seen > MAX_BODY_BYTES + DRAIN_CAP_BYTES {
                break;
            }
        }
    };
    let _ = tokio::time::timeout(DRAIN_TIMEOUT, discard).await;
}

fn query_parameter(query: Option<&str>, name: &str) -> Option<String> {
    query?
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| percent_decode(value))
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
                match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    Some(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    None => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query(query: Option<&str>) -> Vec<(String, String)> {
    query
        .unwrap_or("")
        .split('&')
        .filter(|s| !s.is_empty())
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            Some((k.to_string(), v.to_string()))
        })
        .collect()
}

async fn push_register(state: &AppState, req: Request<Incoming>) -> Response<ResponseBody> {
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "body must be JSON" }),
        );
    };
    let unified = body
        .get("endpoint")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(endpoint) = unified {
        let endpoint = endpoint.to_string();
        let checked = tokio::task::spawn_blocking(move || {
            crate::push::validate_unifiedpush_endpoint(&endpoint)
        })
        .await
        .unwrap_or_else(|_| Err("endpoint could not be checked".to_string()));
        if let Err(why) = checked {
            return json(StatusCode::BAD_REQUEST, serde_json::json!({ "error": why }));
        }
    }
    let kind = if unified.is_some() {
        crate::push::DeviceKind::UnifiedPush
    } else {
        crate::push::DeviceKind::Apns
    };
    let Some(token) = unified.or_else(|| {
        body.get("token")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }) else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": "one of `endpoint` (UnifiedPush) or `token` (APNs) is required \
                          and must be a non-empty string"
            }),
        );
    };
    let bundle_id = body
        .get("bundle_id")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let registry = state.push_devices.clone();
    let token = token.to_string();
    let now = unix_now();
    run_blocking(move || {
        registry.register_kind(&token, &bundle_id, kind, now);
        json(StatusCode::OK, serde_json::json!({ "ok": true }))
    })
    .await
}

async fn push_unregister(state: &AppState, req: Request<Incoming>) -> Response<ResponseBody> {
    let Ok(body) = read_json(req).await else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "body must be JSON" }),
        );
    };
    let Some(token) = body
        .get("token")
        .and_then(|v| v.as_str())
        .map(str::to_string)
    else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "`token` is required and must be a string" }),
        );
    };
    let registry = state.push_devices.clone();
    run_blocking(move || {
        let removed = registry.unregister(&token);
        json(StatusCode::OK, serde_json::json!({ "removed": removed }))
    })
    .await
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod seat_token_tests {
    use super::{is_member_route, loggable_path, member_token};
    use hyper::Method;

    #[test]
    fn the_member_token_is_a_stable_hash_and_not_the_admin_token() {
        let admin = "operator-secret";
        let member = member_token(admin);
        assert_ne!(
            member, admin,
            "a seat holder must not receive the admin token"
        );
        assert_eq!(
            member,
            member_token(admin),
            "the derivation is deterministic"
        );
        assert_eq!(member.len(), 64, "sha-256, hex");
        assert!(member.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(member, member_token("other-secret"));
    }

    #[test]
    fn governance_routes_are_never_a_member_route() {
        for parts in [
            vec!["license", "activate"],
            vec!["license", "refresh"],
            vec!["roster"],
            vec!["roster", "invite"],
            vec!["roster", "ada"],
            vec!["admin", "settings"],
        ] {
            assert!(
                !is_member_route(&Method::POST, &parts),
                "{parts:?} authorizes governance and must reject the member token"
            );
            assert!(!is_member_route(&Method::GET, &parts), "{parts:?}");
            assert!(!is_member_route(&Method::DELETE, &parts), "{parts:?}");
        }
    }

    #[test]
    fn a_member_reads_the_license_summary_and_works_the_seat_and_chat() {
        assert!(
            !is_member_route(&Method::GET, &["license"]),
            "the paid license summary is served under /enterprise/* by the module, not as a member route"
        );
        assert!(
            !is_member_route(&Method::POST, &["seat", "accept"]),
            "seat/accept is gated by the one-time code, not by a bearer, so it must not be a member route (RD-794)"
        );
        assert!(is_member_route(&Method::POST, &["seat", "renew"]));
        assert!(is_member_route(&Method::POST, &["session"]));
        assert!(is_member_route(&Method::GET, &["session", "abc"]));
        assert!(is_member_route(
            &Method::POST,
            &["session", "abc", "message"]
        ));
        assert!(is_member_route(&Method::GET, &["events"]));
        assert!(is_member_route(&Method::GET, &["app"]));
        assert!(is_member_route(&Method::POST, &["mcp"]));
        assert!(is_member_route(&Method::GET, &["mcp", "servers"]));
        assert!(is_member_route(
            &Method::POST,
            &["v1", "chat", "completions"]
        ));
        assert!(is_member_route(&Method::GET, &["sessions"]));
        assert!(is_member_route(&Method::GET, &["connectors"]));
        assert!(is_member_route(&Method::GET, &["connectors", "brought"]));
        assert!(is_member_route(&Method::GET, &["connectors", "gh", "auth"]));
        assert!(is_member_route(
            &Method::GET,
            &["connectors", "gh", "auth", "where"]
        ));
        assert!(is_member_route(&Method::POST, &["push", "register"]));
        assert!(is_member_route(&Method::POST, &["push", "unregister"]));
        assert!(is_member_route(&Method::POST, &["net", "peers"]));
        assert!(is_member_route(&Method::POST, &["sync", "links"]));
        assert!(is_member_route(&Method::GET, &["sync", "abc", "segments"]));
        let space = "a".repeat(64);
        assert_eq!(
            loggable_path(&format!("/sync/{space}/segments")),
            "/sync/<space>/segments"
        );
        assert_eq!(
            loggable_path(&format!("//sync/{space}/segments")),
            "/sync/<space>/segments"
        );
        assert_eq!(loggable_path(&format!("/sync/{space}")), "/sync/<space>");
        assert_eq!(
            loggable_path("/sync/links/ABCD/holder"),
            "/sync/links/ABCD/holder"
        );
        assert!(is_member_route(
            &Method::POST,
            &["net", "peers", "reachability"]
        ));
        assert!(!is_member_route(&Method::POST, &["license"]));
    }

    #[test]
    fn the_work_api_surface_is_member_reachable() {
        assert!(is_member_route(&Method::GET, &["sessions"]));
        assert!(is_member_route(&Method::POST, &["session"]));
        assert!(is_member_route(&Method::GET, &["session", "abc"]));
        assert!(is_member_route(&Method::DELETE, &["session", "abc"]));
        assert!(is_member_route(
            &Method::POST,
            &["session", "abc", "message"]
        ));
        assert!(is_member_route(&Method::POST, &["session", "abc", "abort"]));
        assert!(is_member_route(
            &Method::POST,
            &["session", "abc", "permissions", "perm_1"]
        ));
        assert!(is_member_route(
            &Method::POST,
            &["session", "abc", "verdict"]
        ));
        assert!(is_member_route(&Method::GET, &["events"]));
    }

    #[test]
    fn operator_only_routes_reject_the_member_token() {
        for (method, parts) in [
            (Method::GET, vec!["config"]),
            (Method::GET, vec!["stack"]),
            (Method::GET, vec!["digest"]),
            (Method::GET, vec!["vitals"]),
            (Method::GET, vec!["push", "devices"]),
            (Method::POST, vec!["connectors", "gh", "disconnect"]),
            (Method::GET, vec!["connectors", "google_drive", "picker"]),
            (Method::GET, vec!["connectors", "gh", "picked"]),
            (Method::POST, vec!["connectors", "gh", "picked"]),
            (Method::POST, vec!["partner", "grant"]),
            (Method::GET, vec!["partner", "grants"]),
            (Method::GET, vec!["admin", "update"]),
            (Method::DELETE, vec!["partner", "grants", "c1"]),
            (Method::GET, vec!["connectors", "style-profile"]),
            (Method::POST, vec!["connectors", "style-profile"]),
            (Method::POST, vec!["connectors", "style-profile", "rebuild"]),
            (Method::DELETE, vec!["connectors", "style-profile"]),
        ] {
            assert!(
                !is_member_route(&method, &parts),
                "{parts:?} reads or mutates operator-wide state and must reject the member token"
            );
        }
    }

    #[test]
    fn an_unknown_route_is_operator_only_by_default() {
        assert!(!is_member_route(&Method::GET, &["something", "new"]));
        assert!(!is_member_route(&Method::POST, &["future"]));
        assert!(!is_member_route(&Method::GET, &[]));
    }
}

#[cfg(test)]
mod brought_list_tests {
    use super::{brought_connector_rows, manifest_connector_rows};

    fn remote(id: &str, endpoint: &str) -> Vec<(String, String)> {
        vec![(id.to_string(), endpoint.to_string())]
    }

    #[test]
    fn a_remote_server_reports_its_host() {
        let rows = brought_connector_rows(remote("acme", "https://mcp.acme.example/mcp"), vec![]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "acme");
        assert_eq!(rows[0]["transport"], "remote");
        assert_eq!(rows[0]["reaches"], "mcp.acme.example");
        assert_eq!(rows[0]["verified"], false);
    }

    #[test]
    fn a_token_in_the_endpoint_is_not_reported() {
        let rows = brought_connector_rows(
            remote("acme", "https://mcp.acme.example/mcp?key=s3cret-token"),
            vec![],
        );
        let rendered = rows[0].to_string();
        assert_eq!(rows[0]["reaches"], "mcp.acme.example");
        assert!(!rendered.contains("s3cret-token"), "{rendered}");
        assert!(!rendered.contains("key="), "{rendered}");
    }

    #[test]
    fn an_unparsable_endpoint_reports_no_host() {
        let rows = brought_connector_rows(remote("acme", "not a url"), vec![]);
        assert!(rows[0]["reaches"].is_null(), "{}", rows[0]);
        assert!(!rows[0].to_string().contains("not a url"), "{}", rows[0]);
    }

    #[test]
    fn a_stdio_server_claims_no_host_and_drops_its_arguments() {
        let rows = brought_connector_rows(
            vec![],
            vec![(
                "notes".to_string(),
                "npx".to_string(),
                vec!["--token".to_string(), "s3cret-token".to_string()],
            )],
        );
        assert_eq!(rows[0]["id"], "notes");
        assert_eq!(rows[0]["transport"], "stdio");
        assert!(rows[0]["reaches"].is_null(), "{}", rows[0]);
        assert_eq!(rows[0]["program"], "npx");
        assert!(!rows[0].to_string().contains("s3cret-token"), "{}", rows[0]);
    }

    #[test]
    fn no_row_claims_a_per_conversation_enable_state() {
        let rows = brought_connector_rows(
            remote("acme", "https://mcp.acme.example/mcp"),
            vec![("notes".to_string(), "npx".to_string(), vec![])],
        );
        assert_eq!(rows.len(), 2);
        for row in &rows {
            let object = row.as_object().expect("a row is an object");
            assert!(!object.contains_key("enabled"), "{row}");
            assert!(!object.contains_key("badged"), "{row}");
            assert!(!object.contains_key("display_name"), "{row}");
        }
    }

    #[test]
    fn nothing_configured_is_no_rows() {
        assert!(brought_connector_rows(vec![], vec![]).is_empty());
    }

    #[test]
    fn an_id_the_gateway_refuses_is_reported_as_refused() {
        let rows = brought_connector_rows(
            remote("github", "https://mcp.example/mcp"),
            vec![("my.notes".to_string(), "npx".to_string(), vec![])],
        );
        assert_eq!(rows[0]["served"], false, "{}", rows[0]);
        assert!(
            rows[0]["refusal"].as_str().unwrap().contains("built-in"),
            "{}",
            rows[0]
        );
        assert!(
            rows[0]["refusal"]
                .as_str()
                .unwrap()
                .contains("WHELK_MCP_SERVERS"),
            "{}",
            rows[0]
        );
        assert_eq!(rows[1]["served"], false, "{}", rows[1]);
        assert!(rows[1]["refusal"]
            .as_str()
            .unwrap()
            .contains("only letters"));
    }

    #[test]
    fn a_duplicate_id_is_refused_second_and_says_so() {
        let rows = brought_connector_rows(
            remote("notes", "https://mcp.example/mcp"),
            vec![("notes".to_string(), "npx".to_string(), vec![])],
        );
        assert_eq!(rows[0]["served"], true, "{}", rows[0]);
        assert!(rows[0]["refusal"].is_null(), "{}", rows[0]);
        assert_eq!(rows[1]["served"], false, "{}", rows[1]);
        let why = rows[1]["refusal"].as_str().unwrap();
        assert!(why.contains("already serving"), "{why}");
        assert!(why.contains("WHELK_MCP_STDIO_SERVERS"), "{why}");
    }

    #[test]
    fn a_refused_id_does_not_become_the_reason_the_next_one_is_refused() {
        let rows = brought_connector_rows(
            vec![
                ("my.notes".to_string(), "https://a.example/mcp".to_string()),
                ("my.notes".to_string(), "https://b.example/mcp".to_string()),
            ],
            vec![],
        );
        for row in &rows {
            assert_eq!(row["served"], false, "{row}");
            let why = row["refusal"].as_str().unwrap();
            assert!(why.contains("only letters"), "{why}");
            assert!(!why.contains("already serving"), "{why}");
        }
    }

    #[test]
    fn an_ordinary_entry_is_served() {
        let rows = brought_connector_rows(
            remote("acme", "https://mcp.acme.example/mcp"),
            vec![("notes".to_string(), "npx".to_string(), vec![])],
        );
        assert!(rows.iter().all(|r| r["served"] == true), "{rows:?}");
        assert!(rows.iter().all(|r| r["refusal"].is_null()), "{rows:?}");
    }

    fn manifest(
        id: &str,
        tier: whelk_core::plugin::ConnectorTier,
    ) -> crate::plugin_install::InstalledManifest {
        crate::plugin_install::InstalledManifest {
            manifest: whelk_core::plugin::PluginManifest {
                version: 1,
                id: id.to_string(),
                name: id.to_string(),
                author: None,
                origin: None,
                icon: None,
                transport: whelk_core::plugin::Transport::Remote {
                    url: "https://mcp.acme.example/mcp".to_string(),
                },
                tools: vec![],
                auth: vec![],
                placement: whelk_core::plugin::Placement::Remote,
                egress: whelk_core::connector_egress::ConnectorEgress::NoHost,
                lifecycle: whelk_core::plugin::Lifecycle::PerSession,
                runtime: None,
                boundary: None,
                fingerprint: None,
                signed_by: None,
                signature: None,
            },
            tier,
            placement: whelk_core::plugin::Placement::Remote,
            egress: whelk_core::connector_egress::ConnectorEgress::NoHost,
        }
    }

    #[test]
    fn a_verified_manifest_lists_with_its_tier() {
        let rows = manifest_connector_rows(vec![manifest(
            "acmenotes",
            whelk_core::plugin::ConnectorTier::Verified,
        )]);
        assert_eq!(rows[0]["id"], "acmenotes");
        assert_eq!(rows[0]["tier"], "verified");
        assert_eq!(rows[0]["verified"], true);
        assert_eq!(rows[0]["served"], true, "{}", rows[0]);
    }

    #[test]
    fn a_manifest_id_that_breaks_tool_routing_is_refused() {
        let rows = manifest_connector_rows(vec![manifest(
            "acme.notes",
            whelk_core::plugin::ConnectorTier::Verified,
        )]);
        assert_eq!(rows[0]["served"], false, "{}", rows[0]);
        assert!(rows[0]["refusal"]
            .as_str()
            .unwrap()
            .contains("only letters"));
    }

    #[test]
    fn a_repeated_manifest_id_is_refused_the_second_time() {
        let rows = manifest_connector_rows(vec![
            manifest("notes", whelk_core::plugin::ConnectorTier::Verified),
            manifest("notes", whelk_core::plugin::ConnectorTier::Community),
        ]);
        assert_eq!(rows[0]["served"], true, "{}", rows[0]);
        assert_eq!(rows[1]["served"], false, "{}", rows[1]);
        assert!(rows[1]["refusal"]
            .as_str()
            .unwrap()
            .contains("already serving"));
    }

    fn manifest_with(
        id: &str,
        transport: whelk_core::plugin::Transport,
    ) -> crate::plugin_install::InstalledManifest {
        let mut installed = manifest(id, whelk_core::plugin::ConnectorTier::Unsigned);
        installed.manifest.transport = transport;
        installed
    }

    #[test]
    fn a_manifest_row_carries_the_boundary_its_transport_earns() {
        use whelk_core::plugin::Transport;
        let cloud = manifest_connector_rows(vec![manifest(
            "acmenotes",
            whelk_core::plugin::ConnectorTier::Verified,
        )]);
        assert_eq!(cloud[0]["boundary"], "cloud");

        let local = manifest_connector_rows(vec![manifest_with(
            "localnotes",
            Transport::Stdio {
                command: "notes-mcp".to_string(),
                args: vec![],
                network: false,
            },
        )]);
        assert_eq!(local[0]["boundary"], "local");

        let lan = manifest_connector_rows(vec![manifest_with(
            "lannotes",
            Transport::Remote {
                url: "http://192.168.1.50:7777/mcp".to_string(),
            },
        )]);
        assert_eq!(lan[0]["boundary"], "your_network");
    }

    #[test]
    fn a_brought_remote_boundary_follows_its_host_and_a_plain_stdio_is_local() {
        let cloud = brought_connector_rows(remote("acme", "https://mcp.acme.example/mcp"), vec![]);
        assert_eq!(cloud[0]["boundary"], "cloud");

        let lan = brought_connector_rows(remote("box", "http://192.168.1.50:7777/mcp"), vec![]);
        assert_eq!(lan[0]["boundary"], "your_network");

        let stdio = brought_connector_rows(
            vec![],
            vec![("notes".to_string(), "npx".to_string(), vec![])],
        );
        assert_eq!(stdio[0]["boundary"], "local");
    }
}

#[cfg(test)]
mod sync_batch_tests {
    use super::sync_batch_segments;
    use crate::sync_store::MAX_PAGE;

    fn batch_of(count: usize) -> serde_json::Value {
        let tag = "a".repeat(64);
        let segments: Vec<_> = (1..=count)
            .map(|seq| serde_json::json!({ "conversation": tag, "device": tag, "seq": seq, "sealed": "AAAA" }))
            .collect();
        serde_json::json!({ "segments": segments })
    }

    #[test]
    fn a_full_batch_is_taken_and_one_more_segment_is_refused() {
        assert_eq!(
            sync_batch_segments(batch_of(MAX_PAGE)).unwrap().len(),
            MAX_PAGE
        );
        let refused = sync_batch_segments(batch_of(MAX_PAGE + 1)).unwrap_err();
        assert!(
            refused.contains(&format!("1 to {MAX_PAGE} segments")),
            "{refused}"
        );
    }
}

#[cfg(test)]
mod brought_id_tests {
    use super::brought_id_is_usable;

    #[test]
    fn an_in_process_built_in_is_refused() {
        let why = brought_id_is_usable("github", &[], "WHELK_MCP_STDIO_SERVERS")
            .expect_err("github is a built-in");
        assert!(why.contains("built-in"), "{why}");
        assert!(brought_id_is_usable("notion", &[], "WHELK_MCP_STDIO_SERVERS").is_err());
        assert!(brought_id_is_usable("local_files", &[], "WHELK_MCP_STDIO_SERVERS").is_err());
    }

    #[test]
    fn an_id_already_serving_is_refused() {
        let why = brought_id_is_usable("notes", &["notes"], "WHELK_MCP_STDIO_SERVERS")
            .expect_err("already live");
        assert!(why.contains("already serving"), "{why}");
    }

    #[test]
    fn an_id_that_would_break_routing_is_refused() {
        assert!(brought_id_is_usable("my.notes", &[], "WHELK_MCP_STDIO_SERVERS").is_err());
        assert!(brought_id_is_usable("", &[], "WHELK_MCP_STDIO_SERVERS").is_err());
        assert!(brought_id_is_usable("has space", &[], "WHELK_MCP_STDIO_SERVERS").is_err());
    }

    #[test]
    fn a_refusal_names_the_variable_it_came_from() {
        let why = brought_id_is_usable("github", &[], "WHELK_MCP_SERVERS")
            .expect_err("github is a built-in");
        assert!(why.contains("WHELK_MCP_SERVERS"), "{why}");
        assert!(
            !why.contains("STDIO"),
            "the endpoint path must not name the program list: {why}"
        );

        let why = brought_id_is_usable("notes", &["notes"], "WHELK_MCP_STDIO_SERVERS")
            .expect_err("already live");
        assert!(why.contains("WHELK_MCP_STDIO_SERVERS"), "{why}");
    }

    #[test]
    fn an_ordinary_id_is_allowed() {
        assert!(brought_id_is_usable("notes", &[], "WHELK_MCP_STDIO_SERVERS").is_ok());
        assert!(brought_id_is_usable("my-notes_2", &["other"], "WHELK_MCP_STDIO_SERVERS").is_ok());
    }
}

#[cfg(test)]
mod withheld_environment_tests {
    use super::{browser_environment, carried_environment, carried_from};
    use crate::settings::{withheld_from_children, EDITABLE};

    #[cfg(unix)]
    #[test]
    fn a_named_bearer_reaches_its_own_connection_and_no_child() {
        let variable = "WHK_NAMED_BEARER_CHILD_TEST_TOKEN";
        let secret = "named-bearer-child-test-secret";
        std::env::set_var(variable, secret);
        let servers = crate::named_mcp::NamedMcpServers::taken_from_env(&format!(
            "acme=https://mcp.example.com/mcp|{variable}"
        ));
        let chosen = servers
            .resolve(&["acme".to_string()], false)
            .expect("acme resolves");
        assert_eq!(chosen[0].bearer(), Some(secret));
        assert!(std::env::var_os(variable).is_none());
        assert!(carried_environment()
            .iter()
            .all(|(name, value)| name != variable && value != secret));
        let seen = whelk_connectors::child_env::command("/usr/bin/env")
            .output()
            .expect("env runs")
            .stdout;
        assert!(!String::from_utf8_lossy(&seen).contains(secret));
    }

    #[test]
    fn no_secret_setting_reaches_a_carried_environment() {
        let secrets: Vec<&str> = EDITABLE
            .iter()
            .filter(|it| it.secret)
            .map(|it| it.name)
            .collect();
        assert!(secrets.contains(&"WHELK_ACP_DSH_ENV"));
        let server = secrets
            .iter()
            .map(|name| (name.to_string(), "secret".to_string()))
            .chain([("PATH".to_string(), "/usr/bin".to_string())]);
        let names: Vec<String> = carried_from(server)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(names, ["PATH"]);
    }

    #[test]
    fn every_secret_setting_is_one_a_connector_child_never_reads() {
        for setting in EDITABLE.iter().filter(|it| it.secret) {
            assert!(
                whelk_connectors::child_env::is_server_setting(std::ffi::OsStr::new(setting.name)),
                "{} must carry the prefix whelk_connectors::child_env withholds",
                setting.name
            );
        }
    }

    #[test]
    fn a_browser_driver_gets_only_what_a_browser_needs() {
        let server = [
            ("PATH", "/usr/bin"),
            ("HOME", "/Users/op"),
            ("DISPLAY", ":0"),
            ("WHELK_SERVER_TOKEN", "secret"),
            ("WHELK_ACP_DSH_ENV", "API_KEY=secret"),
            ("AWS_SECRET_ACCESS_KEY", "secret"),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_string(), value.to_string()));
        let names: Vec<String> = browser_environment(server)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(names, ["PATH", "HOME", "DISPLAY"]);
    }

    #[test]
    fn every_bearer_token_and_cloud_key_is_withheld() {
        for name in [
            "WHELK_SERVER_TOKEN",
            "WHELK_DAEMON_TOKEN",
            "WHELK_PUSH_RELAY_TOKEN",
            "WHELK_GOOGLE_PICKER_API_KEY",
            "WHELK_UPSTREAM_ANTHROPIC_KEY",
            "WHELK_UPSTREAM_OPENAI_KEY",
        ] {
            assert!(
                withheld_from_children(name),
                "{name} must not reach a child"
            );
        }
    }

    #[test]
    fn the_server_lists_are_withheld_because_they_carry_other_servers_arguments() {
        assert!(withheld_from_children("WHELK_MCP_SERVERS"));
        assert!(withheld_from_children("WHELK_MCP_STDIO_SERVERS"));
    }

    #[test]
    fn an_upstream_named_later_is_withheld_without_this_list_moving() {
        assert!(withheld_from_children("WHELK_UPSTREAM_SOMETHING_NEW_KEY"));
    }

    #[test]
    fn what_a_server_needs_is_still_carried() {
        for name in ["PATH", "HOME", "LANG", "NODE_OPTIONS", "ACME_MCP_TOKEN"] {
            assert!(!withheld_from_children(name), "{name} must reach a child");
        }
        assert!(!withheld_from_children("WHELK_MCP_STDIO_NETWORK"));
    }
}

#[cfg(test)]
mod arm_exposure_tests {
    use super::worst_cost_micros;
    use std::sync::Arc;

    struct TwoPrices;

    impl whelk_connectors::Connector for TwoPrices {
        fn id(&self) -> &str {
            "meter"
        }
        fn badged(&self) -> bool {
            true
        }
        fn tools(&self) -> Vec<whelk_connectors::ConnectorTool> {
            vec![
                whelk_connectors::ConnectorTool {
                    name: "cheap".to_string(),
                    description: "a cheap call".to_string(),
                    parameters_schema: serde_json::json!({"type": "object"}),
                    requires_permission: false,
                    reaches_third_party: true,
                    cost_micros: Some(100),
                },
                whelk_connectors::ConnectorTool {
                    name: "dear".to_string(),
                    description: "a dear call".to_string(),
                    parameters_schema: serde_json::json!({"type": "object"}),
                    requires_permission: false,
                    reaches_third_party: true,
                    cost_micros: Some(9_000),
                },
            ]
        }
        fn call(
            &self,
            _tool: &str,
            _args: &serde_json::Value,
        ) -> Result<String, whelk_connectors::ConnectorError> {
            Ok("ran".to_string())
        }
        fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
            whelk_connectors::egress_guard::HostPolicy::NoHost
        }
    }

    struct Unpriced;

    impl whelk_connectors::Connector for Unpriced {
        fn id(&self) -> &str {
            "free"
        }
        fn badged(&self) -> bool {
            false
        }
        fn tools(&self) -> Vec<whelk_connectors::ConnectorTool> {
            vec![whelk_connectors::ConnectorTool {
                name: "read".to_string(),
                description: "a read".to_string(),
                parameters_schema: serde_json::json!({"type": "object"}),
                requires_permission: false,
                reaches_third_party: false,
                cost_micros: None,
            }]
        }
        fn call(
            &self,
            _tool: &str,
            _args: &serde_json::Value,
        ) -> Result<String, whelk_connectors::ConnectorError> {
            Ok("ran".to_string())
        }
        fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
            whelk_connectors::egress_guard::HostPolicy::NoHost
        }
    }

    fn registry() -> whelk_connectors::ConnectorRegistry {
        let mut registry = whelk_connectors::ConnectorRegistry::new();
        registry.register(Arc::new(TwoPrices)).expect("one id");
        registry.register(Arc::new(Unpriced)).expect("one id");
        registry
    }

    #[test]
    fn the_worst_call_is_reported_rather_than_the_first_or_the_sum() {
        assert_eq!(worst_cost_micros(&registry(), "meter"), Some(9_000));
    }

    #[test]
    fn a_connector_that_declares_no_price_answers_nothing_rather_than_zero() {
        assert_eq!(worst_cost_micros(&registry(), "free"), None);
    }

    #[test]
    fn a_connector_this_hub_does_not_hold_answers_nothing() {
        assert_eq!(worst_cost_micros(&registry(), "absent"), None);
    }

    #[test]
    fn one_connectors_price_does_not_leak_into_another() {
        let mut registry = registry();
        struct Metering;
        impl whelk_connectors::Connector for Metering {
            fn id(&self) -> &str {
                "metering"
            }
            fn badged(&self) -> bool {
                true
            }
            fn tools(&self) -> Vec<whelk_connectors::ConnectorTool> {
                vec![whelk_connectors::ConnectorTool {
                    name: "run".to_string(),
                    description: "a run".to_string(),
                    parameters_schema: serde_json::json!({"type": "object"}),
                    requires_permission: false,
                    reaches_third_party: true,
                    cost_micros: Some(1),
                }]
            }
            fn call(
                &self,
                _tool: &str,
                _args: &serde_json::Value,
            ) -> Result<String, whelk_connectors::ConnectorError> {
                Ok("ran".to_string())
            }
            fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
                whelk_connectors::egress_guard::HostPolicy::NoHost
            }
        }
        registry.register(Arc::new(Metering)).expect("one id");

        assert_eq!(worst_cost_micros(&registry, "metering"), Some(1));
        assert_eq!(worst_cost_micros(&registry, "meter"), Some(9_000));
    }
}

async fn sync_routes(
    state: &Arc<AppState>,
    method: &Method,
    parts: &[&str],
    query: Option<&str>,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    match (method, &parts[1..]) {
        (&Method::GET, ["activity"]) => sync_activity(state).await,
        (&Method::POST, ["links"]) => sync_link_create(state),
        (&Method::DELETE, ["links", id]) => {
            state.sync_links.close(id, std::time::Instant::now());
            accepted()
        }
        (&Method::GET, ["links", id, slot]) => {
            match state.sync_links.get(id, slot, std::time::Instant::now()) {
                Ok(data) => json(StatusCode::OK, serde_json::json!({ "data": data })),
                Err(err) => sync_link_refusal(err),
            }
        }
        (&Method::PUT, ["links", id, slot]) => {
            let (id, slot) = (id.to_string(), slot.to_string());
            sync_link_put(state, &id, &slot, req).await
        }
        (&Method::POST, [space, "segments"]) => {
            let space = space.to_string();
            sync_segment_append(state, space, req).await
        }
        (&Method::POST, [space, "segments", "batch"]) => {
            let space = space.to_string();
            sync_segment_batch_append(state, space, req).await
        }
        (&Method::GET, [space, "segments"]) => {
            let space = space.to_string();
            let since = match query_parameter(query, "since").map(|v| v.parse::<u64>()) {
                None => 0,
                Some(Ok(since)) => since,
                Some(Err(_)) => return sync_query_refusal("since"),
            };
            let limit = match query_parameter(query, "limit").map(|v| v.parse::<usize>()) {
                None => crate::sync_store::MAX_PAGE,
                Some(Ok(limit)) => limit,
                Some(Err(_)) => return sync_query_refusal("limit"),
            };
            let wait_ms = match query_parameter(query, "wait").map(|v| v.parse::<u64>()) {
                None => 0,
                Some(Ok(wait)) => whelk_core::sync_realtime::sync_long_poll_wait_ms(wait),
                Some(Err(_)) => return sync_query_refusal("wait"),
            };
            sync_segment_list(state, space, since, limit, wait_ms).await
        }
        _ => json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": "no such sync route. See docs/server-api.md for the sync routes" }),
        ),
    }
}

fn loggable_path(path: &str) -> String {
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    match parts.as_slice() {
        ["sync", space, rest @ ..] if crate::sync_store::valid_space(space) => {
            ["/sync/<space>".to_string(), rest.join("/")]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("/")
        }
        _ => path.to_string(),
    }
}

fn sync_link_refusal(err: crate::sync_store::LinkError) -> Response<ResponseBody> {
    use crate::sync_store::LinkError;
    let status = match err {
        LinkError::Unknown => StatusCode::NOT_FOUND,
        LinkError::Full => StatusCode::TOO_MANY_REQUESTS,
        LinkError::OutOfOrder | LinkError::AlreadyWritten => StatusCode::CONFLICT,
        LinkError::UnknownSlot | LinkError::BadData => StatusCode::BAD_REQUEST,
        LinkError::NoRandom => StatusCode::SERVICE_UNAVAILABLE,
    };
    json(status, serde_json::json!({ "error": err.sentence() }))
}

fn sync_link_create(state: &Arc<AppState>) -> Response<ResponseBody> {
    match state.sync_links.create(std::time::Instant::now()) {
        Ok(link) => json(
            StatusCode::CREATED,
            serde_json::json!({
                "link": link,
                "expires_in": crate::sync_store::LINK_LIFETIME.as_secs(),
            }),
        ),
        Err(err) => sync_link_refusal(err),
    }
}

async fn sync_link_put(
    state: &Arc<AppState>,
    id: &str,
    slot: &str,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    let body = match read_json(req).await {
        Ok(body) => body,
        Err(refusal) => return refusal.response(),
    };
    let data = body["data"].as_str().unwrap_or_default();
    match state
        .sync_links
        .put(id, slot, data, std::time::Instant::now())
    {
        Ok(()) => accepted(),
        Err(err) => sync_link_refusal(err),
    }
}

fn sync_query_refusal(name: &str) -> Response<ResponseBody> {
    json(
        StatusCode::BAD_REQUEST,
        serde_json::json!({ "error": format!("{name} must be a whole number of zero or more") }),
    )
}

fn sync_store_refusal(err: crate::sync_store::StoreError) -> Response<ResponseBody> {
    use crate::sync_store::StoreError;
    let status = match err {
        StoreError::Io | StoreError::Held => StatusCode::INTERNAL_SERVER_ERROR,
        StoreError::Full => StatusCode::INSUFFICIENT_STORAGE,
    };
    json(status, serde_json::json!({ "error": err.sentence() }))
}

fn sync_space_refusal() -> Response<ResponseBody> {
    json(
        StatusCode::BAD_REQUEST,
        serde_json::json!({ "error": "the sync space must be 64 lowercase hex characters, the id whelk-core derives from the sync key" }),
    )
}

async fn sync_segment_append(
    state: &Arc<AppState>,
    space: String,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    if !crate::sync_store::valid_space(&space) {
        return sync_space_refusal();
    }
    let body = match read_json(req).await {
        Ok(body) => body,
        Err(refusal) => return refusal.response(),
    };
    let Ok(segment) = serde_json::from_value::<crate::sync_store::Segment>(body) else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": "the body must carry conversation, device, seq and sealed" }),
        );
    };
    if let Some(problem) = crate::sync_store::segment_problem(&segment) {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": problem }),
        );
    }
    let store = state.sync_store.clone();
    run_blocking(move || match store.append(&space, segment) {
        Ok(cursor) => json(StatusCode::CREATED, serde_json::json!({ "cursor": cursor })),
        Err(err) => sync_store_refusal(err),
    })
    .await
}

async fn sync_segment_batch_append(
    state: &Arc<AppState>,
    space: String,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    if !crate::sync_store::valid_space(&space) {
        return sync_space_refusal();
    }
    let body = match read_json(req).await {
        Ok(body) => body,
        Err(refusal) => return refusal.response(),
    };
    let segments = match sync_batch_segments(body) {
        Ok(segments) => segments,
        Err(problem) => {
            return json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({ "error": problem }),
            )
        }
    };
    let store = state.sync_store.clone();
    run_blocking(move || match store.append_batch(&space, segments) {
        Ok(cursors) => json(
            StatusCode::CREATED,
            serde_json::json!({ "cursors": cursors }),
        ),
        Err(err) => sync_store_refusal(err),
    })
    .await
}

fn sync_batch_segments(body: serde_json::Value) -> Result<Vec<crate::sync_store::Segment>, String> {
    let shape = format!(
        "the body must carry segments: a list of 1 to {} segments, each with conversation, device, seq and sealed",
        crate::sync_store::MAX_PAGE
    );
    let Ok(segments) = serde_json::from_value::<Vec<crate::sync_store::Segment>>(
        body.get("segments").cloned().unwrap_or_default(),
    ) else {
        return Err(shape);
    };
    if segments.is_empty() || segments.len() > crate::sync_store::MAX_PAGE {
        return Err(shape);
    }
    for (index, segment) in segments.iter().enumerate() {
        if let Some(problem) = crate::sync_store::segment_problem(segment) {
            return Err(format!("segment {index}: {problem}"));
        }
    }
    Ok(segments)
}

async fn sync_activity(state: &Arc<AppState>) -> Response<ResponseBody> {
    let store = state.sync_store.clone();
    match tokio::task::spawn_blocking(move || store.active()).await {
        Ok(Ok(active)) => json(StatusCode::OK, serde_json::json!({ "active": active })),
        Ok(Err(err)) => sync_store_refusal(err),
        Err(_) => sync_store_refusal(crate::sync_store::StoreError::Io),
    }
}

async fn sync_segment_list(
    state: &Arc<AppState>,
    space: String,
    since: u64,
    limit: usize,
    wait_ms: u64,
) -> Response<ResponseBody> {
    if !crate::sync_store::valid_space(&space) {
        return sync_space_refusal();
    }
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(wait_ms);
    loop {
        let notify = state.sync_store.waker(&space);
        let notified = notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        let store = state.sync_store.clone();
        let space_now = space.clone();
        let page = tokio::task::spawn_blocking(move || store.since(&space_now, since, limit)).await;
        let (segments, next) = match page {
            Ok(Ok(page)) => page,
            Ok(Err(err)) => return sync_store_refusal(err),
            Err(_) => return sync_store_refusal(crate::sync_store::StoreError::Io),
        };
        let now = tokio::time::Instant::now();
        if !segments.is_empty() || now >= deadline {
            return json(
                StatusCode::OK,
                serde_json::json!({ "segments": segments, "next": next }),
            );
        }
        tokio::select! {
            _ = &mut notified => {}
            _ = tokio::time::sleep_until(deadline) => {
                return json(
                    StatusCode::OK,
                    serde_json::json!({ "segments": segments, "next": next }),
                );
            }
        }
    }
}

async fn overlay_route(
    state: &Arc<AppState>,
    method: &Method,
    parts: &[&str],
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    if !state.overlay.enabled {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({
                "error": "this server does not run a private network. Set WHELK_OVERLAY_ENDPOINT \
                          and WHELK_OVERLAY_PUBLIC_KEY to turn one on."
            }),
        );
    }

    let enroller = whelk_core::overlay::overlay_enroller_fingerprint(bearer(&req));

    if parts.len() == 2 && method == Method::GET {
        let state = state.clone();
        return run_blocking(move || {
            let peers = match state.overlay_peers.peers() {
                Ok(peers) => peers,
                Err(reason) => {
                    return json(
                        StatusCode::SERVICE_UNAVAILABLE,
                        serde_json::json!({ "error": reason }),
                    )
                }
            };
            json(
                StatusCode::OK,
                serde_json::json!({
                    "prefix": whelk_core::overlay_prefix(),
                    "server_address": whelk_core::overlay_server_address(),
                    "reach": state.overlay.reach,
                    "reach_sentence": whelk_core::overlay_reach_sentence(
                        whelk_core::overlay_reach_from_wire(state.overlay.reach.clone())
                    ),
                    "peers": peers,
                }),
            )
        })
        .await;
    }

    if parts.len() == 2 && method == Method::POST {
        let Ok(body) = read_json(req).await else {
            return json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({ "error": "the body must be JSON" }),
            );
        };
        let device_id = body["device_id"].as_str().unwrap_or_default().to_string();
        let public_key = body["public_key"].as_str().unwrap_or_default().to_string();
        let state = state.clone();
        return run_blocking(move || {
            let enrolled =
                state
                    .overlay_peers
                    .enroll(&device_id, &public_key, &enroller, now_unix());
            if let Ok(enrolled) = &enrolled {
                if let Err(reason) = state
                    .overlay_device
                    .apply(&state.overlay.interface, std::slice::from_ref(&enrolled.peer))
                {
                    let sentence = match enrolled.inserted {
                        true => {
                            let _ = state.overlay_peers.revoke(&enrolled.peer.device_id, &enroller);
                            format!(
                                "the address was not given out, because the private network did not take the peer: {reason}"
                            )
                        }
                        false => format!(
                            "this device keeps the address it already had, because the private network would not take its peer again: {reason}"
                        ),
                    };
                    return json(
                        StatusCode::SERVICE_UNAVAILABLE,
                        serde_json::json!({ "error": sentence }),
                    );
                }
            }
            match enrolled.map(|it| it.peer) {
                Ok(peer) => json(
                    StatusCode::OK,
                    serde_json::json!({
                        "address": peer.address,
                        "prefix": whelk_core::overlay_prefix(),
                        "server_public_key": state.overlay.public_key,
                        "server_endpoint": state.overlay.endpoint,
                        "reach": state.overlay.reach,
                        "config": whelk_core::overlay_client_config_for(
                            peer.address.clone(),
                            state.overlay.public_key.clone(),
                            state.overlay.endpoint.clone(),
                            whelk_core::overlay_reach_from_wire(state.overlay.reach.clone()),
                        ),
                    }),
                ),
                Err(reason) => json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({ "error": reason.to_string() }),
                ),
            }
        })
        .await;
    }

    if parts.len() == 3 && parts[2] == "reachability" && method == Method::POST {
        let state = state.clone();
        let handle = tokio::runtime::Handle::current();
        return run_blocking(move || {
            let port = state
                .overlay
                .endpoint
                .rsplit(':')
                .next()
                .and_then(|it| it.parse::<u16>().ok())
                .unwrap_or(whelk_core::OVERLAY_LISTEN_PORT);
            let Some(address) = crate::reachability::default_gateway() else {
                return json(
                    StatusCode::OK,
                    serde_json::json!({
                        "opened": false,
                        "port": port.to_string(),
                        "error": "This machine's default gateway could not be read, so there is no router to ask. Set WHELK_OVERLAY_GATEWAY to your router's address."
                    }),
                );
            };
            let gateway = crate::reachability::RealGateway { address };
            match crate::reachability::map_port(&gateway, port, OVERLAY_PORT_LIFETIME_SECONDS) {
                crate::reachability::Reachability::Mapped { external, how } => {
                    keep_port_mapped(handle, port);
                    json(
                        StatusCode::OK,
                        serde_json::json!({ "opened": true, "port": external, "how": how }),
                    )
                }
                crate::reachability::Reachability::Refused { sentence } => json(
                    StatusCode::OK,
                    serde_json::json!({ "opened": false, "port": port.to_string(), "error": sentence }),
                ),
            }
        })
        .await;
    }

    if parts.len() == 3 && parts[2] != "reachability" && method == Method::DELETE {
        let device_id = percent_decode(parts[2]);
        let state = state.clone();
        return run_blocking(move || {
            let key = match state.overlay_peers.authorize_revoke(&device_id, &enroller) {
                Ok(crate::overlay::RevokeAuth::Authorized { public_key }) => public_key,
                Ok(crate::overlay::RevokeAuth::NotFound) => {
                    return json(
                        StatusCode::NOT_FOUND,
                        serde_json::json!({ "error": format!("no device is enrolled as `{device_id}`") }),
                    )
                }
                Ok(crate::overlay::RevokeAuth::NotYours) => {
                    return json(
                        StatusCode::FORBIDDEN,
                        serde_json::json!({
                            "error": format!(
                                "`{device_id}` was enrolled by someone else, so you cannot remove it from the private network"
                            )
                        }),
                    )
                }
                Err(reason) => {
                    return json(
                        StatusCode::SERVICE_UNAVAILABLE,
                        serde_json::json!({ "error": reason }),
                    )
                }
            };
            if let Err(reason) = state.overlay_device.remove(&state.overlay.interface, &key) {
                return json(
                    StatusCode::SERVICE_UNAVAILABLE,
                    serde_json::json!({
                        "error": format!(
                            "the device is still in the roster, because the private network would not let go of its peer: {reason}"
                        )
                    }),
                );
            }
            match state.overlay_peers.revoke(&device_id, &enroller) {
                Ok(true) => json(StatusCode::OK, serde_json::json!({ "revoked": device_id })),
                Ok(false) => json(
                    StatusCode::CONFLICT,
                    serde_json::json!({
                        "error": format!(
                            "`{device_id}` was taken off the private network's interface, but its roster entry changed during the request and was left in place. It is listed while the tunnel no longer accepts it. Read GET /net/peers."
                        )
                    }),
                ),
                Err(reason) => json(
                    StatusCode::SERVICE_UNAVAILABLE,
                    serde_json::json!({ "error": reason }),
                ),
            }
        })
        .await;
    }

    json(
        StatusCode::METHOD_NOT_ALLOWED,
        serde_json::json!({ "error": "this route takes GET, POST and DELETE" }),
    )
}

const OVERLAY_PORT_LIFETIME_SECONDS: u32 = 7200;

static OVERLAY_PORT_RENEWING: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn keep_port_mapped(handle: tokio::runtime::Handle, port: u16) {
    let already = OVERLAY_PORT_RENEWING.swap(u32::from(port), std::sync::atomic::Ordering::SeqCst);
    if already == u32::from(port) {
        return;
    }
    handle.spawn(async move {
        let every =
            std::time::Duration::from_secs(u64::from(OVERLAY_PORT_LIFETIME_SECONDS) / 2);
        let mut refused = 0u32;
        loop {
            tokio::time::sleep(every).await;
            let renewed = tokio::task::spawn_blocking(move || {
                let address = crate::reachability::default_gateway()?;
                let gateway = crate::reachability::RealGateway { address };
                Some(crate::reachability::map_port(
                    &gateway,
                    port,
                    OVERLAY_PORT_LIFETIME_SECONDS,
                ))
            })
            .await;
            if let Ok(Some(crate::reachability::Reachability::Refused { sentence })) = renewed {
                crate::log_warn!(
                    "the private network's port mapping was not renewed: {}. Peers holding a tunnel open still reach the server, and a device that has been away cannot get back in until a renewal succeeds.",
                    sentence
                );
                refused += 1;
                if refused >= GIVE_UP_AFTER {
                    crate::log_warn!(
                        "the private network's port mapping has not renewed {GIVE_UP_AFTER} times, so this stops trying. Ask the router again to start it over."
                    );
                    let _ = OVERLAY_PORT_RENEWING.compare_exchange(
                        u32::from(port),
                        0,
                        std::sync::atomic::Ordering::SeqCst,
                        std::sync::atomic::Ordering::SeqCst,
                    );
                    return;
                }
            } else {
                refused = 0;
            }
        }
    });
}

const GIVE_UP_AFTER: u32 = 3;

#[cfg(test)]
mod self_endpoint_tests {
    use super::endpoint_names_this_server;

    fn bind() -> std::net::SocketAddr {
        "127.0.0.1:41235".parse().unwrap()
    }

    #[test]
    fn a_loopback_url_on_the_bind_port_names_this_server() {
        assert!(endpoint_names_this_server(
            "http://127.0.0.1:41235",
            &bind(),
            None
        ));
        assert!(endpoint_names_this_server(
            "http://127.0.0.1:41235/v1",
            &bind(),
            None
        ));
        assert!(endpoint_names_this_server(
            "http://localhost:41235",
            &bind(),
            None
        ));
    }

    #[test]
    fn a_remote_client_url_matches_the_request_host_header() {
        let served = "0.0.0.0:41235".parse().unwrap();
        assert!(endpoint_names_this_server(
            "http://mac-studio.local:41235/v1",
            &served,
            Some("mac-studio.local:41235")
        ));
        assert!(endpoint_names_this_server(
            "http://100.64.0.2:41235/v1",
            &served,
            Some("100.64.0.2:41235")
        ));
    }

    #[test]
    fn a_query_string_and_default_port_still_parse() {
        assert!(endpoint_names_this_server(
            "http://host:80?x=1",
            &"0.0.0.0:80".parse().unwrap(),
            Some("host")
        ));
    }

    #[test]
    fn a_slash_inside_the_query_is_not_read_as_a_path() {
        assert!(endpoint_names_this_server(
            "http://127.0.0.1:41235?api-version=2024-02-01/x",
            &bind(),
            None
        ));
    }

    #[test]
    fn another_host_or_port_does_not() {
        assert!(!endpoint_names_this_server(
            "http://mac-studio.local:1234/v1",
            &bind(),
            Some("mac-studio.local:41235")
        ));
        assert!(!endpoint_names_this_server(
            "http://127.0.0.1:1234/v1",
            &bind(),
            None
        ));
        assert!(!endpoint_names_this_server(
            "http://elsewhere.example:41235/v1",
            &bind(),
            Some("mac-studio.local:41235")
        ));
    }

    #[test]
    fn the_host_comparison_ignores_case() {
        let served = "0.0.0.0:41235".parse().unwrap();
        assert!(endpoint_names_this_server(
            "http://Mac-Studio.local:41235/v1",
            &served,
            Some("mac-studio.local:41235")
        ));
        assert!(endpoint_names_this_server(
            "http://LOCALHOST:41235",
            &bind(),
            None
        ));
    }

    #[test]
    fn a_bracketed_ipv6_authority_keeps_its_address() {
        let served = "0.0.0.0:41235".parse().unwrap();
        assert!(endpoint_names_this_server(
            "http://[::1]:41235/v1",
            &served,
            Some("[::1]:41235")
        ));
        assert!(!endpoint_names_this_server(
            "http://[2001:db8::5]:41235/v1",
            &served,
            Some("[::1]:41235")
        ));
    }

    #[test]
    fn a_non_v1_path_under_the_matching_authority_is_not_this_server() {
        let served = "0.0.0.0:443".parse().unwrap();
        assert!(!endpoint_names_this_server(
            "https://ai.example.com/lmstudio/v1",
            &served,
            Some("ai.example.com")
        ));
    }

    #[test]
    fn a_v1_rooted_path_under_the_matching_authority_reads_as_this_server() {
        let served = "0.0.0.0:443".parse().unwrap();
        assert!(
            endpoint_names_this_server(
                "https://ai.example.com/v1",
                &served,
                Some("ai.example.com")
            ),
            "the match is authority plus a /v1-rooted path: the server cannot know its own \
             reverse-proxy mount path, so a distinct /v1 service under the same authority is \
             read as this server. docs/server-api.md §5 names this hazard."
        );
    }
}

#[cfg(test)]
mod partner_gate_decision_tests {
    use super::{partner_route_allowed, partner_scope_for};
    use whelk_core::seat::PartnerScope;

    fn scope(partner: &str) -> PartnerScope {
        PartnerScope {
            partner: partner.to_string(),
            allowed_models: vec![],
            rate_per_min: 0,
            iat: 0,
            renewal: None,
        }
    }

    #[test]
    fn only_v1_routes_are_partner_reachable() {
        assert!(partner_route_allowed(&["v1", "models"]));
        assert!(partner_route_allowed(&["v1", "chat", "completions"]));
        assert!(!partner_route_allowed(&["session"]));
        assert!(!partner_route_allowed(&["connectors"]));
        assert!(!partner_route_allowed(&["seat", "accept"]));
        assert!(!partner_route_allowed(&["license"]));
        assert!(!partner_route_allowed(&["net", "peers"]));
        assert!(!partner_route_allowed(&["events"]));
        assert!(!partner_route_allowed(&["partner", "grant"]));
        assert!(!partner_route_allowed(&["partner", "grants"]));
        assert!(!partner_route_allowed(&[]));
    }

    #[test]
    fn a_valid_grant_authorizes_only_on_an_inference_route() {
        assert_eq!(
            partner_scope_for(Some(scope("Klik")), &["v1", "models"]).map(|s| s.partner),
            Some("Klik".to_string())
        );
        assert!(partner_scope_for(Some(scope("Klik")), &["session"]).is_none());
    }

    #[test]
    fn no_scope_never_authorizes() {
        assert!(partner_scope_for(None, &["v1", "models"]).is_none());
    }
}

#[cfg(test)]
mod playbook_command_tests {
    use super::parse_playbook_command;

    #[test]
    fn the_marker_command_names_a_playbook_id() {
        assert_eq!(
            parse_playbook_command("/playbook acme.triage"),
            Some("acme.triage".to_string())
        );
        assert_eq!(
            parse_playbook_command("/playbook   acme.triage  "),
            Some("acme.triage".to_string())
        );
    }

    #[test]
    fn prose_and_malformed_markers_are_ordinary_turns() {
        assert_eq!(parse_playbook_command("run the deploy playbook"), None);
        assert_eq!(parse_playbook_command("what playbook should I run"), None);
        assert_eq!(parse_playbook_command("/playbook"), None);
        assert_eq!(parse_playbook_command("/playbook a b"), None);
        assert_eq!(parse_playbook_command("please /playbook acme.triage"), None);
    }
}

#[cfg(test)]
mod partner_gate_tests {
    use super::{AppState, LockRecover, PartnerRate};
    use bytes::Bytes;
    use http_body_util::{BodyExt, Full};
    use hyper::body::Incoming;
    use hyper::{Method, Request, Response, StatusCode};
    use hyper_util::rt::TokioIo;
    use std::net::SocketAddr;
    use std::sync::Arc;
    use tokio::net::{TcpListener, TcpStream};

    struct NoDevice;

    impl crate::overlay::WireGuardDevice for NoDevice {
        fn apply(&self, _interface: &str, _peers: &[crate::overlay::Peer]) -> Result<(), String> {
            Ok(())
        }

        fn remove(&self, _interface: &str, _public_key: &str) -> Result<(), String> {
            Ok(())
        }
    }

    fn licensing_for_test() -> (crate::licensing::Licensing, i64) {
        let now = super::now_unix();
        let (licensing, _path) = crate::licensing::Licensing::for_test(vec![]);
        (licensing, now)
    }

    async fn spawn_hub_with(
        registry: crate::upstream::UpstreamRegistry,
        licensing: crate::licensing::Licensing,
    ) -> SocketAddr {
        spawn_hub_with_device(registry, licensing, Arc::new(NoDevice)).await
    }

    async fn spawn_hub_with_device(
        registry: crate::upstream::UpstreamRegistry,
        licensing: crate::licensing::Licensing,
        overlay_device: Arc<dyn crate::overlay::WireGuardDevice>,
    ) -> SocketAddr {
        let gateway = crate::config::GatewayConfig {
            tools: None,
            skills_dir: std::env::temp_dir(),
            work: false,
            enabled: false,
            connectors: vec![],
            workspace: std::env::temp_dir(),
        };
        spawn_hub_state(registry, licensing, overlay_device, "admin-token", gateway)
            .await
            .0
    }

    async fn spawn_hub_state(
        registry: crate::upstream::UpstreamRegistry,
        licensing: crate::licensing::Licensing,
        overlay_device: Arc<dyn crate::overlay::WireGuardDevice>,
        token: &str,
        gateway: crate::config::GatewayConfig,
    ) -> (SocketAddr, Arc<AppState>) {
        spawn_hub_state_naming(
            registry,
            licensing,
            overlay_device,
            token,
            gateway,
            Default::default(),
        )
        .await
    }

    async fn spawn_hub_state_naming(
        registry: crate::upstream::UpstreamRegistry,
        licensing: crate::licensing::Licensing,
        overlay_device: Arc<dyn crate::overlay::WireGuardDevice>,
        token: &str,
        gateway: crate::config::GatewayConfig,
        mcp_servers: crate::named_mcp::NamedMcpServers,
    ) -> (SocketAddr, Arc<AppState>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let review = crate::tool_review::ToolReview::in_memory(&mcp_servers.names());

        let state = Arc::new(AppState {
            config: crate::config::HubConfig {
                bind: addr,
                token: token.to_string(),
                max_concurrent_turns: 4,
            },
            sessions: crate::session::SessionStore::new().with_tools(Arc::new(review)),
            push_devices: crate::push::DeviceRegistry::with_path(
                std::env::temp_dir()
                    .join(format!("whelk-test-partner-devices-{}.json", addr.port())),
            ),
            push_relay: None,
            turn_semaphore: Arc::new(tokio::sync::Semaphore::new(4)),
            token_store: crate::oauth::store::TokenStore::with_service(format!(
                "whelk-server-test-partner-{}-{}",
                std::process::id(),
                addr.port()
            )),
            auth_flows: Arc::new(tokio::sync::Semaphore::new(super::MAX_INFLIGHT_AUTH_FLOWS)),
            oauth: crate::oauth::provider::OAuthConfig::from_env(),
            picker: None,
            decision_audit: crate::decision_audit::DecisionAudit::default(),
            gateway_pool: crate::gateway_pool::GatewayPool::new(),
            plugin_manager: crate::plugin_manager::PluginManager::new(),
            proxy: crate::proxy::ProxyState::new(registry),
            pick_tickets: crate::oauth::picker::TicketStore::new(),
            overlay_peers: crate::overlay::PeerRegistry::with_path(std::env::temp_dir().join(
                format!(
                    "whelk-test-partner-overlay-{}-{}.json",
                    std::process::id(),
                    addr.port()
                ),
            )),
            overlay: crate::config::OverlayConfig {
                enabled: true,
                endpoint: "server.example:51820".to_string(),
                public_key: "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".to_string(),
                interface: "wg-test".to_string(),
                reach: "solo".to_string(),
                listen_port: 51820,
                manage_interface: false,
            },
            overlay_device,
            licensing,
            picked_files: crate::oauth::picker::PickedFileStore::with_path(
                std::env::temp_dir().join(format!(
                    "whelk-server-test-partner-picks-{}-{}.json",
                    std::process::id(),
                    addr.port()
                )),
            ),
            gateway,
            partner_rate: super::PartnerRate::default(),
            env_report: Default::default(),
            model_pulls: Default::default(),
            model_host: Default::default(),
            products: Default::default(),
            ingress: Default::default(),
            work_root: std::env::temp_dir().join(format!(
                "whelk-test-work-{}-{}",
                std::process::id(),
                addr.port()
            )),
            sync_store: crate::sync_store::SyncStore::with_root(std::env::temp_dir().join(
                format!(
                    "whelk-sync-unit-{}-{:?}",
                    std::process::id(),
                    std::thread::current().id()
                ),
            )),
            sync_links: Default::default(),
            mcp_servers,
            enterprise: Default::default(),
        });
        tokio::spawn(crate::serve(state.clone(), listener));
        (addr, state)
    }

    async fn spawn_partner_hub() -> (SocketAddr, String, String) {
        let (licensing, now) = licensing_for_test();
        let grant = licensing
            .mint_partner_grant("Klik", vec!["m".into()], 0, 3600, false, now)
            .unwrap()
            .grant;
        let expired_grant = licensing
            .mint_partner_grant("Klik", vec!["m".into()], 0, -1000, false, now)
            .unwrap()
            .grant;

        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);

        let addr = spawn_hub_with(registry, licensing).await;
        (addr, grant, expired_grant)
    }

    async fn request_with_bearer(
        addr: SocketAddr,
        method: Method,
        path: &str,
        token: &str,
    ) -> StatusCode {
        let stream = TcpStream::connect(addr).await.unwrap();
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io).await.unwrap();
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "hub")
            .header("authorization", format!("Bearer {token}"))
            .body(Full::new(Bytes::new()))
            .unwrap();
        let resp = sender.send_request(req).await.unwrap();
        let status = resp.status();
        let _ = resp.into_body().collect().await;
        status
    }

    async fn request_with_bearer_body(
        addr: SocketAddr,
        method: Method,
        path: &str,
        token: &str,
        body: &str,
    ) -> (StatusCode, serde_json::Value) {
        let stream = TcpStream::connect(addr).await.unwrap();
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io).await.unwrap();
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "hub")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Full::new(Bytes::from(body.to_string())))
            .unwrap();
        let resp = sender.send_request(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let value = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        (status, value)
    }

    async fn spawn_stub_models_upstream(ids: &'static [&'static str]) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let body = serde_json::json!({
            "object": "list",
            "data": ids.iter().map(|id| serde_json::json!({ "id": id })).collect::<Vec<_>>(),
        })
        .to_string();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let body = body.clone();
                tokio::spawn(async move {
                    let io = TokioIo::new(stream);
                    let service = hyper::service::service_fn(move |_req: Request<Incoming>| {
                        let body = body.clone();
                        async move {
                            Ok::<_, std::convert::Infallible>(
                                Response::builder()
                                    .status(StatusCode::OK)
                                    .header("content-type", "application/json")
                                    .body(Full::new(Bytes::from(body)))
                                    .unwrap(),
                            )
                        }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(io, service)
                        .await;
                });
            }
        });
        addr
    }

    async fn request_no_auth_json(
        addr: SocketAddr,
        method: Method,
        path: &str,
    ) -> (StatusCode, serde_json::Value) {
        let stream = TcpStream::connect(addr).await.unwrap();
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io).await.unwrap();
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "hub")
            .body(Full::new(Bytes::new()))
            .unwrap();
        let resp = sender.send_request(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let value = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        (status, value)
    }

    #[test]
    fn discovery_is_on_by_default_and_an_operator_can_turn_it_off() {
        assert!(super::discovery_enabled_from(None), "on unless disabled");
        assert!(super::discovery_enabled_from(Some("1".into())));
        for off in ["0", "false", "no", "off", "OFF", " off "] {
            assert!(
                !super::discovery_enabled_from(Some(off.to_string())),
                "WHELK_DISCOVERY={off:?} turns discovery off"
            );
        }
    }

    #[tokio::test]
    async fn discovery_is_unauthenticated_and_names_the_server_and_auth() {
        let (licensing, _now) = licensing_for_test();
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        let (status, body) = request_no_auth_json(addr, Method::GET, "/.well-known/whelk").await;

        assert_eq!(status, StatusCode::OK, "discovery needs no credential");
        assert_eq!(body["whelk"], "server");
        assert_eq!(body["discovery"], 1);
        assert_eq!(body["auth"]["scheme"], "bearer");
        assert_eq!(body["auth"]["credential"], "partner-grant");
        assert!(
            body.get("models").is_none(),
            "discovery names no model: the grant-scoped GET /v1/models is the model route"
        );
    }

    #[tokio::test]
    async fn healthz_is_off_by_default_and_says_so_without_a_credential() {
        let (licensing, _now) = licensing_for_test();
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        let (status, _) = request_no_auth_json(addr, Method::GET, "/healthz").await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "healthz is off unless WHELK_HEALTHZ is set, and it needs no token to say so"
        );
    }

    #[test]
    fn healthz_is_off_by_default_and_a_truthy_switch_turns_it_on() {
        assert!(!super::healthz_enabled_from(None), "off unless turned on");
        for off in ["0", "false", "no", "off", "", "  "] {
            assert!(
                !super::healthz_enabled_from(Some(off.into())),
                "{off:?} does not turn it on"
            );
        }
        for on in ["1", "true", "yes", "on", " ON "] {
            assert!(
                super::healthz_enabled_from(Some(on.into())),
                "WHELK_HEALTHZ={on:?} turns it on"
            );
        }
    }

    #[tokio::test]
    async fn a_partner_grant_reaches_inference_and_not_sessions() {
        let (addr, grant, _expired) = spawn_partner_hub().await;

        let ok = request_with_bearer(addr, Method::GET, "/v1/models", &grant).await;
        assert_eq!(
            ok,
            StatusCode::OK,
            "an inference route admits a valid partner grant"
        );

        let denied_session = request_with_bearer(addr, Method::POST, "/session", &grant).await;
        assert_eq!(
            denied_session,
            StatusCode::UNAUTHORIZED,
            "a partner grant must not reach /session"
        );

        let denied_connectors =
            request_with_bearer(addr, Method::POST, "/connectors", &grant).await;
        assert_eq!(
            denied_connectors,
            StatusCode::UNAUTHORIZED,
            "a partner grant must not reach /connectors"
        );
    }

    #[tokio::test]
    async fn an_expired_partner_grant_is_refused_even_on_v1() {
        let (addr, _grant, expired) = spawn_partner_hub().await;

        let denied = request_with_bearer(addr, Method::GET, "/v1/models", &expired).await;
        assert_eq!(
            denied,
            StatusCode::UNAUTHORIZED,
            "an expired grant must never authorize, inference route or not"
        );
    }

    #[tokio::test]
    async fn a_model_outside_the_grant_is_refused() {
        let (licensing, now) = licensing_for_test();
        let grant = licensing
            .mint_partner_grant("Klik", vec!["allowed".into()], 0, 3600, false, now)
            .unwrap()
            .grant;
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        let (status, _) = request_with_bearer_body(
            addr,
            Method::POST,
            "/v1/chat/completions",
            &grant,
            r#"{"model":"denied-model"}"#,
        )
        .await;

        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn an_empty_grant_denies_every_model() {
        let (licensing, now) = licensing_for_test();
        let grant = licensing
            .mint_partner_grant("Klik", vec![], 0, 3600, false, now)
            .unwrap()
            .grant;
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        let (status, _) = request_with_bearer_body(
            addr,
            Method::POST,
            "/v1/chat/completions",
            &grant,
            r#"{"model":"anything"}"#,
        )
        .await;

        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "an empty allowed_models list must deny every model, never admit one"
        );
    }

    #[tokio::test]
    async fn a_malformed_rate_per_min_is_refused_not_silently_unlimited() {
        let (licensing, _now) = licensing_for_test();
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        for body in [
            r#"{"partner":"Klik","rate_per_min":-1}"#,
            r#"{"partner":"Klik","rate_per_min":"60"}"#,
            r#"{"partner":"Klik","rate_per_min":1.5}"#,
            r#"{"partner":"Klik","rate_per_min":4294967296}"#,
        ] {
            let (status, _) =
                request_with_bearer_body(addr, Method::POST, "/partner/grant", "admin-token", body)
                    .await;
            assert_eq!(
                status,
                StatusCode::BAD_REQUEST,
                "a malformed rate_per_min must be refused, not minted as unlimited: {body}"
            );
        }
    }

    #[tokio::test]
    async fn a_member_token_cannot_mint_a_partner_grant() {
        let (licensing, _now) = licensing_for_test();
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        let member = super::member_token("admin-token");
        let (status, _) = request_with_bearer_body(
            addr,
            Method::POST,
            "/partner/grant",
            &member,
            r#"{"partner":"Klik","allowed_models":["local/qwen"]}"#,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "a seat holder's member token must not mint an org-wide partner grant; only the operator's own bearer may"
        );
    }

    #[tokio::test]
    async fn a_grant_naming_a_bare_or_virtual_model_is_refused_at_the_mint() {
        let (licensing, _now) = licensing_for_test();
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        for body in [
            r#"{"partner":"Klik","allowed_models":["qwen"]}"#,
            r#"{"partner":"Klik","allowed_models":["whelk/coding"]}"#,
            r#"{"partner":"Klik","allowed_models":["local/"]}"#,
        ] {
            let (status, _) =
                request_with_bearer_body(addr, Method::POST, "/partner/grant", "admin-token", body)
                    .await;
            assert_eq!(
                status,
                StatusCode::BAD_REQUEST,
                "a model a partner can never call must be refused at the mint, not signed: {body}"
            );
        }
    }

    #[tokio::test]
    async fn a_malformed_expires_seconds_is_refused_not_silently_defaulted() {
        let (licensing, _now) = licensing_for_test();
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        for body in [
            r#"{"partner":"Klik","expires_seconds":"300"}"#,
            r#"{"partner":"Klik","expires_seconds":1.5}"#,
            r#"{"partner":"Klik","expires_seconds":-1}"#,
        ] {
            let (status, _) =
                request_with_bearer_body(addr, Method::POST, "/partner/grant", "admin-token", body)
                    .await;
            assert_eq!(
                status,
                StatusCode::BAD_REQUEST,
                "a malformed or non-positive expires_seconds must be refused, not defaulted: {body}"
            );
        }
    }

    #[tokio::test]
    async fn an_expires_seconds_past_the_ceiling_is_refused() {
        let (licensing, _now) = licensing_for_test();
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        let over = crate::licensing::MAX_PARTNER_GRANT_SECONDS + 1;
        let (status, body) = request_with_bearer_body(
            addr,
            Method::POST,
            "/partner/grant",
            "admin-token",
            &format!(r#"{{"partner":"Klik","expires_seconds":{over}}}"#),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(
            body["error"]
                .as_str()
                .unwrap_or_default()
                .contains("30 days"),
            "an over-ceiling grant must be refused with the mechanism and consequence: {body}"
        );
    }

    #[tokio::test]
    async fn a_long_poll_returns_as_soon_as_a_segment_lands() {
        let addr = spawn_local_partner_hub().await;
        let space = "a".repeat(64);
        let tag = "b".repeat(64);
        let reader = {
            let space = space.clone();
            tokio::spawn(async move {
                let started = std::time::Instant::now();
                let (status, body) = request_with_bearer_body(
                    addr,
                    Method::GET,
                    &format!("/sync/{space}/segments?since=0&wait=3000"),
                    "admin-token",
                    "",
                )
                .await;
                (status, body, started.elapsed())
            })
        };
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        let body = format!(
            r#"{{"segments":[{{"conversation":"{tag}","device":"{tag}","seq":1,"sealed":"AAAA"}}]}}"#
        );
        let (post_status, _) = request_with_bearer_body(
            addr,
            Method::POST,
            &format!("/sync/{space}/segments/batch"),
            "admin-token",
            &body,
        )
        .await;
        assert_eq!(post_status, StatusCode::CREATED);
        let (status, body, waited) = reader.await.unwrap();
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body["segments"].as_array().map(Vec::len),
            Some(1),
            "the long-poll returns the new segment, not an empty page: {body}"
        );
        assert!(
            waited < std::time::Duration::from_millis(2_500),
            "the long-poll returns on the append, not on the 3s timeout: waited {waited:?}"
        );
    }

    #[tokio::test]
    async fn a_long_poll_with_nothing_new_returns_empty_at_the_timeout() {
        let addr = spawn_local_partner_hub().await;
        let space = "c".repeat(64);
        let started = std::time::Instant::now();
        let (status, body) = request_with_bearer_body(
            addr,
            Method::GET,
            &format!("/sync/{space}/segments?since=0&wait=300"),
            "admin-token",
            "",
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["segments"].as_array().map(Vec::len), Some(0));
        assert!(
            started.elapsed() >= std::time::Duration::from_millis(250),
            "a quiet long-poll waits for its timeout before it answers empty"
        );
    }

    #[tokio::test]
    async fn sync_activity_turns_true_once_a_segment_lands() {
        let addr = spawn_local_partner_hub().await;
        let (status, body) =
            request_with_bearer_body(addr, Method::GET, "/sync/activity", "admin-token", "").await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            body["active"].is_boolean(),
            "activity reports a boolean: {body}"
        );
        let space = "d".repeat(64);
        let tag = "e".repeat(64);
        let seg = format!(
            r#"{{"segments":[{{"conversation":"{tag}","device":"{tag}","seq":1,"sealed":"AAAA"}}]}}"#
        );
        let (post, _) = request_with_bearer_body(
            addr,
            Method::POST,
            &format!("/sync/{space}/segments/batch"),
            "admin-token",
            &seg,
        )
        .await;
        assert_eq!(post, StatusCode::CREATED);
        let (status, body) =
            request_with_bearer_body(addr, Method::GET, "/sync/activity", "admin-token", "").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["active"], serde_json::json!(true));
    }

    async fn spawn_local_partner_hub() -> SocketAddr {
        let (licensing, _now) = licensing_for_test();
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        spawn_hub_with(registry, licensing).await
    }

    async fn issue(addr: SocketAddr, renewable: &str) -> (StatusCode, serde_json::Value) {
        request_with_bearer_body(
            addr,
            Method::POST,
            "/partner/grant",
            "admin-token",
            &format!(
                r#"{{"partner":"scriptorium","allowed_models":["local/qwen"],"expires_seconds":3600{renewable}}}"#
            ),
        )
        .await
    }

    #[tokio::test]
    async fn a_renewable_grant_renews_with_its_own_bearer_and_the_old_one_dies() {
        let addr = spawn_local_partner_hub().await;
        let (status, issued) = issue(addr, r#","renewable":true"#).await;
        assert_eq!(status, StatusCode::CREATED, "{issued}");
        assert_eq!(issued["renewable"], true);
        let old = issued["grant"].as_str().unwrap().to_string();

        let (status, renewed) =
            request_with_bearer_body(addr, Method::POST, "/partner/grant/renew", &old, "").await;
        assert_eq!(status, StatusCode::OK, "{renewed}");
        let new = renewed["grant"].as_str().unwrap().to_string();
        assert!(renewed["expires_at"].as_i64().unwrap() > super::now_unix());

        assert_eq!(
            request_with_bearer(addr, Method::GET, "/v1/nope", &new).await,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request_with_bearer(addr, Method::GET, "/v1/nope", &old).await,
            StatusCode::UNAUTHORIZED
        );
        let (status, refused) =
            request_with_bearer_body(addr, Method::POST, "/partner/grant/renew", &old, "").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(refused["reason"], "superseded");
    }

    #[tokio::test]
    async fn a_grant_issued_without_the_flag_is_refused_a_renewal() {
        let addr = spawn_local_partner_hub().await;
        let (_, issued) = issue(addr, "").await;
        assert_eq!(issued["renewable"], false);
        assert!(issued.get("id").is_none());
        let grant = issued["grant"].as_str().unwrap();
        let (status, refused) =
            request_with_bearer_body(addr, Method::POST, "/partner/grant/renew", grant, "").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(refused["reason"], "not_renewable");
        let (status, refused) = request_with_bearer_body(
            addr,
            Method::POST,
            "/partner/grant/renew",
            "not-a-grant",
            "",
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(refused["reason"], "unknown");
        let (status, _) = issue(addr, r#","renewable":"yes""#).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn a_revoked_grant_is_refused_and_only_the_operator_lists_or_revokes() {
        let addr = spawn_local_partner_hub().await;
        let (_, issued) = issue(addr, r#","renewable":true"#).await;
        let grant = issued["grant"].as_str().unwrap().to_string();
        let id = issued["id"].as_str().unwrap().to_string();

        let (status, _) =
            request_with_bearer_body(addr, Method::GET, "/partner/grants", &grant, "").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, listed) =
            request_with_bearer_body(addr, Method::GET, "/partner/grants", "admin-token", "").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(listed["grants"][0]["id"], id.as_str());
        assert_eq!(listed["grants"][0]["partner"], "scriptorium");

        let path = format!("/partner/grants/{id}");
        let (status, _) = request_with_bearer_body(addr, Method::DELETE, &path, &grant, "").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, _) =
            request_with_bearer_body(addr, Method::DELETE, &path, "admin-token", "").await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) =
            request_with_bearer_body(addr, Method::DELETE, &path, "admin-token", "").await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        assert_eq!(
            request_with_bearer(addr, Method::GET, "/v1/nope", &grant).await,
            StatusCode::UNAUTHORIZED
        );
        let (status, refused) =
            request_with_bearer_body(addr, Method::POST, "/partner/grant/renew", &grant, "").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(refused["reason"], "revoked");
    }

    #[tokio::test]
    async fn an_expired_grant_is_refused_a_renewal() {
        let (licensing, now) = licensing_for_test();
        let expired = licensing
            .mint_partner_grant("Klik", vec![], 0, -1000, true, now)
            .unwrap()
            .grant;
        let registry = crate::upstream::UpstreamRegistry::of(vec![]);
        let addr = spawn_hub_with(registry, licensing).await;
        let (status, refused) =
            request_with_bearer_body(addr, Method::POST, "/partner/grant/renew", &expired, "")
                .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(refused["reason"], "expired");
    }

    #[tokio::test]
    async fn every_v1_route_a_partner_reaches_is_rate_counted_including_an_unknown_one() {
        let (licensing, now) = licensing_for_test();
        let grant = licensing
            .mint_partner_grant("Klik", vec!["local/qwen".into()], 1, 3600, false, now)
            .unwrap()
            .grant;
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        let first = request_with_bearer(addr, Method::GET, "/v1/nope", &grant).await;
        assert_eq!(
            first,
            StatusCode::NOT_FOUND,
            "an unknown v1 route still 404s after the rate check"
        );
        let second = request_with_bearer(addr, Method::GET, "/v1/nope", &grant).await;
        assert_eq!(
            second,
            StatusCode::TOO_MANY_REQUESTS,
            "the rate is counted at the gate, so even an unrecognized v1 route counts against it"
        );
    }

    async fn spawn_cut_upstream() -> (SocketAddr, tokio::sync::oneshot::Sender<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (go, rest) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut scratch = [0u8; 4096];
            let _ = stream.read(&mut scratch).await;
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\ndata: one\n\n")
                .await;
            let _ = rest.await;
            let _ = stream.write_all(b"data: two\n\ndata: [DONE]\n\n").await;
        });
        (addr, go)
    }

    async fn open(addr: SocketAddr, method: Method, path: &str, body: &str) -> Response<Incoming> {
        let stream = TcpStream::connect(addr).await.unwrap();
        let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "hub")
            .header("authorization", "Bearer admin-token")
            .header("x-whelk-turn", "t-1")
            .header("content-type", "application/json")
            .body(Full::new(Bytes::from(body.to_string())))
            .unwrap();
        sender.send_request(req).await.unwrap()
    }

    #[tokio::test]
    async fn a_chat_answer_keeps_going_after_the_client_drops_and_resumes_from_its_offset() {
        let (licensing, _now) = licensing_for_test();
        let (upstream, go) = spawn_cut_upstream().await;
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: format!("http://{upstream}"),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;
        let turn = r#"{"model":"local/m","stream":true}"#;

        let mut first = open(addr, Method::POST, "/v1/chat/completions", turn).await;
        assert_eq!(first.headers().get("x-whelk-resumable").unwrap(), "1");
        let head = first
            .body_mut()
            .frame()
            .await
            .unwrap()
            .unwrap()
            .into_data()
            .unwrap();
        assert_eq!(&head[..], b"data: one\n\n");
        drop(first);
        go.send(()).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;

        let rest = open(addr, Method::GET, "/v1/chat/turns/t-1?since=11", "").await;
        assert_eq!(rest.status(), StatusCode::OK);
        let rest = rest.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&rest[..], b"data: two\n\ndata: [DONE]\n\n");

        let again = open(addr, Method::POST, "/v1/chat/completions", turn).await;
        let whole = again.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            &whole[..],
            b"data: one\n\ndata: two\n\ndata: [DONE]\n\n",
            "the same turn sent twice reads the held answer rather than asking the model again"
        );

        let gone = open(addr, Method::GET, "/v1/chat/turns/t-2?since=0", "").await;
        assert_eq!(gone.status(), StatusCode::GONE);
    }

    #[tokio::test]
    async fn a_grant_scoped_to_the_exposed_id_passes_to_the_upstream() {
        let (licensing, now) = licensing_for_test();
        let grant = licensing
            .mint_partner_grant("Klik", vec!["local/qwen".into()], 0, 3600, false, now)
            .unwrap()
            .grant;
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        let (status, _) = request_with_bearer_body(
            addr,
            Method::POST,
            "/v1/chat/completions",
            &grant,
            r#"{"model":"local/qwen"}"#,
        )
        .await;

        assert_eq!(
            status,
            StatusCode::BAD_GATEWAY,
            "a grant naming the exposed <upstream>/<model> id must pass the scope gate and reach the upstream"
        );
    }

    #[tokio::test]
    async fn a_grant_scoped_to_a_bare_id_does_not_authorize_the_resolved_destination() {
        let (licensing, now) = licensing_for_test();
        let grant = licensing
            .mint_partner_grant("Klik", vec!["qwen".into()], 0, 3600, false, now)
            .unwrap()
            .grant;
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        let (status, _) = request_with_bearer_body(
            addr,
            Method::POST,
            "/v1/chat/completions",
            &grant,
            r#"{"model":"qwen"}"#,
        )
        .await;

        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "a bare model id resolves to a real upstream, so a grant that names only the bare id must not reach it"
        );
    }

    #[tokio::test]
    async fn a_partner_with_a_blank_model_gets_a_clean_400_not_a_catalog_oracle() {
        let (licensing, now) = licensing_for_test();
        let grant = licensing
            .mint_partner_grant("Klik", vec!["local/qwen".into()], 0, 3600, false, now)
            .unwrap()
            .grant;
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        let (status, _) = request_with_bearer_body(
            addr,
            Method::POST,
            "/v1/chat/completions",
            &grant,
            r#"{"model":""}"#,
        )
        .await;

        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "a partner-scoped blank model must be a clean 400, never a fallback the scope then 403s and names"
        );
    }

    #[tokio::test]
    async fn a_non_string_model_is_a_400_before_any_scope_check() {
        let (licensing, now) = licensing_for_test();
        let grant = licensing
            .mint_partner_grant("Klik", vec!["local/qwen".into()], 0, 3600, false, now)
            .unwrap()
            .grant;
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        let (status, _) = request_with_bearer_body(
            addr,
            Method::POST,
            "/v1/chat/completions",
            &grant,
            r#"{"model":42}"#,
        )
        .await;

        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "a non-string model is a 400, kept apart from a missing or null model that resolves"
        );
    }

    #[tokio::test]
    async fn v1_models_counts_against_the_partner_rate() {
        let (licensing, now) = licensing_for_test();
        let grant = licensing
            .mint_partner_grant("Klik", vec!["local/qwen".into()], 1, 3600, false, now)
            .unwrap()
            .grant;
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        let first = request_with_bearer(addr, Method::GET, "/v1/models", &grant).await;
        assert_eq!(
            first,
            StatusCode::OK,
            "the first models call is within the rate"
        );
        let second = request_with_bearer(addr, Method::GET, "/v1/models", &grant).await;
        assert_eq!(
            second,
            StatusCode::TOO_MANY_REQUESTS,
            "a second models call in the same window must be rate limited, not unbounded"
        );
    }

    #[tokio::test]
    async fn v1_models_is_filtered_to_the_grant() {
        let (licensing, now) = licensing_for_test();
        let grant = licensing
            .mint_partner_grant("Klik", vec!["stub/allowed".into()], 0, 3600, false, now)
            .unwrap()
            .grant;
        let upstream_addr = spawn_stub_models_upstream(&["allowed", "other"]).await;
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "stub".to_string(),
            base_url: format!("http://{upstream_addr}"),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        let (status, body) =
            request_with_bearer_body(addr, Method::GET, "/v1/models", &grant, "").await;

        assert_eq!(status, StatusCode::OK);
        let ids: Vec<&str> = body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["stub/allowed"]);
    }

    #[tokio::test]
    async fn a_partner_grant_trips_its_rate_limit() {
        let (licensing, now) = licensing_for_test();
        let grant = licensing
            .mint_partner_grant("Klik", vec!["m".into()], 1, 3600, false, now)
            .unwrap()
            .grant;
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;

        let (first, _) = request_with_bearer_body(
            addr,
            Method::POST,
            "/v1/chat/completions",
            &grant,
            r#"{"model":"m"}"#,
        )
        .await;
        assert_ne!(
            first,
            StatusCode::TOO_MANY_REQUESTS,
            "the first call is within the allowance"
        );

        let (second, _) = request_with_bearer_body(
            addr,
            Method::POST,
            "/v1/chat/completions",
            &grant,
            r#"{"model":"m"}"#,
        )
        .await;
        assert_eq!(
            second,
            StatusCode::TOO_MANY_REQUESTS,
            "a second call within the same minute trips the one-per-minute allowance"
        );
    }

    #[test]
    fn the_rate_window_trips_past_the_limit() {
        let rate = PartnerRate::default();
        let now = 1_000_000;
        assert!(rate.allow("Klik", 1, 2, now));
        assert!(rate.allow("Klik", 1, 2, now));
        assert!(!rate.allow("Klik", 1, 2, now));
        assert!(rate.allow("Klik", 1, 0, now), "0 = unlimited");
    }

    #[test]
    fn the_rate_window_map_evicts_stale_minutes() {
        let rate = PartnerRate::default();
        for grant in 0..100 {
            let minted = 1_000_000 + grant * 60;
            assert!(rate.allow("Klik", grant, 5, minted));
            assert!(
                rate.windows.lock_recover().len() <= 2,
                "the map holds the live minute and the one before it, never the whole run"
            );
        }
        let far = 1_000_000 + 100_000 * 60;
        assert!(rate.allow("Klik", 100_000, 5, far));
        let held = rate.windows.lock_recover().len();
        assert_eq!(
            held, 1,
            "a later call evicts every past-minute window, so the map stays bounded"
        );
    }

    #[test]
    fn an_unlimited_grant_still_sweeps_stale_windows() {
        let rate = PartnerRate::default();
        let early = 1_000_000;
        assert!(rate.allow("Klik", 1, 5, early));
        assert_eq!(rate.windows.lock_recover().len(), 1);
        let far = early + 100_000 * 60;
        assert!(rate.allow("Acme", 2, 0, far), "0 = unlimited");
        assert_eq!(
            rate.windows.lock_recover().len(),
            0,
            "an unlimited call sweeps stale windows rather than skipping the eviction, and adds none of its own"
        );
    }

    const OVERLAY_KEY: &str = "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=";

    async fn spawn_hub_with_recording_device() -> (SocketAddr, Arc<crate::overlay::RecordingDevice>)
    {
        let (licensing, _now) = licensing_for_test();
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let device = Arc::new(crate::overlay::RecordingDevice::default());
        let addr = spawn_hub_with_device(registry, licensing, device.clone()).await;
        (addr, device)
    }

    #[tokio::test]
    async fn a_member_token_cannot_drop_an_operator_enrolled_peer_off_the_interface() {
        let (addr, device) = spawn_hub_with_recording_device().await;
        let member = super::member_token("admin-token");

        let (enrolled, _) = request_with_bearer_body(
            addr,
            Method::POST,
            "/net/peers",
            "admin-token",
            &format!(r#"{{"device_id":"operator-phone","public_key":"{OVERLAY_KEY}"}}"#),
        )
        .await;
        assert_eq!(
            enrolled,
            StatusCode::OK,
            "the operator enrolls its own device"
        );

        let (refused, body) = request_with_bearer_body(
            addr,
            Method::DELETE,
            "/net/peers/operator-phone",
            &member,
            "",
        )
        .await;
        assert_eq!(
            refused,
            StatusCode::FORBIDDEN,
            "a member token did not enroll the operator's device and cannot revoke it"
        );
        assert!(
            body["error"]
                .as_str()
                .unwrap_or_default()
                .contains("someone else"),
            "the refusal says why: {body}"
        );
        assert!(
            device.removed.lock_recover().is_empty(),
            "a refused revoke must leave the WireGuard interface untouched"
        );
    }

    #[tokio::test]
    async fn the_enroller_revokes_its_own_peer_and_the_interface_follows() {
        let (addr, device) = spawn_hub_with_recording_device().await;

        request_with_bearer_body(
            addr,
            Method::POST,
            "/net/peers",
            "admin-token",
            &format!(r#"{{"device_id":"operator-phone","public_key":"{OVERLAY_KEY}"}}"#),
        )
        .await;

        let (revoked, body) = request_with_bearer_body(
            addr,
            Method::DELETE,
            "/net/peers/operator-phone",
            "admin-token",
            "",
        )
        .await;
        assert_eq!(
            revoked,
            StatusCode::OK,
            "the enroller may revoke its own peer"
        );
        assert_eq!(body["revoked"], "operator-phone");
        let removed = device.removed.lock_recover();
        assert_eq!(
            removed.len(),
            1,
            "an authorized revoke takes the peer off the interface"
        );
        assert_eq!(
            removed[0].1, OVERLAY_KEY,
            "the peer's own key is the one removed"
        );
    }

    async fn spawn_team_hub() -> (SocketAddr, String, String) {
        let (licensing, now) = licensing_for_test();
        let code_a = licensing.create_invite(now).expect("invite a");
        let alice = licensing
            .accept_invite(&code_a, "alice", now)
            .expect("alice lease");
        let code_b = licensing.create_invite(now).expect("invite b");
        let bob = licensing
            .accept_invite(&code_b, "bob", now)
            .expect("bob lease");
        let registry = crate::upstream::UpstreamRegistry::of(vec![crate::upstream::Upstream {
            name: "local".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            exposure: crate::upstream::Exposure::Local,
            api_key: None,
        }]);
        let addr = spawn_hub_with(registry, licensing).await;
        (addr, alice, bob)
    }

    #[tokio::test]
    async fn a_session_takes_a_policy_from_the_ladder_and_refuses_a_stranger() {
        let (licensing, _) = licensing_for_test();
        let addr = spawn_hub_with(crate::upstream::UpstreamRegistry::of(vec![]), licensing).await;
        let workspace = std::env::temp_dir().to_string_lossy().to_string();

        let body = serde_json::json!({
            "workspace": workspace,
            "model_endpoint": "http://127.0.0.1:1/v1",
            "model": "m",
            "policy": "ask_me_maybe",
        })
        .to_string();
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session", "admin-token", &body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let error = value["error"].as_str().unwrap_or_default();
        assert!(
            error.contains("ask_me_maybe") && error.contains("leaves_workspace"),
            "the refusal names the stranger and the ladder: {error}"
        );

        let body = serde_json::json!({
            "workspace": workspace,
            "model_endpoint": "http://127.0.0.1:1/v1",
            "model": "m",
            "policy": "network_only",
        })
        .to_string();
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session", "admin-token", &body).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        let id = value["session_id"].as_str().unwrap_or_default().to_string();
        let (status, shown) = request_with_bearer_body(
            addr,
            Method::GET,
            &format!("/session/{id}"),
            "admin-token",
            "",
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            shown["policy"], "network_only",
            "a second device reads the first one's choice back: {shown}"
        );

        let (_, plain) = create_session_as(addr, "admin-token").await;
        let (_, shown) = request_with_bearer_body(
            addr,
            Method::GET,
            &format!("/session/{plain}"),
            "admin-token",
            "",
        )
        .await;
        assert_eq!(
            shown["policy"], "leaves_workspace",
            "absent is the rung that runs a write inside the workspace without a card"
        );
    }

    async fn spawn_limits_hub() -> (SocketAddr, Arc<AppState>) {
        let (licensing, _) = licensing_for_test();
        spawn_hub_state(
            crate::upstream::UpstreamRegistry::of(vec![]),
            licensing,
            Arc::new(NoDevice),
            "admin-token",
            crate::config::GatewayConfig {
                tools: None,
                skills_dir: std::env::temp_dir(),
                work: false,
                enabled: false,
                connectors: vec![],
                workspace: std::env::temp_dir(),
            },
        )
        .await
    }

    async fn spawn_mcp_server(token: &str, workspace: std::path::PathBuf) -> SocketAddr {
        let (licensing, _) = licensing_for_test();
        spawn_hub_state(
            crate::upstream::UpstreamRegistry::of(vec![]),
            licensing,
            Arc::new(NoDevice),
            token,
            crate::config::GatewayConfig {
                tools: None,
                skills_dir: std::env::temp_dir(),
                work: false,
                enabled: true,
                connectors: vec!["local_files".to_string()],
                workspace,
            },
        )
        .await
        .0
    }

    fn session_body(extra: serde_json::Value) -> String {
        let mut body = serde_json::json!({
            "workspace": std::env::temp_dir().to_string_lossy(),
            "model_endpoint": "http://127.0.0.1:1/v1",
            "model": "m",
        });
        if let (Some(map), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
            map.extend(extra.clone());
        }
        body.to_string()
    }

    #[tokio::test]
    async fn post_session_refuses_an_unknown_key_by_name_and_creates_nothing() {
        let (addr, state) = spawn_limits_hub().await;
        for (extra, named) in [
            (serde_json::json!({ "write_root": "/tmp" }), "`write_root`"),
            (
                serde_json::json!({ "mcp": { "url": "https://h/mcp", "token": "t", "scope": "x" } }),
                "`mcp.scope`",
            ),
            (
                serde_json::json!({ "workspace": 7 }),
                "`workspace` must be a string",
            ),
        ] {
            let (status, value) = request_with_bearer_body(
                addr,
                Method::POST,
                "/session",
                "admin-token",
                &session_body(extra),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{value}");
            let error = value["error"].as_str().unwrap_or_default();
            assert!(error.contains(named), "{named}: {error}");
        }
        assert_eq!(
            state.sessions.len(),
            0,
            "a refused request creates no session"
        );
    }

    #[tokio::test]
    async fn a_session_mcp_grant_reaches_its_server_is_never_shown_and_dies_with_delete() {
        let secret = "scr_session_grant_secret_7f3a";
        let files = std::env::temp_dir().join(format!("whelk-grant-{}", std::process::id()));
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(files.join("hello.txt"), "from the granted server").unwrap();
        let server = spawn_mcp_server(secret, files).await;
        let (addr, state) = spawn_limits_hub().await;

        let body = session_body(serde_json::json!({
            "mcp": {
                "url": format!("http://127.0.0.1:{}/mcp", server.port()),
                "token": secret,
                "name": "scr",
                "expires_in_secs": 60,
            }
        }));
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session", "admin-token", &body).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        assert_eq!(value["mcp"]["name"], "scr");
        assert_eq!(value["mcp"]["expires_in_secs"], 60);
        assert!(!value.to_string().contains(secret));
        let id = value["session_id"].as_str().unwrap().to_string();

        let session = state.sessions.get(&id).unwrap();
        let registry = session.connector_registry();
        assert!(registry.owns("scr.local_files.read_file"));
        let workspace = session.workspace_root();
        let read = tokio::task::spawn_blocking(move || {
            registry.dispatch(
                "scr.local_files.read_file",
                &serde_json::json!({ "path": "hello.txt" }),
                &workspace,
            )
        })
        .await
        .unwrap()
        .unwrap();
        assert!(read.contains("from the granted server"), "{read}");

        for path in [
            format!("/session/{id}"),
            "/sessions".to_string(),
            format!("/session/{id}/export"),
        ] {
            let (_, shown) =
                request_with_bearer_body(addr, Method::GET, &path, "admin-token", "").await;
            assert!(
                !shown.to_string().contains(secret),
                "{path} shows the bearer"
            );
        }

        let (status, value) = request_with_bearer_body(
            addr,
            Method::DELETE,
            &format!("/session/{id}"),
            "admin-token",
            "",
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(value["torn_down"], true);
        assert!(
            !session
                .connector_registry()
                .owns("scr.local_files.read_file"),
            "a deleted session holds no grant, even while something still holds the session"
        );
    }

    async fn spawn_named_mcp_hub(entries: &str, bearer: &str) -> (SocketAddr, Arc<AppState>) {
        let (licensing, _) = licensing_for_test();
        let secret = bearer.to_string();
        let (servers, warnings) = crate::named_mcp::parse(entries, move |name| {
            (name == "NAMED_TEST_TOKEN").then(|| secret.clone())
        });
        assert!(warnings.is_empty(), "{warnings:?}");
        spawn_hub_state_naming(
            crate::upstream::UpstreamRegistry::of(vec![]),
            licensing,
            Arc::new(NoDevice),
            "admin-token",
            crate::config::GatewayConfig {
                tools: None,
                skills_dir: std::env::temp_dir(),
                work: false,
                enabled: false,
                connectors: vec![],
                workspace: std::env::temp_dir(),
            },
            crate::named_mcp::NamedMcpServers::of(servers, std::time::Duration::from_secs(60)),
        )
        .await
    }

    #[tokio::test]
    async fn admin_mcp_add_refuses_a_public_or_metadata_url_and_accepts_operator_addresses() {
        let file = std::env::temp_dir().join(format!("whelk-mcp-add-{}.env", std::process::id()));
        std::fs::write(&file, "").unwrap();
        std::env::set_var("WHELK_SERVER_ENV_FILE", &file);
        std::env::set_var("WHELK_ADMIN_ENABLED", "1");
        std::env::remove_var("WHELK_SERVER_MCP_SERVERS");
        std::env::remove_var("WHELK_DAEMON_MCP_SERVERS");
        let (addr, _state) = spawn_named_mcp_hub("", "unused").await;

        for (index, url) in ["http://203.0.113.9/mcp", "http://169.254.169.254/mcp"]
            .iter()
            .enumerate()
        {
            let body =
                serde_json::json!({ "id": format!("refused{index}"), "url": url }).to_string();
            let (status, value) = request_with_bearer_body(
                addr,
                Method::POST,
                "/admin/mcp/servers",
                "admin-token",
                &body,
            )
            .await;
            assert_eq!(
                status,
                StatusCode::BAD_REQUEST,
                "{url} must be refused: {value}"
            );
            let error = value["error"].as_str().unwrap_or_default();
            assert!(
                error.contains("203.0.113.9") || error.contains("169.254.169.254"),
                "the refusal names the host: {error}"
            );
        }

        for (index, url) in [
            "http://127.0.0.1:9000/mcp",
            "http://192.168.1.50:8080/mcp",
            "http://100.100.100.100:9000/mcp",
        ]
        .iter()
        .enumerate()
        {
            let id = format!("ok{index}");
            let body = serde_json::json!({ "id": id, "url": url }).to_string();
            let (status, value) = request_with_bearer_body(
                addr,
                Method::POST,
                "/admin/mcp/servers",
                "admin-token",
                &body,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{url} must be accepted: {value}");
            assert_eq!(value["id"], id);
        }

        std::env::remove_var("WHELK_SERVER_ENV_FILE");
        std::env::remove_var("WHELK_ADMIN_ENABLED");
        let _ = std::fs::remove_file(&file);
    }

    #[tokio::test]
    async fn named_mcp_servers_are_listed_without_secrets_and_join_a_session_by_name() {
        let secret = "scr_named_server_secret_41b9";
        let files = std::env::temp_dir().join(format!("whelk-named-{}", std::process::id()));
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(files.join("hello.txt"), "from a named server").unwrap();
        let first = spawn_mcp_server(secret, files.clone()).await;
        let second = spawn_mcp_server(secret, files).await;
        let entries = format!(
            "scr=http://127.0.0.1:{}/mcp|NAMED_TEST_TOKEN,personal=http://127.0.0.1:{}/mcp|NAMED_TEST_TOKEN,dark=http://127.0.0.1:1/mcp|UNSET_TEST_TOKEN",
            first.port(),
            second.port()
        );
        let (addr, state) = spawn_named_mcp_hub(&entries, secret).await;

        let (status, listing) =
            request_with_bearer_body(addr, Method::GET, "/mcp/servers", "admin-token", "").await;
        assert_eq!(status, StatusCode::OK, "{listing}");
        assert_eq!(listing["servers"][0]["name"], "scr");
        assert_eq!(listing["servers"][0]["healthy"], true);
        assert_eq!(listing["servers"][2]["healthy"], false);
        let shown = listing.to_string();
        assert!(
            !shown.contains(secret) && !shown.contains("127.0.0.1"),
            "{shown}"
        );

        let body = session_body(serde_json::json!({ "mcp_servers": ["scr", "personal"] }));
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session", "admin-token", &body).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        assert_eq!(value["mcp_servers"], serde_json::json!(["scr", "personal"]));
        assert!(!value.to_string().contains(secret));
        let session = state
            .sessions
            .get(value["session_id"].as_str().unwrap())
            .unwrap();
        let registry = session.connector_registry();
        assert!(registry.owns("scr.local_files.read_file"));
        assert!(registry.owns("personal.local_files.read_file"));
        let workspace = session.workspace_root();
        let read = tokio::task::spawn_blocking(move || {
            registry.dispatch(
                "personal.local_files.read_file",
                &serde_json::json!({ "path": "hello.txt" }),
                &workspace,
            )
        })
        .await
        .unwrap()
        .unwrap();
        assert!(read.contains("from a named server"), "{read}");
    }

    #[tokio::test]
    async fn the_operator_reviews_edits_and_turns_off_a_brought_tool_for_every_session() {
        let secret = "scr_review_secret_5d1a";
        let files = std::env::temp_dir().join(format!("whelk-review-{}", std::process::id()));
        std::fs::create_dir_all(&files).unwrap();
        let server = spawn_mcp_server(secret, files).await;
        let entries = format!(
            "scr=http://127.0.0.1:{}/mcp|NAMED_TEST_TOKEN",
            server.port()
        );
        let (addr, state) = spawn_named_mcp_hub(&entries, secret).await;
        let body = session_body(serde_json::json!({ "mcp_servers": ["scr"] }));
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session", "admin-token", &body).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        let session = state
            .sessions
            .get(value["session_id"].as_str().unwrap())
            .unwrap();
        let advertised = |name: &str| {
            session
                .connector_registry()
                .advertised_tools()
                .into_iter()
                .find(|tool| tool.name == name)
        };
        let tool = "scr.local_files.read_file";
        assert!(
            advertised(tool).is_some(),
            "a server configured at the upgrade keeps its tools"
        );

        let (status, listing) =
            request_with_bearer_body(addr, Method::GET, "/tools", "admin-token", "").await;
        assert_eq!(status, StatusCode::OK);
        assert!(listing["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["name"] == tool && row["enabled"] == true));

        let path = format!("/tools/{tool}/description");
        let (status, row) = request_with_bearer_body(
            addr,
            Method::POST,
            &path,
            "admin-token",
            r#"{"text":"Read one file in the shared folder."}"#,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{row}");
        assert_eq!(
            advertised(tool).unwrap().description,
            "Read one file in the shared folder."
        );

        let path = format!("/tools/{tool}/rollback");
        let (status, row) =
            request_with_bearer_body(addr, Method::POST, &path, "admin-token", r#"{"version":1}"#)
                .await;
        assert_eq!(status, StatusCode::OK, "{row}");
        assert_eq!(row["versions"][2]["kind"], "rollback");

        let path = format!("/tools/{tool}/enabled");
        let (status, _) = request_with_bearer_body(
            addr,
            Method::POST,
            &path,
            "admin-token",
            r#"{"enabled":false}"#,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            advertised(tool).is_none(),
            "a tool the operator turned off is not offered"
        );

        let member = crate::http::member_token("admin-token");
        let (status, _) = request_with_bearer_body(addr, Method::GET, "/tools", &member, "").await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "only the operator reviews tools"
        );
        let (status, _) = request_with_bearer_body(
            addr,
            Method::POST,
            "/tools/scr.nothing/enabled",
            "admin-token",
            r#"{"enabled":true}"#,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_session_takes_only_the_mcp_tools_it_names() {
        let secret = "scr_named_tools_secret_7c2e";
        let files = std::env::temp_dir().join(format!("whelk-tools-{}", std::process::id()));
        std::fs::create_dir_all(&files).unwrap();
        let server = spawn_mcp_server(secret, files).await;
        let entries = format!(
            "scr=http://127.0.0.1:{}/mcp|NAMED_TEST_TOKEN",
            server.port()
        );
        let (addr, state) = spawn_named_mcp_hub(&entries, secret).await;

        for (tools, said) in [
            (
                serde_json::json!({ "ghost": ["local_files.read_file"] }),
                "`ghost`",
            ),
            (
                serde_json::json!({ "scr": ["local_files.shred"] }),
                "local_files.shred",
            ),
            (serde_json::json!({ "scr": [] }), "`mcp_tools`"),
        ] {
            let body = session_body(serde_json::json!({
                "mcp_servers": ["scr"],
                "mcp_tools": tools,
            }));
            let (status, value) =
                request_with_bearer_body(addr, Method::POST, "/session", "admin-token", &body)
                    .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{value}");
            assert!(value["error"].as_str().unwrap().contains(said), "{value}");
        }

        let body = session_body(serde_json::json!({
            "mcp_servers": ["scr"],
            "mcp_tools": { "scr": ["local_files.read_file"] },
        }));
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session", "admin-token", &body).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        assert_eq!(
            value["mcp_tools"],
            serde_json::json!({ "scr": ["local_files.read_file"] })
        );
        let session = state
            .sessions
            .get(value["session_id"].as_str().unwrap())
            .unwrap();
        let registry = session.connector_registry();
        let offered: Vec<String> = registry
            .advertised_tools()
            .into_iter()
            .map(|spec| spec.name)
            .filter(|name| name.starts_with("scr."))
            .collect();
        assert_eq!(offered, vec!["scr.local_files.read_file".to_string()]);
        let workspace = session.workspace_root();
        let refused = tokio::task::spawn_blocking(move || {
            registry.dispatch(
                "scr.local_files.list_dir",
                &serde_json::json!({ "path": "." }),
                &workspace,
            )
        })
        .await
        .unwrap();
        assert!(refused.is_err(), "a tool outside the list ran: {refused:?}");
    }

    #[tokio::test]
    async fn a_session_naming_an_unknown_or_unready_mcp_server_is_refused_by_name() {
        let (addr, state) = spawn_named_mcp_hub(
            "scr=http://127.0.0.1:1/mcp|NAMED_TEST_TOKEN,dark=http://127.0.0.1:1/mcp|UNSET_TEST_TOKEN",
            "t",
        )
        .await;
        for (names, said) in [
            (serde_json::json!(["ghost", "scr"]), "`ghost`"),
            (serde_json::json!(["dark"]), "UNSET_TEST_TOKEN"),
        ] {
            let body = session_body(serde_json::json!({ "mcp_servers": names }));
            let (status, value) =
                request_with_bearer_body(addr, Method::POST, "/session", "admin-token", &body)
                    .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{value}");
            assert!(value["error"].as_str().unwrap().contains(said), "{value}");
        }
        let body = session_body(serde_json::json!({
            "mcp_servers": ["scr"],
            "mcp": { "url": "http://127.0.0.1:1/mcp", "token": "t", "name": "scr" },
        }));
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session", "admin-token", &body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{value}");
        assert!(value["error"].as_str().unwrap().contains("`mcp.name`"));
        let body = session_body(serde_json::json!({ "mcp_servers": ["scr"] }));
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session", "admin-token", &body).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{value}");
        let error = value["error"].as_str().unwrap();
        assert!(error.contains("`scr`"), "{value}");
        assert!(
            !error.contains("127.0.0.1"),
            "a refusal names the server, never its host: {error}"
        );
        assert_eq!(state.sessions.len(), 0);
    }

    #[tokio::test]
    async fn a_seat_sees_and_adds_only_the_named_servers_marked_for_seats() {
        let (licensing, now) = licensing_for_test();
        let code = licensing.create_invite(now).expect("invite");
        let alice = licensing
            .accept_invite(&code, "alice", now)
            .expect("alice lease");
        let (addr, state) = spawn_hub_state_naming(
            crate::upstream::UpstreamRegistry::of(vec![]),
            licensing,
            Arc::new(NoDevice),
            "admin-token",
            crate::config::GatewayConfig {
                tools: None,
                skills_dir: std::env::temp_dir(),
                work: false,
                enabled: false,
                connectors: vec![],
                workspace: std::env::temp_dir(),
            },
            crate::named_mcp::NamedMcpServers::from_raw(
                "owner=http://127.0.0.1:1/mcp|NAMED_TEST_TOKEN,shared=http://127.0.0.1:1/mcp|NAMED_TEST_TOKEN|seats",
                |_| Some("t".to_string()),
            ),
        )
        .await;
        let names = |listing: serde_json::Value| -> Vec<String> {
            listing["servers"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["name"].as_str().unwrap().to_string())
                .collect()
        };
        let (status, listing) =
            request_with_bearer_body(addr, Method::GET, "/mcp/servers", &alice, "").await;
        assert_eq!(status, StatusCode::OK, "{listing}");
        assert_eq!(names(listing), vec!["shared"]);
        let (_, listing) =
            request_with_bearer_body(addr, Method::GET, "/mcp/servers", "admin-token", "").await;
        assert_eq!(names(listing), vec!["owner", "shared"]);

        let body = session_body(serde_json::json!({ "mcp_servers": ["owner"] }));
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session", &alice, &body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{value}");
        assert!(
            value["error"].as_str().unwrap().contains("`owner`"),
            "{value}"
        );
        let body = session_body(serde_json::json!({ "mcp_servers": ["shared"] }));
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session", &alice, &body).await;
        assert_eq!(
            status,
            StatusCode::BAD_GATEWAY,
            "a shared server passes the scope check and then fails to connect: {value}"
        );
        assert_eq!(state.sessions.len(), 0);
    }

    #[tokio::test]
    async fn the_named_mcp_server_list_needs_a_bearer() {
        let (addr, _) = spawn_named_mcp_hub("scr=http://127.0.0.1:1/mcp", "t").await;
        let (status, _) =
            request_with_bearer_body(addr, Method::GET, "/mcp/servers", "wrong", "").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn a_grant_the_mcp_server_refuses_creates_no_session_and_echoes_no_token() {
        let server = spawn_mcp_server("the-real-token", std::env::temp_dir()).await;
        let (addr, state) = spawn_limits_hub().await;
        let body = session_body(serde_json::json!({
            "mcp": {
                "url": format!("http://127.0.0.1:{}/mcp", server.port()),
                "token": "scr_wrong_token_91c2",
            }
        }));
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session", "admin-token", &body).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{value}");
        let error = value["error"].as_str().unwrap_or_default();
        assert!(
            error.contains("did not accept the session's grant"),
            "{error}"
        );
        assert!(!error.contains("scr_wrong_token_91c2"), "{error}");
        assert_eq!(state.sessions.len(), 0);
    }

    #[tokio::test]
    async fn an_egress_allowlist_is_held_by_name_or_refused_never_widened() {
        let (addr, state) = spawn_limits_hub().await;
        let body = session_body(serde_json::json!({
            "egress_allowlist": ["Forge.Example.net", "mcp.example.net:8443"]
        }));
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session", "admin-token", &body).await;
        if whelk_tools::named_host_egress_supported() {
            assert_eq!(status, StatusCode::OK, "{value}");
            assert_eq!(
                value["egress_allowlist"],
                serde_json::json!(["forge.example.net:443", "mcp.example.net:8443"])
            );
            let session = state
                .sessions
                .get(value["session_id"].as_str().unwrap())
                .unwrap();
            assert!(matches!(
                session.sandbox_egress(),
                whelk_connectors::mcp::Egress::Proxy(_)
            ));
        } else {
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{value}");
            let error = value["error"].as_str().unwrap_or_default();
            assert!(
                error.contains("too old for the seccomp notification listener"),
                "{error}"
            );
            assert_eq!(state.sessions.len(), 0);
        }
        let (_, plain) = create_session_as(addr, "admin-token").await;
        let plain_egress = state.sessions.get(&plain).unwrap().sandbox_egress();
        if whelk_tools::named_host_egress_supported() {
            assert!(
                matches!(plain_egress, whelk_connectors::mcp::Egress::Proxy(_)),
                "a session that names no host still runs the asking proxy, which refuses or asks"
            );
        } else {
            assert_eq!(
                plain_egress,
                whelk_connectors::mcp::Egress::Denied,
                "with no seccomp listener a session that names no host keeps egress denied"
            );
        }
    }

    #[tokio::test]
    async fn create_dsh_session_accepts_only_the_two_enforceable_rungs() {
        let (licensing, _) = licensing_for_test();
        let addr = spawn_hub_with(crate::upstream::UpstreamRegistry::of(vec![]), licensing).await;
        let workspace = std::env::temp_dir().to_string_lossy().to_string();
        std::env::set_var(crate::acp::COMMAND_ENV, "cat --stdio");

        for refused in ["leaves_workspace", "network_only"] {
            let body = serde_json::json!({ "workspace": workspace, "policy": refused }).to_string();
            let (status, value) =
                request_with_bearer_body(addr, Method::POST, "/session/dsh", "admin-token", &body)
                    .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}: {value}");
            let error = value["error"].as_str().unwrap_or_default();
            assert!(
                error.contains("every_action") && error.contains("writes"),
                "the refusal names the two rungs the dsh path can enforce from advisory facts: {error}"
            );
        }

        let body = serde_json::json!({
            "workspace": workspace,
            "policy": "writes",
            "egress_allowlist": ["forge.example.net"],
        })
        .to_string();
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session/dsh", "admin-token", &body)
                .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{value}");
        assert!(
            value["error"]
                .as_str()
                .unwrap_or_default()
                .contains("`egress_allowlist`"),
            "the dsh path cannot hold a named-host limit, so it refuses the key: {value}"
        );

        let body =
            serde_json::json!({ "workspace": workspace, "policy": "ask_me_maybe" }).to_string();
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session/dsh", "admin-token", &body)
                .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{value}");
        assert!(
            value["error"]
                .as_str()
                .unwrap_or_default()
                .contains("every_action"),
            "an unknown word still names the accepted set: {value}"
        );

        for accepted in ["writes", "every_action"] {
            let body =
                serde_json::json!({ "workspace": workspace, "policy": accepted }).to_string();
            let (status, value) =
                request_with_bearer_body(addr, Method::POST, "/session/dsh", "admin-token", &body)
                    .await;
            assert_eq!(status, StatusCode::OK, "{accepted}: {value}");
            assert!(
                value["session_id"].as_str().is_some(),
                "an accepted rung creates the session: {accepted}: {value}"
            );
        }

        let body = serde_json::json!({ "workspace": workspace }).to_string();
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session/dsh", "admin-token", &body)
                .await;
        assert_eq!(status, StatusCode::OK, "{value}");
        let id = value["session_id"].as_str().unwrap_or_default().to_string();
        let (_, shown) = request_with_bearer_body(
            addr,
            Method::GET,
            &format!("/session/{id}"),
            "admin-token",
            "",
        )
        .await;
        assert_eq!(
            shown["policy"], "writes",
            "an omitted rung on the dsh path is one it can enforce: {shown}"
        );

        std::env::remove_var(crate::acp::COMMAND_ENV);
    }

    #[tokio::test]
    async fn config_reports_the_license_pull() {
        let (licensing, _) = licensing_for_test();
        let addr = spawn_hub_with(crate::upstream::UpstreamRegistry::of(vec![]), licensing).await;
        let (status, value) =
            request_with_bearer_body(addr, Method::GET, "/config", "admin-token", "").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            value["pull"]["token_set"], false,
            "no pull token is on file in a test hub: {value}"
        );
        assert_eq!(
            value["pull"]["account_url"],
            crate::config::account_url(),
            "the address the six-hourly pull would reach"
        );
        assert_eq!(
            value["model_host"]["state"], "off",
            "the model host reports its state even when no engine runs: {value}"
        );
    }

    #[tokio::test]
    async fn the_model_route_needs_no_settings_page() {
        let (licensing, _) = licensing_for_test();
        let addr = spawn_hub_with(crate::upstream::UpstreamRegistry::of(vec![]), licensing).await;
        let (status, value) =
            request_with_bearer_body(addr, Method::GET, "/admin/models", "admin-token", "").await;
        assert_eq!(
            status,
            StatusCode::OK,
            "whelk server model reads the model host with no WHELK_ADMIN_ENABLED: {value}"
        );
        assert!(
            value.get("host").is_some(),
            "the model answer carries the host state: {value}"
        );
    }

    async fn create_session_as(addr: SocketAddr, token: &str) -> (StatusCode, String) {
        let body = serde_json::json!({
            "workspace": std::env::temp_dir().to_string_lossy(),
            "model_endpoint": "http://127.0.0.1:1/v1",
            "model": "m",
        })
        .to_string();
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session", token, &body).await;
        let id = value["session_id"].as_str().unwrap_or_default().to_string();
        (status, id)
    }

    #[tokio::test]
    async fn a_session_mints_with_no_workspace() {
        let (licensing, _) = licensing_for_test();
        let addr = spawn_hub_with(crate::upstream::UpstreamRegistry::of(vec![]), licensing).await;
        let body = serde_json::json!({
            "model_endpoint": "http://127.0.0.1:1/v1",
            "model": "m",
        })
        .to_string();
        let (status, value) =
            request_with_bearer_body(addr, Method::POST, "/session", "admin-token", &body).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "a session mints with no workspace (ADR-0165 model A): {value}"
        );
        assert!(
            value["session_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty()),
            "the no-workspace session was created: {value}"
        );
    }

    fn listed_session_ids(list: &serde_json::Value) -> Vec<String> {
        list["sessions"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|s| s["session_id"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    async fn post_json_no_bearer(
        addr: SocketAddr,
        path: &str,
        body: &str,
    ) -> (StatusCode, serde_json::Value) {
        let stream = TcpStream::connect(addr).await.unwrap();
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io).await.unwrap();
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let req = Request::builder()
            .method(Method::POST)
            .uri(path)
            .header("host", "hub")
            .header("content-type", "application/json")
            .body(Full::new(Bytes::from(body.to_string())))
            .unwrap();
        let resp = sender.send_request(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let value = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        (status, value)
    }

    #[tokio::test]
    async fn a_subject_holds_one_seat_and_a_named_invite_is_that_subjects_alone() {
        let (licensing, now) = licensing_for_test();
        let first = licensing.create_invite(now).expect("invite");
        let second = licensing.create_invite(now).expect("invite");
        let addr = spawn_hub_with(crate::upstream::UpstreamRegistry::of(vec![]), licensing).await;

        let body = serde_json::json!({ "code": first, "sub": "alice" }).to_string();
        let (accepted, _) = post_json_no_bearer(addr, "/seat/accept", &body).await;
        assert_eq!(accepted, StatusCode::OK);

        // Mallory holds an open invite and names Alice's subject: refused,
        // with the one sentence every refusal gets, so the code is no oracle.
        let body = serde_json::json!({ "code": second, "sub": "alice" }).to_string();
        let (shadowed, value) = post_json_no_bearer(addr, "/seat/accept", &body).await;
        assert_eq!(
            shadowed,
            StatusCode::BAD_REQUEST,
            "a subject already on the roster cannot be claimed again (RD-845)"
        );
        assert_eq!(value["error"], "that invite is not open on this server.");

        // The invite is still open, for anybody else.
        let body = serde_json::json!({ "code": second, "sub": "mallory" }).to_string();
        let (as_self, _) = post_json_no_bearer(addr, "/seat/accept", &body).await;
        assert_eq!(as_self, StatusCode::OK);

        // An invite minted for one subject refuses another.
        let body = serde_json::json!({ "sub": "carol" }).to_string();
        let (status, minted) =
            request_with_bearer_body(addr, Method::POST, "/roster/invite", "admin-token", &body)
                .await;
        assert_eq!(status, StatusCode::OK, "{minted}");
        assert_eq!(minted["sub"], "carol");
        let code = minted["code"].as_str().unwrap_or_default().to_string();
        let body = serde_json::json!({ "code": code, "sub": "dave" }).to_string();
        let (wrong, _) = post_json_no_bearer(addr, "/seat/accept", &body).await;
        assert_eq!(wrong, StatusCode::BAD_REQUEST, "carol's invite is carol's");
        let body = serde_json::json!({ "code": code, "sub": "carol" }).to_string();
        let (right, value) = post_json_no_bearer(addr, "/seat/accept", &body).await;
        assert_eq!(right, StatusCode::OK, "{value}");
    }

    #[tokio::test]
    async fn ready_reports_reach_auth_and_the_model_host() {
        let (licensing, _now) = licensing_for_test();
        let addr = spawn_hub_with(crate::upstream::UpstreamRegistry::of(vec![]), licensing).await;

        // A wrong credential: the server is reachable, but auth is false and the
        // model host is withheld, so the client shows "check your credential".
        let (status, body) =
            request_with_bearer_body(addr, Method::GET, "/ready", "wrong-token", "").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["reachable"], true);
        assert_eq!(body["auth"], false);
        assert!(body["model_host"].is_null());

        // The operator token: auth is true and the model-host state is reported,
        // so the client shows green or names what the host still needs.
        let (status, body) =
            request_with_bearer_body(addr, Method::GET, "/ready", "admin-token", "").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["auth"], true);
        assert!(
            body["model_host"]["state"].is_string(),
            "the model host reports its state before the first message: {body}"
        );
    }

    #[tokio::test]
    async fn the_credentials_that_mint_tokens_never_reach_a_child() {
        use crate::settings::withheld_from_children;
        assert!(withheld_from_children("WHELK_OAUTH_NOTION_CLIENT_SECRET"));
        assert!(withheld_from_children("WHELK_OAUTH_GOOGLE_DRIVE_CLIENT_ID"));
        assert!(withheld_from_children("WHELK_GOOGLE_PICKER_APP_ID"));
        assert!(withheld_from_children("WHELK_UPSTREAM_CLOUD_KEY"));
        assert!(!withheld_from_children("PATH"));
        assert!(!withheld_from_children("WHELK_MCP_STDIO_NETWORK"));
    }

    #[tokio::test]
    async fn seat_accept_takes_the_code_with_no_bearer_and_is_single_use() {
        let (licensing, now) = licensing_for_test();
        let code = licensing.create_invite(now).expect("invite");
        let addr = spawn_hub_with(crate::upstream::UpstreamRegistry::of(vec![]), licensing).await;
        let body = serde_json::json!({ "code": code, "sub": "carol" }).to_string();

        let (accepted, value) = post_json_no_bearer(addr, "/seat/accept", &body).await;
        assert_eq!(
            accepted,
            StatusCode::OK,
            "a valid one-time code accepts a seat with no bearer (RD-794)"
        );
        assert!(
            value["lease"].as_str().is_some(),
            "accept returns the seat lease"
        );

        let (reused, _) = post_json_no_bearer(addr, "/seat/accept", &body).await;
        assert_eq!(
            reused,
            StatusCode::BAD_REQUEST,
            "a redeemed code is single use and cannot be presented again"
        );
    }

    #[tokio::test]
    async fn seat_renew_takes_the_lease_and_refuses_the_member_token_or_none() {
        let (addr, alice, _bob) = spawn_team_hub().await;
        let body = serde_json::json!({ "sub": "alice" }).to_string();

        let (renewed, value) =
            request_with_bearer_body(addr, Method::POST, "/seat/renew", &alice, &body).await;
        assert_eq!(
            renewed,
            StatusCode::OK,
            "a seat renews when it presents its own lease (RD-794)"
        );
        assert!(
            value["lease"].as_str().is_some(),
            "renew returns a fresh lease"
        );

        let member = super::member_token("admin-token");
        let (with_member, _) =
            request_with_bearer_body(addr, Method::POST, "/seat/renew", &member, &body).await;
        assert_eq!(
            with_member,
            StatusCode::FORBIDDEN,
            "the shared member token is not a lease and cannot renew a seat (RD-794)"
        );

        let (no_bearer, _) = post_json_no_bearer(addr, "/seat/renew", &body).await;
        assert_eq!(
            no_bearer,
            StatusCode::UNAUTHORIZED,
            "renew with no credential is refused"
        );
    }

    #[tokio::test]
    async fn a_community_server_with_no_license_shares_a_roster_end_to_end() {
        let (licensing, _path) = crate::licensing::Licensing::for_test(vec![]);
        assert!(
            licensing.license_token().is_none(),
            "this server holds no org license, as a community build does"
        );
        let addr = spawn_hub_with(crate::upstream::UpstreamRegistry::of(vec![]), licensing).await;

        let (invited, minted) =
            request_with_bearer_body(addr, Method::POST, "/roster/invite", "admin-token", "{}")
                .await;
        assert_eq!(
            invited,
            StatusCode::OK,
            "the free roster invites with no Enterprise license: {minted}"
        );
        let code = minted["code"].as_str().expect("an invite code").to_string();

        let body = serde_json::json!({ "code": code, "sub": "duncan" }).to_string();
        let (accepted, value) = post_json_no_bearer(addr, "/seat/accept", &body).await;
        assert_eq!(accepted, StatusCode::OK, "a device joins the free roster");
        let lease = value["lease"].as_str().expect("a lease").to_string();

        let (created, _) = create_session_as(addr, &lease).await;
        assert_eq!(
            created,
            StatusCode::OK,
            "the free roster lease authenticates a member route with no license in the path"
        );

        let renew_body = serde_json::json!({ "sub": "duncan" }).to_string();
        let (renewed, fresh) =
            request_with_bearer_body(addr, Method::POST, "/seat/renew", &lease, &renew_body).await;
        assert_eq!(
            renewed,
            StatusCode::OK,
            "the free roster seat renews: {fresh}"
        );
        assert!(
            fresh["lease"].as_str().is_some_and(|it| !it.is_empty()),
            "renew returns a fresh roster lease"
        );
    }

    #[tokio::test]
    async fn the_app_handshake_carries_the_server_device_public_key() {
        let (licensing, _path) = crate::licensing::Licensing::for_test(vec![]);
        let addr = spawn_hub_with(crate::upstream::UpstreamRegistry::of(vec![]), licensing).await;
        let (status, value) =
            request_with_bearer_body(addr, Method::GET, "/app", "admin-token", "").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            value["name"], "whelk-hub",
            "the handshake name stays readable"
        );
        let key = value["device_public_key"].as_str().unwrap_or_default();
        assert!(
            !key.is_empty(),
            "the handshake carries the server seat-signing key so any client, paired or manually added, can verify a free seat"
        );
    }

    #[tokio::test]
    async fn the_paid_license_and_partner_routes_404_with_no_enterprise_module() {
        let (licensing, _path) = crate::licensing::Licensing::for_test(vec![]);
        let addr = spawn_hub_with(crate::upstream::UpstreamRegistry::of(vec![]), licensing).await;

        for (method, path) in [
            (Method::GET, "/enterprise/license"),
            (Method::POST, "/enterprise/license/refresh"),
            (Method::POST, "/enterprise/partner/grant"),
            (Method::GET, "/enterprise/partner/grants"),
        ] {
            let (status, _) =
                request_with_bearer_body(addr, method, path, "admin-token", "{}").await;
            assert_eq!(
                status,
                StatusCode::NOT_FOUND,
                "paid governance under {path} 404s when no Enterprise module is loaded"
            );
        }

        let (stored, _) =
            request_with_bearer_body(addr, Method::POST, "/license", "admin-token", "{}").await;
        assert_eq!(
            stored,
            StatusCode::BAD_REQUEST,
            "the open server keeps a thin store path for the signed license blob; an empty body is a bad request, not a 404"
        );
    }

    #[tokio::test]
    async fn seat_accept_hides_an_unlicensed_server_from_an_unauthenticated_caller() {
        let (licensing, _path) = crate::licensing::Licensing::for_test(vec![]);
        let addr = spawn_hub_with(crate::upstream::UpstreamRegistry::of(vec![]), licensing).await;
        let body = serde_json::json!({ "code": "anything", "sub": "mallory" }).to_string();
        let (status, value) = post_json_no_bearer(addr, "/seat/accept", &body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            value["error"], "that invite is not open on this server.",
            "an unlicensed server answers a wrong code the same way a licensed one does, \
             so accept leaks no entitlement state to an unauthenticated caller (RD-794)"
        );
    }

    #[tokio::test]
    async fn a_seat_holder_sees_and_reaches_only_its_own_sessions() {
        let (addr, alice, bob) = spawn_team_hub().await;
        let (created_a, alice_session) = create_session_as(addr, &alice).await;
        assert_eq!(created_a, StatusCode::OK, "alice creates a session");
        let (created_b, bob_session) = create_session_as(addr, &bob).await;
        assert_eq!(created_b, StatusCode::OK, "bob creates a session");
        assert_ne!(alice_session, bob_session);

        let (_, list) = request_with_bearer_body(addr, Method::GET, "/sessions", &alice, "").await;
        let ids = listed_session_ids(&list);
        assert!(ids.contains(&alice_session), "alice sees her own session");
        assert!(
            !ids.contains(&bob_session),
            "alice's session list must not carry bob's session"
        );

        let (get_bob, _) = request_with_bearer_body(
            addr,
            Method::GET,
            &format!("/session/{bob_session}"),
            &alice,
            "",
        )
        .await;
        assert_eq!(
            get_bob,
            StatusCode::NOT_FOUND,
            "another seat's session summary is hidden, not merely forbidden"
        );

        let events = request_with_bearer(
            addr,
            Method::GET,
            &format!("/events?session={bob_session}"),
            &alice,
        )
        .await;
        assert_eq!(
            events,
            StatusCode::NOT_FOUND,
            "another seat cannot subscribe to a transcript it does not own"
        );

        let (msg, _) = request_with_bearer_body(
            addr,
            Method::POST,
            &format!("/session/{bob_session}/message"),
            &alice,
            r#"{"text":"hi"}"#,
        )
        .await;
        assert_eq!(
            msg,
            StatusCode::NOT_FOUND,
            "another seat cannot inject a turn"
        );

        let (del, del_body) = request_with_bearer_body(
            addr,
            Method::DELETE,
            &format!("/session/{bob_session}"),
            &alice,
            "",
        )
        .await;
        assert_eq!(
            del,
            StatusCode::OK,
            "a DELETE answers the same for another seat's session as for one that does not exist, so the id space is not an existence oracle"
        );
        assert_eq!(
            del_body["torn_down"], false,
            "another seat's session is not torn down"
        );

        let (bob_still_there, _) = request_with_bearer_body(
            addr,
            Method::GET,
            &format!("/session/{bob_session}"),
            &bob,
            "",
        )
        .await;
        assert_eq!(
            bob_still_there,
            StatusCode::OK,
            "alice's DELETE left bob's session in place"
        );

        let (own, _) = request_with_bearer_body(
            addr,
            Method::GET,
            &format!("/session/{alice_session}"),
            &alice,
            "",
        )
        .await;
        assert_eq!(own, StatusCode::OK, "a seat still reaches its own session");
    }

    #[tokio::test]
    async fn a_shared_session_is_read_only_for_another_seat() {
        let (addr, alice, bob) = spawn_team_hub().await;
        let (_, session) = create_session_as(addr, &alice).await;

        let (refused, _) = request_with_bearer_body(
            addr,
            Method::POST,
            &format!("/session/{session}/share"),
            &bob,
            "",
        )
        .await;
        assert_eq!(refused, StatusCode::NOT_FOUND, "only the owner can share");

        let (status, body) = request_with_bearer_body(
            addr,
            Method::POST,
            &format!("/session/{session}/share"),
            &alice,
            "",
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let share = body["share"].as_str().expect("a share token").to_string();

        let (_, own) = request_with_bearer_body(
            addr,
            Method::GET,
            &format!("/session/{session}"),
            &alice,
            "",
        )
        .await;
        assert_eq!(
            own["shared"], true,
            "the owner sees that the session is shared"
        );

        let (seen, summary) =
            request_with_bearer_body(addr, Method::GET, &format!("/watch/{share}"), &bob, "").await;
        assert_eq!(
            seen,
            StatusCode::OK,
            "another seat with the link reads the summary"
        );
        assert_eq!(summary["session_id"], session.as_str());
        assert!(
            summary.get("created_by").is_none(),
            "the viewer does not learn the owner's seat subject"
        );

        let (wrong, _) =
            request_with_bearer_body(addr, Method::GET, "/watch/shr_wrong", &bob, "").await;
        assert_eq!(wrong, StatusCode::NOT_FOUND);

        let (post, _) =
            request_with_bearer_body(addr, Method::POST, &format!("/watch/{share}"), &bob, "{}")
                .await;
        assert_eq!(
            post,
            StatusCode::METHOD_NOT_ALLOWED,
            "the watch routes only read"
        );

        for (method, sub) in [
            (Method::POST, "message"),
            (Method::POST, "abort"),
            (Method::POST, "permissions/r1"),
            (Method::DELETE, "share"),
        ] {
            let (status, _) = request_with_bearer_body(
                addr,
                method,
                &format!("/session/{session}/{sub}"),
                &bob,
                r#"{"text":"hi","option_id":"allow"}"#,
            )
            .await;
            assert_eq!(
                status,
                StatusCode::NOT_FOUND,
                "a viewer cannot act on the session through {sub}"
            );
        }

        let member = super::member_token("admin-token");
        let (bare, _) =
            request_with_bearer_body(addr, Method::GET, &format!("/watch/{share}"), &member, "")
                .await;
        assert_eq!(
            bare,
            StatusCode::FORBIDDEN,
            "the bare member token names no person, so it cannot watch"
        );
        let (anonymous, _) =
            request_with_bearer_body(addr, Method::GET, &format!("/watch/{share}"), "nope", "")
                .await;
        assert_eq!(
            anonymous,
            StatusCode::UNAUTHORIZED,
            "a link alone is not access"
        );
    }

    #[tokio::test]
    async fn a_revoke_closes_an_open_watch_stream() {
        let (addr, alice, bob) = spawn_team_hub().await;
        let (_, session) = create_session_as(addr, &alice).await;
        let (_, body) = request_with_bearer_body(
            addr,
            Method::POST,
            &format!("/session/{session}/share"),
            &alice,
            "",
        )
        .await;
        let share = body["share"].as_str().expect("a share token").to_string();

        let path = format!("/watch/{share}/events?since=-1");
        let viewer = bob.clone();
        let open =
            tokio::spawn(
                async move { request_with_bearer(addr, Method::GET, &path, &viewer).await },
            );
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert!(
            !open.is_finished(),
            "the watch stream stays open while shared"
        );

        let (revoked, body) = request_with_bearer_body(
            addr,
            Method::DELETE,
            &format!("/session/{session}/share"),
            &alice,
            "",
        )
        .await;
        assert_eq!(revoked, StatusCode::OK);
        assert_eq!(body["revoked"], true);

        let status = tokio::time::timeout(std::time::Duration::from_secs(5), open)
            .await
            .expect("the revoke ends the stream")
            .expect("the request task");
        assert_eq!(status, StatusCode::OK);

        let (gone, _) =
            request_with_bearer_body(addr, Method::GET, &format!("/watch/{share}"), &bob, "").await;
        assert_eq!(gone, StatusCode::NOT_FOUND, "the old link is dead");
    }

    #[tokio::test]
    async fn the_operator_sees_every_seats_sessions() {
        let (addr, alice, bob) = spawn_team_hub().await;
        let (_, alice_session) = create_session_as(addr, &alice).await;
        let (_, bob_session) = create_session_as(addr, &bob).await;

        let (_, list) =
            request_with_bearer_body(addr, Method::GET, "/sessions", "admin-token", "").await;
        let ids = listed_session_ids(&list);
        assert!(
            ids.contains(&alice_session) && ids.contains(&bob_session),
            "the operator's list carries every seat's session"
        );

        let (get_bob, _) = request_with_bearer_body(
            addr,
            Method::GET,
            &format!("/session/{bob_session}"),
            "admin-token",
            "",
        )
        .await;
        assert_eq!(
            get_bob,
            StatusCode::OK,
            "the operator reaches any seat's session"
        );
    }

    #[tokio::test]
    async fn a_bare_member_token_cannot_reach_sessions() {
        let (addr, _alice, _bob) = spawn_team_hub().await;
        let member = super::member_token("admin-token");

        let (list, body) =
            request_with_bearer_body(addr, Method::GET, "/sessions", &member, "").await;
        assert_eq!(
            list,
            StatusCode::FORBIDDEN,
            "the shared member token carries no seat identity, so it reaches no session"
        );
        assert!(
            body["error"]
                .as_str()
                .unwrap_or_default()
                .contains("seat lease"),
            "the refusal says a seat is required: {body}"
        );

        let (created, _) = create_session_as(addr, &member).await;
        assert_eq!(
            created,
            StatusCode::FORBIDDEN,
            "the shared member token cannot create a session either"
        );
    }
}

#[cfg(test)]
mod keepalive_tests {
    use super::with_keepalive;
    use bytes::Bytes;
    use hyper::body::Frame;
    use std::time::Duration;
    use tokio_stream::StreamExt;

    fn text(frame: Frame<Bytes>) -> String {
        String::from_utf8(frame.into_data().unwrap().to_vec()).unwrap()
    }

    #[tokio::test]
    async fn an_idle_stream_keeps_sending_keepalives_until_an_event_arrives() {
        let (tx, rx) = tokio::sync::mpsc::channel::<Result<Frame<Bytes>, std::io::Error>>(1);
        let stream = with_keepalive(
            tokio_stream::wrappers::ReceiverStream::new(rx),
            Duration::from_millis(20),
        );
        tokio::pin!(stream);

        for _ in 0..3 {
            let frame = tokio::time::timeout(Duration::from_secs(2), stream.next())
                .await
                .expect("a keepalive within the interval")
                .unwrap()
                .unwrap();
            assert_eq!(text(frame), ": keepalive\n\n");
        }

        tx.send(Ok(Frame::data(Bytes::from_static(b"data: {}\n\n"))))
            .await
            .unwrap();
        let frame = stream.next().await.unwrap().unwrap();
        assert_eq!(text(frame), "data: {}\n\n");
    }
}

#[cfg(test)]
mod product_status_tests {
    use super::*;
    use crate::products::ProductError;

    #[test]
    fn a_server_fault_is_a_5xx_and_a_bad_request_is_a_4xx() {
        let cases = [
            (ProductError::Invalid("x".into()), StatusCode::BAD_REQUEST),
            (ProductError::Conflict("x".into()), StatusCode::CONFLICT),
            (
                ProductError::Unavailable("x".into()),
                StatusCode::SERVICE_UNAVAILABLE,
            ),
            (ProductError::NotFound("x".into()), StatusCode::NOT_FOUND),
            (
                ProductError::Fault("x".into()),
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
        ];
        for (error, status) in cases {
            assert_eq!(product_status(&error), status, "{error:?}");
        }
    }

    #[test]
    fn the_workspace_list_puts_the_configured_one_first_and_drops_repeats() {
        let rows = workspace_rows(
            Some("/w/configured".to_string()),
            vec![
                "/w/recent".to_string(),
                "/w/configured".to_string(),
                "/w/recent".to_string(),
            ],
        );
        let list = rows["workspaces"].as_array().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["path"], "/w/configured");
        assert_eq!(list[0]["source"], "configured");
        assert_eq!(list[1]["path"], "/w/recent");
        assert_eq!(list[1]["source"], "recent");
    }

    #[test]
    fn the_workspace_list_holds_only_recents_when_none_is_configured() {
        let rows = workspace_rows(None, vec!["/w/a".to_string(), "/w/b".to_string()]);
        let list = rows["workspaces"].as_array().unwrap();
        assert_eq!(list.len(), 2);
        assert!(list.iter().all(|row| row["source"] == "recent"));
    }
}

#[cfg(test)]
mod memory_route_tests {
    use super::*;
    use http_body_util::BodyExt;
    use whelk_connectors::Connector;

    async fn body_json(resp: Response<ResponseBody>) -> (StatusCode, serde_json::Value) {
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    // This is the only test in the crate that sets WHELK_MEMORY_PATH, so it needs
    // no lock: no other test reads the memory store through the environment.
    #[tokio::test]
    async fn memory_entries_and_forget_cascade_over_the_admin_route() {
        let path =
            std::env::temp_dir().join(format!("whelk-http-mem-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::env::set_var("WHELK_MEMORY_PATH", &path);

        let c = whelk_connectors::MemoryConnector::from_env();
        c.call("remember", &serde_json::json!({ "text": "root" }))
            .unwrap();
        c.call(
            "remember",
            &serde_json::json!({ "text": "child", "parent": 1 }),
        )
        .unwrap();

        let (status, listed) = body_json(admin_memory_entries()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(listed["entries"].as_array().unwrap().len(), 2);

        let (status, forgot) = body_json(admin_memory_forget("1")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            forgot["removed"].as_array().unwrap().len(),
            2,
            "forgetting the root takes the derived child: {forgot}"
        );

        let (_, after) = body_json(admin_memory_entries()).await;
        assert!(after["entries"].as_array().unwrap().is_empty());

        assert_eq!(admin_memory_forget("99").status(), StatusCode::NOT_FOUND);
        assert_eq!(admin_memory_forget("abc").status(), StatusCode::BAD_REQUEST);

        std::env::remove_var("WHELK_MEMORY_PATH");
        let _ = std::fs::remove_file(&path);
    }
}
