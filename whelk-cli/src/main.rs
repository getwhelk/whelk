mod coding_agent;
mod hub;
mod operate;
mod server_logs;

use std::io::{IsTerminal, Read, Write};

const EXIT_FAILURE: i32 = 1;
const EXIT_USAGE: i32 = 2;

#[derive(Debug, PartialEq, Eq)]
enum Problem {
    Usage(String),
    Failed(String),
}

impl Problem {
    fn sentence(&self) -> &str {
        match self {
            Self::Usage(it) | Self::Failed(it) => it,
        }
    }

    fn code(&self) -> i32 {
        match self {
            Self::Usage(_) => EXIT_USAGE,
            Self::Failed(_) => EXIT_FAILURE,
        }
    }
}

impl From<String> for Problem {
    fn from(sentence: String) -> Self {
        Self::Failed(sentence)
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let parsed = match split(&arguments) {
        Ok(parsed) => parsed,
        Err(problem) => {
            eprintln!("whelk: {}", problem.sentence());
            std::process::exit(problem.code());
        }
    };
    let json = parsed.json;
    let question = parsed.question.as_str();
    let options = &parsed;

    let outcome = match parsed.words.as_slice() {
        [] => match whelk_tui::run() {
            Ok(()) => return,
            Err(sentence) => {
                eprintln!("whelk: {sentence}");
                std::process::exit(1);
            }
        },
        ["help"] => {
            print!("{USAGE}");
            return;
        }
        ["version"] => version(json),
        ["skill"] => skill(json),
        ["server", "vitals"] => hub_get("/vitals", json),
        ["server", "digest"] => hub_get("/digest", json),
        ["sessions", "ls"] => sessions_ls(json),
        ["sessions", "new"] => sessions_new(options, json),
        ["sessions", "steer", id, rest @ ..] => sessions_steer(id, rest, json),
        ["sessions", "wait", id] => sessions_wait(id, json),
        ["sessions", "show", id] => hub_get(&format!("/session/{id}"), json),
        ["sessions", "trace", id] => hub_get(&format!("/session/{id}/trace"), json),
        ["sessions", "rm", id] => sessions_rm(id, json),
        ["sessions", "export", id] => {
            sessions_export(id, options.option("out"), options.option("redact"), json)
        }
        ["sessions", "import", path] => sessions_import(path, json),
        ["sessions", "dataset", id] => sessions_dataset(id, options.option("out"), json),
        ["sessions", "replay", path] => sessions_replay(path, options, json),
        ["server", "config"] => hub_get("/config", json),
        ["server", "stack"] => hub_get("/stack", json),
        ["server", "stack", "check"] => stack_check(None, json),
        ["server", "stack", "check", dir] => stack_check(Some(dir), json),
        ["server", "stack", "export"] => stack_export(None),
        ["server", "stack", "export", dir] => stack_export(Some(dir)),
        ["server", "status"] => hub_status(json),
        ["server", "license"] => hub_get("/enterprise/license", json),
        ["server", "license", "activate"] => license_activate(options, json),
        ["server", "license", "refresh"] => license_refresh(options, json),
        ["server", "roster"] | ["server", "roster", "ls"] => hub_get("/roster", json),
        ["server", "roster", "invite"] => roster_invite(options, json),
        ["server", "roster", "rm", sub] => roster_remove(sub, json),
        ["server", "model"] | ["server", "model", "ls"] => model_list(json),
        ["server", "model", "pull", target] => model_pull(target, json),
        ["server", "product"] | ["server", "product", "ls"] => product_list(json),
        ["server", "product", "add", file] => product_add(file, json),
        ["server", "product", "rm", name] => product_remove(name, json),
        ["server", "product", "log", name] => product_log(name, json),
        ["server", "secret", "set", product, name] => secret_set(product, name, json),
        ["server", "secret", "rm", product, name] => secret_remove(product, name, json),
        ["server", "ingress"] | ["server", "ingress", "ls"] => ingress_list(json),
        ["server", "ingress", "add", host, product, port] => ingress_add(host, product, port, json),
        ["server", "ingress", "rm", host] => ingress_remove(host, json),
        ["server", "backup"] => backup_status(json),
        ["server", "backup", "pair", source] => backup_pair(source, json),
        ["server", "backup", "ls", name] => backup_list(name, json),
        ["server", "backup", "restore", name, from] => backup_restore(name, from, json),
        ["loop", "status", id] => hub_get(&format!("/session/{id}/loop"), json),
        ["loop", "start", id] => loop_start(id, options, json),
        ["loop", "stop", id] => loop_stop(id, json),
        ["schedule", "status", id] => hub_get(&format!("/session/{id}/schedule"), json),
        ["schedule", "set", id] => schedule_set(id, options, json),
        ["schedule", "clear", id] => schedule_clear(id, json),
        ["connectors", "ls", id] => hub_get(&format!("/session/{id}/connectors"), json),
        ["connectors", "enable", id, connector] => connector_set(id, connector, true, json),
        ["connectors", "disable", id, connector] => connector_set(id, connector, false, json),
        ["connectors", "auth", connector] => connector_auth(connector, json),
        ["connectors", "disconnect", connector] => connector_disconnect(connector, json),
        ["connectors", "access", connector, access] => connector_access(connector, access, json),
        ["memory", "ls"] => memory_ls(json),
        ["memory", "forget", id] => memory_forget(id, json),
        ["style", "show"] => style_show(json),
        ["style", "set"] => style_set(json),
        ["style", "rebuild"] => style_rebuild(json),
        ["style", "forget"] => style_forget(json),
        ["relay", "status"] => relay_status(json),
        ["relay", "devices"] => relay_devices(json),
        ["relay", "devices", "rm", token] => relay_device_rm(token, json),
        ["server", "install"] => operate::install(
            options.option("binary"),
            options.option("model"),
            options.option("host"),
            options.option("workspace"),
            options.auto_update,
        )
        .map_err(Problem::Failed),
        ["server", "pair"] => operate::hub_pair().map_err(Problem::Failed),
        ["server", "uninstall"] => operate::uninstall().map_err(Problem::Failed),
        ["server", "logs"] => server_logs(options),
        ["server", "update"] if options.check => hub_update_check(options, json),
        ["server", "update"] => hub_update(options),
        ["server", "connect-agent"] => connect_agent(options).map_err(Problem::Failed),
        ["server", "revert-agent"] => coding_agent::revert().map_err(Problem::Failed),
        ["server", "credential", rest @ ..] => operate::credential(rest).map_err(Problem::Failed),
        ["server", "plugin", rest @ ..] => operate::plugin(rest).map_err(Problem::Failed),
        ["server", "net", "enable"] => operate::net_enable(
            options.option("endpoint"),
            options.option("port"),
            options.managed,
        )
        .map_err(Problem::Failed),
        ["server", "net", "disable"] => operate::net_disable().map_err(Problem::Failed),
        ["server", "net", "status"] => operate::net_status().map_err(Problem::Failed),
        ["push", "enable"] => push_enable(options),
        ["push", "disable"] => operate::push(None).map_err(Problem::Failed),
        ["partner", "grant"] => partner_grant(options, json),
        ["partner", "grants"] => partner_grants(json),
        ["partner", "revoke", id] => partner_revoke(id, json),
        ["plugin", "check", file] => plugin_check(file, json),
        ["plugin", "sign", file] => plugin_sign(file, options, json),
        ["pair"] => pair(json),
        ["pair", "accept", code] => pair_accept(code, json),
        ["ask"] => ask(question, json),
        _ => {
            eprintln!("whelk: no such command. Run `whelk help`.");
            std::process::exit(EXIT_USAGE);
        }
    };

    if let Err(problem) = outcome {
        eprintln!("whelk: {}", problem.sentence());
        std::process::exit(problem.code());
    }
}

fn known(name: &str) -> Result<(), Problem> {
    if OPTIONS.contains(&name) {
        return Ok(());
    }
    let nearest = OPTIONS
        .iter()
        .filter(|known| {
            let shared = known
                .chars()
                .zip(name.chars())
                .take_while(|(a, b)| a == b)
                .count();
            shared >= 3
        })
        .max_by_key(|known| known.len());
    Err(Problem::Usage(match nearest {
        Some(nearest) => format!("--{name} is not an option. Did you mean --{nearest}?"),
        None => format!("--{name} is not an option. Run `whelk help`."),
    }))
}

#[derive(Default, PartialEq, Eq, Debug)]
struct Parsed<'a> {
    json: bool,
    follow: bool,
    force: bool,
    managed: bool,
    renewable: bool,
    check: bool,
    auto_update: bool,
    words: Vec<&'a str>,
    question: String,
    options: Vec<(&'a str, &'a str)>,
}

const OPTIONS: [&str; 32] = [
    "running",
    "out",
    "host",
    "redact",
    "judge",
    "judge-endpoint",
    "prompt",
    "iterations",
    "done",
    "every",
    "binary",
    "url",
    "token",
    "endpoint",
    "port",
    "license",
    "key",
    "code",
    "pull-token",
    "partner",
    "model",
    "rate",
    "expires",
    "workspace",
    "level",
    "since",
    "grep",
    "git",
    "base",
    "branch",
    "system-prompt",
    "policy",
];

impl<'a> Parsed<'a> {
    fn option(&self, name: &str) -> Option<&'a str> {
        self.options
            .iter()
            .find(|(given, _)| *given == name)
            .map(|(_, value)| *value)
    }

    fn all(&self, name: &str) -> Vec<&'a str> {
        self.options
            .iter()
            .filter(|(given, _)| *given == name)
            .map(|(_, value)| *value)
            .collect()
    }
}

fn split(arguments: &[String]) -> Result<Parsed<'_>, Problem> {
    let mut parsed = Parsed::default();
    let mut index = 0;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        if argument == "--help" || argument == "-h" {
            return Ok(Parsed {
                words: vec!["help"],
                ..Parsed::default()
            });
        }
        if argument == "--skill" {
            return Ok(Parsed {
                words: vec!["skill"],
                ..Parsed::default()
            });
        }
        if argument == "ask" && parsed.words.is_empty() {
            parsed.words.push("ask");
            parsed.question = arguments[index + 1..].join(" ");
            return Ok(parsed);
        }
        let Some(name) = argument.strip_prefix("--") else {
            parsed.words.push(argument);
            index += 1;
            continue;
        };
        if name == "json" {
            parsed.json = true;
            index += 1;
            continue;
        }
        if name == "follow" {
            parsed.follow = true;
            index += 1;
            continue;
        }
        if name == "force" {
            parsed.force = true;
            index += 1;
            continue;
        }
        if name == "managed" {
            parsed.managed = true;
            index += 1;
            continue;
        }
        if name == "check" {
            parsed.check = true;
            index += 1;
            continue;
        }
        if name == "auto-update" {
            parsed.auto_update = true;
            index += 1;
            continue;
        }
        if name == "renewable" {
            parsed.renewable = true;
            index += 1;
            continue;
        }
        if let Some((name, value)) = name.split_once('=') {
            known(name)?;
            parsed.options.push((name, value));
            index += 1;
            continue;
        }
        known(name)?;
        let Some(value) = arguments.get(index + 1) else {
            return Err(Problem::Usage(format!("--{name} needs a value.")));
        };
        parsed.options.push((name, value.as_str()));
        index += 2;
    }
    Ok(parsed)
}

const USAGE: &str = "\
whelk: the Whelk client for the terminal.

  whelk                       Open the client. This is the whole app.

  whelk ask <question>        Ask the model at WHELK_ENDPOINT, or at the first
                              OpenAI-compatible endpoint on this device's
                              roster. WHELK_MODEL names the model. It reads
                              stdin when you pipe text in.
  whelk server status         Whether the server runs, its address, and what is
                              off.
  whelk server config         Every setting it resolved, and where each came from.
  whelk server stack          The agent stack it runs on: each item, its value,
                              and its source (stack file, environment, default).
  whelk server stack check [<dir>]
                              Check a stack directory before a restart. With no
                              <dir>, check the one that the server reads.
  whelk server stack export [<dir>]
                              Write the stack items in server.env as stack
                              files. It never replaces a file. Secrets, ports
                              and paths stay in server.env.
  whelk server vitals         Load, memory, uptime, sessions alive.
  whelk server digest         What every session did while you were away.

  whelk sessions ls           Every session the server holds.
  whelk sessions show <id>    One session.
  whelk sessions trace <id>   The run trace of one session: each turn, each
                              tool call with its rung and outcome, the tokens,
                              and any revert.
  whelk sessions rm <id>      Remove one session.
  whelk sessions export <id>  One session as a versioned archive, with every
      --out <file>              credential shape scrubbed; --redact names the
      --redact <fields>         event fields to blank besides (comma-separated).
                              Without --out it prints to stdout.
  whelk sessions import <file>
                              Replay an archive into a new session on this
                              server; prints the new id.
  whelk sessions dataset <id> The judged answers as JSON Lines: one row per
      --out <file>              verdict, and a preference pair wherever a
                              correction exists. Without --out it prints.
  whelk sessions replay <file>
      --model <id>            Run an archive's prompts again against a
      --endpoint <url>          candidate, tool calls answered from the
      --judge <id>              record, and read one table: exact match,
      --judge-endpoint <url>    the judge's pass rate, the human verdicts,
      --out <file>              tokens, latency, first token, cost. The
                              endpoint is the server's own unless named.
  whelk server license        The Enterprise license, its seats and its true-up,
                              as the Enterprise module reports them under
                              /enterprise. Buy seats at
                              https://account.getwhelk.com/.
  whelk server license activate
                              Store the signed Enterprise license for the
                              module-load gate. --license carries the license.
                              --pull-token lets this server pull a renewed one.
                              The seats and the true-up are the Enterprise
                              module's, under /enterprise.
  whelk server license refresh
                              Store a renewed license. --license.
  whelk server roster         The devices that share the free roster on this
                              server.
  whelk server roster invite  Invite a device and print an invite code. --url
                              <public-server-url> also prints a shareable link.
  whelk server roster rm <sub>
                              Take a seat back. It lapses within one lease.
  whelk server model          The models this server has pulled, any pull in
                              progress, and the model certified for this
                              machine's memory. Needs WHELK_ADMIN_ENABLED=1.
  whelk server model pull <repo>[@<revision>]
                              Download an open-weight model from Hugging Face,
                              pinned to a commit, each file checked against the
                              SHA-256 or git blob hash Hugging Face lists. Runs
                              on the server.
  whelk server product        The products this server hosts in containers, and
                              the state of each. Needs WHELK_ADMIN_ENABLED=1.
  whelk server product add <file>
                              Accept a product manifest and start its service.
                              docs/products.md has the shape.
  whelk server product rm <name> Stop a product and remove its manifest. Its
                              volumes are kept.
  whelk server product log <name>
                              The last 200 lines the product's service wrote.
  whelk server secret set <product> <NAME>
                              Store a secret the product declares, read from
                              stdin, and start its service again. The value is
                              never an argument, and no route returns it.
  whelk server secret rm <product> <NAME>
                              Remove a stored secret.
  whelk server ingress        The names this server serves over HTTPS, and the
                              certificate of each.
  whelk server ingress add <name> <product> <port>
                              Serve a product's port at a DNS name you control,
                              with a Let's Encrypt certificate.
  whelk server ingress rm <name> Stop serving that name and drop its certificate.
  whelk server backup         The off-host backup targets of this server, and
                              the servers paired to send it their archives.
  whelk server backup pair <source>
                              Let the server named <source> keep its product
                              archives here. Prints the pairing token once.
  whelk server backup ls <name>
                              The archives a product stored, each with its
                              SHA-256 and the state of each off-host copy.
  whelk server backup restore <name> <peer|s3>
                              Fetch a product's archives from an off-host
                              target, each checked against its SHA-256.
  whelk partner grant         Mint a scoped inference grant for a partner app.
      --partner <name>          Required.
      --model <id>              A concrete model the grant may call, the
                                <upstream>/<model> form GET /v1/models prints,
                                not a virtual whelk/<task> route. Repeatable,
                                and required: a grant with no model can call
                                none.
      --rate <n>                Requests a minute. Default 0, which is no
                                limit.
      --expires <secs>          Seconds until it lapses. Default 86400, max
                                2592000 (30 days).
      --renewable               Let the partner app exchange the grant for a
                                new one before it lapses. A renewable grant
                                lasts until you revoke it.
  whelk partner grants        The renewable grants that are live, by id.
  whelk partner revoke <id>   Revoke a renewable grant. The partner app loses
                              access at once and cannot renew.
  whelk plugin check <file>   Read a plugin manifest the way a server would:
                              its id, transport, tools, what it needs, and the
                              tier it installs at. WHELK_PLUGIN_ROOTS decides
                              verified. A manifest a server would refuse is
                              refused here, by name.
  whelk plugin sign <file>    Sign a manifest with an Ed25519 seed read from a
      --key <path>              file, never an argument, and print it signed;
      --out <file>              --out writes it there instead. Prints the
                                public key to list in WHELK_PLUGIN_ROOTS.
  whelk server install        Install Whelk Server as a service, so it survives a
                              reboot. --binary <path> names the server binary;
                              without it the one beside this binary is used, or
                              the signed release and its llama-server are
                              fetched to ~/.local/bin and verified first, the
                              way `whelk server update` does.
      --model <owner/name>      Pull this model and check it. The server serves
                                a GGUF model with the llama-server it carries.
                                An engine you install serves other models:
                                mlx_lm.server, ds4-server, or the
                                WHELK_MODEL_HOST_COMMAND engine.
                                `certified` takes the model certified for this
                                machine's memory.
      --host <address>          Listen where a phone reaches this machine,
                                and end with a pairing code for it.
      --auto-update             Turn on the daily update timer. It stays on
                                when you install again.
      --workspace <dir>         The directory a paired device's Work runs in.
                                It is made when missing, and the pairing code
                                carries it, so arming asks for no path.
  whelk server pair           This server's address and token as a pairing
                              code and a QR, for a phone to scan.
  whelk server connect-agent  Point Codex, OpenCode and Claude Code at this
      --model <id>              server. The command writes the model setting of
      --url <base>              each agent, and saves a backup of the old setting
      --token <token>           first. --model names the model id, which
                                `whelk server model` lists. --url names the
                                server, or the command reads WHELK_SERVER.
                                --token is the bearer the agents send. Codex and
                                OpenCode use the OpenAI-compatible API; Claude
                                Code uses the Anthropic Messages API ingress.
  whelk server revert-agent   Restore the model setting of Codex, OpenCode and
                              Claude Code from the backup that `connect-agent`
                              saved.
  whelk server uninstall      Remove the service. The record is untouched.
  whelk server update         Update Whelk Server, its llama-server and the whelk
                                CLI it ships with, to the
      --check                   Report whether a newer release exists. Change
                                nothing. --json prints the report.
      --force                   latest release, and restart it. --force skips
                                the version check and the check for a live
                                loop. WHELK_SERVER_CHANNEL names the channel:
                                live, beta or nightly.
  whelk server logs           What the service wrote, one timed line per
      --follow                  request and per event, in this machine's time
      --level <level>           zone. --follow prints new lines as they come.
      --since <span|time>       --level keeps that level and worse (error,
      --grep <text>             warn, info, debug). --since takes 10m, 2h, 1d
                                or a time. --grep keeps lines that contain
                                the text. --json prints one object per line.

  whelk server net status     Whether this server runs a private network, and the
                              public key its clients are given.
  whelk server net enable     Build the network: mint a key, write the interface,
      --endpoint <host:port>    bring it up, and set what the server reads. The
      --port <number>           endpoint is the address your devices reach this
      --managed                 machine on. The interface needs sudo to come up.
                                With --managed the server brings the interface up
                                itself on every start: this grants it that, sets
                                the endpoint, and leaves the key to the server.
  whelk server net disable    Take it down. The key is kept, so turning it on
                              again keeps this server's identity.

  whelk push enable           Turn the wake path on. Both flags are required,
      --url <relay>             because one without the other is off.
      --token <shared>
  whelk push disable          Turn it off.

  These five act on files on this machine and answer in sentences. --json is
  for the commands that carry a server's own answer, and there is none here.

  whelk pair                  This device's roster as a pairing code, and a QR
                              of it to scan.
  whelk pair accept <code>    Write the servers a pairing code carries into this
                              device's record: the terminal's way to be paired.

  whelk relay status          Is the wake relay reachable, and does it refuse
                              a call that has no token.
  whelk relay devices         Every device this server will wake.
  whelk relay devices rm <t>  Forget one, so the server stops waking it.

  whelk version               This binary and the core it carries.

  whelk loop status <id>      Whether a loop runs, and what bounds it.
  whelk loop start <id>       Arm a continuous loop on a session.
      --prompt <text>           What the loop works on. Required.
      --iterations <n>          Turns it may take, 1 to 1000. Required.
      --done <marker>           Stop early when the answer contains this.
  whelk loop stop <id>        Stop a running loop.

  whelk schedule status <id>  Whether a schedule is set, and what bounds it.
  whelk schedule set <id>     Run a prompt on an interval.
      --prompt <text>           What it runs. Required.
      --every <seconds>         10 to 86400. Required.
      --iterations <n>          Turns per run.
  whelk schedule clear <id>   Cancel a schedule.

  whelk connectors ls <id>            This session's connectors, and their state.
  whelk connectors enable <id> <c>    Turn one on for this session.
  whelk connectors disable <id> <c>   Turn one off.
  whelk connectors auth <c>           Where to connect one. Opened on the server.
  whelk connectors disconnect <c>     Forget a connector's credential.
  whelk connectors access <c> <a>     Set read or write. Read hides each write tool.

  whelk memory ls                     The memories the agent stored on this server.
  whelk memory forget <id>            Forget a memory, and anything derived from it.

  whelk style show                    The writing-style profile built from your sent mail.
  whelk style set                     Replace the profile with the guidance on stdin.
  whelk style rebuild                 Build the profile again from your sent mail.
  whelk style forget                  Delete the writing-style profile.

  --json                      The server's own answer as JSON, for a script.
                              Without it, most verbs answer in sentences.
                              server license activate, server license refresh and
                              server roster rm print the server's answer as JSON.

