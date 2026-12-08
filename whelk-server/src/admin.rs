use std::collections::BTreeMap;

use crate::settings;

pub fn enabled() -> bool {
    crate::config::env_flag("WHELK_ADMIN_ENABLED")
}

pub fn qr_svg(data: &str) -> Option<String> {
    use qrcode::render::svg;
    let code = qrcode::QrCode::new(data).ok()?;
    Some(
        code.render::<svg::Color>()
            .min_dimensions(220, 220)
            .quiet_zone(true)
            .build(),
    )
}

struct SettingRow {
    secret: bool,
}

pub fn state(bind: &std::net::SocketAddr) -> serde_json::Value {
    let file = settings::env_file();
    let stored = file
        .as_ref()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|text| settings::read(&text))
        .unwrap_or_default();

    let upstream_rows: Vec<(String, &'static str, bool)> = stored
        .get("WHELK_UPSTREAMS")
        .map(|names| {
            names
                .split(',')
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
        .into_iter()
        .flat_map(|name| {
            let key = settings::upstream_key(name);
            ["_URL", "_EXPOSURE"].into_iter().map(move |suffix| {
                let full = format!("WHELK_UPSTREAM_{key}{suffix}");
                let about = settings::upstream_setting(&full).unwrap_or("");
                (full, about, false)
            })
        })
        .collect();
    let rows = settings::EDITABLE
        .iter()
        .map(|s| (s.name.to_string(), s.about, s.secret))
        .chain(upstream_rows);
    let settings: Vec<serde_json::Value> = rows
        .map(|(name, about, secret)| {
            let value = stored.get(&name);
            let setting = SettingRow { secret };
            serde_json::json!({
                "name": name,
                "about": about,
                "secret": setting.secret,
                "set": value.is_some_and(|it| !it.trim().is_empty()),
                "value": if setting.secret { None } else { value.cloned() },
                "stack": crate::stack::owner_of(&name).map(|(file, key, _)| format!("{key} in {file}")),
            })
        })
        .collect();

    serde_json::json!({
        "file": file.as_ref().map(|it| it.display().to_string()),
        "settings": settings,
        "restart_required": true,
        "restart": {
            "macos": "launchctl kickstart -k gui/$(id -u)/com.whelk.server",
            "linux": "systemctl --user restart whelk-server",
        },
        "exposure": exposure(bind),
    })
}

pub fn exposure(bind: &std::net::SocketAddr) -> &'static str {
    if bind.ip().is_loopback() {
        "loopback"
    } else if is_private(bind) {
        "local"
    } else {
        "exposed"
    }
}

fn is_private(bind: &std::net::SocketAddr) -> bool {
    match bind.ip() {
        std::net::IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_link_local()
                || (v4.octets()[0] == 100 && (64..=127).contains(&v4.octets()[1]))
        }
        std::net::IpAddr::V6(v6) => v6.is_unique_local() || v6.is_unicast_link_local(),
    }
}

pub fn changes_from(body: &serde_json::Value) -> Result<BTreeMap<String, String>, String> {
    let object = body.as_object().ok_or_else(|| {
        "the body has to be a JSON object of setting names to values.".to_string()
    })?;
    let mut out = BTreeMap::new();
    for (name, value) in object {
        let text = match value {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Null => String::new(),
            other => other.to_string(),
        };
        out.insert(name.clone(), text);
    }
    if out.is_empty() {
        return Err("no setting was named, so nothing was written.".to_string());
    }
    Ok(out)
}

pub fn page() -> String {
    format!("{}{}{}", PAGE_HEAD, include_str!("admin.css"), PAGE_BODY)
}

const PAGE_HEAD: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Whelk Server</title><style>"#;

const PAGE_BODY: &str = r#"</style></head><body>
<main>
<h1>Whelk Server</h1>
<p id="where" class="muted"></p>
<p id="exposure" class="notice" hidden></p>

<section id="gate">
  <h2>Token</h2>
  <p class="muted">The bearer token that this server started with. This page holds it only while it is open, and the browser never stores it.</p>
  <label for="token">Token</label>
  <input id="token" type="password" autocomplete="off" spellcheck="false">
  <button id="unlock" type="button">Read the settings</button>
  <p id="gate-error" class="error" hidden></p>
</section>

<section id="editor" hidden>
  <h2>Settings</h2>
  <p class="notice">Nothing here takes effect until this server restarts. The command is at the bottom of the page.</p>
  <form id="form"></form>
  <button id="save" type="button">Write the file</button>
  <p id="save-note" class="muted" hidden></p>
  <p id="save-error" class="error" hidden></p>

  <h2>Restart</h2>
  <pre><code id="restart-macos"></code></pre>
  <pre><code id="restart-linux"></code></pre>
</section>

<section id="models" hidden>
  <h2>Model host</h2>
  <p class="muted">The model this server pulls and checks. The llama-server that this server carries serves a GGUF model, and an engine that you set wins. The model is one upstream beside the ones in WHELK_UPSTREAMS. Set WHELK_MODEL_HOST_MODEL above to owner/name, or to certified, then restart.</p>
  <p id="host-state"></p>
  <h3>Health</h3>
  <p id="health-line"></p>
  <p id="health-model"></p>
  <p id="health-disk"></p>
  <p id="update-line"></p>
  <p id="update-note" class="muted" hidden></p>
  <p id="update-timer" class="muted"></p>
  <h3>Certified for this machine</h3>
  <p id="certified-pick"></p>
  <h3>Catalog</h3>
  <p class="muted">One model for each tier, and only for a tier that a coding eval run measured.</p>
  <ul id="catalog-list"></ul>
  <h3>Pulled</h3>
  <p id="pulled-empty" class="muted" hidden>No model is pulled yet.</p>
  <ul id="pulled-list"></ul>
  <h3>Pulls in progress</h3>
  <ul id="pull-list"></ul>
  <h3>Pull a model</h3>
  <p class="muted">Name a model as owner/name. Add a quant, such as Q4_K_M, to pull one file set. This server checks the SHA-256 of each file.</p>
  <div class="row">
    <label for="pull-repo">Model</label>
    <input id="pull-repo" type="text" autocomplete="off" spellcheck="false" placeholder="owner/name">
    <label for="pull-quant">Quant</label>
    <input id="pull-quant" type="text" autocomplete="off" spellcheck="false" placeholder="optional">
  </div>
  <button id="pull-start" type="button">Pull</button>
  <h3>Served by upstream</h3>
  <ul id="served-list"></ul>
  <h3>Disk budget</h3>
  <p class="muted">The most disk the model store may use, in gigabytes. A pull that goes over it is refused. Leave it empty for no budget.</p>
  <div class="row">
    <label for="budget-gb">Budget in GB</label>
    <input id="budget-gb" type="text" inputmode="decimal" autocomplete="off" placeholder="empty for none">
  </div>
  <button id="budget-set" type="button">Set the budget</button>
  <button id="models-refresh" type="button">Refresh</button>
  <p id="models-note" class="muted" hidden></p>
  <p id="models-error" class="error" hidden></p>
</section>

<section id="pairing" hidden>
  <h2>Pair a device (your own first device)</h2>
  <p class="muted">Scan this code with the Whelk app to connect your own phone, tablet or computer to this server. The code carries the server address, the token and the workspace. Keep the code private. To add a second device once one is paired, use Invite a device below.</p>
  <p id="pairing-warn" class="error" hidden></p>
  <p id="pairing-url" class="muted"></p>
  <div id="pairing-qr"></div>
  <button id="pairing-refresh" type="button">Refresh</button>
  <p id="pairing-error" class="error" hidden></p>
</section>

