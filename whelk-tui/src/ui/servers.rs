use super::*;

pub(crate) struct Probed {
    pub(crate) kind: String,
    pub(crate) dialect: String,
    pub(crate) models: Vec<String>,
}

pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into()
}

pub(crate) fn models_from(body: &serde_json::Value) -> Vec<String> {
    body.get("data")
        .and_then(|data| data.as_array())
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row.get("id")?.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn probe(base_url: &str, api_key: &str) -> Result<Probed, String> {
    let token = (!api_key.is_empty()).then_some(api_key);
    if whelk_server_client::is_whelk_server(base_url, token) {
        // The whelk/<task> routes are kept: on a Whelk Server a route is a
        // model to pick, and the server does the routing (RD-895).
        let models = whelk_server_client::served_routes_probe(base_url, token)
            .map(|served| served.into_iter().map(|model| model.id).collect())
            .map_err(|end| whelk_server_client::sentence_for_end(&end))?;
        return Ok(Probed {
            kind: whelk_record::store::KIND_WHELK_HUB.to_string(),
            dialect: "generic".to_string(),
            models,
        });
    }
    let endpoint = format!("{}/models", whelk_core::address::chat_base(base_url));
    let mut request = agent().get(&endpoint);
    if !api_key.is_empty() {
        request = request.header("Authorization", &format!("Bearer {api_key}"));
    }
    match request.call() {
        Ok(mut response) => {
            let body = response.body_mut().read_json::<serde_json::Value>().ok();
            let Some(body) = body.filter(|it| it.get("data").is_some_and(|d| d.is_array())) else {
                return Err(format!(
                    "{endpoint} answered, and not with a model list. It is reachable and it is not an OpenAI-compatible endpoint: a web page or a proxy's front door answers 200 too. Check the address."
                ));
            };
            let models = models_from(&body);
            Ok(Probed {
                kind: whelk_record::store::KIND_OPENAI_COMPAT.to_string(),
                dialect: dialect_of(base_url, api_key),
                models,
            })
        }
        Err(ureq::Error::StatusCode(401) | ureq::Error::StatusCode(403)) => Err(format!(
            "{endpoint} refused the key. Check the API key, or leave it empty if the server wants none."
        )),
        Err(ureq::Error::StatusCode(404)) => Err(format!(
            "{endpoint} answered 404. The address is reachable but it is not an OpenAI-compatible endpoint."
        )),
        Err(error) => Err(format!(
            "{endpoint} could not be reached: {error}. Check the server is running and the address is right."
        )),
    }
}

pub(crate) fn identity_url(base_url: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base_url.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

pub(crate) fn dialect_of(base_url: &str, api_key: &str) -> String {
    let Some(port) = base_url
        .rsplit(':')
        .next()
        .and_then(|it| it.parse::<u16>().ok())
    else {
        return "generic".to_string();
    };
    let probes = whelk_core::discovery::port_probes();
    let Some(entry) = probes.into_iter().find(|probe| probe.port == port) else {
        return "generic".to_string();
    };
    let answered: Vec<_> = entry
        .claimants
        .iter()
        .copied()
        .filter(|claimant| {
            let Some(path) = claimant.identity_path() else {
                return false;
            };
            let mut request = agent().get(&identity_url(base_url, path));
            if !api_key.is_empty() {
                request = request.header("Authorization", &format!("Bearer {api_key}"));
            }
            request.call().is_ok()
        })
        .collect();
    whelk_core::discovery::resolve(&entry.claimants, &answered)
        .map(|dialect| dialect.wire().to_string())
        .unwrap_or_else(|| "generic".to_string())
}

/// One focused-or-not form field: the accent mark, a padded label, the
/// value, a caret when editable and focused, and a hint trailing in the
/// secondary ink. Every form on the screen draws its fields through this.
pub(crate) fn field_row(
    ledger: &Ledger,
    label: String,
    shown: String,
    focused: bool,
    caret: bool,
    trailing: String,
) -> Line<'static> {
    Line::from(vec![
        Span::styled(
            if focused { "\u{258c} " } else { "  " },
            Style::default().fg(ledger.accent),
        ),
        Span::styled(label, Style::default().fg(ledger.secondary)),
        Span::styled(shown, Style::default().fg(ledger.foreground)),
        Span::styled(
            if caret { "\u{2588}" } else { "" },
            Style::default().fg(ledger.accent),
        ),
        Span::styled(trailing, Style::default().fg(ledger.secondary)),
    ])
}

pub(crate) const ANTHROPIC_BASE: &str = "https://api.anthropic.com";

pub(crate) fn add_server_intro(first_run: bool) -> &'static str {
    if first_run {
        "  Whelk Server is the recommended path: one address answers for every model, agent and connector you run. Type its address here, or paste a pairing code below, and Whelk finds it. Other ways to answer: type a local runtime address like localhost:1234 (LM Studio, Ollama, llama.cpp, vLLM), or paste an Anthropic key below for a badged cloud answer. No server is required."
    } else {
        "  Add a server this device can reach."
    }
}