The server is WHELK_SERVER, or the server's own WHELK_SERVER_HOST and
WHELK_SERVER_PORT (what its env file carries, so a service on the server's
machine reaches it),
or the first Whelk Server on this device's roster. The token is WHELK_TOKEN, or
WHELK_SERVER_TOKEN, or the key this device already holds for that server.
";

fn hub_from_environment() -> Result<hub::Hub, String> {
    let named = std::env::var("WHELK_SERVER")
        .ok()
        .filter(|it| !it.is_empty());
    let row = roster_row(whelk_record::store::KIND_WHELK_HUB);
    match hub_base(named, hub_from_server_env(), row.as_ref()) {
        Ok(base) => Ok(hub::Hub {
            base,
            token: token_for(row.as_ref()),
        }),
        Err(why) => operate::installed_hub()
            .map(|(base, token)| hub::Hub {
                base,
                token: token_for(None).or(token),
            })
            .ok_or(why),
    }
}

fn connect_agent(options: &Parsed<'_>) -> Result<(), String> {
    let model = options.option("model").ok_or(
        "Name the model with --model <id>. Run `whelk server model` to see the ids this server serves.",
    )?;
    let (base, hub_token) = match options.option("url").or(options.option("endpoint")) {
        Some(url) => (url.to_string(), None),
        None => {
            let hub = hub_from_environment()?;
            (hub.base, hub.token)
        }
    };
    let token = options.option("token").map(str::to_string).or(hub_token);
    coding_agent::connect(&base, model, token.as_deref())
}

/// Where the hub is, in the order the refusal names: WHELK_SERVER, then the
/// server's own env names, then the first Whelk Server row in the record.
fn hub_base(
    named: Option<String>,
    server_env: Option<String>,
    row: Option<&whelk_record::store::Server>,
) -> Result<String, String> {
    named
        .or(server_env)
        .or_else(|| row.map(|server| server.base_url.clone()))
        .ok_or_else(|| {
            "No Whelk Server is set. Set WHELK_SERVER, or run where the server's WHELK_SERVER_HOST and WHELK_SERVER_PORT \
             are set, or add one on a client that shares this device's record, or install one \
             here with `whelk server install`."
                .to_string()
        })
}

/// The server's own address, from the names its env file carries. A oneshot
/// under systemd reads that file and nothing else, so this is how an unattended
/// update reaches the server it is about to restart. A bind on 0.0.0.0 is
/// reached on loopback; every other bind is reached where it listens.
fn hub_from_server_env() -> Option<String> {
    let host = std::env::var("WHELK_SERVER_HOST")
        .ok()
        .filter(|it| !it.trim().is_empty());
    let port = std::env::var("WHELK_SERVER_PORT")
        .ok()
        .filter(|it| !it.trim().is_empty());
    if host.is_none() && port.is_none() {
        return None;
    }
    Some(server_address(host.as_deref(), port.as_deref()))
}

fn server_address(host: Option<&str>, port: Option<&str>) -> String {
    let host = match host.map(str::trim) {
        None | Some("") | Some("0.0.0.0") => "127.0.0.1",
        Some(host) => host,
    };
    let port = port
        .map(str::trim)
        .filter(|it| !it.is_empty())
        .unwrap_or("41235");
    format!("http://{host}:{port}")
}

fn token_for(row: Option<&whelk_record::store::Server>) -> Option<String> {
    if let Some(named) = std::env::var("WHELK_TOKEN")
        .ok()
        .or_else(|| std::env::var("WHELK_SERVER_TOKEN").ok())
        .filter(|it| !it.is_empty())
    {
        return Some(named);
    }
    let row = row?;
    if !row.has_api_key {
        return None;
    }
    whelk_record::key::server_key(&row.id).ok().flatten()
}

fn roster_row(kind: &str) -> Option<whelk_record::store::Server> {
    let store = open_record().ok()?;
    store
        .servers()
        .ok()?
        .into_iter()
        .find(|server| server.kind == kind)
}

fn open_record() -> Result<whelk_record::store::Store, String> {
    let path = whelk_record::record_path();
    if !path.exists() {
        return Err(format!(
            "this device has no record at {}. Open a Whelk client on it first.",
            path.display()
        ));
    }
    let key = whelk_record::key::database_key()
        .map_err(|_| "the keyring did not answer, so this device's record cannot be opened.")?;
    let mut store = whelk_record::store::Store::open(&path, &key)
        .map_err(|error| format!("this device's record could not be opened: {error}"))?;
    store.adopt_device_key(whelk_record::key::device_key_bytes().ok());
    let _ = whelk_record::key::forget_legacy_license();
    Ok(store)
}

fn version(json: bool) -> Result<(), Problem> {
    let core = whelk_core::whelk_core_version();
    let mine = env!("CARGO_PKG_VERSION");
    if json {
        say(&serde_json::json!({ "whelk": mine, "core": core }));
    } else {
        println!("whelk {mine}, core {core}");
    }
    Ok(())
}

const SKILL_MD: &str = include_str!("../skills/whelk-sessions/SKILL.md");

fn skill_body() -> &'static str {
    if let Some(rest) = SKILL_MD.strip_prefix("---\n") {
        if let Some(end) = rest.find("\n---\n") {
            return rest[end + 5..].trim_start_matches('\n');
        }
    }
    SKILL_MD
}

fn skill(json: bool) -> Result<(), Problem> {
    let body = skill_body();
    if json {
        say(&serde_json::json!({ "skill": body }));
    } else {
        print!("{body}");
    }
    Ok(())
}

fn sessions_new(options: &Parsed<'_>, json: bool) -> Result<(), Problem> {
    let mut body = serde_json::Map::new();
    for (flag, key) in [
        ("model", "model"),
        ("endpoint", "model_endpoint"),
        ("workspace", "workspace"),
        ("system-prompt", "system_prompt"),
        ("policy", "policy"),
    ] {
        if let Some(value) = options.option(flag).filter(|value| !value.is_empty()) {
            body.insert(
                key.to_string(),
                serde_json::Value::String(value.to_string()),
            );
        }
    }
    if let Some(remote) = options.option("git").filter(|value| !value.is_empty()) {
        let mut git = serde_json::Map::new();
        git.insert(
            "remote".to_string(),
            serde_json::Value::String(remote.to_string()),
        );
        for (flag, key) in [("base", "base"), ("branch", "branch")] {
            if let Some(value) = options.option(flag).filter(|value| !value.is_empty()) {
                git.insert(
                    key.to_string(),
                    serde_json::Value::String(value.to_string()),
                );
            }
        }
        body.insert("git".to_string(), serde_json::Value::Object(git));
    }
    let answer = hub_from_environment()?
        .post("/session", serde_json::Value::Object(body))
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        let id = answer
            .get("session_id")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        println!("Started session {id}. Steer it with: whelk sessions steer {id} <message>");
    }
    Ok(())
}

fn sessions_steer(id: &str, rest: &[&str], json: bool) -> Result<(), Problem> {
    let text = rest.join(" ");
    if text.trim().is_empty() {
        return Err(Problem::Usage(
            "whelk sessions steer <id> <message>: name the task or the next instruction to send."
                .to_string(),
        ));
    }
    let answer = hub_from_environment()?
        .post(
            &format!("/session/{id}/message"),
            serde_json::json!({ "text": text }),
        )
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        println!("Sent. Wait for the turn with: whelk sessions wait {id}");
    }
    Ok(())
}