<section id="licensing" hidden>
  <h2>Roster</h2>
  <p class="muted">Your own devices share a roster on this server. The roster is free. It needs no license and no Enterprise module. This server mints a seat lease with its own device key, and each device verifies the lease with the key it learned at pairing.</p>

  <p id="roster-empty" class="muted" hidden>No device is on the roster yet.</p>
  <ul id="roster-list"></ul>
  <button id="roster-refresh" type="button">Refresh the roster</button>
  <p id="roster-error" class="error" hidden></p>

  <h3>Invite another device (this server is already paired)</h3>
  <p class="muted">Use this to add another device to the roster once a first device is paired. It mints a seat invite that carries this server's reachable address, not a token.</p>
  <button id="invite-create" type="button">Create an invite</button>
  <p id="invite-error" class="error" hidden></p>
  <div id="invite-out" hidden>
    <div class="row">
      <label for="invite-code">Code</label>
      <input id="invite-code" type="text" readonly autocomplete="off">
    </div>
    <div class="row">
      <label for="invite-link">Link</label>
      <input id="invite-link" type="text" readonly autocomplete="off">
    </div>
    <p class="muted">Send the person this code, or the link, which carries this server's address and a one-time code. The code is single use and expires.</p>
    <div id="invite-qr"></div>
  </div>

  <h2>Enterprise license</h2>
  <p class="muted">The paid org license, its seats, its true-up and the people who hold a paid seat are the Enterprise module's. The module serves them under /enterprise. Buy seats at account.getwhelk.com. This page stores only the signed license, which the module-load gate reads.</p>

  <h3>Store the license</h3>
  <p class="muted">The license email carries the license. The pull token is optional: with it, this server pulls a renewed license on its own. Set the module path in WHELK_SERVER_ENTERPRISE_MODULE, then restart, to load the module.</p>
  <div class="row">
    <label for="lic-license">License</label>
    <textarea id="lic-license" rows="3" autocomplete="off" spellcheck="false"></textarea>
  </div>
  <div class="row">
    <label for="lic-pull">Pull token</label>
    <input id="lic-pull" type="password" autocomplete="off" spellcheck="false">
  </div>
  <button id="lic-activate" type="button">Store</button>
  <p id="lic-note" class="muted" hidden></p>
  <p id="lic-error" class="error" hidden></p>
</section>

<section id="products" hidden>
  <h2>Products</h2>
  <p class="muted">The products this server runs in containers. A product that exits is started again, and its volumes keep its state.</p>
  <p id="products-runtime" class="muted"></p>
  <p id="products-macos" class="muted"></p>
  <p id="products-backup" class="muted"></p>
  <p id="products-empty" class="muted" hidden>No product is hosted yet.</p>
  <ul id="products-list"></ul>
  <pre id="products-log" hidden><code id="products-log-text"></code></pre>
  <h3>Add a product</h3>
  <p class="muted">Paste the product's manifest. Its image must carry a digest pin.</p>
  <div class="row">
    <label for="product-manifest">Manifest</label>
    <textarea id="product-manifest" rows="8" autocomplete="off" spellcheck="false"></textarea>
  </div>
  <button id="product-add" type="button">Add and start</button>
  <button id="products-refresh" type="button">Refresh</button>
  <p id="products-note" class="muted" hidden></p>
  <p id="products-error" class="error" hidden></p>
</section>

<section id="ingress" hidden>
  <h2>HTTPS ingress</h2>
  <p class="muted">Each name serves one product port over HTTPS, with a certificate from Let's Encrypt that this server renews.</p>
  <p id="ingress-state" class="muted"></p>
  <ul id="ingress-list"></ul>
  <h3>Serve a product</h3>
  <div class="row">
    <label for="ingress-host">Name</label>
    <input id="ingress-host" type="text" placeholder="scriptorium.example.com" autocomplete="off" spellcheck="false">
  </div>
  <div class="row">
    <label for="ingress-product">Product</label>
    <input id="ingress-product" type="text" autocomplete="off" spellcheck="false">
  </div>
  <div class="row">
    <label for="ingress-port">Port name</label>
    <input id="ingress-port" type="text" autocomplete="off" spellcheck="false">
  </div>
  <button id="ingress-add" type="button">Serve</button>
  <p id="ingress-note" class="muted" hidden></p>
  <p id="ingress-error" class="error" hidden></p>
</section>
<section id="tools" hidden>
  <h2>Tools</h2>
  <p class="muted">Each tool that a brought MCP server or an OpenAPI source offers. A tool on a server that this server already had at the upgrade stays on. A new tool, a tool on a server added later, and each tool from an OpenAPI source start off. A tool reaches a Work session only after you turn it on. Each edit to a description is a new version, and a rollback is a new version too.</p>
  <p id="tools-empty" class="muted" hidden>No brought tool is known yet. A brought MCP server lists its tools the first time a session or the gateway uses it.</p>
  <ul id="tools-list"></ul>
  <button id="tools-refresh" type="button">Refresh</button>
  <p id="tools-note" class="muted" hidden></p>
  <p id="tools-error" class="error" hidden></p>
  <h3>OpenAPI sources</h3>
  <ul id="sources-list"></ul>
  <h3>Add an OpenAPI source</h3>
  <p class="muted">Name an OpenAPI 3.0 document in JSON, at an address on your network or in a file on this server. This server makes one tool for each operation, and your own model drafts each description. The base URL must be a loopback, LAN or tailnet address. The credential stays in this server's keychain and never reaches a client.</p>
  <div class="row">
    <label for="source-id">Name</label>
    <input id="source-id" type="text" placeholder="home" autocomplete="off" spellcheck="false">
  </div>
  <div class="row">
    <label for="source-document">Document</label>
    <input id="source-document" type="text" placeholder="10.0.0.5:8123/openapi.json or /srv/api/openapi.json, with its scheme" autocomplete="off" spellcheck="false">
  </div>
  <div class="row">
    <label for="source-base">Base URL</label>
    <input id="source-base" type="text" placeholder="leave empty to use the server in the document" autocomplete="off" spellcheck="false">
  </div>
  <div class="row">
    <label for="source-header">Credential header</label>
    <input id="source-header" type="text" placeholder="leave empty for Authorization: Bearer" autocomplete="off" spellcheck="false">
  </div>
  <div class="row">
    <label for="source-credential">Credential</label>
    <input id="source-credential" type="password" autocomplete="off" spellcheck="false">
  </div>
  <button id="source-add" type="button">Add the source</button>
</section>
<section id="connectors" hidden>
  <h2>Connectors</h2>
  <p class="muted">Turn a connector on from here, with no file edit. A badged connector reaches a third party, so the agent asks before each call. A secret you paste stays on this server and reaches no client. Restart this server to apply a change.</p>
  <div id="connectors-list"></div>
  <p id="connectors-error" class="error" hidden></p>
</section>
<section id="mcp" hidden>
  <h2>MCP servers</h2>
  <p class="muted">Add an MCP server a Work session may use by name, such as Scriptorium. The URL must be a loopback, LAN or tailnet address. The bearer stays on this server. A person picks the server when they arm a session. Restart this server to apply a change.</p>
  <ul id="mcp-list"></ul>
  <h3>Add an MCP server</h3>
  <div class="row">
    <label for="mcp-id">Name</label>
    <input id="mcp-id" type="text" placeholder="scriptorium" autocomplete="off" spellcheck="false">
  </div>
  <div class="row">
    <label for="mcp-url">URL</label>
    <input id="mcp-url" type="text" placeholder="scriptorium.example/mcp, with its scheme" autocomplete="off" spellcheck="false">
  </div>
  <div class="row">
    <label for="mcp-bearer">Bearer</label>
    <input id="mcp-bearer" type="password" placeholder="leave empty for a server with no bearer" autocomplete="off" spellcheck="false">
  </div>
  <div class="row">
    <label for="mcp-seats">Share with seats</label>
    <input id="mcp-seats" type="checkbox">
  </div>
  <button id="mcp-add" type="button">Add the server</button>
  <p id="mcp-note" class="muted" hidden></p>
  <p id="mcp-error" class="error" hidden></p>
</section>
<section id="plugins" hidden>
  <h2>Plugins</h2>
  <p class="muted">The plugin store for this server. Each plugin shows its boundary, its trust tier, its license and the hosts it may reach. Install or remove a plugin with the operator token. A plugin that needs the Enterprise module installs only when the module is loaded.</p>
  <p id="plugins-empty" class="muted" hidden>No plugin is in this server's catalog.</p>
  <ul id="plugin-list"></ul>
  <button id="plugins-refresh" type="button">Refresh</button>
  <p id="plugins-note" class="muted" hidden></p>
  <p id="plugins-error" class="error" hidden></p>
</section>
<section id="traces" hidden>
  <h2>Run traces</h2>
  <p class="muted">Each Work session on this server, and the run trace of the one you pick. The trace shows each turn, its model and route, each tool call with the rung it asked at, the tokens it used, and each file it reverted.</p>
  <p id="traces-empty" class="muted" hidden>No session is on this server yet.</p>
  <ul id="traces-list"></ul>
  <button id="traces-refresh" type="button">Refresh</button>
  <div id="trace-view" hidden></div>
  <p id="traces-error" class="error" hidden></p>
</section>
</main>
<script>
const $ = (id) => document.getElementById(id);
let token = "";
let shape = null;