pub(crate) fn lan_local_ipv4() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:80").ok()?;
    match socket.local_addr().ok()? {
        std::net::SocketAddr::V4(addr)
            if !addr.ip().is_loopback() && !addr.ip().is_unspecified() =>
        {
            Some(addr.ip().to_string())
        }
        _ => None,
    }
}

pub(crate) fn whelk_server_at(host: &str) -> Option<Discovered> {
    let port = whelk_core::discovery::WHELK_SERVER_PORT;
    let hub = format!("http://{host}:{port}");
    let lan: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(std::time::Duration::from_millis(700)))
        .timeout_global(Some(std::time::Duration::from_millis(700)))
        .http_status_as_error(false)
        .build()
        .into();
    let body = lan
        .get(&format!(
            "{hub}/{}",
            whelk_core::discovery::WHELK_SERVER_IDENTITY_PATH
        ))
        .call()
        .ok()?
        .body_mut()
        .read_to_string()
        .ok()?;
    whelk_core::discovery::is_whelk_server_answer(body).then(|| Discovered {
        name: format!("Whelk Server ({host}:{port})"),
        base_url: hub,
    })
}

pub(crate) fn sweep_lan() -> Vec<Discovered> {
    let Some(local) = lan_local_ipv4() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for batch in whelk_core::discovery::subnet_hosts(local).chunks(32) {
        let handles: Vec<_> = batch
            .iter()
            .map(|host| {
                let host = host.clone();
                std::thread::spawn(move || whelk_server_at(&host))
            })
            .collect();
        for handle in handles {
            if let Ok(Some(server)) = handle.join() {
                found.push(server);
            }
        }
    }
    found
}

pub(crate) fn draw_add_server(frame: &mut Frame, area: Rect, app: &App, form: &AddServer) {
    let ledger = app.ledger;
    let mut lines = Vec::new();

    lines.push(Line::styled(
        if form.existing.is_some() {
            "  Edit this server. Enter tests the address again and saves what is here; a blank \
             key keeps the one on file."
        } else if form.asking_workspace.is_some() {
            "  That address is a Whelk Server. Which directory may the agent read and write? An \
             absolute path on the server. Leave it blank for chat only."
        } else {
            add_server_intro(form.first_run)
        },
        Style::default().fg(ledger.foreground),
    ));
    lines.push(Line::from(""));

    let editing = form.existing.is_some();
    let mut rows = vec![
        ("ADDRESS", form.address.as_str(), "127.0.0.1:41235"),
        ("NAME", form.name.as_str(), "optional"),
        (
            "API KEY",
            form.api_key.as_str(),
            if editing && form.existing.as_ref().is_some_and(|it| it.has_api_key) {
                "on file; type one to replace it"
            } else {
                "optional"
            },
        ),
    ];
    if form.asking_workspace.is_some() || editing {
        rows.push(("WORKSPACE", form.workspace.as_str(), "/home/you/project"));
    }
    if form.offers_cloud_key() {
        rows.push((
            "CLOUD KEY",
            form.cloud_key.as_str(),
            "paste an Anthropic key for a cloud answer",
        ));
    }
    if editing {
        rows.push(("MODEL", form.model.as_str(), "the server's first model"));
    }
    if form.has_code_field() {
        rows.push((
            "CODE",
            form.code.as_str(),
            "paste a pairing code or whelk:// link",
        ));
    }
    for (index, (label, value, hint)) in rows.iter().enumerate() {
        let focused = index == form.field;
        let shown = if (*label == "API KEY" || *label == "CLOUD KEY") && !value.is_empty() {
            "\u{2022}".repeat(value.chars().count())
        } else {
            (*value).to_string()
        };
        let trailing = if value.is_empty() && !focused {
            format!("  {hint}")
        } else {
            String::new()
        };
        lines.push(field_row(
            &ledger,
            format!("{label:<9}"),
            shown,
            focused,
            focused,
            trailing,
        ));
    }

    if form.offers_cloud_key() {
        lines.push(Line::from(""));
        let cloud_off = whelk_server_client::managed_policy::cloud_notice(&app.team_policy());
        lines.push(Line::styled(
            format!(
                "  {}",
                cloud_off.unwrap_or_else(|| "Whelk sends your prompts to Anthropic when you use \
                     this key. No Whelk service is in the path. You can switch to a local model \
                     or your own server at any time."
                    .to_string())
            ),
            Style::default().fg(ledger.secondary),
        ));
    }

    if !form.discovered.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            "  Found on your network:",
            Style::default().fg(ledger.secondary),
        ));
        for server in &form.discovered {
            lines.push(Line::styled(
                format!("    {}", server.name),
                Style::default().fg(ledger.foreground),
            ));
        }
    }

    lines.push(Line::from(""));
    if form.probe.is_some() {
        lines.push(Line::styled(
            "  Testing the address...",
            Style::default().fg(ledger.secondary),
        ));
        lines.push(Line::from(""));
    }
    if form.pairing.is_some() {
        lines.push(Line::styled(
            "  Reading the code and looking for each server...",
            Style::default().fg(ledger.secondary),
        ));
        lines.push(Line::from(""));
    }
    if let Some(problem) = &form.problem {
        lines.push(Line::styled(
            format!("  {problem}"),
            Style::default().fg(ledger.failure),
        ));
        lines.push(Line::from(""));
    }
    lines.push(Line::styled(
        if form.asking_workspace.is_some() {
            "  Enter saves the server with this workspace, Esc leaves."
        } else if form.has_code_field() {
            "  Tab moves, Enter tests the address or reads a pasted code, Esc leaves."
        } else {
            "  Tab moves, Enter tests the address and saves, Esc leaves."
        },
        Style::default().fg(ledger.secondary),
    ));
    lines.push(Line::styled(
        "  Nothing is sent anywhere but the address you type.",
        Style::default().fg(ledger.secondary),
    ));

    let block = hairline(
        ledger,
        if editing {
            " Edit a server "
        } else {
            " Add a server "
        },
    );
    let inside = block.inner(area);
    frame.render_widget(block, area);
    let rest = if form.first_run && !editing && form.asking_workspace.is_none() {
        crate::tuck::draw_above(frame, inside, &ledger, lines.len() as u16)
    } else {
        inside
    };
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), rest);
}