fn sessions_wait(id: &str, json: bool) -> Result<(), Problem> {
    let hub = hub_from_environment()?;
    loop {
        let answer = hub
            .get(&format!("/session/{id}"))
            .map_err(|error| error.to_string())?;
        let status = answer
            .get("status")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        if status != "working" {
            if json {
                say(&answer);
            } else {
                println!("Session {id} is {}.", status.replace('_', " "));
            }
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
}

fn server_logs(options: &Parsed<'_>) -> Result<(), Problem> {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as i64)
        .unwrap_or(0);
    let filter = server_logs::Filter::from_options(
        options.option("level"),
        options.option("since"),
        options.option("grep"),
        options.json,
        now_ms,
    )
    .map_err(Problem::Usage)?;
    operate::logs(options.follow, &filter).map_err(Problem::Failed)
}

fn hub_update_check(options: &Parsed<'_>, json: bool) -> Result<(), Problem> {
    let running = options.option("running").map(str::to_string).or_else(|| {
        hub_from_environment()
            .ok()
            .and_then(|hub| hub.get("/app").ok())
            .and_then(|app| {
                app.get("version")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
            })
    });
    let report = operate::update_check(running.as_deref()).map_err(Problem::Failed)?;
    if json {
        say(&report);
    } else {
        println!("{}", operate::describe_update_check(&report));
    }
    Ok(())
}

fn hub_update(options: &Parsed<'_>) -> Result<(), Problem> {
    operate::adopt_old_settings().map_err(Problem::Failed)?;
    let hub = hub_from_environment().ok();
    let running = hub
        .as_ref()
        .and_then(|hub| hub.get("/app").ok())
        .and_then(|app| {
            app.get("version")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        });
    let loops = match hub.as_ref().map(|hub| hub.get("/vitals")) {
        Some(Ok(vitals)) => vitals
            .get("loops")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
        _ if options.force => 0,
        _ => {
            return Err(Problem::Failed(
                "Could not reach Whelk Server to check for running loops, and the update \
                 restarts it. Start the server so the check can run, or re-run with --force \
                 to update without it."
                    .to_string(),
            ));
        }
    };
    // After the restart the new binary has to answer before the old one is let
    // go. A signed build that does not start is still a broken server.
    let probe = || -> Result<(), String> {
        let hub = hub_from_environment()?;
        let mut last = String::new();
        for _ in 0..20 {
            match hub.get("/app") {
                Ok(_) => return Ok(()),
                Err(why) => last = why.to_string(),
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        Err(format!(
            "the restarted server did not answer /app within 20s: {last}"
        ))
    };
    operate::update(options.force, running.as_deref(), loops, &probe).map_err(Problem::Failed)
}

fn stack_check(dir: Option<&str>, json: bool) -> Result<(), Problem> {
    let output = operate::server_stack("check", dir).map_err(Problem::Failed)?;
    if !output.status.success() {
        return Err(Problem::Failed(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).map_err(|why| {
        Problem::Failed(format!(
            "whelk-server stack check did not print a stack report ({why}). Update Whelk Server with `whelk server update`."
        ))
    })?;
    if json {
        say(&report);
    } else {
        println!("{}", describe::answer("/stack", &report));
    }
    Ok(())
}

fn stack_export(dir: Option<&str>) -> Result<(), Problem> {
    let output = operate::server_stack("export", dir).map_err(Problem::Failed)?;
    print!("{}", String::from_utf8_lossy(&output.stdout));
    if output.status.success() {
        Ok(())
    } else {
        Err(Problem::Failed(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ))
    }
}

fn memory_ls(json: bool) -> Result<(), Problem> {
    let hub = hub_from_environment().map_err(Problem::Failed)?;
    let answer = hub
        .get("/admin/connectors/memory/entries")
        .map_err(|error| Problem::Failed(error.to_string()))?;
    if json {
        say(&answer);
        return Ok(());
    }
    let entries = answer["entries"].as_array().cloned().unwrap_or_default();
    if entries.is_empty() {
        println!("No memories yet.");
        return Ok(());
    }
    for entry in &entries {
        let id = entry["id"].as_u64().unwrap_or(0);
        let text = entry["text"].as_str().unwrap_or("");
        let derived = if entry
            .get("parent_id")
            .and_then(serde_json::Value::as_u64)
            .is_some()
        {
            " (derived)"
        } else {
            ""
        };
        let tags = entry["tags"]
            .as_array()
            .map(|tags| {
                tags.iter()
                    .filter_map(serde_json::Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let tags = if tags.is_empty() {
            String::new()
        } else {
            format!(" [{tags}]")
        };
        println!("{id:>4}  {text}{tags}{derived}");
    }
    Ok(())
}

fn memory_forget(id: &str, json: bool) -> Result<(), Problem> {
    let id: u64 = id
        .parse()
        .map_err(|_| Problem::Usage(format!("the memory id must be a number, not `{id}`.")))?;
    let hub = hub_from_environment().map_err(Problem::Failed)?;
    let answer = hub
        .delete(&format!("/admin/connectors/memory/entries/{id}"))
        .map_err(|error| Problem::Failed(error.to_string()))?;
    if json {
        say(&answer);
        return Ok(());
    }
    let removed = answer["removed"].as_array().cloned().unwrap_or_default();
    if removed.is_empty() {
        println!("No memory with id {id}.");
    } else {
        let derived = removed.len() - 1;
        if derived == 0 {
            println!("Forgot id {id}.");
        } else {
            println!("Forgot id {id} and {derived} derived.");
        }
    }
    Ok(())
}

fn style_show(json: bool) -> Result<(), Problem> {
    let hub = hub_from_environment().map_err(Problem::Failed)?;
    let answer = hub
        .get("/admin/connectors/style-profile")
        .map_err(|error| Problem::Failed(error.to_string()))?;
    if json {
        say(&answer);
        return Ok(());
    }
    if !answer["enabled"].as_bool().unwrap_or(false) {
        println!(
            "The writing-style profile is off. Set WHELK_SERVER_STYLE_PROFILE on this server to turn it on."
        );
    }
    match answer["profile"].as_str() {
        Some(profile) => {
            let sample = answer["sample_size"].as_u64().unwrap_or(0);
            if answer["edited"].as_bool().unwrap_or(false) {
                println!("Edited style guidance.");
            } else if let Some(at) = answer["built_at"].as_str() {
                println!("Built {at} from {sample} sent messages.");
            } else {
                println!("Built from {sample} sent messages.");
            }
            println!();
            println!("{profile}");
        }
        None => println!(
            "No writing-style profile yet. Run `whelk style rebuild` to build one from your sent mail."
        ),
    }
    Ok(())
}

fn style_set(json: bool) -> Result<(), Problem> {
    use std::io::Read;
    let mut profile = String::new();
    std::io::stdin()
        .read_to_string(&mut profile)
        .map_err(|error| {
            Problem::Failed(format!(
                "stdin could not be read: {error}. Send the style guidance as UTF-8 text."
            ))
        })?;
    if profile.trim().is_empty() {
        return Err(Problem::Usage(
            "stdin held no guidance. Send the style guidance on stdin, for example `whelk style set < style.txt`."
                .to_string(),
        ));
    }
    let hub = hub_from_environment().map_err(Problem::Failed)?;
    let answer = hub
        .post(
            "/admin/connectors/style-profile",
            serde_json::json!({ "profile": profile.trim() }),
        )
        .map_err(|error| Problem::Failed(error.to_string()))?;
    if json {
        say(&answer);
        return Ok(());
    }
    println!("Saved your writing-style profile.");
    Ok(())
}

fn style_rebuild(json: bool) -> Result<(), Problem> {
    let hub = hub_from_environment().map_err(Problem::Failed)?;
    let answer = hub
        .post_slowly(
            "/admin/connectors/style-profile/rebuild",
            serde_json::json!({}),
        )
        .map_err(|error| Problem::Failed(error.to_string()))?;
    if json {
        say(&answer);
        return Ok(());
    }
    let built = answer["built"].as_u64().unwrap_or(0);
    println!("Built the profile from {built} sent messages.");
    Ok(())
}

fn style_forget(json: bool) -> Result<(), Problem> {
    let hub = hub_from_environment().map_err(Problem::Failed)?;
    let answer = hub
        .delete("/admin/connectors/style-profile")
        .map_err(|error| Problem::Failed(error.to_string()))?;
    if json {
        say(&answer);
        return Ok(());
    }
    println!("Deleted the writing-style profile.");
    Ok(())
}

fn hub_get(path: &str, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .get(path)
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        println!("{}", describe::answer(path, &answer));
    }
    Ok(())
}

/// Sentences for the answers `hub_get` carries: what a person reads at a
/// terminal, with `--json` staying the server's own answer for a script.
mod describe {
    use serde_json::Value;

    pub fn answer(path: &str, answer: &Value) -> String {
        let route = path.trim_start_matches('/');
        let segments: Vec<&str> = route.split('/').collect();
        match segments.as_slice() {
            ["vitals"] => vitals(answer),
            ["digest"] => digest(answer),
            ["session", _, "loop"] => loop_status(answer),
            ["session", _, "schedule"] => schedule(answer),
            ["session", _, "connectors"] => connectors(answer),
            ["session", _] => session(answer),
            ["stack"] => stack(answer),
            _ => fields(answer),
        }
    }

    fn vitals(v: &Value) -> String {
        let mut lines = Vec::new();
        match (v["load"].as_array(), v["cores"].as_u64()) {
            (Some(load), Some(cores)) if load.len() == 3 => lines.push(format!(
                "Load {:.2} {:.2} {:.2} over {cores} cores.",
                load[0].as_f64().unwrap_or(0.0),
                load[1].as_f64().unwrap_or(0.0),
                load[2].as_f64().unwrap_or(0.0)
            )),
            (Some(load), None) if load.len() == 3 => lines.push(format!(
                "Load {:.2} {:.2} {:.2}.",
                load[0].as_f64().unwrap_or(0.0),
                load[1].as_f64().unwrap_or(0.0),
                load[2].as_f64().unwrap_or(0.0)
            )),
            _ => {}
        }
        if let (Some(total), Some(free)) = (v["memory_total"].as_u64(), v["memory_free"].as_u64()) {
            lines.push(format!("Memory {} free of {}.", bytes(free), bytes(total)));
        }
        if let Some(uptime) = v["uptime"].as_u64() {
            lines.push(format!("Up {}.", duration(uptime)));
        }
        if let Some(thermal) = v["thermal_pressure"].as_str() {
            lines.push(format!("Thermal pressure {thermal}."));
        }
        lines.push(format!(
            "{} session(s) alive, {} looping.",
            v["sessions"].as_u64().unwrap_or(0),
            v["loops"].as_u64().unwrap_or(0)
        ));
        lines.join("\n")
    }

    fn digest(v: &Value) -> String {
        let sessions = v["sessions"].as_array().cloned().unwrap_or_default();
        if sessions.is_empty() {
            return "No session did anything while you were away.".to_string();
        }
        let mut lines = vec![format!(
            "{} session(s): {} waiting on you, {} quiet.",
            sessions.len(),
            v["awaiting_you"].as_u64().unwrap_or(0),
            v["quiet"].as_u64().unwrap_or(0)
        )];
        for s in sessions {
            let mut line = format!(
                "  {}  {}: {} turn(s), {} tool call(s) ({} failed), {} error(s)",
                short(s["session_id"].as_str().unwrap_or("?")),
                s["workspace"].as_str().unwrap_or("?"),
                s["turns"].as_u64().unwrap_or(0),
                s["tools_run"].as_u64().unwrap_or(0),
                s["tools_failed"].as_u64().unwrap_or(0),
                s["errors"].as_u64().unwrap_or(0)
            );
            if s["awaiting_you"].as_bool().unwrap_or(false) {
                line.push_str(", waiting on you");
            }
            line.push('.');
            if let Some(word) = s["last_word"].as_str() {
                line.push_str(&format!("\n    Last said: {word}"));
            }
            lines.push(line);
        }
        lines.join("\n")
    }

    fn loop_status(v: &Value) -> String {
        let active = v["active"].as_bool().unwrap_or(false);
        let mut lines = Vec::new();
        if active {
            lines.push(format!(
                "A loop is running: {} of {} iteration(s) left.",
                v["remaining"].as_u64().unwrap_or(0),
                v["total"].as_u64().unwrap_or(0)
            ));
        } else {
            lines.push(match v["last_exit"].as_str() {
                Some(exit) => format!("No loop is running. The last one ended: {exit}."),
                None => "No loop is running, and none has run on this session.".to_string(),
            });
        }
        lines.push(format!(
            "Tools {}, connectors {}.",
            scope(&v["allowed_tools"]),
            scope(&v["allowed_connectors"])
        ));
        if let Some(stuck) = v["stuck_for"].as_u64().filter(|n| *n > 0) {
            lines.push(format!("{stuck} iteration(s) in a row changed nothing."));
        }
        if let Some(tripped) = v["tripped_tools"].as_array().filter(|t| !t.is_empty()) {
            lines.push(format!(
                "Cut off for this run after failing the same way: {}.",
                names(tripped)
            ));
        }
        let spent = v["spent_micros"].as_u64().unwrap_or(0);
        match (
            v["loop_spent_micros"].as_u64(),
            v["spend_cap_micros"].as_u64(),
        ) {
            (Some(loop_spent), Some(cap)) => lines.push(format!(
                "Spent {} this loop of a {} cap; {} over the session's life.",
                dollars(loop_spent),
                dollars(cap),
                dollars(spent)
            )),
            (Some(loop_spent), None) => lines.push(format!(
                "Spent {} this loop, uncapped; {} over the session's life.",
                dollars(loop_spent),
                dollars(spent)
            )),
            _ => lines.push(format!("Spent {} over the session's life.", dollars(spent))),
        }
        lines.join("\n")
    }

    fn schedule(v: &Value) -> String {
        if !v["active"].as_bool().unwrap_or(false) {
            return "No schedule is set on this session.".to_string();
        }
        format!(
            "Runs every {}, {} iteration(s) per run. Tools {}, connectors {}.",
            duration(v["interval_secs"].as_u64().unwrap_or(0)),
            v["max_iterations"].as_u64().unwrap_or(1),
            scope(&v["allowed_tools"]),
            scope(&v["allowed_connectors"])
        )
    }

    fn connectors(v: &Value) -> String {
        let rows = v["connectors"].as_array().cloned().unwrap_or_default();
        if rows.is_empty() {
            return "This server offers no connectors.".to_string();
        }
        rows.iter()
            .map(|c| {
                format!(
                    "  {:<3} {}  ({}){}{}",
                    if c["enabled"].as_bool().unwrap_or(false) {
                        "on"
                    } else {
                        "off"
                    },
                    c["display_name"]
                        .as_str()
                        .or(c["id"].as_str())
                        .unwrap_or("?"),
                    c["id"].as_str().unwrap_or("?"),
                    if c["badged"].as_bool().unwrap_or(false) {
                        ""
                    } else {
                        ", brought"
                    },
                    match c["auth"].as_str() {
                        Some("not_required") | None => String::new(),
                        Some(auth) => format!(", {}", auth.replace('_', " ")),
                    } + &c["access"]
                        .as_str()
                        .map(|access| format!(
                            ", {}",
                            whelk_core::connector_egress::access_label(access)
                        ))
                        .unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn session(v: &Value) -> String {
        let mut lines = vec![format!(
            "Session {} in {}, thinking with {}: {} turn(s).",
            short(v["session_id"].as_str().unwrap_or("?")),
            v["workspace"].as_str().unwrap_or("?"),
            v["model"]
                .as_str()
                .filter(|m| !m.is_empty())
                .unwrap_or("the server's default"),
            v["turns"].as_u64().unwrap_or(0)
        )];
        if v["looping"].as_bool().unwrap_or(false) {
            lines.push(format!(
                "Looping: {} of {} iteration(s) left.",
                v["loop_remaining"].as_u64().unwrap_or(0),
                v["loop_total"].as_u64().unwrap_or(0)
            ));
        }
        if v["scheduled"].as_bool().unwrap_or(false) {
            lines.push(format!(
                "Scheduled every {}.",
                duration(v["interval_secs"].as_u64().unwrap_or(0))
            ));
        }
        if v["awaiting_you"].as_bool().unwrap_or(false) {
            lines.push("Waiting on you.".to_string());
        }
        if let Some(by) = v["created_by"].as_str() {
            lines.push(format!("Opened by {by}."));
        }
        lines.join("\n")
    }

    fn stack(v: &Value) -> String {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        let mut lines = vec![match v["dir_named_by"].as_str() {
            Some(named_by) => format!("Stack directory: {} ({named_by}).", text(&v["dir"])),
            None => format!("Stack directory: {} (the default).", text(&v["dir"])),
        }];
        lines.push(format!("Files: {}.", scalar(&v["files"])));
        lines.push(text(&v["precedence"]));
        let mut file = String::new();
        for item in v["items"].as_array().into_iter().flatten() {
            if item["file"].as_str() != Some(file.as_str()) {
                file = text(&item["file"]);
                lines.push(String::new());
                lines.push(file.clone());
            }
            let value = match (&item["value"], item["withheld"].as_bool()) {
                (_, Some(true)) => "set, and withheld".to_string(),
                (Value::Null, _) => format!("default: {}", text(&item["default"])),
                (Value::Bool(on), _) => if *on { "on" } else { "off" }.to_string(),
                (value, _) => scalar(value),
            };
            lines.push(format!(
                "  {:<28} {value}  ({}, {})",
                text(&item["key"]),
                text(&item["source"]),
                text(&item["env"])
            ));
        }
        let rungs = &v["rungs"];
        lines.push(String::new());
        lines.push(format!(
            "{} (version {}): the default rung is {} ({}).",
            text(&rungs["file"]),
            rungs["version"],
            text(&rungs["default"]),
            text(&rungs["default_source"])
        ));
        for rung in rungs["table"].as_array().into_iter().flatten() {
            lines.push(format!(
                "  {:<28} parks {}  ({})",
                text(&rung["rung"]),
                scalar(&rung["parks"]),
                text(&rung["source"])
            ));
        }
        for shadow in v["shadowed"].as_array().into_iter().flatten() {
            lines.push(format!("Shadowed: {}", text(shadow)));
        }
        lines.join("\n")
    }

    fn fields(v: &Value) -> String {
        match v.as_object() {
            Some(map) => sorted(map)
                .into_iter()
                .map(|(key, value)| format!("{key}: {}", scalar(value)))
                .collect::<Vec<_>>()
                .join("\n"),
            None => scalar(v),
        }
    }

    fn scalar(v: &Value) -> String {
        match v {
            Value::Null => "none".to_string(),
            Value::Bool(b) => if *b { "yes" } else { "no" }.to_string(),
            Value::Number(n) => n.to_string(),
            Value::String(s) => s.clone(),
            Value::Array(items) => {
                if items.is_empty() {
                    "none".to_string()
                } else {
                    items.iter().map(scalar).collect::<Vec<_>>().join(", ")
                }
            }
            Value::Object(map) => sorted(map)
                .into_iter()
                .map(|(key, value)| format!("{key} {}", scalar(value)))
                .collect::<Vec<_>>()
                .join("; "),
        }
    }

    fn sorted(map: &serde_json::Map<String, Value>) -> Vec<(&String, &Value)> {
        let mut entries: Vec<_> = map.iter().collect();
        entries.sort_by(|a, b| a.0.cmp(b.0));
        entries
    }

    fn scope(v: &Value) -> String {
        match v.as_array() {
            None => "unrestricted".to_string(),
            Some(items) if items.is_empty() => "none".to_string(),
            Some(items) => names(items),
        }
    }

    fn names(items: &[Value]) -> String {
        items
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn short(id: &str) -> String {
        id.chars().take(8).collect()
    }

    fn bytes(n: u64) -> String {
        const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
        const MIB: f64 = 1024.0 * 1024.0;
        let n = n as f64;
        if n >= GIB {
            format!("{:.1} GiB", n / GIB)
        } else {
            format!("{:.0} MiB", n / MIB)
        }
    }

    pub fn duration(secs: u64) -> String {
        let (days, hours, minutes) = (secs / 86_400, (secs % 86_400) / 3_600, (secs % 3_600) / 60);
        if days > 0 {
            format!("{days}d {hours}h")
        } else if hours > 0 {
            format!("{hours}h {minutes}m")
        } else if minutes > 0 {
            format!("{minutes}m")
        } else {
            format!("{secs}s")
        }
    }

    fn dollars(micros: u64) -> String {
        format!("${:.4}", micros as f64 / 1_000_000.0)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use serde_json::json;

        #[test]
        fn vitals_read_as_sentences_and_omit_what_the_platform_did_not_answer() {
            let text = answer(
                "/vitals",
                &json!({ "load": [0.5, 0.25, 0.125], "cores": 8, "memory_total": 17179869184u64,
                         "memory_free": 4294967296u64, "uptime": 90061, "sessions": 2, "loops": 1 }),
            );
            assert_eq!(
                text,
                "Load 0.50 0.25 0.12 over 8 cores.\nMemory 4.0 GiB free of 16.0 GiB.\nUp 1d 1h.\n2 session(s) alive, 1 looping."
            );
            assert!(
                !text.contains("Thermal"),
                "an omitted field is not zeroed: {text}"
            );
        }

        #[test]
        fn a_loop_that_is_not_running_says_how_the_last_one_ended() {
            let text = answer(
                "/session/abc/loop",
                &json!({ "active": false, "remaining": 0, "total": 0, "allowed_tools": null,
                         "allowed_connectors": [], "stuck_for": 0, "tripped_tools": ["bash"],
                         "last_exit": "done", "spent_micros": 2500000, "spend_cap_micros": null,
                         "loop_spent_micros": null }),
            );
            assert!(
                text.starts_with("No loop is running. The last one ended: done."),
                "{text}"
            );
            assert!(
                text.contains("Tools unrestricted, connectors none."),
                "{text}"
            );
            assert!(
                text.contains("Cut off for this run after failing the same way: bash."),
                "{text}"
            );
            assert!(
                text.ends_with("Spent $2.5000 over the session's life."),
                "{text}"
            );
        }

        #[test]
        fn the_digest_leads_with_who_is_waiting() {
            let text = answer(
                "/digest",
                &json!({ "sessions": [{ "session_id": "s1234567890", "workspace": "/w", "turns": 3,
                         "tools_run": 4, "tools_failed": 1, "awaiting_you": true, "errors": 0,
                         "last_word": "Ready when you are." }], "quiet": 0, "awaiting_you": 1 }),
            );
            assert!(
                text.starts_with("1 session(s): 1 waiting on you, 0 quiet."),
                "{text}"
            );
            assert!(text.contains("s1234567  /w: 3 turn(s), 4 tool call(s) (1 failed), 0 error(s), waiting on you."), "{text}");
            assert!(text.ends_with("Last said: Ready when you are."), "{text}");
        }

        #[test]
        fn an_unknown_shape_is_still_lines_rather_than_json() {
            let text = answer(
                "/config",
                &json!({ "bind": "127.0.0.1:41235", "token": { "present": true, "insecure": false } }),
            );
            assert_eq!(
                text,
                "bind: 127.0.0.1:41235\ntoken: insecure no; present yes"
            );
        }
    }
}

fn license_activate(options: &Parsed<'_>, json: bool) -> Result<(), Problem> {
    let license = options
        .option("license")
        .map(|value| value.to_string())
        .ok_or_else(|| Problem::Failed("pass --license with the Enterprise license".to_string()))?;
    let mut body = serde_json::json!({ "license": license });
    if let Some(pull_token) = options
        .option("pull-token")
        .filter(|value| !value.is_empty())
    {
        body["pull_token"] = serde_json::json!(pull_token);
    }
    let answer = hub_from_environment()?
        .post("/license", body)
        .map_err(|error| error.to_string())?;
    render(&answer, json);
    Ok(())
}

fn license_refresh(options: &Parsed<'_>, json: bool) -> Result<(), Problem> {
    let license = options
        .option("license")
        .map(|value| value.to_string())
        .ok_or_else(|| Problem::Failed("pass --license with the refreshed token".to_string()))?;
    let answer = hub_from_environment()?
        .post("/license", serde_json::json!({ "license": license }))
        .map_err(|error| error.to_string())?;
    render(&answer, json);
    Ok(())
}

fn model_target(target: &str) -> (&str, &str) {
    match target.split_once('@') {
        Some((repo, revision)) if !revision.is_empty() => (repo, revision),
        Some((repo, _)) => (repo, "main"),
        None => (target, "main"),
    }
}

fn model_pull(target: &str, json: bool) -> Result<(), Problem> {
    let (repo, revision) = model_target(target);
    let answer = hub_from_environment()?
        .post(
            "/admin/models/pull",
            serde_json::json!({ "repo": repo, "revision": revision }),
        )
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        println!("The server is pulling {repo} at {revision}. Watch it with `whelk server model`.");
    }
    Ok(())
}

fn model_host_line(report: &serde_json::Value) -> Option<String> {
    let field = |key: &str| report.get(key).and_then(serde_json::Value::as_str);
    let state = field("state")?;
    if state == "off" {
        return None;
    }
    let model = field("model").unwrap_or("its configured model");
    let engine = field("engine")
        .map(|engine| format!(" with the {engine} engine"))
        .unwrap_or_default();
    let reason = field("reason")
        .map(|reason| format!(". {reason}"))
        .unwrap_or_default();
    Some(format!("Model host: {model}{engine}, {state}{reason}"))
}

fn tier_phrase(tier: &serde_json::Value) -> Option<String> {
    let gb = tier.get("gb")?.as_u64()?;
    let kind = match tier.get("memory")?.as_str()? {
        "unified" => "of unified memory on Apple silicon",
        _ => "of GPU memory",
    };
    Some(format!("{gb} GB or more {kind}"))
}

fn certified_line(report: &serde_json::Value) -> Option<String> {
    let Some(entry) = report.get("certified").filter(|entry| entry.is_object()) else {
        return report
            .get("reason")
            .and_then(serde_json::Value::as_str)
            .map(|reason| format!("Certified model: none, because {reason}"));
    };
    let field = |value: &serde_json::Value, key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let eval = entry.get("eval").cloned().unwrap_or_default();
    Some(format!(
        "Certified model for {}: {} at {}, license {}, engine {}. Certified by {} on {}: {}. Serve it with WHELK_MODEL_HOST_MODEL=certified.",
        report
            .get("tier")
            .and_then(tier_phrase)
            .unwrap_or_else(|| "this machine".to_string()),
        field(entry, "repo"),
        field(entry, "revision"),
        field(entry, "license"),
        field(entry, "engine"),
        field(&eval, "task"),
        field(&eval, "date"),
        field(&eval, "result"),
    ))
}

fn model_list(json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .get("/admin/models")
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
        return Ok(());
    }
    let empty = Vec::new();
    let models = answer
        .get("models")
        .and_then(|v| v.as_array())
        .unwrap_or(&empty);
    let pulls = answer
        .get("pulls")
        .and_then(|v| v.as_array())
        .unwrap_or(&empty);
    let text = |value: &serde_json::Value, key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let number = |value: &serde_json::Value, key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0)
    };
    if let Some(line) = answer.get("host").and_then(model_host_line) {
        println!("{line}");
    }
    if let Some(line) = answer.get("certified").and_then(certified_line) {
        println!("{line}");
    }
    if models.is_empty() {
        println!("No model is pulled yet. Pull one with `whelk server model pull <owner/name>`.");
    }
    for model in models {
        let license = text(model, "license");
        let bytes: u64 = model
            .get("files")
            .and_then(|v| v.as_array())
            .map(|files| files.iter().map(|f| number(f, "size")).sum())
            .unwrap_or(0);
        println!(
            "{}  {}  {bytes} bytes  license {}",
            text(model, "repo"),
            text(model, "commit"),
            if license.is_empty() {
                "not stated".to_string()
            } else {
                license
            }
        );
    }
    for pull in pulls {
        let state = text(pull, "state");
        let error = text(pull, "error");
        println!(
            "pull {}@{}: {state}, {} of {} bytes{}",
            text(pull, "repo"),
            text(pull, "revision"),
            number(pull, "bytes_done"),
            number(pull, "bytes_total"),
            if error.is_empty() {
                String::new()
            } else {
                format!(". {error}")
            }
        );
    }
    Ok(())
}

fn product_lines(answer: &serde_json::Value) -> Vec<String> {
    let text = |value: &serde_json::Value, key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let mut lines = Vec::new();
    let runtime = &answer["runtime"];
    if runtime["available"] == true {
        lines.push(format!(
            "Runtime: {} at {}",
            text(runtime, "kind"),
            text(runtime, "program")
        ));
    } else {
        lines.push(format!(
            "This server can not host products: {}",
            text(runtime, "reason")
        ));
    }
    let mac = &answer["macos_runner"];
    if mac["available"] == true {
        lines.push(format!(
            "macOS runner: {} with the golden image {}, {} of {} VMs in use",
            text(mac, "tool"),
            text(mac, "image"),
            mac["vms_running"].as_u64().unwrap_or(0),
            mac["vms_max"].as_u64().unwrap_or(0)
        ));
    } else if mac["available"] == false {
        lines.push(format!("No macOS runner: {}", text(mac, "reason")));
    }
    let empty = Vec::new();
    let products = answer["products"].as_array().unwrap_or(&empty);
    if products.is_empty() {
        lines.push(
            "No product is hosted yet. Add one with `whelk server product add <file>`.".to_string(),
        );
    }
    for product in products {
        let mut line = format!(
            "{}  {}  started {} time(s)",
            text(product, "name"),
            text(product, "state"),
            product["starts"].as_u64().unwrap_or(0)
        );
        let last_exit = text(product, "last_exit");
        if !last_exit.is_empty() {
            line.push_str(&format!(", last {last_exit}"));
        }
        let reason = text(product, "reason");
        if !reason.is_empty() {
            line.push_str(&format!(". {reason}"));
        }
        lines.push(line);
        let secrets: Vec<String> = product["secrets"]
            .as_array()
            .unwrap_or(&empty)
            .iter()
            .map(|secret| {
                let state = if secret["set"] == true {
                    "set"
                } else {
                    "not set"
                };
                format!("{} {state}", text(secret, "name"))
            })
            .collect();
        if !secrets.is_empty() {
            lines.push(format!("  secrets: {}", secrets.join(", ")));
        }
        for remote in product["mirror"].as_array().unwrap_or(&empty) {
            lines.push(format!("  mirror {}", remote.as_str().unwrap_or("")));
        }
        let relays: Vec<&str> = product["relays"]
            .as_array()
            .unwrap_or(&empty)
            .iter()
            .filter_map(|relay| relay.as_str())
            .collect();
        if !relays.is_empty() {
            lines.push(format!("  relays: {}", relays.join(", ")));
        }
        for delivery in product["deliveries"].as_array().unwrap_or(&empty) {
            lines.push(format!(
                "  lane {} delivered {} to {}:{} (run {})",
                text(delivery, "lane"),
                text(delivery, "sha"),
                text(delivery, "volume"),
                text(delivery, "path"),
                text(delivery, "run")
            ));
        }
    }
    lines
}

fn secret_value(mut input: impl Read, is_terminal: bool) -> Result<String, Problem> {
    if is_terminal {
        return Err(Problem::Failed(
            "send the value on stdin, for example `whelk server secret set <product> <NAME> < value.txt`, so it never shows on the screen or in a command line.".to_string(),
        ));
    }
    let mut value = String::new();
    input.read_to_string(&mut value).map_err(|error| {
        format!("stdin could not be read: {error}. Send the value as UTF-8 text.")
    })?;
    let value = value
        .strip_suffix('\n')
        .map(|rest| rest.strip_suffix('\r').unwrap_or(rest))
        .unwrap_or(&value)
        .to_string();
    if value.is_empty() {
        return Err(Problem::Failed(
            "stdin held no value. Send the secret's value on stdin.".to_string(),
        ));
    }
    Ok(value)
}

fn secret_set(product: &str, name: &str, json: bool) -> Result<(), Problem> {
    let value = secret_value(std::io::stdin(), std::io::stdin().is_terminal())?;
    let answer = hub_from_environment()?
        .post(
            &format!("/admin/products/{product}/secrets/{name}"),
            serde_json::json!({ "value": value }),
        )
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        println!("The server stored {name} for {product} and started its service again.");
    }
    Ok(())
}

fn secret_remove(product: &str, name: &str, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .delete(&format!("/admin/products/{product}/secrets/{name}"))
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        println!("The server removed {name} for {product}.");
    }
    Ok(())
}

fn product_list(json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .get("/admin/products")
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        for line in product_lines(&answer) {
            println!("{line}");
        }
    }
    Ok(())
}

fn product_add(file: &str, json: bool) -> Result<(), Problem> {
    let text = std::fs::read_to_string(file)
        .map_err(|error| format!("could not read {file}: {error}. Check the path."))?;
    let manifest: serde_json::Value = serde_json::from_str(&text).map_err(|error| {
        format!("{file} is not JSON: {error}. docs/products.md has the manifest shape.")
    })?;
    let answer = hub_from_environment()?
        .post("/admin/products", manifest)
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        println!(
            "The server accepted {} and started its service. Watch it with `whelk server product`.",
            answer["product"]["name"].as_str().unwrap_or(file)
        );
    }
    Ok(())
}

fn product_remove(name: &str, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .delete(&format!("/admin/products/{name}"))
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        println!("The server stopped {name} and removed its manifest. Its volumes are kept.");
    }
    Ok(())
}

fn product_log(name: &str, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .get(&format!("/admin/products/{name}/log"))
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        println!("{}", answer["log"].as_str().unwrap_or(""));
    }
    Ok(())
}

fn ingress_lines(answer: &serde_json::Value, now: u64) -> Vec<String> {
    let mut lines = Vec::new();
    match (answer["enabled"] == true, answer["problem"].as_str()) {
        (_, Some(problem)) => lines.push(format!("HTTPS ingress is off: {problem}")),
        (false, None) => lines.push(
            "HTTPS ingress is off. Set WHELK_SERVER_ACME_CHALLENGE to http-01 or dns-01 and restart the server.".to_string(),
        ),
        (true, None) => lines.push(format!(
            "HTTPS ingress on port {}, certificates by {} from {}",
            answer["https_port"],
            answer["challenge"].as_str().unwrap_or(""),
            answer["directory"].as_str().unwrap_or("")
        )),
    }
    for route in answer["routes"].as_array().into_iter().flatten() {
        let certificate = match (route["issued_at"].as_u64(), route["problem"].as_str()) {
            (_, Some(problem)) => format!("no certificate: {problem}"),
            (Some(at), None) => {
                format!("certificate {} day(s) old", now.saturating_sub(at) / 86_400)
            }
            (None, None) => "certificate requested".to_string(),
        };
        lines.push(format!(
            "{}  {} {}  {certificate}",
            route["url"].as_str().unwrap_or(""),
            route["product"].as_str().unwrap_or(""),
            route["port"].as_str().unwrap_or("")
        ));
    }
    lines
}

fn ingress_list(json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .get("/admin/ingress")
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        for line in ingress_lines(&answer, now) {
            println!("{line}");
        }
    }
    Ok(())
}

fn ingress_add(host: &str, product: &str, port: &str, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .post(
            "/admin/ingress",
            serde_json::json!({ "host": host, "product": product, "port": port }),
        )
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        println!(
            "The server serves {product} at {} once Let's Encrypt issues the certificate. Watch it with `whelk server ingress`.",
            answer["url"].as_str().unwrap_or(host)
        );
    }
    Ok(())
}

fn ingress_remove(host: &str, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .delete(&format!("/admin/ingress/{host}"))
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        println!("The server no longer serves {host}.");
    }
    Ok(())
}