async function call(method, body) {
  const response = await fetch("/admin/settings", {
    method,
    headers: {
      "authorization": "Bearer " + token,
      ...(body ? {"content-type": "application/json"} : {}),
    },
    ...(body ? {body: JSON.stringify(body)} : {}),
  });
  const text = await response.text();
  let parsed = null;
  try { parsed = JSON.parse(text); } catch (e) { parsed = null; }
  if (!response.ok) {
    throw new Error(parsed && parsed.error ? parsed.error : "the server answered " + response.status + ".");
  }
  return parsed;
}

function draw() {
  $("where").textContent = shape.file
    ? "Reading and writing " + shape.file
    : "This server has no configuration file, so nothing here can be written.";
  if (shape.exposure === "exposed") {
    const notice = $("exposure");
    notice.textContent = "This server is reachable from outside a private network, and this page sends the token in the clear over plain HTTP. Move it behind a private network or a VPN.";
    notice.hidden = false;
  }
  $("restart-macos").textContent = shape.restart.macos;
  $("restart-linux").textContent = shape.restart.linux;

  const form = $("form");
  form.replaceChildren();
  for (const setting of shape.settings) {
    const row = document.createElement("div");
    row.className = "row";
    const label = document.createElement("label");
    label.setAttribute("for", setting.name);
    label.textContent = setting.name;
    const about = document.createElement("p");
    about.className = "muted";
    about.textContent = setting.about;
    const input = document.createElement("input");
    input.id = setting.name;
    input.name = setting.name;
    input.type = setting.secret ? "password" : "text";
    input.autocomplete = "off";
    input.spellcheck = false;
    input.value = setting.value || "";
    if (setting.secret) {
      input.placeholder = setting.set ? "set, and not shown" : "not set";
    }
    row.append(label, about, input);
    if (setting.stack) {
      input.readOnly = true;
      const owner = document.createElement("p");
      owner.className = "muted";
      owner.textContent = "The stack file sets this as " + setting.stack + ". The stack file wins over this file, so change it there.";
      row.append(owner);
    }
    form.append(row);
  }
  $("editor").hidden = false;
  $("models").hidden = false;
  $("pairing").hidden = false;
  $("licensing").hidden = false;
  $("products").hidden = false;
  $("ingress").hidden = false;
  $("tools").hidden = false;
  $("connectors").hidden = false;
  $("mcp").hidden = false;
  $("plugins").hidden = false;
  $("traces").hidden = false;
  $("gate").hidden = true;
  loadRoster();
  loadProducts();
  loadModels();
  loadPairing();
  loadIngress();
  loadTools();
  loadConnectors();
  loadMcp();
  loadPlugins();
  loadTraces();
}

async function loadPairing() {
  $("pairing-error").hidden = true;
  try {
    const answer = await callPath("GET", "/admin/pair");
    if (answer.error) {
      $("pairing-url").textContent = answer.error;
      $("pairing-qr").replaceChildren();
      $("pairing-warn").hidden = true;
      return;
    }
    $("pairing-url").textContent = answer.url;
    $("pairing-qr").innerHTML = answer.qr || "";
    $("pairing-warn").hidden = !answer.insecure;
    if (answer.insecure) {
      $("pairing-warn").textContent = "This page is on plain HTTP off loopback, so the code and its token cross the network in the clear. Prefer a trusted network or your private VPN.";
    }
  } catch (problem) {
    $("pairing-error").textContent = problem.message;
    $("pairing-error").hidden = false;
  }
}

function tierText(tier) {
  if (!tier) return "no tier";
  const kind = tier.memory === "unified" ? "of unified memory on Apple silicon" : "of GPU memory";
  return tier.gb + " GB or more " + kind;
}

function entryText(entry) {
  const head = entry.repo + " at " + entry.revision.slice(0, 12) + ", license " + entry.license +
    ", served by " + entry.engine + ".";
  const p = entry.provenance || {};
  if (p.kind === "pinned") {
    return head + " Pinned by " + p.task + " since " + p.since +
      " (" + p.hardware + "): " + p.note + ".";
  }
  return head + " Certified by " + p.task + " on " + p.date +
    " (" + p.hardware + "): " + p.result + ".";
}

function fill(list, items) {
  list.replaceChildren();
  for (const text of items) {
    const row = document.createElement("li");
    row.textContent = text;
    list.append(row);
  }
}

async function loadModels() {
  $("models-error").hidden = true;
  try {
    const answer = await callPath("GET", "/admin/models");
    const host = answer.host || {state: "off"};
    $("host-state").textContent = host.state === "off"
      ? "The model host is off."
      : "The model host is " + host.state + (host.model ? " with " + host.model : "") +
        (host.engine ? " on the " + host.engine + " engine" : "") + "." +
        (host.reason ? " " + host.reason : "");
    const certified = answer.certified || {};
    $("certified-pick").textContent = certified.certified
      ? "This machine is on the tier of " + tierText(certified.tier) + ". " + entryText(certified.certified)
      : certified.reason || "";
    fill($("catalog-list"), (certified.catalog || []).map((entry) => tierText(entry.tier) + ": " + entryText(entry)));
    const models = answer.models || [];
    $("pulled-empty").hidden = models.length !== 0;
    renderPulled(models, host.model);
    renderPulls(answer.pulls || []);
    loadHealth();
    loadUpdate();
    loadServed();
  } catch (problem) {
    $("models-error").textContent = problem.message;
    $("models-error").hidden = false;
  }
}

function formatBytes(bytes) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) { value /= 1000; unit += 1; }
  return unit === 0 ? bytes + " B" : value.toFixed(1) + " " + units[unit];
}

function isVerified(model) {
  const files = model.files || [];
  return files.length > 0 && files.every((file) => file.sha256);
}

function renderPulled(models, active) {
  const list = $("pulled-list");
  list.replaceChildren();
  for (const model of models) {
    const row = document.createElement("li");
    const size = (model.files || []).reduce((sum, file) => sum + file.size, 0);
    const isActive = active === model.repo;
    row.textContent = model.repo + " at " + model.commit.slice(0, 12) + ", " + formatBytes(size) +
      ", license " + (model.license || "not stated") +
      (isVerified(model) ? ". SHA-256 checked" : ". SHA-256 not checked") +
      (isActive ? ". Active. " : ". ");
    const serve = document.createElement("button");
    serve.type = "button";
    serve.textContent = "Serve this model";
    serve.disabled = isActive;
    serve.addEventListener("click", () => serveModel(model.repo));
    const remove = document.createElement("button");
    remove.type = "button";
    remove.textContent = "Remove";
    remove.addEventListener("click", () => removeModel(model.repo, remove));
    row.append(serve, remove);
    list.append(row);
  }
}

function renderPulls(pulls) {
  const list = $("pull-list");
  list.replaceChildren();
  for (const pull of pulls) {
    const row = document.createElement("li");
    const label = document.createElement("span");
    label.textContent = pull.repo + ": " + pull.state +
      (pull.state === "failed" ? ". " + (pull.error || "") : "") + " ";
    row.append(label);
    if (pull.state === "running") {
      const bar = document.createElement("progress");
      bar.max = pull.bytes_total || 1;
      bar.value = pull.bytes_done;
      const text = document.createElement("span");
      text.textContent = " " + formatBytes(pull.bytes_done) + " of " + formatBytes(pull.bytes_total);
      row.append(bar, text);
    }
    list.append(row);
  }
  clearTimeout(pullTimer);
  if (pulls.some((pull) => pull.state === "running")) {
    pullTimer = setTimeout(loadModels, 2000);
  }
}

let pullTimer = null;

function modelsNote(text) {
  $("models-note").textContent = text;
  $("models-note").hidden = false;
}

function modelsProblem(problem) {
  $("models-error").textContent = problem.message;
  $("models-error").hidden = false;
}

async function loadUpdate() {
  try {
    const update = await callPath("GET", "/admin/update");
    $("update-line").textContent = update.available ? "An update is available: " + update.latest + "." : "";
    $("update-note").textContent = "Run whelk server update on the machine that runs Whelk Server. It restarts the server.";
    $("update-note").hidden = !update.available;
    $("update-timer").textContent = update.auto_update ? "Automatic updates: on." : "Automatic updates: off.";
  } catch (problem) {
    $("update-line").textContent = "";
    $("update-note").hidden = true;
    $("update-timer").textContent = "";
  }
}