pub(crate) fn server_kind_word(kind: &str) -> &'static str {
    use whelk_record::store::{
        KIND_ACP_DSH, KIND_ANTHROPIC, KIND_ON_DEVICE, KIND_OPENAI_COMPAT, KIND_OPENCODE, KIND_PI,
        KIND_WHELK_HUB,
    };
    match kind {
        KIND_WHELK_HUB => "Whelk Server",
        KIND_ANTHROPIC => "Anthropic, cloud",
        KIND_ON_DEVICE => "on-device model",
        KIND_OPENCODE => "opencode",
        KIND_PI => "pi over SSH",
        KIND_ACP_DSH => "DeepSeek Harness",
        KIND_OPENAI_COMPAT => "model server",
        _ => "model server",
    }
}

pub(crate) fn server_order_rank(kind: &str) -> u8 {
    use whelk_record::store::{
        KIND_ACP_DSH, KIND_ANTHROPIC, KIND_ON_DEVICE, KIND_OPENAI_COMPAT, KIND_OPENCODE, KIND_PI,
        KIND_WHELK_HUB,
    };
    match kind {
        KIND_WHELK_HUB => 0,
        KIND_ANTHROPIC | KIND_OPENAI_COMPAT | KIND_ON_DEVICE => 1,
        KIND_OPENCODE | KIND_PI => 2,
        KIND_ACP_DSH => 3,
        _ => 4,
    }
}

pub(crate) fn order_servers(
    mut rows: Vec<whelk_record::store::Server>,
) -> Vec<whelk_record::store::Server> {
    rows.sort_by_key(|server| server_order_rank(&server.kind));
    rows
}

pub(crate) struct ServersSections {
    pub(crate) personal: Vec<whelk_record::store::Server>,
    pub(crate) shared_by_team: Vec<(String, Vec<whelk_record::store::Server>)>,
    pub(crate) can_add: bool,
}

pub(crate) fn servers_sections(
    servers: Vec<whelk_record::store::Server>,
    locked: bool,
) -> ServersSections {
    let mut personal: Vec<whelk_record::store::Server> = servers
        .iter()
        .filter(|server| server.shared_from.is_none())
        .cloned()
        .collect();
    personal.sort_by_key(|server| server_order_rank(&server.kind));

    let mut by_team: std::collections::BTreeMap<String, Vec<whelk_record::store::Server>> =
        std::collections::BTreeMap::new();
    for server in servers {
        if let Some(team) = server.shared_from.clone() {
            by_team.entry(team).or_default().push(server);
        }
    }
    let shared_by_team = by_team
        .into_iter()
        .map(|(team, mut rows)| {
            rows.sort_by_key(|server| server_order_rank(&server.kind));
            (team, rows)
        })
        .collect();

    ServersSections {
        personal,
        shared_by_team,
        can_add: !locked,
    }
}

pub(crate) fn locked_note(set_by: Option<&str>, managed_by: Option<&str>) -> String {
    match managed_by {
        Some(org) => whelk_server_client::managed_policy::servers_locked(org),
        None => roster_locked_note(set_by),
    }
}