fn backup_status_lines(answer: &serde_json::Value) -> Vec<String> {
    let empty = Vec::new();
    let mut lines: Vec<String> = answer["targets"]
        .as_array()
        .unwrap_or(&empty)
        .iter()
        .map(|target| match target["name"].as_str() {
            Some("peer") => format!("Paired server: {}", target["url"].as_str().unwrap_or("")),
            _ => format!(
                "S3 bucket: {} at {}",
                target["bucket"].as_str().unwrap_or(""),
                target["endpoint"].as_str().unwrap_or("")
            ),
        })
        .collect();
    if lines.is_empty() {
        lines.push("No off-host target is set. docs/products.md tells how to set one.".to_string());
    }
    for problem in answer["problems"].as_array().unwrap_or(&empty) {
        lines.push(format!("Not used: {}", problem.as_str().unwrap_or("")));
    }
    for source in answer["paired"].as_array().unwrap_or(&empty) {
        lines.push(format!(
            "Keeps archives for: {}",
            source.as_str().unwrap_or("")
        ));
    }
    lines
}

fn backup_status(json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .get("/admin/backups")
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        for line in backup_status_lines(&answer) {
            println!("{line}");
        }
    }
    Ok(())
}

fn backup_pair(source: &str, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .post(
            "/admin/backups/pair",
            serde_json::json!({ "source": source }),
        )
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        println!(
            "Paired {source}. On {source}, set WHELK_SERVER_BACKUP_PEER_URL to this server's address and WHELK_SERVER_BACKUP_PEER_TOKEN to:\n{}\nThis token is shown only once.",
            answer["token"].as_str().unwrap_or("")
        );
    }
    Ok(())
}

fn backup_list(name: &str, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .get(&format!("/admin/products/{name}/backups"))
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
        return Ok(());
    }
    let empty = Vec::new();
    let archives = answer["archives"].as_array().unwrap_or(&empty);
    if archives.is_empty() {
        println!("{name} has stored no archive yet.");
    }
    for archive in archives {
        let copies: Vec<String> = archive["copies"]
            .as_object()
            .map(|copies| {
                copies
                    .iter()
                    .map(|(target, state)| format!("{target} {}", state.as_str().unwrap_or("")))
                    .collect()
            })
            .unwrap_or_default();
        println!(
            "{}  {} bytes  sha256 {}  {}",
            archive["file"].as_str().unwrap_or(""),
            archive["bytes"].as_u64().unwrap_or(0),
            archive["sha256"].as_str().unwrap_or(""),
            copies.join(", ")
        );
    }
    Ok(())
}

fn backup_restore(name: &str, from: &str, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .post_slowly(
            &format!("/admin/products/{name}/restore"),
            serde_json::json!({ "from": from }),
        )
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        let empty = Vec::new();
        let restored = answer["restored"].as_array().unwrap_or(&empty);
        println!(
            "Restored {} archive(s) of {name} from {from}, each checked against its SHA-256.",
            restored.len()
        );
    }
    Ok(())
}

fn roster_invite(options: &Parsed<'_>, json: bool) -> Result<(), Problem> {
    let hub = hub_from_environment()?;
    let mut request = serde_json::json!({});
    // The server builds the seat link from its own reachable host, refusing
    // loopback, so the code never carries a dead address. --url overrides that
    // host and the server holds it to the same check.
    if let Some(url) = options.option("url").filter(|value| !value.is_empty()) {
        request["url"] = serde_json::Value::String(url.to_string());
    }
    let answer = hub
        .post("/roster/invite", request)
        .map_err(|error| error.to_string())?;
    let code = answer
        .get("code")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_string();
    let link = answer
        .get("link")
        .and_then(serde_json::Value::as_str)
        .map(str::to_string);
    let host_problem = answer
        .get("host_problem")
        .and_then(serde_json::Value::as_str)
        .map(str::to_string);

    if json {
        say(&serde_json::json!({ "code": code, "link": link, "host_problem": host_problem }));
        return Ok(());
    }
    println!("code: {code}");
    match link {
        Some(link) => {
            println!("link: {link}");
            if let Some(qr) = render_qr(&link) {
                println!("\n{qr}");
            }
        }
        None => {
            println!(
                "{}",
                host_problem.unwrap_or_else(|| {
                    "The server has no reachable address for a seat link.".to_string()
                })
            );
        }
    }
    Ok(())
}

fn partner_grant_body(options: &Parsed<'_>) -> Result<(serde_json::Value, i64), Problem> {
    let partner = required(options, "partner", "the partner this grant is for")?;
    let models = options.all("model");
    if models.is_empty() {
        return Err(Problem::Usage(
            "whelk partner grant needs at least one --model <id>".to_string(),
        ));
    }
    let rate: u32 = match options.option("rate") {
        Some(value) => value
            .parse()
            .map_err(|_| Problem::Usage(format!("--rate takes a whole number, not {value:?}.")))?,
        None => 0,
    };
    let expires: i64 = match options.option("expires") {
        Some(value) => value.parse().map_err(|_| {
            Problem::Usage(format!(
                "--expires takes a whole number of seconds, not {value:?}."
            ))
        })?,
        None => 86_400,
    };
    let body = serde_json::json!({
        "partner": partner,
        "allowed_models": models,
        "rate_per_min": rate,
        "expires_seconds": expires,
        "renewable": options.renewable,
    });
    Ok((body, expires))
}

fn partner_grant(options: &Parsed<'_>, json: bool) -> Result<(), Problem> {
    let (body, expires) = partner_grant_body(options)?;
    let answer = hub_from_environment()?
        .post("/partner/grant", body)
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
        return Ok(());
    }
    let grant = answer
        .get("grant")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    println!("{grant}");
    if let Some(qr) = render_qr(grant) {
        println!("\n{qr}");
    }
    println!("\nGive this to the partner app once. It expires in {expires} seconds.");
    match answer.get("id").and_then(serde_json::Value::as_str) {
        Some(id) => println!(
            "The partner app can renew this grant before it expires, so it lasts until you revoke it: whelk partner revoke {id}"
        ),
        None => println!("A grant cannot be recalled before it expires. To end access sooner, rotate the org sub-key, which lapses every seat too."),
    }
    Ok(())
}

fn partner_grants(json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .get("/partner/grants")
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
        return Ok(());
    }
    let grants = answer["grants"].as_array().cloned().unwrap_or_default();
    if grants.is_empty() {
        println!("No renewable grant is live on this server.");
    }
    for grant in grants {
        println!(
            "{}  {}  {}",
            grant["id"].as_str().unwrap_or_default(),
            grant["partner"].as_str().unwrap_or_default(),
            grant["allowed_models"]
                .as_array()
                .map(|models| models
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .collect::<Vec<_>>()
                    .join(","))
                .unwrap_or_default()
        );
    }
    Ok(())
}

fn partner_revoke(id: &str, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .delete(&format!("/partner/grants/{id}"))
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        println!("Revoked {id}. The partner app can no longer call or renew.");
    }
    Ok(())
}

fn render_qr(text: &str) -> Option<String> {
    use qrcode::render::unicode::Dense1x2;
    let code = qrcode::QrCode::new(text).ok()?;
    Some(
        code.render::<Dense1x2>()
            .dark_color(Dense1x2::Dark)
            .light_color(Dense1x2::Light)
            .quiet_zone(true)
            .build(),
    )
}

fn encode_path_segment(segment: &str) -> String {
    segment
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

fn roster_remove(sub: &str, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .delete(&format!("/roster/{}", encode_path_segment(sub)))
        .map_err(|error| error.to_string())?;
    render(&answer, json);
    Ok(())
}

fn sessions_ls(json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .get("/sessions")
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
        return Ok(());
    }
    let Some(sessions) = answer.get("sessions").and_then(serde_json::Value::as_array) else {
        return Err(Problem::Failed(
            "the server answered without a session list. It may be older than this binary."
                .to_string(),
        ));
    };
    if sessions.is_empty() {
        println!("This server holds no sessions.");
        return Ok(());
    }
    for session in sessions {
        let field = |name: &str| {
            session
                .get(name)
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
        };
        let flag =
            |name: &str| session.get(name).and_then(serde_json::Value::as_bool) == Some(true);
        let state = if flag("awaiting_you") {
            "waiting on you"
        } else if flag("looping") {
            "looping"
        } else if flag("scheduled") {
            "scheduled"
        } else {
            "idle"
        };
        println!(
            "{}  {}  {}  {}",
            field("session_id"),
            state,
            field("model"),
            field("workspace")
        );
    }
    Ok(())
}

fn sessions_export(
    id: &str,
    out: Option<&str>,
    redact: Option<&str>,
    json: bool,
) -> Result<(), Problem> {
    let path = match redact.map(str::trim).filter(|r| !r.is_empty()) {
        Some(fields) => format!("/session/{id}/export?redact={fields}"),
        None => format!("/session/{id}/export"),
    };
    let answer = hub_from_environment()?
        .get(&path)
        .map_err(|error| error.to_string())?;
    let text = serde_json::to_string_pretty(&answer).unwrap_or_default();
    match out {
        Some(file) => {
            std::fs::write(file, format!("{text}\n"))
                .map_err(|error| format!("could not write {file}: {error}"))?;
            if json {
                say(
                    &serde_json::json!({ "written": file, "events": answer["events"].as_array().map(Vec::len).unwrap_or(0) }),
                );
            } else {
                println!(
                    "Wrote {file}: {} event(s) from session {id}.",
                    answer["events"].as_array().map(Vec::len).unwrap_or(0)
                );
            }
        }
        None => println!("{text}"),
    }
    Ok(())
}

fn sessions_dataset(id: &str, out: Option<&str>, json: bool) -> Result<(), Problem> {
    let text = hub_from_environment()?
        .get_text(&format!("/session/{id}/dataset"))
        .map_err(|error| error.to_string())?;
    let rows = text.lines().filter(|line| !line.trim().is_empty()).count();
    match out {
        Some(file) => {
            std::fs::write(file, &text)
                .map_err(|error| format!("could not write {file}: {error}"))?;
            if json {
                say(&serde_json::json!({ "written": file, "lines": rows }));
            } else {
                println!("Wrote {file}: {rows} line(s) from session {id}.");
            }
        }
        None => print!("{text}"),
    }
    Ok(())
}