async function loadHealth() {
  try {
    const response = await fetch("/app");
    const app = await response.json();
    $("health-line").textContent = "Reachable. Version " + app.version + ", channel " + app.channel + ".";
    $("health-model").textContent = app.model
      ? "Model " + app.model + (app.model_ready ? " is ready." : " is not ready.") + (app.model_gap ? " " + app.model_gap : "")
      : "No model is loaded." + (app.model_gap ? " " + app.model_gap : "");
    const disk = app.disk || {};
    $("health-disk").textContent = "Disk: " + formatBytes(disk.models_bytes || 0) + " used by models, " +
      formatBytes(disk.free_bytes || 0) + " free, " +
      (disk.budget_bytes ? "budget " + formatBytes(disk.budget_bytes) + "." : "no budget.");
  } catch (problem) {
    $("health-line").textContent = "This page cannot read the health of the server. Check that the server runs, then refresh.";
    $("health-model").textContent = "";
    $("health-disk").textContent = "";
  }
}

async function loadServed() {
  try {
    const answer = await callPath("GET", "/v1/models");
    fill($("served-list"), (answer.data || []).map((entry) => entry.id));
  } catch (problem) {
    fill($("served-list"), []);
  }
}

async function serveModel(repo) {
  $("models-error").hidden = true;
  try {
    await callPath("POST", "/admin/settings", {WHELK_MODEL_HOST_MODEL: repo});
    modelsNote(repo + " is the model to serve. Restart Whelk Server to apply this change.");
  } catch (problem) { modelsProblem(problem); }
}

async function removeModel(repo, button) {
  if (button.dataset.sure !== "yes") {
    button.dataset.sure = "yes";
    button.textContent = "Press again to remove " + repo;
    return;
  }
  $("models-error").hidden = true;
  try {
    await callPath("DELETE", "/admin/models/" + repo.split("/").map(encodeURIComponent).join("/"));
    modelsNote(repo + " is removed.");
    loadModels();
  } catch (problem) { modelsProblem(problem); }
}

$("unlock").addEventListener("click", async () => {
  token = $("token").value.trim();
  $("gate-error").hidden = true;
  try {
    shape = await call("GET");
    draw();
  } catch (problem) {
    $("gate-error").textContent = problem.message;
    $("gate-error").hidden = false;
  }
});

$("save").addEventListener("click", async () => {
  $("save-error").hidden = true;
  $("save-note").hidden = true;
  const body = {};
  for (const setting of shape.settings) {
    const input = $(setting.name);
    if (setting.secret && input.value === "") continue;
    if (!setting.secret && input.value === (setting.value || "")) continue;
    body[setting.name] = input.value;
  }
  if (Object.keys(body).length === 0) {
    $("save-note").textContent = "Nothing changed, so nothing was written.";
    $("save-note").hidden = false;
    return;
  }
  try {
    const result = await call("POST", body);
    $("save-note").textContent = "Written to " + result.file + ". Restart this server to apply it.";
    $("save-note").hidden = false;
  } catch (problem) {
    $("save-error").textContent = problem.message;
    $("save-error").hidden = false;
  }
});

async function callPath(method, path, body) {
  const response = await fetch(path, {
    method,
    headers: {
      "authorization": "Bearer " + token,
      ...(body ? {"content-type": "application/json"} : {}),
    },
    ...(body ? {body: JSON.stringify(body)} : {}),
  });
  const text = await response.text();
  let parsed = null;
  try { parsed = JSON.parse(text); } catch (e) { parsed = null; }
  if (!response.ok) {
    throw new Error(parsed && parsed.error ? parsed.error : "the server answered " + response.status + ".");
  }
  return parsed;
}

async function loadRoster() {
  $("roster-error").hidden = true;
  try {
    const answer = await callPath("GET", "/roster");
    const roster = (answer && answer.roster) || [];
    const list = $("roster-list");
    list.replaceChildren();
    $("roster-empty").hidden = roster.length !== 0;
    for (const member of roster) {
      const row = document.createElement("li");
      const who = document.createElement("span");
      who.textContent = member.sub + " (" + member.seat_id + ")";
      const remove = document.createElement("button");
      remove.type = "button";
      remove.textContent = "Remove";
      remove.addEventListener("click", async () => {
        $("roster-error").hidden = true;
        try {
          await callPath("DELETE", "/roster/" + encodeURIComponent(member.sub));
          loadRoster();
        } catch (problem) {
          $("roster-error").textContent = problem.message;
          $("roster-error").hidden = false;
        }
      });
      row.append(who, remove);
      list.append(row);
    }
  } catch (problem) {
    $("roster-error").textContent = problem.message;
    $("roster-error").hidden = false;
  }
}

$("lic-activate").addEventListener("click", async () => {
  $("lic-error").hidden = true;
  $("lic-note").hidden = true;
  const body = { license: $("lic-license").value.trim() };
  const pull = $("lic-pull").value.trim();
  if (pull) body.pull_token = pull;
  try {
    await callPath("POST", "/license", body);
    $("lic-note").textContent = "Stored the license. Set WHELK_SERVER_ENTERPRISE_MODULE and restart to load the Enterprise module, which serves the seats and the true-up under /enterprise.";
    $("lic-note").hidden = false;
  } catch (problem) {
    $("lic-error").textContent = problem.message;
    $("lic-error").hidden = false;
  }
});

function productProblem(problem) {
  $("products-error").textContent = problem.message;
  $("products-error").hidden = false;
}

async function loadProducts() {
  $("products-error").hidden = true;
  try {
    const answer = await callPath("GET", "/admin/products");
    const runtime = answer.runtime || {};
    $("products-runtime").textContent = runtime.available
      ? "Runtime: " + runtime.kind + " at " + runtime.program + "."
      : "This server cannot host products: " + runtime.reason;
    $("product-add").disabled = !runtime.available;
    const mac = answer.macos_runner || {};
    $("products-macos").textContent = mac.available
      ? "macOS runner: " + mac.tool + " with the golden image " + mac.image + ", " + mac.vms_running + " of " + mac.vms_max + " VMs in use."
      : "No macOS runner: " + (mac.reason || "this server did not report one.");
    const backup = await callPath("GET", "/admin/backups");
    const targets = (backup.targets || []).map((t) => t.name === "peer" ? "the paired server " + t.url : "the S3 bucket " + t.bucket);
    $("products-backup").textContent = (targets.length ? "Off-host backup copies go to " + targets.join(" and ") + "." : "No off-host backup target is set.")
      + (backup.problems || []).map((p) => " Not used: " + p).join("");
    const products = answer.products || [];
    const list = $("products-list");
    list.replaceChildren();
    $("products-empty").hidden = products.length !== 0;
    for (const product of products) {
      const row = document.createElement("li");
      const what = document.createElement("span");
      let line = product.name + ": " + product.state + ", started " + product.starts + " time(s)";
      if (product.last_exit) line += ", last " + product.last_exit;
      if (product.reason) line += ". " + product.reason;
      if (product.mirror && product.mirror.length) line += ". Mirror: " + product.mirror.join(", ");
      if (product.relays && product.relays.length) line += ". Relays: " + product.relays.join(", ");
      if (product.deliveries && product.deliveries.length) line += ". Last delivered: " + product.deliveries.map((d) => "lane " + d.lane + " " + d.sha.slice(0, 12) + " to " + d.volume + ":" + d.path).join(", ");
      what.textContent = line;
      const log = document.createElement("button");
      log.type = "button";
      log.textContent = "Log";
      log.addEventListener("click", async () => {
        try {
          const answer = await callPath("GET", "/admin/products/" + encodeURIComponent(product.name) + "/log");
          $("products-log-text").textContent = answer.log;
          $("products-log").hidden = false;
        } catch (problem) { productProblem(problem); }
      });
      const remove = document.createElement("button");
      remove.type = "button";
      remove.textContent = "Remove";
      remove.addEventListener("click", async () => {
        if (!confirm("Stop " + product.name + " and remove its manifest? Its volumes are kept.")) return;
        try {
          await callPath("DELETE", "/admin/products/" + encodeURIComponent(product.name));
          $("products-note").textContent = "Removed " + product.name + ". Its volumes are kept.";
          $("products-note").hidden = false;
          loadProducts();
        } catch (problem) { productProblem(problem); }
      });
      const archives = document.createElement("button");
      archives.type = "button";
      archives.textContent = "Backups";
      archives.addEventListener("click", async () => {
        try {
          const answer = await callPath("GET", "/admin/products/" + encodeURIComponent(product.name) + "/backups");
          $("products-log-text").textContent = (answer.archives || []).map((a) =>
            a.file + "  " + a.bytes + " bytes  sha256 " + a.sha256 + "  " +
            Object.entries(a.copies || {}).map(([target, state]) => target + " " + state).join(", ")
          ).join("\n") || "No archive is stored yet.";
          $("products-log").hidden = false;
        } catch (problem) { productProblem(problem); }
      });
      row.append(what, log, archives, remove);
      for (const secret of product.secrets || []) {
        row.append(secretField(product.name, secret));
      }
      list.append(row);
    }
  } catch (problem) { productProblem(problem); }
}