pub(crate) fn roster_locked_note(set_by: Option<&str>) -> String {
    match set_by.map(str::trim).filter(|who| !who.is_empty()) {
        Some(who) => format!(
            "{who} shared these servers and asked that they stay fixed, so they can't be \
             changed here. This is a shared setting rather than a lock: it keeps everyone \
             pointed at the same machines."
        ),
        None => "These servers were set by a shared pairing code, so they can't be changed \
                 here. This is a shared setting rather than a lock: it keeps everyone pointed \
                 at the same machines."
            .to_string(),
    }
}

pub(crate) fn server_line(
    ledger: Ledger,
    row: &whelk_record::store::Server,
    selected: bool,
) -> Line<'static> {
    let mut meta = format!("  {}  {}", server_kind_word(&row.kind), row.base_url);
    if let Some(model) = &row.default_model {
        meta.push_str(&format!("  {model}"));
    }
    if let Some(workspace) = &row.workspace {
        meta.push_str(&format!("  in {workspace}"));
    }
    if row.has_api_key {
        meta.push_str("  key on file");
    }
    if whelk_core::server_kind::is_chat_backend(&row.kind)
        && row.kind != whelk_record::store::KIND_ON_DEVICE
        && row.cached_models().is_empty()
    {
        meta.push_str("  no model yet");
    }
    Line::from(vec![
        Span::styled(
            if selected { "\u{258c} " } else { "  " },
            Style::default().fg(ledger.accent),
        ),
        Span::styled(
            row.name.clone(),
            Style::default()
                .fg(ledger.foreground)
                .add_modifier(if selected {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
        ),
        Span::styled(meta, Style::default().fg(ledger.secondary)),
    ])
}

pub(crate) fn draw_servers(frame: &mut Frame, area: Rect, app: &App, panel: &ServersPanel) {
    let ledger = app.ledger;
    let sections = servers_sections(panel.rows.clone(), panel.locked);
    let hint = if sections.can_add {
        "  Enter edits the one picked, a adds one, r asks it again what it serves, d twice \
         removes it."
            .to_string()
    } else {
        format!(
            "  {}",
            locked_note(panel.locked_by.as_deref(), panel.managed_by.as_deref())
        )
    };
    let mut lines = vec![
        Line::styled(
            "  Every endpoint this device talks to, in one list, each tagged by kind. A Whelk \
             Server is one address you run: it answers chat and runs Work in its workspace. A \
             runtime you run or a cloud provider is a direct path, with no server between. \
             Adding a server does not move your chats; turn on sync to carry history between \
             your devices, encrypted so the server cannot read it.",
            Style::default().fg(ledger.foreground),
        ),
        Line::from(""),
        Line::styled(hint, Style::default().fg(ledger.secondary)),
        Line::from(""),
    ];
    if let Some(cloud_off) = whelk_server_client::managed_policy::cloud_notice(&app.team_policy()) {
        lines.push(Line::styled(
            format!("  {cloud_off}"),
            Style::default().fg(ledger.secondary),
        ));
        lines.push(Line::from(""));
    }

    if sections.can_add {
        for (index, row) in panel.rows.iter().enumerate() {
            lines.push(server_line(ledger, row, index == panel.selected));
        }
    } else {
        for row in &sections.personal {
            lines.push(server_line(ledger, row, false));
        }
        for (team, rows) in &sections.shared_by_team {
            lines.push(Line::from(""));
            lines.push(Line::styled(
                format!("  Shared by {team}"),
                Style::default().fg(ledger.foreground),
            ));
            for row in rows {
                lines.push(server_line(ledger, row, false));
            }
        }
    }

    for row in &panel.rows {
        if let Some(warning) = whelk_server_client::exposure::warning_for(&row.base_url) {
            lines.push(Line::from(""));
            lines.push(Line::styled(
                format!("  {}: {warning}", row.name),
                Style::default().fg(ledger.failure),
            ));
        }
    }
    if panel.rows.is_empty() && sections.can_add {
        lines.push(Line::styled(
            "  No servers yet. a adds one.",
            Style::default().fg(ledger.secondary),
        ));
    }

    if let Some((notice, failed)) = &panel.notice {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            format!("  {notice}"),
            Style::default().fg(if *failed {
                ledger.failure
            } else {
                ledger.secondary
            }),
        ));
    }

    let offset = if sections.can_add {
        list_scroll_offset(4, 1, panel.selected, area.height)
    } else {
        0
    };
    frame.render_widget(
        Paragraph::new(lines)
            .scroll((offset, 0))
            .wrap(Wrap { trim: true })
            .block(hairline(ledger, " Servers ")),
        area,
    );
}