fn sessions_replay(file: &str, options: &Parsed<'_>, json: bool) -> Result<(), Problem> {
    let Some(model) = options.option("model") else {
        return Err(Problem::Failed(
            "name the candidate with --model <id>, as the server lists it.".to_string(),
        ));
    };
    let text =
        std::fs::read_to_string(file).map_err(|error| format!("could not read {file}: {error}"))?;
    let archive = whelk_core::session_archive::decode_session_archive(&text)
        .map_err(|problem| problem.to_string())?;
    let mut body = serde_json::json!({
        "archive": serde_json::to_value(&archive).unwrap_or_default(),
        "model": model,
    });
    if let Some(endpoint) = options.option("endpoint") {
        body["model_endpoint"] = serde_json::Value::String(endpoint.to_string());
    }
    if let Some(judge) = options.option("judge") {
        let mut judge_body = serde_json::json!({ "model": judge });
        if let Some(endpoint) = options.option("judge-endpoint") {
            judge_body["model_endpoint"] = serde_json::Value::String(endpoint.to_string());
        }
        body["judge"] = judge_body;
    }
    let answer = hub_from_environment()?
        .post_slowly("/replay", body)
        .map_err(|error| error.to_string())?;
    if let Some(out) = options.option("out") {
        std::fs::write(
            out,
            serde_json::to_string_pretty(&answer).unwrap_or_default(),
        )
        .map_err(|error| format!("could not write {out}: {error}"))?;
    }
    if json {
        say(&answer);
        return Ok(());
    }
    let report: whelk_core::replay::ReplayReport = serde_json::from_value(answer["report"].clone())
        .map_err(|_| "Whelk Server answered without a report this build can read.".to_string())?;
    print!(
        "{}",
        whelk_core::replay::table(std::slice::from_ref(&report))
    );
    if options.option("out").is_none() && answer.get("candidate").is_some() {
        println!("The report contains the candidate's record. Use --out <file> to keep both.");
    }
    Ok(())
}

fn sessions_import(file: &str, json: bool) -> Result<(), Problem> {
    let text =
        std::fs::read_to_string(file).map_err(|error| format!("could not read {file}: {error}"))?;
    let archive = whelk_core::session_archive::decode_session_archive(&text)
        .map_err(|problem| problem.to_string())?;
    let answer = hub_from_environment()?
        .post(
            "/session/import",
            serde_json::json!({ "archive": serde_json::to_value(&archive).unwrap_or_default() }),
        )
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
        return Ok(());
    }
    match answer.get("session_id").and_then(serde_json::Value::as_str) {
        Some(id) => println!(
            "Imported as session {id}: {} event(s).",
            answer["events"].as_u64().unwrap_or(0)
        ),
        None => println!("Whelk Server answered, and did not name the new session."),
    }
    Ok(())
}

fn sessions_rm(id: &str, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .delete(&format!("/session/{id}"))
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
        return Ok(());
    }
    match answer.get("torn_down").and_then(serde_json::Value::as_bool) {
        Some(true) => println!("That session is torn down."),
        Some(false) => {
            println!("Whelk Server was not holding that session, so nothing was torn down.")
        }
        None => println!("Whelk Server answered, and did not say whether anything was torn down."),
    }
    Ok(())
}

fn relay_url() -> Result<String, Problem> {
    let config = hub_from_environment()?
        .get("/config")
        .map_err(|error| error.to_string())?;
    config
        .get("push")
        .and_then(|push| push.get("url"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
        .filter(|url| !url.trim().is_empty())
        .ok_or_else(|| {
            Problem::Failed(
                "This server has no relay URL set, so it wakes no device. Set \
                 WHELK_PUSH_RELAY_URL and WHELK_PUSH_RELAY_TOKEN together in the server's \
                 environment file, then restart it."
                    .to_string(),
            )
        })
}

fn wake_probe_address(configured: &str) -> String {
    configured.to_string()
}

fn relay_status(json: bool) -> Result<(), Problem> {
    let url = relay_url()?;
    let probe = wake_probe_address(&url);
    let answered = hub::Hub::probe_unauthenticated(&probe);
    if json {
        say(&serde_json::json!({
            "url": url,
            "reachable": answered.is_some(),
            "status": answered,
            "refuses_unauthenticated": answered == Some(401),
        }));
        return Ok(());
    }
    println!("Relay: {url}");
    match answered {
        None => {
            return Err(Problem::Failed(format!(
            "Nothing answered at {probe}. Whelk Server cannot wake a device while that is true. \
                 Check the address and that the worker is deployed."
        )))
        }
        Some(401) => println!("  Reachable, and it refuses a wake that carries no token."),
        Some(404) => {
            return Err(Problem::Failed(format!(
                "{probe} answered 404. Something is at that address and it is not the wake \
                 relay, so a wake would be posted to the wrong service."
            )))
        }
        Some(status) => {
            return Err(Problem::Failed(format!(
                "{probe} answered {status} to a call carrying no token, and the only safe \
                 answer is 401. A relay that accepts an unauthenticated wake will push to any \
                 token anybody posts."
            )))
        }
    }
    println!("  Whether its APNs key still signs is not checked here: only a real send says.");
    Ok(())
}

fn relay_devices(json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .get("/push/devices")
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
        return Ok(());
    }
    let Some(devices) = answer.get("devices").and_then(serde_json::Value::as_array) else {
        return Err(Problem::Failed(
            "the server answered without a device list. It may be older than this binary."
                .to_string(),
        ));
    };
    if devices.is_empty() {
        println!("This server will wake no devices.");
        return Ok(());
    }
    for device in devices {
        let field = |name: &str| {
            device
                .get(name)
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
        };
        println!(
            "{}  {}",
            field("kind"),
            if field("bundle_id").is_empty() {
                "(no bundle id)"
            } else {
                field("bundle_id")
            }
        );
        println!("  {}", field("token"));
    }
    Ok(())
}

fn relay_device_rm(token: &str, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .post("/push/unregister", serde_json::json!({ "token": token }))
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
        return Ok(());
    }
    match answer.get("removed").and_then(serde_json::Value::as_bool) {
        Some(true) => println!("That device is forgotten. Whelk Server will not wake it."),
        Some(false) => println!("Whelk Server was not holding that device, so nothing changed."),
        None => println!("Whelk Server answered, and did not say whether anything was forgotten."),
    }
    Ok(())
}

fn hub_status(json: bool) -> Result<(), Problem> {
    let hub = hub_from_environment()?;
    let config = hub.get("/config").map_err(|error| error.to_string())?;
    if json {
        say(&config);
        return Ok(());
    }
    let flag = |path: [&str; 2]| {
        config
            .get(path[0])
            .and_then(|it| it.get(path[1]))
            .and_then(serde_json::Value::as_bool)
            == Some(true)
    };
    println!(
        "Up, on {}.",
        config
            .get("bind")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("an address it did not report")
    );
    if flag(["token", "insecure"]) {
        println!(
            "  The token is the built-in one or blank. Set WHELK_SERVER_TOKEN before exposing it."
        );
    }
    println!(
        "  Gateway: {}",
        if flag(["gateway", "enabled"]) {
            "on"
        } else {
            "off"
        }
    );
    let (url, token) = (flag(["push", "url_set"]), flag(["push", "token_set"]));
    match (url, token) {
        (true, true) => println!("  Push: on"),
        (true, false) => println!("  Push: off, because a relay URL is set and its token is not"),
        (false, true) => println!("  Push: off, because a token is set and the relay URL is not"),
        (false, false) => println!("  Push: off"),
    }
    if let Some(line) = config.get("model_host").and_then(model_host_line) {
        println!("  {line}");
    }
    let legacy = config
        .get("legacy_names_in_use")
        .and_then(serde_json::Value::as_array)
        .map(|it| it.len())
        .unwrap_or(0);
    if legacy > 0 {
        println!("  {legacy} setting(s) are still read from their WHELK_DAEMON_ names.");
    }
    Ok(())
}

fn required<'a>(options: &Parsed<'a>, name: &str, what: &str) -> Result<&'a str, Problem> {
    options
        .option(name)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| Problem::Usage(format!("--{name} is required: {what}.")))
}

fn push_enable(options: &Parsed<'_>) -> Result<(), Problem> {
    let url = required(options, "url", "the address of the wake relay")?;
    let token = required(
        options,
        "token",
        "the secret the relay and the server share",
    )?;
    operate::push(Some((url, token))).map_err(Problem::Failed)
}

fn number(options: &Parsed<'_>, name: &str, low: u64, high: u64) -> Result<Option<u64>, Problem> {
    let Some(given) = options.option(name) else {
        return Ok(None);
    };
    let parsed: u64 = given
        .parse()
        .map_err(|_| Problem::Usage(format!("--{name} takes a whole number, not {given:?}.")))?;
    if !(low..=high).contains(&parsed) {
        return Err(Problem::Usage(format!(
            "--{name} must be {low} to {high}, not {parsed}."
        )));
    }
    Ok(Some(parsed))
}

fn required_number(
    options: &Parsed<'_>,
    name: &str,
    low: u64,
    high: u64,
    what: &str,
) -> Result<u64, Problem> {
    number(options, name, low, high)?
        .ok_or_else(|| Problem::Usage(format!("--{name} is required: {what}, {low} to {high}.")))
}

fn loop_start(id: &str, options: &Parsed<'_>, json: bool) -> Result<(), Problem> {
    let prompt = required(options, "prompt", "what the loop works on")?;
    let iterations = required_number(
        options,
        "iterations",
        1,
        1000,
        "how many turns the loop may take",
    )?;
    let mut body = serde_json::json!({ "prompt": prompt, "max_iterations": iterations });
    if let Some(marker) = options.option("done").filter(|it| !it.is_empty()) {
        body["done_marker"] = serde_json::Value::String(marker.to_string());
    }
    let answer = hub_from_environment()?
        .post(&format!("/session/{id}/loop"), body)
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        println!("The loop is running, for up to {iterations} turns.");
    }
    Ok(())
}

fn schedule_set(id: &str, options: &Parsed<'_>, json: bool) -> Result<(), Problem> {
    let prompt = required(options, "prompt", "what the schedule runs")?;
    let every = required_number(options, "every", 10, 86_400, "the interval in seconds")?;
    let mut body = serde_json::json!({ "prompt": prompt, "interval_secs": every });
    if let Some(iterations) = number(options, "iterations", 1, 1000)? {
        body["max_iterations"] = serde_json::Value::from(iterations);
    }
    let answer = hub_from_environment()?
        .post(&format!("/session/{id}/schedule"), body)
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        println!("The schedule is set, every {every} seconds.");
    }
    Ok(())
}

fn schedule_clear(id: &str, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .delete(&format!("/session/{id}/schedule"))
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
        return Ok(());
    }
    match answer.get("cancelled").and_then(serde_json::Value::as_bool) {
        Some(true) => println!("The schedule is canceled."),
        Some(false) => println!("That session had no schedule, so nothing was canceled."),
        None => {
            println!("Whelk Server answered, and did not say whether a schedule was canceled.")
        }
    }
    Ok(())
}

fn connector_set(id: &str, connector: &str, enabled: bool, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .post_slowly(
            &format!("/session/{id}/connectors/{connector}"),
            serde_json::json!({ "enabled": enabled }),
        )
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
    } else {
        let state = if enabled { "on" } else { "off" };
        println!("{connector} is {state} for this session.");
    }
    Ok(())
}

fn connector_auth(connector: &str, json: bool) -> Result<(), Problem> {
    let hub = hub_from_environment()?;
    let answer = hub
        .get(&format!("/connectors/{connector}/auth/where"))
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
        return Ok(());
    }
    let path = answer
        .get("auth_path")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    println!("Sign {connector} in on the server. Open this in a browser there:");
    println!("  {}{path}", hub.base.trim_end_matches('/'));
    if path.contains("ticket=") {
        println!("The link is good once.");
        if let Some(seconds) = answer
            .get("ticket_expires_in")
            .and_then(serde_json::Value::as_u64)
        {
            println!("It expires in {} minutes.", seconds / 60);
        }
    } else {
        println!(
            "This server is older than this command and gave no sign-in ticket, so that address \
             answers unauthorized in a browser. Update the server, or start the flow from its own \
             screen."
        );
    }
    if let Some(port) = answer
        .get("redirect_port")
        .and_then(serde_json::Value::as_u64)
    {
        println!("It redirects to 127.0.0.1:{port} on the server.");
    }
    Ok(())
}

fn connector_access(connector: &str, access: &str, json: bool) -> Result<(), Problem> {
    if !matches!(access, "read" | "write") {
        return Err(format!("{access} is not an access. Write read or write.").into());
    }
    let answer = hub_from_environment()?
        .post(
            &format!("/connectors/{connector}/access"),
            serde_json::json!({ "access": access }),
        )
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
        return Ok(());
    }
    println!(
        "{connector}: {}. {}",
        whelk_core::connector_egress::access_label(access),
        whelk_core::connector_egress::ACCESS_NOTE
    );
    Ok(())
}

fn connector_disconnect(connector: &str, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .post(
            &format!("/connectors/{connector}/disconnect"),
            serde_json::json!({}),
        )
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
        return Ok(());
    }
    match answer
        .get("revocation")
        .and_then(serde_json::Value::as_str)
    {
        Some("revoked") => println!(
            "{connector} is disconnected. The token is revoked at the provider, and gone from the server."
        ),
        Some("failed") => println!(
            "{connector} is disconnected on the server. The provider refused the revocation, so the \
             token may still work there: revoke it in the provider's settings."
        ),
        _ => println!(
            "{connector} is disconnected. Its credential is gone from the server. The provider has no \
             revocation endpoint, so revoke it there if you need to."
        ),
    }
    Ok(())
}

fn loop_stop(id: &str, json: bool) -> Result<(), Problem> {
    let answer = hub_from_environment()?
        .post(&format!("/session/{id}/loop/stop"), serde_json::json!({}))
        .map_err(|error| error.to_string())?;
    if json {
        say(&answer);
        return Ok(());
    }
    match answer.get("stopped").and_then(serde_json::Value::as_bool) {
        Some(true) => println!("The loop stopped."),
        Some(false) => println!("That session had no loop running, so nothing stopped."),
        None => println!("Whelk Server answered, and did not say whether a loop stopped."),
    }
    Ok(())
}

fn kept_overlay_invite() -> Option<whelk_core::pairing::OverlayInvite> {
    whelk_record::key::overlay_invite()
        .ok()
        .flatten()
        .and_then(whelk_core::pairing::overlay_invite_decode)
}

fn pair(json: bool) -> Result<(), Problem> {
    let store = open_record()?;
    let servers = store
        .servers()
        .map_err(|error| format!("the roster could not be read: {error}"))?;
    let url = pairing_url(&servers, kept_overlay_invite())?;
    if json {
        say(&serde_json::json!({ "url": url }));
    } else {
        println!("{url}");
        if let Some(qr) = render_qr(&url) {
            println!("{qr}");
        }
    }
    Ok(())
}

/// The roster as a pairing code: every row but the Anthropic one, by name,
/// one address each, and never a token, since a key does not leave the
/// device this way.
fn pairing_url(
    servers: &[whelk_record::store::Server],
    overlay: Option<whelk_core::pairing::OverlayInvite>,
) -> Result<String, Problem> {
    let entries: Vec<whelk_core::pairing::RosterEntry> = servers
        .iter()
        .filter(|server| server.kind != whelk_record::store::KIND_ANTHROPIC)
        .map(|server| whelk_core::pairing::RosterEntry {
            name: Some(server.name.clone()),
            urls: vec![server.base_url.clone()],
            token: None,
            kind: Some(server.kind.clone()),
            workspace: server.workspace.clone(),
            device_key: None,
        })
        .collect();
    if entries.is_empty() {
        return Err(Problem::Failed(
            "this device has no servers to share.".to_string(),
        ));
    }
    let made = whelk_core::pairing::encode_pairing_code(entries, None, None, Vec::new(), overlay);
    made.url.ok_or_else(|| {
        Problem::Failed(format!(
            "the roster could not be written as a code: {:?}",
            made.problem
        ))
    })
}

/// The receiving half of pairing, which the terminal has no scanner for: a
/// code pasted here writes its servers into this device's record, the way a
/// scanned one does on a phone.
fn plugin_roots() -> Vec<Vec<u8>> {
    std::env::var("WHELK_PLUGIN_ROOTS")
        .ok()
        .map(|value| {
            value
                .split([',', ':'])
                .map(str::trim)
                .filter(|entry| !entry.is_empty())
                .filter_map(whelk_core::signature::decode_base64_url)
                .collect()
        })
        .unwrap_or_default()
}

fn plugin_manifest_from(file: &str) -> Result<whelk_core::plugin::PluginManifest, Problem> {
    let text =
        std::fs::read_to_string(file).map_err(|error| format!("could not read {file}: {error}"))?;
    let Some(manifest) = whelk_core::plugin::decode_manifest(&text) else {
        return Err(Problem::Failed(format!(
            "{file} is not a plugin manifest: a JSON object with version, id, name, transport and tools."
        )));
    };
    if manifest.version > whelk_core::plugin::CURRENT_VERSION {
        return Err(Problem::Failed(format!(
            "{file} is manifest version {}, and this build reads up to {}. Update whelk.",
            manifest.version,
            whelk_core::plugin::CURRENT_VERSION
        )));
    }
    Ok(manifest)
}

fn plugin_seed(path: &str) -> Result<Vec<u8>, Problem> {
    let bytes = std::fs::read(path)
        .map_err(|error| format!("could not read the key at {path}: {error}"))?;
    if bytes.len() == 32 {
        return Ok(bytes);
    }
    let seed = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|text| whelk_core::signature::decode_base64_url(text.trim()))
        .filter(|seed| seed.len() == 32);
    seed.ok_or_else(|| {
        Problem::Failed(format!(
            "the key at {path} must hold a 32-byte Ed25519 seed, raw or base64url. Make one with `head -c 32 /dev/urandom > {path}` and keep it mode 600."
        ))
    })
}

fn transport_sentence(transport: &whelk_core::plugin::Transport) -> String {
    match transport {
        whelk_core::plugin::Transport::Stdio {
            command,
            args,
            network,
        } => format!(
            "stdio: {command}{}{}",
            args.iter().map(|arg| format!(" {arg}")).collect::<String>(),
            if *network {
                ", asks for network"
            } else {
                ", network closed"
            }
        ),
        whelk_core::plugin::Transport::Remote { url } => format!("remote: {url}"),
        whelk_core::plugin::Transport::HttpService {
            container_port,
            health_path,
        } => format!("http service: port {container_port}, health {health_path}"),
        whelk_core::plugin::Transport::InProcess => {
            "in-process: a first-party connector".to_string()
        }
    }
}