function secretField(name, secret) {
  const path = "/admin/products/" + encodeURIComponent(name) + "/secrets/" + encodeURIComponent(secret.name);
  const row = document.createElement("div");
  row.className = "row";
  const label = document.createElement("label");
  label.textContent = secret.name;
  const input = document.createElement("input");
  input.type = "password";
  input.autocomplete = "off";
  input.spellcheck = false;
  input.placeholder = secret.set ? "set, and not shown" : "not set";
  const set = document.createElement("button");
  set.type = "button";
  set.textContent = "Set";
  set.addEventListener("click", async () => {
    try {
      await callPath("POST", path, { value: input.value });
      input.value = "";
      $("products-note").textContent = "Stored " + secret.name + " for " + name + " and started its service again.";
      $("products-note").hidden = false;
      loadProducts();
    } catch (problem) { productProblem(problem); }
  });
  row.append(label, input, set);
  if (secret.set) {
    const clear = document.createElement("button");
    clear.type = "button";
    clear.textContent = "Remove";
    clear.addEventListener("click", async () => {
      try {
        await callPath("DELETE", path);
        loadProducts();
      } catch (problem) { productProblem(problem); }
    });
    row.append(clear);
  }
  return row;
}

$("product-add").addEventListener("click", async () => {
  $("products-error").hidden = true;
  $("products-note").hidden = true;
  let manifest = null;
  try {
    manifest = JSON.parse($("product-manifest").value);
  } catch (e) {
    productProblem(new Error("the manifest is not JSON. Paste the product's manifest as it was published."));
    return;
  }
  try {
    const answer = await callPath("POST", "/admin/products", manifest);
    $("products-note").textContent = "Accepted " + answer.product.name + " and started its service.";
    $("products-note").hidden = false;
    loadProducts();
  } catch (problem) { productProblem(problem); }
});

$("products-refresh").addEventListener("click", loadProducts);

function ingressProblem(problem) {
  $("ingress-error").textContent = problem.message;
  $("ingress-error").hidden = false;
}

async function loadIngress() {
  $("ingress-error").hidden = true;
  try {
    const answer = await callPath("GET", "/admin/ingress");
    $("ingress-state").textContent = answer.problem
      ? "HTTPS ingress is off: " + answer.problem
      : answer.enabled
        ? "Port " + answer.https_port + ", certificates by " + answer.challenge + " from " + answer.directory + "."
        : "HTTPS ingress is off. Set WHELK_SERVER_ACME_CHALLENGE to http-01 or dns-01 and restart the server.";
    $("ingress-add").disabled = !answer.enabled;
    const list = $("ingress-list");
    list.replaceChildren();
    for (const route of answer.routes || []) {
      const row = document.createElement("li");
      const what = document.createElement("span");
      const certificate = route.problem
        ? "no certificate: " + route.problem
        : route.issued_at
          ? "certificate issued " + new Date(route.issued_at * 1000).toLocaleDateString()
          : "certificate requested";
      what.textContent = route.url + " to " + route.product + " " + route.port + ", " + certificate;
      const remove = document.createElement("button");
      remove.type = "button";
      remove.textContent = "Remove";
      remove.addEventListener("click", async () => {
        if (!confirm("Stop serving " + route.host + "?")) return;
        try {
          await callPath("DELETE", "/admin/ingress/" + encodeURIComponent(route.host));
          loadIngress();
        } catch (problem) { ingressProblem(problem); }
      });
      row.append(what, remove);
      list.append(row);
    }
  } catch (problem) { ingressProblem(problem); }
}

$("ingress-add").addEventListener("click", async () => {
  $("ingress-error").hidden = true;
  try {
    const answer = await callPath("POST", "/admin/ingress", {
      host: $("ingress-host").value.trim(),
      product: $("ingress-product").value.trim(),
      port: $("ingress-port").value.trim(),
    });
    $("ingress-note").textContent = "Serving " + answer.url + " once Let's Encrypt issues the certificate.";
    $("ingress-note").hidden = false;
    loadIngress();
  } catch (problem) { ingressProblem(problem); }
});

function toolsProblem(problem) {
  $("tools-error").textContent = problem.message;
  $("tools-error").hidden = false;
}

function toolPath(name, action) {
  return "/tools/" + encodeURIComponent(name) + "/" + action;
}

async function toolAction(path, body, note) {
  $("tools-error").hidden = true;
  try {
    await callPath("POST", path, body);
    $("tools-note").textContent = note;
    $("tools-note").hidden = false;
    loadTools();
  } catch (problem) { toolsProblem(problem); }
}

function versionBlock(tool, version) {
  const block = document.createElement("div");
  const head = document.createElement("p");
  head.className = "muted";
  head.textContent = "Version " + version.version + ", " + version.kind +
    (version.from ? " of version " + version.from : "") + ", " + new Date(version.at * 1000).toLocaleString();
  const diff = document.createElement("pre");
  diff.textContent = version.diff.map((line) =>
    (line.op === "add" ? "+ " : line.op === "remove" ? "- " : "  ") + line.text).join("\n");
  block.append(head, diff);
  if (version.text !== tool.description) {
    const back = document.createElement("button");
    back.type = "button";
    back.textContent = "Roll back to version " + version.version;
    back.addEventListener("click", () => toolAction(toolPath(tool.name, "rollback"),
      {version: version.version}, "Rolled " + tool.name + " back to version " + version.version + "."));
    block.append(back);
  }
  return block;
}

function toolRow(tool) {
  const row = document.createElement("li");
  const head = document.createElement("p");
  const name = document.createElement("code");
  name.textContent = tool.name;
  const state = document.createElement("span");
  state.textContent = (tool.enabled ? " on" : " off") + ", from " + (tool.kind === "openapi" ? "OpenAPI" : "MCP") +
    (tool.reads === true ? ", a read" : tool.reads === false ? ", a write that asks" : "") + ", version " + tool.version;
  const toggle = document.createElement("button");
  toggle.type = "button";
  toggle.textContent = tool.enabled ? "Turn off" : "Turn on";
  toggle.addEventListener("click", () => toolAction(toolPath(tool.name, "enabled"),
    {enabled: !tool.enabled}, (tool.enabled ? "Turned off " : "Turned on ") + tool.name + "."));
  head.append(name, state, toggle);
  const text = document.createElement("textarea");
  text.rows = 3;
  text.value = tool.description;
  const save = document.createElement("button");
  save.type = "button";
  save.textContent = "Save as a new version";
  save.addEventListener("click", () => toolAction(toolPath(tool.name, "description"),
    {text: text.value}, "Saved a new description for " + tool.name + "."));
  const history = document.createElement("details");
  const summary = document.createElement("summary");
  summary.textContent = "Versions";
  history.append(summary, ...tool.versions.slice().reverse().map((v) => versionBlock(tool, v)));
  row.append(head, text, save, history);
  return row;
}

async function loadTools() {
  $("tools-error").hidden = true;
  try {
    const answer = await callPath("GET", "/tools");
    const tools = answer.tools || [];
    $("tools-empty").hidden = tools.length !== 0;
    $("tools-list").replaceChildren(...tools.map(toolRow));
    const sources = $("sources-list");
    sources.replaceChildren();
    for (const source of answer.sources || []) {
      const row = document.createElement("li");
      const what = document.createElement("span");
      what.textContent = source.id + ": " + source.title + " at " + source.base_url +
        (source.credential ? ", with a credential" : "") +
        (source.drafting ? ". Your model is drafting the descriptions." : ".") +
        (source.skipped.length ? " Skipped: " + source.skipped.join("; ") + "." : "");
      const remove = document.createElement("button");
      remove.type = "button";
      remove.textContent = "Remove";
      remove.addEventListener("click", async () => {
        if (!confirm("Remove " + source.id + ", its tools and their versions, and its credential?")) return;
        try {
          await callPath("DELETE", "/admin/tools/sources/" + encodeURIComponent(source.id));
          loadTools();
        } catch (problem) { toolsProblem(problem); }
      });
      row.append(what, remove);
      sources.append(row);
    }
  } catch (problem) { toolsProblem(problem); }
}

$("tools-refresh").addEventListener("click", loadTools);

$("source-add").addEventListener("click", async () => {
  $("tools-error").hidden = true;
  const body = {
    id: $("source-id").value.trim(),
    document: $("source-document").value.trim(),
  };
  const base = $("source-base").value.trim();
  const header = $("source-header").value.trim();
  const credential = $("source-credential").value;
  if (base) body.base_url = base;
  if (header) body.auth_header = header;
  if (credential) body.credential = credential;
  try {
    await callPath("POST", "/admin/tools/sources", body);
    $("source-credential").value = "";
    $("tools-note").textContent = "Added " + body.id + ". Each of its tools is off until you review it and turn it on.";
    $("tools-note").hidden = false;
    loadTools();
  } catch (problem) { toolsProblem(problem); }
});

$("roster-refresh").addEventListener("click", loadRoster);
$("models-refresh").addEventListener("click", loadModels);

$("pull-start").addEventListener("click", async () => {
  $("models-error").hidden = true;
  const repo = $("pull-repo").value.trim();
  if (!repo) {
    modelsProblem(new Error("Write the model as owner/name."));
    return;
  }
  const body = {repo: repo};
  const quant = $("pull-quant").value.trim();
  if (quant) body.quant = quant;
  try {
    await callPath("POST", "/admin/models/pull", body);
    modelsNote("The pull of " + repo + " started.");
    loadModels();
  } catch (problem) { modelsProblem(problem); }
});

$("budget-set").addEventListener("click", async () => {
  $("models-error").hidden = true;
  const gigabytes = $("budget-gb").value.trim();
  if (gigabytes && !(Number(gigabytes) > 0)) {
    modelsProblem(new Error("Write the budget as a number of gigabytes, like 200. Leave it empty for no budget."));
    return;
  }
  try {
    await callPath("POST", "/admin/settings", {WHELK_MODEL_DISK_BUDGET_GB: gigabytes});
    modelsNote((gigabytes ? "The disk budget is " + gigabytes + " GB." : "The disk budget is off.") +
      " Restart Whelk Server to apply this change.");
  } catch (problem) { modelsProblem(problem); }
});
$("pairing-refresh").addEventListener("click", loadPairing);

$("invite-create").addEventListener("click", async () => {
  $("invite-error").hidden = true;
  try {
    const answer = await callPath("POST", "/roster/invite", {});
    const code = answer.code;
    const link = answer.link;
    $("invite-code").value = code;
    $("invite-qr").innerHTML = "";
    if (!link) {
      $("invite-link").value = "";
      $("invite-out").hidden = true;
      $("invite-error").textContent = answer.host_problem ||
        "This server has no reachable address for a seat link.";
      $("invite-error").hidden = false;
      loadRoster();
      return;
    }
    $("invite-link").value = link;
    try {
      const qr = await fetch("/admin/qr", {
        method: "POST",
        headers: {"authorization": "Bearer " + token, "content-type": "application/json"},
        body: JSON.stringify({data: link}),
      });
      if (qr.ok) { $("invite-qr").innerHTML = await qr.text(); }
    } catch (ignored) {}
    $("invite-out").hidden = false;
    loadRoster();
  } catch (problem) {
    $("invite-out").hidden = true;
    $("invite-error").textContent = problem.message;
    $("invite-error").hidden = false;
  }
});

function currentValue(name) {
  const row = (shape && shape.settings || []).find((s) => s.name === name);
  return row && row.value ? row.value : "";
}

const STATE_LABEL = {
  ready: "Ready.",
  needs_setup: "Needs setup.",
  needs_auth: "Needs sign in.",
  broken: "Not available.",
};

async function loadConnectors() {
  $("connectors-error").hidden = true;
  const list = $("connectors-list");
  list.replaceChildren();
  let answer;
  try {
    answer = await callPath("GET", "/admin/connectors");
  } catch (problem) {
    $("connectors-error").textContent = problem.message;
    $("connectors-error").hidden = false;
    return;
  }
  for (const connector of answer.connectors || []) {
    list.append(connectorBlock(connector, answer.node_present));
  }
}

function connectorBlock(connector, nodePresent) {
  const block = document.createElement("div");
  block.className = "connector";
  const head = document.createElement("h3");
  head.textContent = connector.display_name;
  if (connector.badged) {
    const badge = document.createElement("span");
    badge.className = "muted";
    badge.textContent = " reaches a third party";
    head.append(badge);
  }
  block.append(head);
  const state = document.createElement("p");
  state.className = connector.state === "ready" ? "muted" : "error";
  state.textContent = (STATE_LABEL[connector.state] || connector.state) +
    (connector.reason ? " " + connector.reason : "");
  block.append(state);
  const steps = document.createElement("ol");
  for (const step of connector.guide || []) {
    const item = document.createElement("li");
    item.textContent = step;
    steps.append(item);
  }
  block.append(steps);
  if (connector.needs_node && !nodePresent) {
    const warn = document.createElement("p");
    warn.className = "error";
    warn.textContent = "Node is not on this server, so this connector cannot run yet.";
    block.append(warn);
  }
  const inputs = {};
  for (const field of connector.fields || []) {
    const row = document.createElement("div");
    row.className = "row";
    const label = document.createElement("label");
    label.textContent = field.label + (field.secret && field.set ? " (set)" : "");
    row.append(label);
    let input;
    if (field.choices && field.choices.length) {
      input = document.createElement("select");
      for (const choice of field.choices) {
        const option = document.createElement("option");
        option.value = choice;
        option.textContent = choice;
        input.append(option);
      }
      input.value = currentValue(field.setting) || field.choices[0];
    } else {
      input = document.createElement("input");
      input.type = field.secret ? "password" : "text";
      input.autocomplete = "off";
      input.spellcheck = false;
      input.placeholder = field.placeholder || "";
      if (!field.secret) input.value = currentValue(field.setting);
    }
    inputs[field.setting] = input;
    row.append(input);
    block.append(row);
  }
  const note = document.createElement("p");
  note.className = "muted";
  note.hidden = true;
  block.append(note);
  if (connector.flow === "github_token") {
    const row = document.createElement("div");
    row.className = "row";
    const label = document.createElement("label");
    label.textContent = "Token";
    const input = document.createElement("input");
    input.type = "password";
    input.autocomplete = "off";
    row.append(label, input);
    block.append(row);
    const connect = document.createElement("button");
    connect.type = "button";
    connect.textContent = "Connect GitHub";
    connect.addEventListener("click", async () => {
      note.hidden = true;
      try {
        await callPath("POST", "/admin/connectors/github/token", { token: input.value });
        note.className = "muted";
        note.textContent = "GitHub is connected.";
        note.hidden = false;
        loadConnectors();
      } catch (problem) {
        note.className = "error";
        note.textContent = problem.message;
        note.hidden = false;
      }
    });
    block.append(connect);
    return block;
  }
  if (connector.flow === "browser") {
    const detect = document.createElement("button");
    detect.type = "button";
    detect.textContent = "Detect a browser";
    detect.addEventListener("click", async () => {
      note.hidden = true;
      try {
        const found = await callPath("GET", "/admin/connectors/browser/detect");
        note.className = "muted";
        note.textContent = (found.browser ? "Found " + found.browser + "." : "No browser found.") +
          " Node " + (found.node ? "is present." : "is missing.") +
          (found.safaridriver ? " safaridriver is present." : "");
        if (found.browser) inputs["WHELK_BROWSER_BIN"].value = found.browser;
        note.hidden = false;
      } catch (problem) {
        note.className = "error";
        note.textContent = problem.message;
        note.hidden = false;
      }
    });
    block.append(detect);
  }
  if (connector.checkable) {
    const check = document.createElement("button");
    check.type = "button";
    check.textContent = "Check";
    check.addEventListener("click", async () => {
      note.hidden = true;
      const body = {};
      for (const name in inputs) body[name] = inputs[name].value;
      try {
        const result = await callPath("POST", "/admin/connectors/" + connector.id + "/check", body);
        note.className = result.ok ? "muted" : "error";
        note.textContent = result.detail;
        note.hidden = false;
      } catch (problem) {
        note.className = "error";
        note.textContent = problem.message;
        note.hidden = false;
      }
    });
    block.append(check);
  }
  const save = document.createElement("button");
  save.type = "button";
  save.textContent = "Save";
  save.addEventListener("click", async () => {
    note.hidden = true;
    const body = {};
    for (const name in inputs) {
      const field = (connector.fields || []).find((f) => f.setting === name);
      if (field && field.secret && inputs[name].value === "") continue;
      body[name] = inputs[name].value;
    }
    try {
      const result = await callPath("POST", "/admin/settings", body);
      note.className = "muted";
      note.textContent = "Written to " + result.file + ". Restart this server to apply it.";
      note.hidden = false;
    } catch (problem) {
      note.className = "error";
      note.textContent = problem.message;
      note.hidden = false;
    }
  });
  block.append(save);
  return block;
}