fn plugin_refusal_sentence(file: &str, refusal: whelk_core::plugin::ManifestRefusal) -> String {
    match refusal {
        whelk_core::plugin::ManifestRefusal::Altered => format!(
            "{file} was altered after it was signed, so a server refuses it. Sign it again, or remove fingerprint, signed_by and signature to install it unsigned."
        ),
        whelk_core::plugin::ManifestRefusal::SignatureRejected => format!(
            "{file} carries a signature its own signed_by key does not verify, so a server refuses it."
        ),
        whelk_core::plugin::ManifestRefusal::Undeclared(names) => format!(
            "{file} would offer tools it does not declare: {}.",
            names.join(", ")
        ),
        whelk_core::plugin::ManifestRefusal::Unsigned => format!(
            "{file} is unsigned. A plugin manifest installs unsigned; only a playbook requires a signature."
        ),
        whelk_core::plugin::ManifestRefusal::Untrusted => format!(
            "{file} is signed by a key that is not among the configured roots."
        ),
        whelk_core::plugin::ManifestRefusal::BoundaryMismatch { declared, derived } => format!(
            "{file} declares the data boundary `{declared}`, but its transport earns `{derived}`, so a server refuses it. Remove the boundary hint, or match it to the transport."
        ),
        whelk_core::plugin::ManifestRefusal::EmptyEgress => format!(
            "{file} declares a host list with no host, so it would reach nothing. Name a host, or set egress to no_host."
        ),
        whelk_core::plugin::ManifestRefusal::IncoherentPlacement(why) => format!(
            "{file} has a placement that does not fit its transport: {why}"
        ),
        whelk_core::plugin::ManifestRefusal::UnpinnedImage(why) => format!(
            "{file} names a container image that is not pinned by digest: {why}"
        ),
    }
}

fn plugin_check(file: &str, json: bool) -> Result<(), Problem> {
    let manifest = plugin_manifest_from(file)?;
    let roots = plugin_roots();
    whelk_core::plugin::validate_manifest(&manifest)
        .map_err(|refusal| plugin_refusal_sentence(file, refusal))?;
    let tier = whelk_core::plugin::verify_manifest(
        &manifest,
        &roots,
        &whelk_core::signature::Ed25519Verifier,
    )
    .map_err(|refusal| plugin_refusal_sentence(file, refusal))?;
    let tools: Vec<&str> = manifest
        .tools
        .iter()
        .map(|tool| tool.name.as_str())
        .collect();
    let needs: Vec<&str> = manifest.auth.iter().map(|need| need.env.as_str()).collect();
    if json {
        say(&serde_json::json!({
            "id": manifest.id,
            "name": manifest.name,
            "tier": tier.wire(),
            "transport": transport_sentence(&manifest.transport),
            "tools": tools,
            "needs": needs,
            "signed_by": manifest.signed_by,
            "fingerprint": whelk_core::plugin::manifest_fingerprint(&manifest),
        }));
        return Ok(());
    }
    println!(
        "{}: {} ({})",
        manifest.id,
        manifest.name,
        transport_sentence(&manifest.transport)
    );
    let tier_sentence = match tier {
        whelk_core::plugin::ConnectorTier::Unsigned => {
            "unsigned. It installs, and every call it makes is badged unsigned.".to_string()
        }
        whelk_core::plugin::ConnectorTier::Community => format!(
            "community, signed by {}. List that key in WHELK_PLUGIN_ROOTS to install it as verified.",
            manifest.signed_by.as_deref().unwrap_or("")
        ),
        whelk_core::plugin::ConnectorTier::Verified => {
            "verified: its key is in WHELK_PLUGIN_ROOTS.".to_string()
        }
    };
    println!("  tier: {tier_sentence}");
    println!(
        "  tools: {}",
        if tools.is_empty() {
            "none declared, so a server refuses every tool it offers".to_string()
        } else {
            tools.join(", ")
        }
    );
    if !needs.is_empty() {
        println!("  needs: {}", needs.join(", "));
    }
    Ok(())
}

fn plugin_sign(file: &str, options: &Parsed<'_>, json: bool) -> Result<(), Problem> {
    let Some(key) = options.option("key") else {
        return Err(Problem::Usage(
            "whelk plugin sign needs --key <path>: the file holding the signing seed. A key is never a command-line argument.".into(),
        ));
    };
    let manifest = plugin_manifest_from(file)?;
    let seed = plugin_seed(key)?;
    let signed = whelk_core::plugin::sign_manifest(&manifest, &seed)
        .ok_or_else(|| Problem::Failed(format!("the key at {key} is not a 32-byte seed.")))?;
    let signed_by = signed.signed_by.clone().unwrap_or_default();
    let text = serde_json::to_string_pretty(&signed)
        .map_err(|error| format!("the signed manifest could not be written: {error}"))?;
    let out = options.option("out");
    match out {
        Some(path) => std::fs::write(path, format!("{text}\n"))
            .map_err(|error| format!("could not write {path}: {error}"))?,
        None => println!("{text}"),
    }
    if json {
        say(&serde_json::json!({
            "signed_by": signed_by,
            "fingerprint": signed.fingerprint,
            "out": out,
        }));
        return Ok(());
    }
    eprintln!(
        "Signed by {signed_by}. A server that lists this key in WHELK_PLUGIN_ROOTS installs it as verified; any other installs it as community."
    );
    Ok(())
}

fn paired_row(
    entry: &whelk_core::pairing::RosterEntry,
    url: &str,
    id: String,
    has_api_key: bool,
) -> whelk_record::store::Server {
    whelk_record::store::Server {
        id,
        name: entry
            .name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| url.to_string()),
        base_url: url.to_string(),
        kind: entry
            .kind
            .clone()
            .unwrap_or_else(|| whelk_record::store::KIND_OPENAI_COMPAT.to_string()),
        dialect: "generic".to_string(),
        default_model: None,
        has_api_key,
        workspace: entry.workspace.clone(),
        cached_models_json: None,
        shared_from: None,
        created_at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0),
    }
}

fn pair_accept(code: &str, json: bool) -> Result<(), Problem> {
    if whelk_core::seat_invite::decode_seat_invite(code.to_string()).is_some() {
        return Err(Problem::Failed(
            "that is a seat invite (whelk://seat), not a pairing code. A seat invite joins a server someone else runs; accept it in the Whelk app, or paste the server's whelk://pair code here.".to_string(),
        ));
    }
    let decoded = whelk_core::pairing::decode_pairing_code(code.to_string());
    let Some(code) = decoded.code else {
        return Err(Problem::Failed(match decoded.problem {
            Some(whelk_core::pairing::PairingProblem::UnsupportedVersion { version }) => format!(
                "this code is version {version}, which this build does not read. Update whelk, or make the code on a client this old."
            ),
            Some(whelk_core::pairing::PairingProblem::CloudKeyInCode { kind }) => format!(
                "this code carries a {kind} key, and a cloud key never travels in a pairing code. Make it again without that server."
            ),
            Some(whelk_core::pairing::PairingProblem::UnsupportedKind { kind }) => {
                format!("this code names a server kind ({kind}) this build does not run.")
            }
            Some(whelk_core::pairing::PairingProblem::NoUsableUrl) => {
                "this code names no address this client can reach.".to_string()
            }
            Some(whelk_core::pairing::PairingProblem::TooManyEntries) => {
                "this code carries more servers than a code may.".to_string()
            }
            Some(whelk_core::pairing::PairingProblem::Malformed) | None => {
                "that is not a pairing code. Paste the whole whelk://pair link.".to_string()
            }
        }));
    };
    let store = open_record()?;
    let known = store
        .servers()
        .map_err(|error| format!("the roster could not be read: {error}"))?;
    let mut added = Vec::new();
    let mut kept = 0usize;
    for entry in &code.servers {
        let Some(url) = entry.urls.first() else {
            continue;
        };
        if known.iter().any(|server| &server.base_url == url) {
            kept += 1;
            continue;
        }
        let id = whelk_record::mint_id("srv");
        let has_api_key = entry
            .token
            .as_deref()
            .map(str::trim)
            .filter(|token| !token.is_empty())
            .is_some_and(|token| whelk_record::key::store_server_key(&id, token).is_ok());
        let server = paired_row(entry, url, id, has_api_key);
        let name = server.name.clone();
        store
            .upsert_server(&server)
            .map_err(|error| format!("the roster could not be written: {error}"))?;
        added.push(serde_json::json!({ "name": name, "url": url, "kind": server.kind, "token": has_api_key, "workspace": server.workspace }));
    }
    if json {
        say(
            &serde_json::json!({ "added": added, "already_held": kept, "presets_in_code": code.presets.len() }),
        );
    } else {
        for server in &added {
            println!(
                "added {} at {}{}",
                server["name"].as_str().unwrap_or_default(),
                server["url"].as_str().unwrap_or_default(),
                if server["token"].as_bool().unwrap_or(false) {
                    ", with its token"
                } else {
                    ""
                }
            );
            if let Some(workspace) = server["workspace"].as_str() {
                println!("Work runs in {workspace} on that server.");
            }
        }
        if kept > 0 {
            println!("{kept} already on this device, left as they were.");
        }
        if added.is_empty() && kept == 0 {
            println!("the code carried no server.");
        }
        if !code.presets.is_empty() {
            println!(
                "{} preset(s) in the code were not written: presets pair on a client with a presets screen.",
                code.presets.len()
            );
        }
    }
    Ok(())
}

fn ask(question: &str, json: bool) -> Result<(), Problem> {
    let mut prompt = question.to_string();
    if !std::io::stdin().is_terminal() {
        let mut piped = String::new();
        std::io::stdin()
            .read_to_string(&mut piped)
            .map_err(|error| format!("stdin could not be read: {error}"))?;
        if !piped.trim().is_empty() {
            prompt = if prompt.is_empty() {
                piped
            } else {
                format!("{prompt}\n\n{piped}")
            };
        }
    }
    if prompt.trim().is_empty() {
        return Err(Problem::Usage(
            "nothing to ask. Give a question, or pipe one in.".to_string(),
        ));
    }

    let row = roster_row(whelk_record::store::KIND_OPENAI_COMPAT);
    let endpoint = std::env::var("WHELK_ENDPOINT")
        .ok()
        .filter(|it| !it.is_empty())
        .or_else(|| row.as_ref().map(|server| server.base_url.clone()))
        .ok_or_else(|| Problem::Failed("no server. Set WHELK_ENDPOINT, or add one on a client that shares this device's record.".to_string()))?;
    let model = std::env::var("WHELK_MODEL")
        .ok()
        .filter(|it| !it.is_empty())
        .or_else(|| row.as_ref().and_then(|server| server.default_model.clone()))
        .ok_or_else(|| {
            Problem::Failed("no model. Set WHELK_MODEL to one the server runs.".to_string())
        })?;
    let key = token_for(row.as_ref());
    let turn = ask_at(&prompt, &endpoint, &model, key.as_deref(), json)?;
    if !json {
        println!();
    }
    if let Some(sentence) = turn.failure {
        return Err(Problem::Failed(sentence));
    }
    if json {
        say(&serde_json::json!({ "model": model, "text": turn.text }));
    }
    Ok(())
}

/// One streamed turn against `endpoint`, on the wire path the app takes.
/// Each text delta is printed as it arrives unless `json`, and the whole
/// turn comes back for the caller to judge.
fn ask_at(
    prompt: &str,
    endpoint: &str,
    model: &str,
    key: Option<&str>,
    json: bool,
) -> Result<Turn, Problem> {
    let body = serde_json::json!({
        "model": model,
        "stream": true,
        "messages": [{ "role": "user", "content": prompt }],
    });
    // A refusal is read for its sentence rather than printed as a transport
    // error, and a server that never starts answering is given up on.
    // The same wire path the app and the terminal client take: the shared
    // rule appends `/v1` to a bare host, so one record reaches one endpoint.
    // A stream that stops arriving is given up on after five quiet minutes,
    // the app's idle limit, rather than held open until the socket dies.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(std::time::Duration::from_secs(10)))
        .timeout_recv_response(Some(std::time::Duration::from_secs(120)))
        .timeout_recv_body(Some(std::time::Duration::from_secs(300)))
        .build()
        .into();
    let mut request = agent
        .post(&format!(
            "{}/chat/completions",
            whelk_core::address::chat_base(endpoint)
        ))
        .header("Accept", "text/event-stream");
    if let Some(key) = key.filter(|key| !key.is_empty()) {
        request = request.header("Authorization", &format!("Bearer {key}"));
    }
    let mut response = request.send_json(body).map_err(|error| {
        format!("{endpoint} did not answer: {error}. Is it running, and is your VPN connected?")
    })?;
    let status = response.status().as_u16();
    if status >= 400 {
        let answer = response.body_mut().read_to_string().unwrap_or_default();
        return Err(Problem::Failed(status_sentence(status, &answer, endpoint)));
    }

    let decoder =
        whelk_core::stream_decoder::ChatStreamDecoder::new("cli".to_string(), model.to_string());
    let mut reader = response.body_mut().as_reader();
    let mut buffer = [0u8; 4096];
    let mut turn = Turn::default();
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| format!("the stream stopped: {error}"))?;
        if read == 0 {
            break;
        }
        for event in decoder.push(buffer[..read].to_vec()) {
            turn.read(&event, json);
        }
    }
    for event in decoder.finish_input() {
        turn.read(&event, json);
    }
    Ok(turn)
}

#[derive(Debug, Default)]
struct Turn {
    text: String,
    failure: Option<String>,
}

impl Turn {
    fn read(&mut self, event_json: &str, json: bool) {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(event_json) else {
            return;
        };
        let field = |name: &str| {
            value
                .get(name)
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        };
        match field("type").as_deref() {
            Some("message_delta") => {
                if field("channel").as_deref() != Some("text") {
                    return;
                }
                let Some(delta) = field("text") else { return };
                self.text.push_str(&delta);
                if !json {
                    print!("{delta}");
                    let _ = std::io::stdout().flush();
                }
            }
            Some("error") => {
                self.failure = Some(field("message").unwrap_or_else(|| {
                    "the turn failed, and the server did not say why.".to_string()
                }))
            }
            Some("message_end") => match field("stop_reason").as_deref() {
                Some("error") => {
                    self.failure.get_or_insert_with(|| {
                        "the turn ended in an error, and nothing said what it was.".to_string()
                    });
                }
                Some("cancelled") => {
                    self.failure
                        .get_or_insert_with(|| "the turn was canceled.".to_string());
                }
                _ => {}
            },
            _ => {}
        }
    }
}

fn render(answer: &serde_json::Value, json: bool) {
    if json {
        say(answer);
    } else {
        println!(
            "{}",
            serde_json::to_string_pretty(answer).unwrap_or_default()
        );
    }
}