async function loadMcp() {
  $("mcp-error").hidden = true;
  const list = $("mcp-list");
  list.replaceChildren();
  let answer;
  try {
    answer = await callPath("GET", "/admin/mcp/servers");
  } catch (problem) {
    $("mcp-error").textContent = problem.message;
    $("mcp-error").hidden = false;
    return;
  }
  for (const server of answer.servers || []) {
    const item = document.createElement("li");
    const name = document.createElement("strong");
    name.textContent = server.id;
    item.append(name);
    const detail = document.createElement("span");
    detail.className = "muted";
    detail.textContent = " " + server.url + (server.seats ? " (shared with seats)" : "") +
      (server.problem ? ". " + server.problem : "");
    item.append(detail);
    const remove = document.createElement("button");
    remove.type = "button";
    remove.textContent = "Remove";
    remove.addEventListener("click", async () => {
      try {
        await callPath("DELETE", "/admin/mcp/servers/" + encodeURIComponent(server.id));
        loadMcp();
      } catch (problem) {
        $("mcp-error").textContent = problem.message;
        $("mcp-error").hidden = false;
      }
    });
    item.append(" ", remove);
    list.append(item);
  }
}

$("mcp-add").addEventListener("click", async () => {
  $("mcp-error").hidden = true;
  $("mcp-note").hidden = true;
  const body = {
    id: $("mcp-id").value.trim(),
    url: $("mcp-url").value.trim(),
    seats: $("mcp-seats").checked,
  };
  const bearer = $("mcp-bearer").value;
  if (bearer) body.bearer = bearer;
  try {
    const result = await callPath("POST", "/admin/mcp/servers", body);
    $("mcp-note").textContent = result.id + " is added. Restart this server to apply it.";
    $("mcp-note").hidden = false;
    $("mcp-id").value = "";
    $("mcp-url").value = "";
    $("mcp-bearer").value = "";
    $("mcp-seats").checked = false;
    loadMcp();
  } catch (problem) {
    $("mcp-error").textContent = problem.message;
    $("mcp-error").hidden = false;
  }
});

function pluginsNote(text) {
  $("plugins-note").textContent = text;
  $("plugins-note").hidden = false;
}

function pluginLine(plugin) {
  const reach = (plugin.reaches && plugin.reaches.length)
    ? "reaches " + plugin.reaches.join(", ")
    : (plugin.egress ? "egress " + plugin.egress : "opens no connection");
  const paid = plugin.paid ? ", Enterprise license" : "";
  const head = plugin.summary ? plugin.summary + ". " : "";
  return head + plugin.boundary + ", trust " + plugin.tier +
    ", license " + plugin.license + paid + ", " + reach + ". ";
}

function renderPlugins(plugins) {
  const list = $("plugin-list");
  list.replaceChildren();
  $("plugins-empty").hidden = plugins.length !== 0;
  for (const plugin of plugins) {
    const row = document.createElement("li");
    const id = document.createElement("code");
    id.textContent = plugin.id;
    const text = document.createElement("span");
    text.textContent = " " + plugin.name + ": " + pluginLine(plugin);
    row.append(id, text);
    const button = document.createElement("button");
    button.type = "button";
    if (plugin.installed) {
      button.textContent = "Remove";
      button.addEventListener("click", () => removePlugin(plugin.id, button));
    } else {
      button.textContent = "Install";
      button.addEventListener("click", () => installPlugin(plugin.id, button));
    }
    row.append(button);
    list.append(row);
  }
}

async function loadPlugins() {
  $("plugins-error").hidden = true;
  try {
    const answer = await callPath("GET", "/plugins/catalog");
    renderPlugins((answer && answer.plugins) || []);
  } catch (problem) {
    $("plugins-error").textContent = problem.message;
    $("plugins-error").hidden = false;
  }
}

async function installPlugin(id, button) {
  $("plugins-error").hidden = true;
  button.disabled = true;
  try {
    await callPath("POST", "/plugins/install", {id});
    pluginsNote(id + " is installed.");
    loadPlugins();
  } catch (problem) {
    button.disabled = false;
    $("plugins-error").textContent = problem.message;
    $("plugins-error").hidden = false;
  }
}

async function removePlugin(id, button) {
  if (button.dataset.sure !== "yes") {
    button.dataset.sure = "yes";
    button.textContent = "Press again to remove " + id;
    return;
  }
  $("plugins-error").hidden = true;
  try {
    await callPath("POST", "/plugins/uninstall", {id});
    pluginsNote(id + " is removed.");
    loadPlugins();
  } catch (problem) {
    $("plugins-error").textContent = problem.message;
    $("plugins-error").hidden = false;
  }
}

function tracesProblem(problem) {
  $("traces-error").textContent = problem.message;
  $("traces-error").hidden = false;
}

async function loadTraces() {
  $("traces-error").hidden = true;
  try {
    const answer = await callPath("GET", "/sessions");
    const sessions = answer.sessions || [];
    const list = $("traces-list");
    list.replaceChildren();
    $("traces-empty").hidden = sessions.length !== 0;
    for (const session of sessions) {
      const row = document.createElement("li");
      const what = document.createElement("span");
      what.textContent = session.session_id + ": " + session.model + ", " + session.turns + " turn(s)" +
        (session.created_by ? ", seat " + session.created_by : "") + " ";
      const view = document.createElement("button");
      view.type = "button";
      view.textContent = "Trace";
      view.addEventListener("click", () => showTrace(session.session_id));
      row.append(what, view);
      list.append(row);
    }
  } catch (problem) { tracesProblem(problem); }
}

async function showTrace(id) {
  $("traces-error").hidden = true;
  try {
    const trace = await callPath("GET", "/session/" + encodeURIComponent(id) + "/trace");
    renderTrace(trace);
  } catch (problem) { tracesProblem(problem); }
}

function renderTrace(trace) {
  const view = $("trace-view");
  view.replaceChildren();
  const head = document.createElement("h3");
  head.textContent = "Session " + trace.session_id;
  view.append(head);
  const turns = trace.turns || [];
  if (turns.length === 0) {
    const none = document.createElement("p");
    none.className = "muted";
    none.textContent = "This session has no turn yet.";
    view.append(none);
  }
  turns.forEach((turn, index) => {
    const block = document.createElement("div");
    block.className = "row";
    const line = document.createElement("p");
    const tokens = turn.tokens || {};
    line.textContent = "Turn " + (index + 1) +
      (turn.model ? ", model " + turn.model : "") +
      (turn.server ? " on " + turn.server : "") +
      (turn.stop_reason ? ", stop " + turn.stop_reason : "") +
      (tokens.total_tokens != null ? ", " + tokens.total_tokens + " tokens" : "") + ".";
    block.append(line);
    const calls = turn.tool_calls || [];
    if (calls.length) {
      const ul = document.createElement("ul");
      for (const call of calls) {
        const item = document.createElement("li");
        const name = document.createElement("code");
        name.textContent = call.name;
        item.append(name);
        const detail = document.createElement("span");
        detail.className = "muted";
        detail.textContent = " " +
          (call.connector ? "connector " + call.connector + ", " : "") +
          (call.rung ? "rung " + call.rung + ", " : "") +
          (call.approval_requested ? "asked, " : "") +
          (call.status ? call.status : "in flight") +
          (call.duration_ms != null ? ", " + call.duration_ms + " ms" : "");
        item.append(detail);
        ul.append(item);
      }
      block.append(ul);
    }
    for (const error of turn.errors || []) {
      const problem = document.createElement("p");
      problem.className = "error";
      problem.textContent = error;
      block.append(problem);
    }
    if ((turn.reverts || []).length) {
      const reverted = document.createElement("p");
      reverted.className = "muted";
      reverted.textContent = "Reverted: " + turn.reverts.join(", ");
      block.append(reverted);
    }
    view.append(block);
  });
  view.hidden = false;
}

$("plugins-refresh").addEventListener("click", loadPlugins);
$("traces-refresh").addEventListener("click", loadTraces);
</script>
</body></html>"#;

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;

    fn bind(text: &str) -> SocketAddr {
        text.parse().expect("an address")
    }

    #[test]
    fn a_seat_link_renders_a_qr_svg() {
        let svg = qr_svg("whelk://seat?blob=YWJjZGVm").expect("a qr for a normal link");
        assert!(svg.contains("<svg"), "the qr is an svg image");
        assert!(
            qr_svg(&"x".repeat(8000)).is_none(),
            "too much data has no qr"
        );
    }

    #[test]
    fn the_page_is_off_unless_the_operator_turned_it_on() {
        std::env::remove_var("WHELK_ADMIN_ENABLED");
        assert!(!enabled(), "a server nobody asked must not serve a page");
        for on in ["1", "true", "yes", "YES", "on"] {
            std::env::set_var("WHELK_ADMIN_ENABLED", on);
            assert!(enabled(), "{on} turns it on");
        }
        for off in ["0", "false", "no", ""] {
            std::env::set_var("WHELK_ADMIN_ENABLED", off);
            assert!(!enabled(), "{off:?} leaves it off");
        }
        std::env::remove_var("WHELK_ADMIN_ENABLED");
    }

    #[test]
    fn the_exposure_reads_in_the_words_the_clients_already_use() {
        assert_eq!(exposure(&bind("127.0.0.1:41235")), "loopback");
        assert_eq!(exposure(&bind("192.168.1.10:41235")), "local");
        assert_eq!(exposure(&bind("10.0.0.4:41235")), "local");
        assert_eq!(exposure(&bind("100.71.2.3:41235")), "local");
        assert_eq!(exposure(&bind("203.0.113.9:41235")), "exposed");
    }

    #[test]
    fn a_body_that_is_not_an_object_of_settings_is_refused() {
        assert!(changes_from(&serde_json::json!([])).is_err());
        assert!(changes_from(&serde_json::json!({})).is_err());
        assert!(changes_from(&serde_json::json!("WHELK_SERVER_LOG=debug")).is_err());
    }

    #[test]
    fn a_null_clears_a_setting_rather_than_writing_the_word_null() {
        let changes = changes_from(&serde_json::json!({"WHELK_SERVER_LOG": null})).expect("parsed");
        assert_eq!(
            changes.get("WHELK_SERVER_LOG").map(String::as_str),
            Some("")
        );
    }

    #[test]
    fn a_secret_is_reported_as_set_and_never_returned() {
        std::env::set_var("WHELK_SERVER_ENV_FILE", "/nonexistent/whelk/server.env");
        let shape = state(&bind("127.0.0.1:41235"));
        let settings = shape["settings"].as_array().expect("settings");
        let token = settings
            .iter()
            .find(|it| it["name"] == "WHELK_SERVER_TOKEN")
            .expect("the token is editable");
        assert_eq!(token["secret"], serde_json::json!(true));
        assert!(
            token["value"].is_null(),
            "a secret never leaves in a response"
        );
        std::env::remove_var("WHELK_SERVER_ENV_FILE");
    }

    #[test]
    fn the_page_says_a_restart_is_needed_because_every_setting_is_read_at_startup() {
        std::env::set_var("WHELK_SERVER_ENV_FILE", "/nonexistent/whelk/server.env");
        let shape = state(&bind("127.0.0.1:41235"));
        assert_eq!(shape["restart_required"], serde_json::json!(true));
        assert!(shape["restart"]["macos"]
            .as_str()
            .is_some_and(|it| it.contains("launchctl")));
        assert!(shape["restart"]["linux"]
            .as_str()
            .is_some_and(|it| it.contains("systemctl")));
        std::env::remove_var("WHELK_SERVER_ENV_FILE");
    }

    #[test]
    fn the_page_shows_the_model_host_the_certified_pick_and_the_catalog() {
        let page = page();
        for id in [
            "host-state",
            "certified-pick",
            "catalog-list",
            "pulled-list",
        ] {
            assert!(page.contains(&format!("id=\"{id}\"")), "the page has {id}");
        }
        assert!(page.contains("callPath(\"GET\", \"/admin/models\")"));
    }

    #[test]
    fn the_page_manages_models_with_the_operator_routes() {
        let page = page();
        for id in [
            "health-line",
            "pull-list",
            "pull-repo",
            "pull-start",
            "budget-gb",
            "budget-set",
            "served-list",
            "update-line",
            "update-timer",
        ] {
            assert!(page.contains(&format!("id=\"{id}\"")), "the page has {id}");
        }
        for call in [
            "callPath(\"POST\", \"/admin/models/pull\", body)",
            "callPath(\"DELETE\", \"/admin/models/\"",
            "{WHELK_MODEL_HOST_MODEL: repo}",
            "{WHELK_MODEL_DISK_BUDGET_GB: gigabytes}",
            "Restart Whelk Server to apply this change.",
            "isVerified(model)",
            "callPath(\"GET\", \"/admin/update\")",
            "An update is available: ",
        ] {
            assert!(page.contains(call), "the page calls {call}");
        }
    }

    #[test]
    fn a_product_secret_field_is_write_only() {
        let page = page();
        let field = &page[page.find("function secretField").expect("a secret field")..];
        let field = &field[..field.find("\n}\n").expect("the end of the field")];
        assert!(field.contains("input.type = \"password\""));
        assert!(field.contains("\"set, and not shown\""));
        assert!(field.contains("callPath(\"POST\", path, { value: input.value })"));
        assert!(field.contains("input.value = \"\""));
        assert!(
            !field.contains("secret.value"),
            "the page never reads a value back"
        );
    }

    #[test]
    fn the_ingress_section_reads_adds_and_removes_names() {
        let page = page();
        assert!(page.contains("<section id=\"ingress\""));
        assert!(page.contains("callPath(\"GET\", \"/admin/ingress\")"));
        assert!(page.contains("callPath(\"POST\", \"/admin/ingress\""));
        assert!(page.contains(
            "callPath(\"DELETE\", \"/admin/ingress/\" + encodeURIComponent(route.host))"
        ));
    }

    #[test]
    fn the_plugins_section_lists_installs_and_removes_with_the_operator_routes() {
        let page = page();
        assert!(page.contains("<section id=\"plugins\""));
        assert!(page.contains("id=\"plugin-list\""));
        assert!(page.contains("callPath(\"GET\", \"/plugins/catalog\")"));
        assert!(page.contains("callPath(\"POST\", \"/plugins/install\", {id})"));
        assert!(page.contains("callPath(\"POST\", \"/plugins/uninstall\", {id})"));
        for field in [
            "plugin.boundary",
            "plugin.tier",
            "plugin.license",
            "plugin.reaches",
        ] {
            assert!(page.contains(field), "the plugin row shows {field}");
        }
    }

    #[test]
    fn the_tools_section_reviews_edits_rolls_back_and_adds_a_source() {
        let page = page();
        assert!(page.contains("<section id=\"tools\""));
        assert!(page.contains("callPath(\"GET\", \"/tools\")"));
        for action in ["\"enabled\"", "\"description\"", "\"rollback\""] {
            assert!(
                page.contains(&format!("toolPath(tool.name, {action})")),
                "{action}"
            );
        }
        assert!(page.contains("callPath(\"POST\", \"/admin/tools/sources\", body)"));
        assert!(page.contains("A new tool, a tool on a server added later"));
        assert!(page.contains("$(\"source-credential\").value = \"\""));
    }

    #[test]
    fn the_page_has_the_connector_and_mcp_setup_sections() {
        let page = page();
        assert!(page.contains("id=\"connectors\""));
        assert!(page.contains("callPath(\"GET\", \"/admin/connectors\")"));
        assert!(page.contains("/admin/connectors/github/token"));
        assert!(page.contains("/admin/connectors/browser/detect"));
        assert!(page.contains("id=\"mcp\""));
        assert!(page.contains("callPath(\"POST\", \"/admin/mcp/servers\", body)"));
        assert!(page.contains("/admin/mcp/servers/\" + encodeURIComponent"));
    }

    #[test]
    fn the_page_lists_sessions_and_shows_a_run_trace() {
        let page = page();
        assert!(page.contains("<section id=\"traces\""));
        for id in [
            "traces-list",
            "trace-view",
            "traces-refresh",
            "traces-empty",
        ] {
            assert!(page.contains(&format!("id=\"{id}\"")), "the page has {id}");
        }
        assert!(page.contains("callPath(\"GET\", \"/sessions\")"));
        assert!(page.contains("\"/session/\" + encodeURIComponent(id) + \"/trace\""));
        assert!(page.contains("loadTraces()"));
        for field in ["rung ", "tokens", "Reverted: "] {
            assert!(page.contains(field), "the trace shows {field}");
        }
    }

    #[test]
    fn the_page_carries_no_framework_and_no_remote_reference() {
        let page = page();
        for forbidden in ["http://", "https://", "cdn", "<script src"] {
            assert!(
                !page.contains(forbidden),
                "the page must fetch nothing: found {forbidden}"
            );
        }
    }
}