fn say(value: &serde_json::Value) {
    println!("{}", serde_json::to_string(value).unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_update_unit_runs_a_command_this_cli_lists() {
        let unit = include_str!("../../whelk-server/packaging/whelk-server-update.service");
        let command = unit
            .lines()
            .find_map(|line| line.strip_prefix("ExecStart=__WHELK_BINARY__ "))
            .expect("the update unit runs the whelk CLI");
        assert_eq!(command, "server update");
        assert!(USAGE
            .lines()
            .any(|line| line.trim_start().starts_with(&format!("whelk {command} "))));
    }

    #[test]
    fn the_certified_line_names_the_tier_the_model_its_license_and_its_eval() {
        let report = serde_json::json!({
            "tier": { "memory": "unified", "gb": 128 },
            "certified": {
                "repo": "org/Model-MLX",
                "revision": "abc",
                "license": "apache-2.0",
                "engine": "mlx",
                "eval": { "task": "WHK-1267", "date": "2026-10-03", "result": "green" }
            }
        });
        let line = certified_line(&report).unwrap();
        for part in [
            "128 GB or more of unified memory",
            "org/Model-MLX",
            "apache-2.0",
            "WHK-1267",
            "mlx",
        ] {
            assert!(line.contains(part), "{line}");
        }
        let none = serde_json::json!({ "certified": null, "reason": "no model is certified for the tier" });
        assert!(certified_line(&none)
            .unwrap()
            .contains("none, because no model is certified"));
        assert!(certified_line(&serde_json::json!({})).is_none());
    }

    fn roster_row(name: &str, kind: &str, base_url: &str) -> whelk_record::store::Server {
        whelk_record::store::Server {
            id: format!("srv-{name}"),
            name: name.to_string(),
            base_url: base_url.to_string(),
            kind: kind.to_string(),
            dialect: "generic".to_string(),
            default_model: Some("qwen3".to_string()),
            has_api_key: true,
            workspace: None,
            cached_models_json: None,
            shared_from: None,
            created_at: 1,
        }
    }

    #[test]
    fn the_server_is_named_by_whelk_server_then_the_servers_env_then_the_record() {
        let row = roster_row(
            "Home",
            whelk_record::store::KIND_WHELK_HUB,
            "http://record.local:41235",
        );
        assert_eq!(
            hub_base(
                Some("http://named:1".into()),
                Some("http://env:2".into()),
                Some(&row)
            )
            .unwrap(),
            "http://named:1",
            "WHELK_SERVER wins"
        );
        assert_eq!(
            hub_base(None, Some("http://env:2".into()), Some(&row)).unwrap(),
            "http://env:2",
            "the server's own env names beat the record"
        );
        assert_eq!(
            hub_base(None, None, Some(&row)).unwrap(),
            "http://record.local:41235",
            "the record's Whelk Server row comes before the installed server's own file"
        );
        let refusal = hub_base(None, None, None).unwrap_err();
        assert!(
            refusal.contains("WHELK_SERVER")
                && refusal.contains("WHELK_SERVER_HOST")
                && refusal.contains("whelk server install"),
            "the refusal names every way in: {refusal}"
        );
    }

    #[test]
    fn a_paired_row_keeps_the_workspace_the_code_carries() {
        let entry = whelk_core::pairing::RosterEntry {
            name: Some("Whelk Server".to_string()),
            urls: vec!["http://100.64.0.2:41235".to_string()],
            token: None,
            kind: Some(whelk_record::store::KIND_WHELK_HUB.to_string()),
            workspace: Some("/srv/work".to_string()),
            device_key: None,
        };
        let row = paired_row(&entry, "http://100.64.0.2:41235", "srv_1".to_string(), true);
        assert_eq!(row.workspace.as_deref(), Some("/srv/work"));
        assert_eq!(row.name, "Whelk Server");
        assert_eq!(row.kind, whelk_record::store::KIND_WHELK_HUB);
        let bare = whelk_core::pairing::RosterEntry {
            name: None,
            workspace: None,
            kind: None,
            ..entry
        };
        let row = paired_row(&bare, "http://h:1", "srv_2".to_string(), false);
        assert_eq!(row.workspace, None);
        assert_eq!(row.name, "http://h:1");
        assert_eq!(row.kind, whelk_record::store::KIND_OPENAI_COMPAT);
    }

    #[test]
    fn a_pairing_code_carries_the_roster_by_name_and_never_a_token() {
        let servers = vec![
            roster_row(
                "Home",
                whelk_record::store::KIND_WHELK_HUB,
                "http://100.64.0.2:41235",
            ),
            roster_row(
                "Cloud",
                whelk_record::store::KIND_ANTHROPIC,
                "https://api.anthropic.com",
            ),
        ];
        let url = pairing_url(&servers, None).expect("a code");
        assert!(url.starts_with("whelk://pair"), "{url}");
        let decoded = whelk_core::pairing::decode_pairing_code(url);
        let code = decoded.code.expect("the code decodes");
        assert_eq!(code.servers.len(), 1, "the Anthropic row is not shared");
        assert_eq!(code.servers[0].name.as_deref(), Some("Home"));
        assert_eq!(
            code.servers[0].urls,
            vec!["http://100.64.0.2:41235".to_string()]
        );
        assert_eq!(
            code.servers[0].kind.as_deref(),
            Some(whelk_record::store::KIND_WHELK_HUB)
        );
        assert_eq!(code.servers[0].token, None, "a key stays on this device");

        let refused = pairing_url(&servers[1..], None).expect_err("nothing to share");
        assert!(
            refused.sentence().contains("no servers"),
            "{}",
            refused.sentence()
        );
    }

    #[test]
    fn ask_streams_a_turn_from_an_openai_compatible_endpoint() {
        use whelk_server_client::fake::{Answer, FakeHub};
        let hub = FakeHub::start(|seen| {
            if seen.route().ends_with("/chat/completions") {
                Answer::Stream {
                    frames: vec![
                        "data: {\"id\":\"x\",\"object\":\"chat.completion.chunk\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi \"}}]}\n\n".to_string(),
                        "data: {\"id\":\"x\",\"object\":\"chat.completion.chunk\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"there.\"},\"finish_reason\":\"stop\"}]}\n\n".to_string(),
                        "data: [DONE]\n\n".to_string(),
                    ],
                    hold: std::time::Duration::from_millis(0),
                }
            } else {
                Answer::Json(404, serde_json::json!({ "error": "no" }))
            }
        });
        let turn = ask_at("hello", hub.base_url(), "qwen3", Some("k"), true).expect("a turn");
        assert_eq!(turn.text, "Hi there.");
        assert_eq!(turn.failure, None);
        let seen = hub.seen();
        assert_eq!(seen.len(), 1, "one request, on the app's wire path");
        assert_eq!(seen[0].route(), "/v1/chat/completions");
        assert_eq!(seen[0].bearer.as_deref(), Some("k"));
        let body = seen[0].json();
        assert_eq!(body["model"], "qwen3");
        assert_eq!(body["stream"], true);
        assert_eq!(body["messages"][0]["content"], "hello");
    }

    #[test]
    fn ask_reads_a_refusal_for_its_sentence() {
        use whelk_server_client::fake::{Answer, FakeHub};
        let hub = FakeHub::start(|_| {
            Answer::Json(
                401,
                serde_json::json!({ "error": { "message": "bad key" } }),
            )
        });
        let refused = ask_at("hello", hub.base_url(), "qwen3", None, true).expect_err("refused");
        assert!(
            !refused.sentence().is_empty(),
            "a refusal is a sentence, not a transport error"
        );
    }

    #[test]
    fn the_servers_own_env_names_reach_it() {
        // server.env carries WHELK_SERVER_HOST/PORT, not WHELK_SERVER, and the oneshot
        // under systemd reads that file and nothing else.
        assert_eq!(server_address(None, None), "http://127.0.0.1:41235");
        assert_eq!(
            server_address(Some("0.0.0.0"), Some("41235")),
            "http://127.0.0.1:41235"
        );
        assert_eq!(
            server_address(Some("100.101.102.103"), None),
            "http://100.101.102.103:41235"
        );
        assert_eq!(
            server_address(Some(" 10.0.0.5 "), Some("5000")),
            "http://10.0.0.5:5000"
        );
    }

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn a_trailing_flag_is_read() {
        let argv = words("server vitals --json");
        let parsed = split(&argv).expect("parses");
        assert!(parsed.json);
        assert_eq!(parsed.words, ["server", "vitals"]);
    }

    #[test]
    fn a_question_keeps_its_own_dashes() {
        let argv = words("ask what does --json do");
        let parsed = split(&argv).expect("parses");
        assert!(
            !parsed.json,
            "a word inside the question is not this binary's flag"
        );
        assert_eq!(parsed.words, ["ask"]);
        assert_eq!(parsed.question, "what does --json do");
    }

    #[test]
    fn a_one_shot_takes_its_flag_first() {
        let argv = words("--json ask why");
        let parsed = split(&argv).expect("parses");
        assert!(parsed.json);
        assert_eq!(parsed.words, ["ask"]);
        assert_eq!(parsed.question, "why");
    }

    #[test]
    fn a_session_named_ask_is_not_the_ask_verb() {
        let argv = words("loop stop ask");
        let parsed = split(&argv).expect("parses");
        assert_eq!(parsed.words, ["loop", "stop", "ask"]);
        assert!(parsed.question.is_empty());
    }

    #[test]
    fn an_option_value_is_not_a_verb_word() {
        let argv = words("loop start s1 --iterations 20");
        let parsed = split(&argv).expect("parses");
        assert_eq!(parsed.words, ["loop", "start", "s1"]);
        assert_eq!(parsed.option("iterations"), Some("20"));
    }

    #[test]
    fn an_option_may_carry_its_value_with_an_equals() {
        let argv = words("schedule set s1 --every=600");
        let parsed = split(&argv).expect("parses");
        assert_eq!(parsed.words, ["schedule", "set", "s1"]);
        assert_eq!(parsed.option("every"), Some("600"));
    }

    #[test]
    fn an_option_with_no_value_is_refused() {
        let argv = words("loop start s1 --prompt");
        let problem = split(&argv).expect_err("refused");
        assert!(problem.sentence().contains("--prompt"), "{problem:?}");
        assert!(matches!(problem, Problem::Usage(_)), "{problem:?}");
    }

    #[test]
    fn a_skill_flag_asks_for_the_skill() {
        let argv = words("--skill");
        let parsed = split(&argv).expect("parses");
        assert_eq!(parsed.words, ["skill"]);
    }

    #[test]
    fn the_skill_guide_names_only_real_session_commands() {
        let guide = skill_body();
        assert!(
            guide.starts_with("# Drive Whelk sessions"),
            "the frontmatter is stripped from the printed guide"
        );
        for command in [
            "whelk sessions ls",
            "whelk sessions new",
            "whelk sessions steer",
            "whelk sessions show",
            "whelk sessions wait",
        ] {
            assert!(guide.contains(command), "the skill guide names {command}");
        }
        let real = ["ls", "new", "steer", "show", "wait", "trace"];
        for line in guide.lines() {
            if let Some(rest) = line.trim().strip_prefix("whelk sessions ") {
                let verb = rest.split_whitespace().next().unwrap_or("");
                assert!(
                    real.contains(&verb),
                    "the skill guide names a command the CLI does not have: whelk sessions {verb}"
                );
            }
        }
    }

    #[test]
    fn a_help_flag_anywhere_asks_for_help() {
        for line in [
            "--help",
            "-h",
            "server status --help",
            "loop start s1 -h --prompt go",
        ] {
            let argv = words(line);
            let parsed = split(&argv).expect("parses");
            assert_eq!(parsed.words, ["help"], "{line}");
        }
        let argv = words("ask what is -h");
        assert_eq!(split(&argv).expect("parses").question, "what is -h");
    }

    #[test]
    fn the_json_flag_takes_no_value() {
        let argv = words("connectors ls s1 --json");
        let parsed = split(&argv).expect("parses");
        assert!(parsed.json);
        assert_eq!(parsed.words, ["connectors", "ls", "s1"]);
        assert!(parsed.options.is_empty());
    }

    #[test]
    fn every_argv_mistake_exits_the_same_way() {
        let argv = words("loop start s1 --prompt");
        assert_eq!(split(&argv).expect_err("refused").code(), EXIT_USAGE);

        let missing = required(&with(&[]), "iterations", "how many turns").expect_err("refused");
        assert_eq!(missing.code(), EXIT_USAGE);

        let unbounded =
            number(&with(&[("iterations", "5000")]), "iterations", 1, 1000).expect_err("refused");
        assert_eq!(unbounded.code(), EXIT_USAGE);

        let absent = required_number(&with(&[]), "iterations", 1, 1000, "how many turns")
            .expect_err("refused");
        assert_eq!(absent.code(), EXIT_USAGE);
        assert!(absent.sentence().contains("--iterations"), "{absent:?}");

        assert_eq!(
            Problem::from("Whelk Server answered 409: no such session".to_string()).code(),
            EXIT_FAILURE
        );
    }

    #[test]
    fn a_misspelled_option_is_refused_rather_than_dropped() {
        let argv = words("loop start s1 --prompt go --iterations 20 --done-marker DONE");
        let problem = split(&argv).expect_err("refused");
        assert_eq!(problem.code(), EXIT_USAGE);
        assert!(problem.sentence().contains("--done-marker"), "{problem:?}");
        assert!(problem.sentence().contains("--done"), "{problem:?}");
    }

    #[test]
    fn a_singular_option_is_refused_and_the_plural_named() {
        let argv = words("schedule set s1 --prompt go --every 600 --iteration 3");
        let problem = split(&argv).expect_err("refused");
        assert!(problem.sentence().contains("--iterations"), "{problem:?}");
    }

    #[test]
    fn an_unknown_option_is_refused_in_the_equals_form_too() {
        let argv = words("schedule set s1 --evry=600");
        assert!(split(&argv).is_err());
    }

    #[test]
    fn an_option_resembling_nothing_is_not_guessed_at() {
        let argv = words("loop start s1 --xyzzy 1");
        let problem = split(&argv).expect_err("refused");
        assert!(problem.sentence().contains("whelk help"), "{problem:?}");
        assert!(!problem.sentence().contains("Did you mean"), "{problem:?}");
    }

    #[test]
    fn the_update_flags_parse_as_switches() {
        let argv = words("server update --check --json --running 2026.9.0");
        let parsed = split(&argv).unwrap();
        assert!(parsed.check && parsed.json);
        assert_eq!(parsed.option("running"), Some("2026.9.0"));
        let argv = words("server install --auto-update");
        assert!(split(&argv).unwrap().auto_update);
    }

    #[test]
    fn every_option_a_command_reads_is_in_the_list() {
        let argv = words("loop start s1 --prompt go --iterations 20 --done END");
        assert!(split(&argv).is_ok());
        let argv = words("schedule set s1 --prompt go --every 600 --iterations 3");
        assert!(split(&argv).is_ok());
    }

    fn with(pairs: &[(&'static str, &'static str)]) -> Parsed<'static> {
        Parsed {
            options: pairs.to_vec(),
            ..Parsed::default()
        }
    }

    #[test]
    fn a_missing_option_is_refused_by_the_name_it_is_typed_with() {
        let problem =
            required(&with(&[]), "prompt", "what the loop works on").expect_err("refused");
        assert!(problem.sentence().contains("--prompt"), "{problem:?}");
        assert!(
            !problem.sentence().contains("max_iterations"),
            "{problem:?}"
        );
    }

    #[test]
    fn a_blank_option_counts_as_missing() {
        assert!(required(&with(&[("prompt", "   ")]), "prompt", "x").is_err());
        assert!(required(&with(&[("prompt", "go")]), "prompt", "x").is_ok());
    }

    #[test]
    fn a_number_outside_its_bounds_is_refused_with_them() {
        let problem =
            number(&with(&[("iterations", "5000")]), "iterations", 1, 1000).expect_err("refused");
        assert!(problem.sentence().contains("1 to 1000"), "{problem:?}");
        assert_eq!(
            number(&with(&[("iterations", "20")]), "iterations", 1, 1000).expect("in range"),
            Some(20)
        );
    }

    #[test]
    fn a_number_that_is_not_a_number_is_quoted_back() {
        let problem =
            number(&with(&[("every", "hourly")]), "every", 10, 86_400).expect_err("refused");
        assert!(problem.sentence().contains("hourly"), "{problem:?}");
    }

    #[test]
    fn an_absent_number_is_none() {
        assert_eq!(
            number(&with(&[]), "iterations", 1, 1000).expect("absent is fine"),
            None
        );
    }

    #[test]
    fn the_product_list_says_each_state_and_why_a_server_can_not_host() {
        let answer = serde_json::json!({
            "runtime": {"available": true, "kind": "podman", "program": "podman"},
            "products": [{"name": "scriptorium", "state": "waiting", "starts": 3, "last_exit": "exit status: 3", "reason": "restarting in 4000 ms", "mirror": ["/products/scriptorium/git/workspace.git"], "relays": ["mail"]}],
        });
        assert_eq!(
            product_lines(&answer),
            [
                "Runtime: podman at podman",
                "scriptorium  waiting  started 3 time(s), last exit status: 3. restarting in 4000 ms",
                "  mirror /products/scriptorium/git/workspace.git",
                "  relays: mail",
            ]
        );
        let mac = serde_json::json!({
            "runtime": {"available": true, "kind": "apple-container", "program": "container"},
            "macos_runner": {"available": true, "tool": "/opt/homebrew/bin/tart", "image": "xcode-26", "vms_max": 2, "vms_running": 1},
            "products": [],
        });
        assert_eq!(
            product_lines(&mac)[1],
            "macOS runner: /opt/homebrew/bin/tart with the golden image xcode-26, 1 of 2 VMs in use"
        );
        let linux = serde_json::json!({
            "runtime": {"available": true, "kind": "podman", "program": "podman"},
            "macos_runner": {"available": false, "reason": "only a Whelk Server on a Mac can start one."},
            "products": [],
        });
        assert_eq!(
            product_lines(&linux)[1],
            "No macOS runner: only a Whelk Server on a Mac can start one."
        );
        let intel = serde_json::json!({
            "runtime": {"available": false, "reason": "this Mac has an Intel processor."},
            "products": [],
        });
        let lines = product_lines(&intel);
        assert_eq!(
            lines[0],
            "This server can not host products: this Mac has an Intel processor."
        );
        assert!(lines[1].contains("whelk server product add"));
    }

    #[test]
    fn a_secret_comes_from_stdin_with_one_line_ending_dropped() {
        assert_eq!(
            secret_value("s3cret\n".as_bytes(), false).unwrap(),
            "s3cret"
        );
        assert_eq!(
            secret_value("s3cret\r\n".as_bytes(), false).unwrap(),
            "s3cret"
        );
        assert!(secret_value("\n".as_bytes(), false).is_err());
        let Err(Problem::Failed(why)) = secret_value("s3cret".as_bytes(), true) else {
            panic!("a terminal must be refused");
        };
        assert!(why.contains("stdin"));
    }

    #[test]
    fn the_product_list_says_which_secrets_are_set_and_never_a_value() {
        let answer = serde_json::json!({
            "runtime": {"available": true, "kind": "podman", "program": "podman"},
            "products": [{"name": "app", "state": "running", "starts": 1, "secrets": [{"name": "DB_PASSWORD", "set": true}, {"name": "API_KEY", "set": false}]}],
        });
        assert_eq!(
            product_lines(&answer)[2],
            "  secrets: DB_PASSWORD set, API_KEY not set"
        );
    }

    #[test]
    fn the_product_list_says_the_last_build_each_lane_delivered() {
        let answer = serde_json::json!({
            "runtime": {"available": true, "kind": "podman", "program": "podman"},
            "products": [{"name": "app", "state": "running", "starts": 1, "deliveries": [{"lane": "image", "sha": "abc123", "run": "0192f3a4b5c6d7e8f9a0", "volume": "state", "path": "builds/abc123", "delivered_at": 1}]}],
        });
        assert_eq!(
            product_lines(&answer)[2],
            "  lane image delivered abc123 to state:builds/abc123 (run 0192f3a4b5c6d7e8f9a0)"
        );
    }

    #[test]
    fn the_ingress_list_says_each_url_and_its_certificate() {
        let answer = serde_json::json!({
            "enabled": true, "challenge": "dns-01", "https_port": 8443,
            "directory": "https://acme-staging-v02.api.letsencrypt.org/directory",
            "routes": [
                {"host": "a.example.com", "url": "https://a.example.com:8443", "product": "scriptorium", "port": "web", "issued_at": 1700000000},
                {"host": "b.example.com", "url": "https://b.example.com:8443", "product": "brain", "port": "mcp", "problem": "the CA did not accept the proof"},
            ],
        });
        let lines = ingress_lines(&answer, 1_700_000_000 + 3 * 86_400);
        assert!(lines[0].starts_with("HTTPS ingress on port 8443, certificates by dns-01"));
        assert_eq!(
            lines[1],
            "https://a.example.com:8443  scriptorium web  certificate 3 day(s) old"
        );
        assert!(lines[2].ends_with("no certificate: the CA did not accept the proof"));
        let off = ingress_lines(&serde_json::json!({"enabled": false, "routes": []}), 0);
        assert!(off[0].contains("WHELK_SERVER_ACME_CHALLENGE"));
        for (line, expected) in [
            ("server ingress", Some("server ingress")),
            (
                "server ingress add a.example.com app web",
                Some("server ingress add"),
            ),
            ("server ingress rm a.example.com", Some("server ingress rm")),
            ("server ingress add a.example.com app", None),
        ] {
            assert_eq!(verb_of(line), expected, "{line}");
        }
    }

    #[test]
    fn the_product_verbs_reach_their_commands() {
        for (line, expected) in [
            ("server product", "server product"),
            ("server product ls", "server product"),
            ("server product add app.json", "server product add"),
            ("server product rm app", "server product rm"),
            ("server product log app", "server product log"),
            ("server secret set app DB_PASSWORD", "server secret set"),
            ("server secret rm app DB_PASSWORD", "server secret rm"),
        ] {
            assert_eq!(verb_of(line), Some(expected), "{line}");
        }
        for line in [
            "server product add",
            "server product rm",
            "server product nonsense x",
            "server secret set app",
            "server secret set app DB_PASSWORD hunter2",
        ] {
            assert_eq!(verb_of(line), None, "{line}");
        }
    }

    #[test]
    fn the_backup_status_names_each_target_and_each_problem() {
        let answer = serde_json::json!({
            "targets": [
                {"name": "peer", "url": "http://second:41235"},
                {"name": "s3", "bucket": "backups", "endpoint": "https://s3.example"},
            ],
            "problems": ["the S3 bucket is not used: set it."],
            "paired": ["primary"],
        });
        assert_eq!(
            backup_status_lines(&answer),
            [
                "Paired server: http://second:41235",
                "S3 bucket: backups at https://s3.example",
                "Not used: the S3 bucket is not used: set it.",
                "Keeps archives for: primary",
            ]
        );
        let none = backup_status_lines(&serde_json::json!({ "targets": [] }));
        assert!(none[0].contains("No off-host target"));
        for (line, expected) in [
            ("server backup", "server backup"),
            ("server backup pair primary", "server backup pair"),
            ("server backup ls app", "server backup ls"),
            ("server backup restore app peer", "server backup restore"),
        ] {
            assert_eq!(verb_of(line), Some(expected), "{line}");
        }
        assert_eq!(verb_of("server backup restore app"), None);
    }

    #[test]
    fn a_model_target_splits_on_the_at_and_defaults_to_main() {
        assert_eq!(model_target("o/n"), ("o/n", "main"));
        assert_eq!(model_target("o/n@v2"), ("o/n", "v2"));
        assert_eq!(model_target("o/n@"), ("o/n", "main"));
        assert_eq!(model_target("o/n@refs/pr/1"), ("o/n", "refs/pr/1"));
    }

    fn verb_of(line: &str) -> Option<&'static str> {
        let argv = words(line);
        let parsed = split(&argv).ok()?;
        Some(match parsed.words.as_slice() {
            [] | ["help"] => "help",
            ["version"] => "version",
            ["server", "vitals"] => "server vitals",
            ["server", "digest"] => "server digest",
            ["server", "config"] => "server config",
            ["server", "stack"] => "server stack",
            ["server", "stack", "check"] | ["server", "stack", "check", _] => "server stack check",
            ["server", "stack", "export"] | ["server", "stack", "export", _] => {
                "server stack export"
            }
            ["server", "status"] => "server status",
            ["server", "model"] => "server model",
            ["server", "model", "pull", _] => "server model pull",
            ["server", "product"] | ["server", "product", "ls"] => "server product",
            ["server", "product", "add", _] => "server product add",
            ["server", "product", "rm", _] => "server product rm",
            ["server", "product", "log", _] => "server product log",
            ["server", "secret", "set", _, _] => "server secret set",
            ["server", "secret", "rm", _, _] => "server secret rm",
            ["server", "ingress"] | ["server", "ingress", "ls"] => "server ingress",
            ["server", "ingress", "add", _, _, _] => "server ingress add",
            ["server", "ingress", "rm", _] => "server ingress rm",
            ["server", "backup"] => "server backup",
            ["server", "backup", "pair", _] => "server backup pair",
            ["server", "backup", "ls", _] => "server backup ls",
            ["server", "backup", "restore", _, _] => "server backup restore",

            ["sessions", "ls"] => "sessions ls",
            ["sessions", "show", _] => "sessions show",
            ["sessions", "trace", _] => "sessions trace",
            ["sessions", "rm", _] => "sessions rm",
            ["sessions", "export", _] => "sessions export",
            ["sessions", "import", _] => "sessions import",
            ["sessions", "dataset", _] => "sessions dataset",
            ["sessions", "replay", _] => "sessions replay",
            ["relay", "status"] => "relay status",
            ["relay", "devices"] => "relay devices",
            ["relay", "devices", "rm", _] => "relay devices rm",
            ["server", "install"] => "server install",
            ["server", "pair"] => "server pair",
            ["server", "uninstall"] => "server uninstall",
            ["server", "logs"] => "server logs",
            ["server", "net", "enable"] => "server net enable",
            ["server", "net", "disable"] => "server net disable",
            ["server", "net", "status"] => "server net status",
            ["push", "enable"] => "push enable",
            ["push", "disable"] => "push disable",
            ["loop", "status", _] => "loop status",
            ["loop", "start", _] => "loop start",
            ["loop", "stop", _] => "loop stop",
            ["schedule", "status", _] => "schedule status",
            ["schedule", "set", _] => "schedule set",
            ["schedule", "clear", _] => "schedule clear",
            ["connectors", "ls", _] => "connectors ls",
            ["connectors", "enable", _, _] => "connectors enable",
            ["connectors", "disable", _, _] => "connectors disable",
            ["connectors", "auth", _] => "connectors auth",
            ["connectors", "disconnect", _] => "connectors disconnect",
            ["connectors", "access", _, _] => "connectors access",
            ["memory", "ls"] => "memory ls",
            ["memory", "forget", _] => "memory forget",
            ["style", "show"] => "style show",
            ["style", "set"] => "style set",
            ["style", "rebuild"] => "style rebuild",
            ["style", "forget"] => "style forget",
            ["partner", "grant"] => "partner grant",
            ["partner", "grants"] => "partner grants",
            ["partner", "revoke", _] => "partner revoke",
            ["plugin", "check", _] => "plugin check",
            ["plugin", "sign", _] => "plugin sign",
            ["pair"] => "pair",
            ["pair", "accept", _] => "pair accept",
            ["ask"] => "ask",
            _ => return None,
        })
    }

    #[test]
    fn the_stack_reads_as_one_line_for_each_item_with_its_source() {
        let report = serde_json::json!({
            "dir": "/home/op/.config/whelk/stack",
            "dir_named_by": null,
            "files": ["models.json"],
            "precedence": "A stack file wins over the environment.",
            "items": [
                { "file": "models.json", "key": "upstreams", "env": "WHELK_UPSTREAMS", "source": "stack", "value": ["lmstudio", "cloud"], "default": "none" },
                { "file": "models.json", "key": "upstreams.cloud.key", "env": "WHELK_UPSTREAM_CLOUD_KEY", "source": "environment", "value": null, "default": "none", "withheld": true },
                { "file": "harnesses.json", "key": "harnesses.dsh.network", "env": "WHELK_ACP_DSH_NETWORK", "source": "environment", "value": true, "default": "off" },
                { "file": "hooks.json", "key": "hooks", "env": "WHELK_HOOKS_PATH", "source": "default", "value": null, "default": "no hooks" }
            ],
            "rungs": {
                "file": "rungs.json", "version": 1, "default": "leaves_workspace", "default_source": "default",
                "table": [{ "rung": "network_only", "parks": ["third_party"], "source": "default" }]
            },
            "shadowed": ["WHELK_UPSTREAMS is set in the environment."]
        });
        let text = describe::answer("/stack", &report);
        for line in [
            "Stack directory: /home/op/.config/whelk/stack (the default).",
            "Files: models.json.",
            "  upstreams                    lmstudio, cloud  (stack, WHELK_UPSTREAMS)",
            "  upstreams.cloud.key          set, and withheld  (environment, WHELK_UPSTREAM_CLOUD_KEY)",
            "  harnesses.dsh.network        on  (environment, WHELK_ACP_DSH_NETWORK)",
            "  hooks                        default: no hooks  (default, WHELK_HOOKS_PATH)",
            "rungs.json (version 1): the default rung is leaves_workspace (default).",
            "  network_only                 parks third_party  (default)",
            "Shadowed: WHELK_UPSTREAMS is set in the environment.",
        ] {
            assert!(text.lines().any(|it| it == line), "{line:?} is not in:\n{text}");
        }
    }

    #[test]
    fn the_session_verbs_reach_their_commands() {
        for (line, expected) in [
            ("sessions ls", "sessions ls"),
            ("sessions show s1", "sessions show"),
            ("sessions trace s1", "sessions trace"),
            ("sessions rm s1", "sessions rm"),
            ("sessions export s1", "sessions export"),
            ("sessions import out.json", "sessions import"),
            ("sessions dataset s1", "sessions dataset"),
            ("sessions replay out.json", "sessions replay"),
            ("server config", "server config"),
            ("server stack", "server stack"),
            ("server stack check", "server stack check"),
            ("server stack check /srv/stack", "server stack check"),
            ("server stack export /srv/stack", "server stack export"),
            ("server status", "server status"),
            ("connectors auth notion", "connectors auth"),
            ("connectors access github read", "connectors access"),
            ("style show", "style show"),
            ("style set", "style set"),
            ("style rebuild", "style rebuild"),
            ("style forget", "style forget"),
        ] {
            assert_eq!(verb_of(line), Some(expected), "{line}");
        }
    }

    #[test]
    fn the_probe_address_is_the_configured_url() {
        for configured in [
            "https://relay.getwhelk.com/wake",
            "https://relay.staging.example/wake",
            "https://relay.example.com/wake/",
        ] {
            assert_eq!(wake_probe_address(configured), configured, "{configured}");
        }
    }

    #[test]
    fn the_local_verbs_reach_their_commands() {
        for (line, expected) in [
            ("server install", "server install"),
            (
                "server install --model org/m --host 100.64.0.2",
                "server install",
            ),
            ("server install --workspace /srv/work", "server install"),
            ("server pair", "server pair"),
            ("server uninstall", "server uninstall"),
            ("server logs", "server logs"),
            ("push enable", "push enable"),
            ("push disable", "push disable"),
            ("partner grant --partner Klik --model qwen", "partner grant"),
            (
                "partner grant --partner Klik --model qwen --renewable",
                "partner grant",
            ),
            ("partner grants", "partner grants"),
            ("partner revoke c1", "partner revoke"),
            ("plugin check tickets.json", "plugin check"),
            ("plugin sign tickets.json --key plugin.key", "plugin sign"),
        ] {
            assert_eq!(verb_of(line), Some(expected), "{line}");
        }
    }

    #[test]
    fn a_partner_grant_needs_at_least_one_model() {
        let options = with(&[("partner", "Klik")]);
        let problem = partner_grant_body(&options).expect_err("refused");
        assert!(problem.sentence().contains("--model"), "{problem:?}");
        assert_eq!(problem.code(), EXIT_USAGE);
    }

    #[test]
    fn a_partner_grant_needs_a_partner_name() {
        let options = with(&[("model", "qwen")]);
        let problem = partner_grant_body(&options).expect_err("refused");
        assert!(problem.sentence().contains("--partner"), "{problem:?}");
        assert_eq!(problem.code(), EXIT_USAGE);
    }

    #[test]
    fn a_partner_grant_collects_every_model_and_defaults_the_rest() {
        let options = with(&[("partner", "Klik"), ("model", "qwen"), ("model", "llama")]);
        let (body, expires) = partner_grant_body(&options).expect("built");
        assert_eq!(body["partner"], "Klik");
        assert_eq!(body["allowed_models"], serde_json::json!(["qwen", "llama"]));
        assert_eq!(body["rate_per_min"], 0);
        assert_eq!(body["expires_seconds"], 86_400);
        assert_eq!(body["renewable"], false);
        assert_eq!(expires, 86_400);
    }

    #[test]
    fn a_partner_grant_is_renewable_only_when_asked() {
        let arguments: Vec<String> = [
            "partner",
            "grant",
            "--partner",
            "Klik",
            "--model",
            "qwen",
            "--renewable",
        ]
        .map(str::to_string)
        .to_vec();
        let options = split(&arguments).expect("parsed");
        let (body, _) = partner_grant_body(&options).expect("built");
        assert_eq!(body["renewable"], true);
    }

    #[test]
    fn a_partner_grant_reads_its_rate_and_expiry() {
        let options = with(&[
            ("partner", "Klik"),
            ("model", "qwen"),
            ("rate", "60"),
            ("expires", "3600"),
        ]);
        let (body, expires) = partner_grant_body(&options).expect("built");
        assert_eq!(body["rate_per_min"], 60);
        assert_eq!(body["expires_seconds"], 3600);
        assert_eq!(expires, 3600);
    }

    #[test]
    fn a_local_verb_that_does_not_exist_reaches_no_command() {
        for line in [
            "push",
            "push nonsense",
            "push enable extra",
            "server install extra",
            "server logs extra",
        ] {
            assert_eq!(verb_of(line), None, "{line}");
        }
    }

    #[test]
    fn the_relay_verbs_reach_their_commands() {
        for (line, expected) in [
            ("relay status", "relay status"),
            ("relay devices", "relay devices"),
            ("relay devices rm abc123", "relay devices rm"),
        ] {
            assert_eq!(verb_of(line), Some(expected), "{line}");
        }
    }

    #[test]
    fn a_relay_verb_that_does_not_exist_reaches_no_command() {
        for line in [
            "relay",
            "relay nonsense",
            "relay status extra",
            "relay devices rm",
            "relay devices rm a b",
        ] {
            assert_eq!(verb_of(line), None, "{line}");
        }
    }

    #[test]
    fn an_invented_verb_reaches_no_command() {
        for line in [
            "sessions nonsense s1",
            "sessions",
            "sessions ls extra",
            "server nonsense",
            "connectors auth",
            "connectors auth notion extra",
            "nonsense",
        ] {
            assert_eq!(verb_of(line), None, "{line} matched a command");
        }
    }

    fn delta(channel: &str, text: &str) -> String {
        serde_json::json!({
            "type": "message_delta",
            "message_id": "m1",
            "channel": channel,
            "text": text,
        })
        .to_string()
    }

    #[test]
    fn the_answer_is_the_text_channel_alone() {
        let mut turn = Turn::default();
        turn.read(&delta("reasoning", "let me think"), true);
        turn.read(&delta("text", "42"), true);
        assert_eq!(turn.text, "42");
    }

    #[test]
    fn an_error_event_fails_the_turn() {
        let mut turn = Turn::default();
        turn.read(&delta("text", "half an ans"), true);
        turn.read(
            &serde_json::json!({
                "type": "error",
                "code": "network",
                "message": "The connection dropped mid-answer.",
            })
            .to_string(),
            true,
        );
        assert_eq!(
            turn.failure.as_deref(),
            Some("The connection dropped mid-answer.")
        );
    }

    #[test]
    fn an_error_stop_reason_fails_the_turn() {
        let mut turn = Turn::default();
        turn.read(
            &serde_json::json!({
                "type": "message_end",
                "message_id": "m1",
                "stop_reason": "error",
            })
            .to_string(),
            true,
        );
        assert!(turn.failure.is_some());
    }

    #[test]
    fn the_first_sentence_is_the_one_kept() {
        let mut turn = Turn::default();
        turn.read(
            &serde_json::json!({
                "type": "error",
                "code": "network",
                "message": "The connection dropped mid-answer.",
            })
            .to_string(),
            true,
        );
        turn.read(
            &serde_json::json!({
                "type": "message_end",
                "message_id": "m1",
                "stop_reason": "error",
            })
            .to_string(),
            true,
        );
        assert_eq!(
            turn.failure.as_deref(),
            Some("The connection dropped mid-answer.")
        );
    }

    #[test]
    fn a_finished_turn_is_not_a_failure() {
        for reason in ["natural", "length", "tool_use"] {
            let mut turn = Turn::default();
            turn.read(&delta("text", "done"), true);
            turn.read(
                &serde_json::json!({
                    "type": "message_end",
                    "message_id": "m1",
                    "stop_reason": reason,
                })
                .to_string(),
                true,
            );
            assert!(turn.failure.is_none(), "{reason}");
            assert_eq!(turn.text, "done");
        }
    }
}

/// What a chat server's refusal means, in a sentence: the same map the
/// terminal client draws, so `whelk ask` and the client agree.
fn status_sentence(status: u16, body: &str, endpoint: &str) -> String {
    let said = {
        let text = body.trim();
        if text.is_empty() || text.len() > 2048 || text.starts_with('<') {
            None
        } else {
            serde_json::from_str::<serde_json::Value>(text)
                .ok()
                .and_then(|value| {
                    value.get("error").and_then(|error| {
                        error
                            .get("message")
                            .and_then(|m| m.as_str())
                            .or_else(|| error.as_str())
                            .map(str::to_string)
                    })
                })
                .filter(|said| said.contains(' '))
        }
    };
    match (status, said) {
        (401 | 403, Some(said)) => format!("{endpoint} refused the key: {said}"),
        (401 | 403, None) => format!("{endpoint} rejected the API key. Set WHELK_TOKEN, or check the key this device holds."),
        (404, _) => format!("No chat endpoint at {endpoint}. Is it an OpenAI-compatible server?"),
        (429, Some(said)) => format!("{endpoint} is rate-limiting requests: {said}"),
        (429, None) => format!("{endpoint} is rate-limiting requests (429). Wait a moment and ask again."),
        (_, Some(said)) => format!("{endpoint} answered {status}: {said}"),
        (500..=599, None) => format!("{endpoint} answered {status}. It is running and something in it failed; its own log says what."),
        (_, None) => format!("{endpoint} answered {status}."),
    }
}

#[cfg(test)]
mod status_sentence_tests {
    #[test]
    fn a_refusal_carries_the_servers_sentence_and_never_blames_the_vpn() {
        let said = super::status_sentence(
            503,
            r#"{"error":{"message":"model qwen3 is not loaded"}}"#,
            "http://box:1234",
        );
        assert!(said.contains("503") && said.contains("qwen3"), "{said}");
        assert!(!said.contains("VPN"));
        let limited = super::status_sentence(429, "", "http://box:1234");
        assert!(limited.contains("rate-limiting"), "{limited}");
        let bare = super::status_sentence(401, r#"{"error":"unauthorized"}"#, "http://box:1234");
        assert!(bare.contains("rejected the API key"), "{bare}");
    }

    #[test]
    fn a_plugin_seed_is_raw_bytes_or_base64url_and_never_short() {
        let dir = std::env::temp_dir().join(format!("whelk-plugin-seed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let raw = dir.join("raw.key");
        std::fs::write(&raw, [3u8; 32]).unwrap();
        assert_eq!(
            super::plugin_seed(raw.to_str().unwrap()).unwrap(),
            vec![3u8; 32]
        );
        let text = dir.join("text.key");
        std::fs::write(
            &text,
            format!("{}\n", whelk_core::signature::encode_base64_url(&[4u8; 32])),
        )
        .unwrap();
        assert_eq!(
            super::plugin_seed(text.to_str().unwrap()).unwrap(),
            vec![4u8; 32]
        );
        let short = dir.join("short.key");
        std::fs::write(&short, [5u8; 16]).unwrap();
        assert!(super::plugin_seed(short.to_str().unwrap()).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_signed_manifest_checks_as_community_then_verified_by_its_root() {
        let dir = std::env::temp_dir().join(format!("whelk-plugin-sign-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join("tickets.json");
        std::fs::write(
            &manifest,
            r#"{"version":1,"id":"tickets","name":"Tickets","transport":{"kind":"remote","url":"https://tickets.local/mcp"},"tools":[{"name":"search","description":"Find tickets.","reaches_third_party":false}]}"#,
        )
        .unwrap();
        let key = dir.join("plugin.key");
        std::fs::write(&key, [9u8; 32]).unwrap();
        let signed = super::plugin_manifest_from(manifest.to_str().unwrap()).unwrap();
        let signed = whelk_core::plugin::sign_manifest(&signed, &[9u8; 32]).unwrap();
        let out = dir.join("signed.json");
        std::fs::write(&out, serde_json::to_string(&signed).unwrap()).unwrap();
        let read = super::plugin_manifest_from(out.to_str().unwrap()).unwrap();
        let tier = whelk_core::plugin::verify_manifest(
            &read,
            &[],
            &whelk_core::signature::Ed25519Verifier,
        )
        .unwrap();
        assert_eq!(tier, whelk_core::plugin::ConnectorTier::Community);
        let root =
            whelk_core::signature::decode_base64_url(read.signed_by.as_deref().unwrap()).unwrap();
        let tier = whelk_core::plugin::verify_manifest(
            &read,
            &[root],
            &whelk_core::signature::Ed25519Verifier,
        )
        .unwrap();
        assert_eq!(tier, whelk_core::plugin::ConnectorTier::Verified);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
