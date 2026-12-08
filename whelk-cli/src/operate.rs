use minisign_verify::{PublicKey, Signature};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

#[path = "migrate.rs"]
mod migrate;

pub(crate) fn owning_home() -> Option<std::ffi::OsString> {
    let Some(user) = invoking_user() else {
        return std::env::var_os("HOME");
    };
    let looked_up = std::process::Command::new("sh")
        .args(["-c", &format!("eval echo ~{user}")])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|it| it.starts_with('/') && it != "/root");
    match looked_up {
        Some(home) => Some(std::ffi::OsString::from(home)),
        None => std::env::var_os("HOME"),
    }
}

pub(crate) fn give_back_to_owner(path: &Path) {
    let Some(user) = invoking_user() else {
        return;
    };
    let _ = std::process::Command::new("chown")
        .arg(&user)
        .arg(path)
        .status();
}

pub(crate) fn invoking_user() -> Option<String> {
    std::env::var("SUDO_USER").ok().filter(|it| {
        !it.trim().is_empty()
            && it != "root"
            && it
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
    })
}

fn env_file(service: &Service) -> Option<PathBuf> {
    let home = owning_home()?;
    let config = match service {
        Service::LaunchAgent => PathBuf::from(&home).join(".config"),
        Service::Systemd => manager_config_home(&home),
    };
    Some(config.join("whelk/server.env"))
}

fn manager_config_home(home: &std::ffi::OsStr) -> PathBuf {
    let asked = std::process::Command::new("systemctl")
        .args(["--user", "show-environment"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| {
            String::from_utf8(output.stdout).ok().and_then(|text| {
                text.lines()
                    .find_map(|line| line.strip_prefix("XDG_CONFIG_HOME=").map(str::to_string))
            })
        })
        .filter(|value| !value.trim().is_empty());
    match asked {
        Some(value) => PathBuf::from(value),
        None => PathBuf::from(home).join(".config"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Service {
    LaunchAgent,
    Systemd,
}

impl Service {
    fn here() -> Option<Self> {
        if cfg!(target_os = "macos") {
            Some(Service::LaunchAgent)
        } else if cfg!(target_os = "linux") {
            Some(Service::Systemd)
        } else {
            None
        }
    }

    fn files(&self) -> Vec<(&'static str, &'static str)> {
        match self {
            Service::LaunchAgent => vec![
                (
                    "install-launchagent.sh",
                    include_str!("../../whelk-server/packaging/install-launchagent.sh"),
                ),
                (
                    "com.whelk.server.plist",
                    include_str!("../../whelk-server/packaging/com.whelk.server.plist"),
                ),
                (
                    "server.env.example",
                    include_str!("../../whelk-server/packaging/server.env.example"),
                ),
            ],
            Service::Systemd => vec![
                (
                    "install-systemd.sh",
                    include_str!("../../whelk-server/packaging/install-systemd.sh"),
                ),
                (
                    "whelk-server.service",
                    include_str!("../../whelk-server/packaging/whelk-server.service"),
                ),
                (
                    "whelk-server-update.service",
                    include_str!("../../whelk-server/packaging/whelk-server-update.service"),
                ),
                (
                    "whelk-server-update.timer",
                    include_str!("../../whelk-server/packaging/whelk-server-update.timer"),
                ),
                (
                    "server.env.example",
                    include_str!("../../whelk-server/packaging/server.env.example"),
                ),
            ],
        }
    }

    fn script(&self) -> &'static str {
        match self {
            Service::LaunchAgent => "install-launchagent.sh",
            Service::Systemd => "install-systemd.sh",
        }
    }
}

fn hub_binary(given: Option<&str>) -> Result<PathBuf, String> {
    if let Some(path) = given {
        let path = PathBuf::from(path);
        return if path.exists() {
            Ok(path)
        } else {
            Err(format!(
                "There is no file at {}. Point --binary at the whelk-server binary you want \
                 installed as a service.",
                path.display()
            ))
        };
    }
    let sibling = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("whelk-server")))
        .filter(|path| path.exists());
    match sibling {
        Some(path) => Ok(path),
        None => fetched_hub_binary(),
    }
}

fn local_server_binary() -> Result<PathBuf, String> {
    if let Some(path) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("whelk-server")))
        .filter(|path| path.exists())
    {
        return Ok(path);
    }
    if let Some(service) = Service::here() {
        if let Ok(path) = installed_hub_binary(&service) {
            return Ok(path);
        }
    }
    Err(
        "Could not find the whelk-server binary. Install Whelk Server first with `whelk server install`."
            .to_string(),
    )
}

pub fn credential(args: &[&str]) -> Result<(), String> {
    let server = local_server_binary()?;
    let status = std::process::Command::new(&server)
        .arg("credential")
        .args(args)
        .status()
        .map_err(|why| format!("could not run {}: {why}", server.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err("the credential command did not finish. See the message above.".to_string())
    }
}

pub fn plugin(args: &[&str]) -> Result<(), String> {
    let server = local_server_binary()?;
    let status = std::process::Command::new(&server)
        .arg("plugin")
        .args(args)
        .status()
        .map_err(|why| format!("could not run {}: {why}", server.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err("the plugin command did not finish. See the message above.".to_string())
    }
}

fn fetched_binary_path(home: &Path) -> PathBuf {
    home.join(".local").join("bin").join("whelk-server")
}

fn fetched_hub_binary() -> Result<PathBuf, String> {
    let asset = this_hub_asset()?;
    let home = owning_home()
        .ok_or("HOME is not set, so there is no ~/.local/bin to put Whelk Server in.")?;
    let target = fetched_binary_path(Path::new(&home));
    let directory = target
        .parent()
        .ok_or("The install path has no directory.")?
        .to_path_buf();
    std::fs::create_dir_all(&directory)
        .map_err(|why| format!("Could not create {}: {why}", directory.display()))?;
    let (binary, engine, sidecar) = latest_release(DOWNLOADS, &asset, asked_channel())?;
    let stage = directory.join(format!(".whelk-server.install.{}", std::process::id()));
    let staged = stage_release(&binary, &engine, RELEASE_SIGNING_KEY, &stage)?;
    let placed = place_release(&staged, &target);
    let _ = std::fs::remove_dir_all(&stage);
    let replaced = placed?;
    discard(&replaced);
    give_back_to_owner(&target);
    give_back_to_owner(&engine_dir(&directory));
    place_sidecar(&sidecar, RELEASE_SIGNING_KEY, &directory);
    place_fetched_cli(&asset, &binary.channel, &target);
    println!(
        "Fetched Whelk Server {} ({}) and the llama-server it carries ({}) from the {} \
         channel to {}, and verified both against the channel's digests and the release \
         signatures.",
        binary.version,
        binary.name,
        engine.name,
        binary.channel,
        directory.display()
    );
    Ok(target)
}

struct Release {
    kind: &'static str,
    name: &'static str,
    channel: String,
    version: String,
    url: String,
    sha256: String,
}

fn asked_channel() -> String {
    channel_named(std::env::var("WHELK_SERVER_CHANNEL").ok())
}

fn latest_release(
    downloads: &str,
    asset: &HubAsset,
    channel: String,
) -> Result<(Release, Release, Option<Release>), String> {
    let pointer = pointer_url(downloads, asset, &channel);
    let latest: serde_json::Value = ureq::get(&pointer)
        .call()
        .map_err(|why| {
            format!(
                "Could not read the {channel} channel at {pointer}: {why}. A channel is \
                 written by the first release on it; until then there is nothing to install \
                 or update from. Set WHELK_SERVER_CHANNEL to beta or nightly to take a channel \
                 that has one."
            )
        })?
        .body_mut()
        .read_json()
        .map_err(|why| format!("The channel pointer at {pointer} was not readable JSON: {why}"))?;
    releases_from(&latest, asset, channel)
}

fn releases_from(
    latest: &serde_json::Value,
    asset: &HubAsset,
    channel: String,
) -> Result<(Release, Release, Option<Release>), String> {
    let release = |name: &'static str| -> Result<Release, String> {
        let (version, url, sha256) = channel_platform(latest, name)?;
        Ok(Release {
            kind: asset.kind,
            name,
            channel: channel.clone(),
            version,
            url,
            sha256,
        })
    };
    let binary = release(asset.name)?;
    let engine = release(asset.engine).map_err(|_| {
        format!(
            "Whelk Server {} on the {channel} channel names no {}, so it was published before \
             Whelk Server carried llama-server. Nothing was installed. Set WHELK_SERVER_CHANNEL to \
             a channel with a newer release, or wait for the next release on this one.",
            binary.version, asset.engine
        )
    })?;
    let sidecar = release(SIDECAR_ASSET).ok();
    Ok((binary, engine, sidecar))
}

fn download_verified(release: &Release, public_key: &str, into: &Path) -> Result<(), String> {
    download_to(&release.url, into).inspect_err(|_| {
        let _ = std::fs::remove_file(into);
    })?;
    let digest = whelk_core::sha256::hex_digest(
        &std::fs::read(into).map_err(|why| format!("Could not read the download: {why}"))?,
    );
    if !digest.eq_ignore_ascii_case(&release.sha256) {
        let _ = std::fs::remove_file(into);
        return Err(format!(
            "The downloaded {} hashed {digest}, not the {} the channel named. It was not \
             installed.",
            release.name, release.sha256
        ));
    }
    verify_release_signature(release, &digest, public_key).inspect_err(|_| {
        let _ = std::fs::remove_file(into);
    })
}

const ENGINE_DIR: &str = "whelk-llama";
const ENGINE_PROGRAM: &str = "llama-server";
const SIDECAR_ASSET: &str = "whelk-egress-proxy.tar";
const SIDECAR_DIR: &str = "whelk-egress";

fn engine_dir(directory: &Path) -> PathBuf {
    directory.join(ENGINE_DIR)
}

fn place_sidecar(sidecar: &Option<Release>, public_key: &str, directory: &Path) {
    let Some(release) = sidecar else {
        return;
    };
    let stage = directory.join(format!(".whelk-egress.install.{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&stage);
    let placed = (|| -> Result<PathBuf, String> {
        create_private_dir(&stage)?;
        let staged = stage.join(SIDECAR_ASSET);
        download_verified(release, public_key, &staged)?;
        let dir = directory.join(SIDECAR_DIR);
        std::fs::create_dir_all(&dir)
            .map_err(|why| format!("Could not create {}: {why}", dir.display()))?;
        let target = dir.join(SIDECAR_ASSET);
        std::fs::rename(&staged, &target).map_err(|why| {
            format!(
                "Could not put the egress sidecar at {}: {why}",
                target.display()
            )
        })?;
        Ok(dir)
    })();
    let _ = std::fs::remove_dir_all(&stage);
    match placed {
        Ok(dir) => give_back_to_owner(&dir),
        Err(why) => eprintln!(
            "Note: {why}. Whelk Server installed, but it has no bundled egress sidecar image. A \
             container plugin that declares egress on the Apple Container backend uses the image \
             in WHELK_EGRESS_SIDECAR_IMAGE, or the dev image, until the next update carries it."
        ),
    }
}

struct Staged {
    binary: PathBuf,
    engine: PathBuf,
}

fn stage_release(
    binary: &Release,
    engine: &Release,
    public_key: &str,
    stage: &Path,
) -> Result<Staged, String> {
    let _ = std::fs::remove_dir_all(stage);
    create_private_dir(stage)?;
    let staged = stage_into(binary, engine, public_key, stage);
    if staged.is_err() {
        let _ = std::fs::remove_dir_all(stage);
    }
    staged
}

fn stage_into(
    binary: &Release,
    engine: &Release,
    public_key: &str,
    stage: &Path,
) -> Result<Staged, String> {
    let staged_binary = stage.join("whelk-server");
    download_verified(binary, public_key, &staged_binary)?;
    make_executable(&staged_binary)?;
    let tarball = stage.join(engine.name);
    download_verified(engine, public_key, &tarball)?;
    let unpacked = stage.join("unpacked");
    create_private_dir(&unpacked)?;
    let mut tar = std::process::Command::new("tar");
    tar.arg("-xzf").arg(&tarball).arg("-C").arg(&unpacked);
    run(tar).map_err(|why| {
        format!(
            "Could not unpack {}: {why}. Whelk Server was not installed.",
            engine.name
        )
    })?;
    let staged_engine = engine_dir(&unpacked);
    if !staged_engine.join(ENGINE_PROGRAM).is_file() {
        return Err(format!(
            "{} holds no {ENGINE_DIR}/{ENGINE_PROGRAM}, so the release is incomplete. Whelk \
             Server was not installed. Try again later, or name another channel in \
             WHELK_SERVER_CHANNEL.",
            engine.name
        ));
    }
    Ok(Staged {
        binary: staged_binary,
        engine: staged_engine,
    })
}

struct Replaced {
    binary: Option<(PathBuf, PathBuf)>,
    engine: Option<(PathBuf, PathBuf)>,
    placed_engine: PathBuf,
}

fn set_aside(path: &Path, previous: &Path) -> Result<Option<(PathBuf, PathBuf)>, String> {
    if std::fs::symlink_metadata(path).is_err() {
        return Ok(None);
    }
    let _ = std::fs::remove_dir_all(previous);
    let _ = std::fs::remove_file(previous);
    std::fs::rename(path, previous)
        .map_err(|why| format!("Could not set {} aside: {why}", path.display()))?;
    Ok(Some((previous.to_path_buf(), path.to_path_buf())))
}

fn place_release(staged: &Staged, target: &Path) -> Result<Replaced, String> {
    let directory = target
        .parent()
        .ok_or("The install path has no directory.")?;
    let placed_engine = engine_dir(directory);
    let binary = set_aside(target, &directory.join(".whelk-server.previous"))?;
    let mut replaced = Replaced {
        binary,
        engine: None,
        placed_engine: placed_engine.clone(),
    };
    let placed = (|| {
        std::fs::rename(&staged.binary, target)
            .map_err(|why| format!("Could not put Whelk Server at {}: {why}", target.display()))?;
        replaced.engine = set_aside(&placed_engine, &directory.join(".whelk-llama.previous"))?;
        std::fs::rename(&staged.engine, &placed_engine).map_err(|why| {
            format!(
                "Could not put llama-server at {}: {why}",
                placed_engine.display()
            )
        })
    })();
    match placed {
        Ok(()) => Ok(replaced),
        Err(why) => {
            if replaced.binary.is_some() {
                let _ = std::fs::remove_file(target);
            }
            restore(&replaced);
            Err(why)
        }
    }
}

fn restore(replaced: &Replaced) -> bool {
    let mut restored = true;
    if let Some((previous, path)) = &replaced.binary {
        restored &= std::fs::rename(previous, path).is_ok();
    }
    match &replaced.engine {
        Some((previous, path)) => {
            let _ = std::fs::remove_dir_all(path);
            restored &= std::fs::rename(previous, path).is_ok();
        }
        None => {
            let _ = std::fs::remove_dir_all(&replaced.placed_engine);
        }
    }
    restored
}

fn discard(replaced: &Replaced) {
    if let Some((previous, _)) = &replaced.binary {
        let _ = std::fs::remove_file(previous);
    }
    if let Some((previous, _)) = &replaced.engine {
        let _ = std::fs::remove_dir_all(previous);
    }
}

pub fn install(
    binary: Option<&str>,
    model: Option<&str>,
    host: Option<&str>,
    workspace: Option<&str>,
    auto_update: bool,
) -> Result<(), String> {
    if auto_update && matches!(Service::here(), Some(Service::LaunchAgent)) {
        return Err(
            "The update timer needs systemd, so it runs on Linux only. Run `whelk server update` by hand on this machine."
                .to_string(),
        );
    }
    let mut pairs = first_answer_settings(model, host, workspace)?;
    let detected = if host.is_none() {
        detect_reachable_host()
    } else {
        None
    };
    match detected_host_setting(host, detected) {
        DetectedHost::Explicit => {}
        DetectedHost::Found(ip) => {
            println!(
                "Detected {ip} as the address a phone reaches this machine on, and set WHELK_SERVER_HOST. Edit server.env to change it."
            );
            pairs.push((HOST_KEY, ip.to_string()));
        }
        DetectedHost::Loopback => {
            println!(
                "Found no reachable address, so Whelk Server binds loopback, which a phone cannot reach. Run `whelk server install --host <address>` with the address a phone reaches this machine on, such as its Tailscale address."
            );
        }
    }
    if let Some(dir) = workspace {
        make_workspace(Path::new(dir.trim()))?;
    }
    let old = adopt_old_install()?;
    if let (Some(service), Some(old)) = (Service::here(), &old) {
        old.stop(&service);
    }
    let auto_update = auto_update || old.as_ref().is_some_and(|old| old.timer);
    match run_installer(Some(binary), false, auto_update) {
        Ok(installed) => {
            if let (Some(service), Some(old)) = (Service::here(), &old) {
                old.retire(&service, installed.as_deref());
            }
        }
        Err(why) => {
            if let (Some(service), Some(old)) = (Service::here(), &old) {
                old.start(&service);
            }
            return Err(why);
        }
    }
    if auto_update {
        println!(
            "The update timer is on. It installs new releases from the {} channel.",
            asked_channel()
        );
    }
    if !pairs.is_empty() {
        let borrowed: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        write_settings(&borrowed)?;
        if let Some(service) = Service::here() {
            restart_service(&service)?;
        }
    }
    if let Some(service) = Service::here() {
        if let Ok(server) = installed_hub_binary(&service) {
            copy_running_cli_beside(&server);
        }
    }
    harden_host();
    let (_, content) = read_env_file()?;
    let pull = model.and_then(|_| pull_report(&content));
    println!("{}", first_answer_steps(&content, pull.as_deref()));
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HardenStep {
    label: String,
    argv: Vec<String>,
    security_trade: bool,
}

fn plan_hardening(service: Service, filevault_opt_in: bool) -> Vec<HardenStep> {
    let argv = |parts: &[&str]| parts.iter().map(|p| p.to_string()).collect::<Vec<_>>();
    match service {
        Service::LaunchAgent => {
            let mut steps = vec![
                HardenStep {
                    label: "Keep the Mac awake and start it again after a power loss".to_string(),
                    argv: argv(&[
                        "pmset",
                        "-a",
                        "sleep",
                        "0",
                        "disksleep",
                        "0",
                        "autorestart",
                        "1",
                    ]),
                    security_trade: false,
                },
                HardenStep {
                    label: "Turn on Remote Login, so you manage this Mac without a screen"
                        .to_string(),
                    argv: argv(&["systemsetup", "-setremotelogin", "on"]),
                    security_trade: false,
                },
            ];
            if filevault_opt_in {
                steps.push(HardenStep {
                    label: "Turn FileVault off, so the server starts after a reboot with no unlock"
                        .to_string(),
                    argv: argv(&["fdesetup", "disable"]),
                    security_trade: true,
                });
            }
            steps
        }
        Service::Systemd => vec![HardenStep {
            label: "Inhibit sleep, so an always-on server does not suspend".to_string(),
            argv: argv(&[
                "systemctl",
                "mask",
                "sleep.target",
                "suspend.target",
                "hibernate.target",
                "hybrid-sleep.target",
            ]),
            security_trade: false,
        }],
    }
}

fn harden_host() {
    let Some(service) = Service::here() else {
        return;
    };
    let interactive = std::io::stdin().is_terminal();
    let filevault_opt_in = interactive && confirm_filevault_trade();
    println!("Hardening the host so an always-on server survives a reboot.");
    for step in plan_hardening(service, filevault_opt_in) {
        println!("  {}", step.label);
        if let Err(why) = run_privileged(&step.argv) {
            println!(
                "  Could not apply it ({why}). Run it yourself: sudo {}",
                step.argv.join(" ")
            );
        }
    }
    if service == Service::LaunchAgent {
        if filevault_opt_in {
            println!(
                "  FileVault is off. Last step, by hand: System Settings > Users & Groups > Automatically log in as, set to this account, so the server comes back after a reboot."
            );
        } else if interactive {
            println!(
                "  FileVault stays on. A reboot waits at the unlock screen, so the server stays down until you unlock the Mac."
            );
        } else {
            println!(
                "  A non-interactive install keeps FileVault on. A reboot waits at the unlock screen until you unlock the Mac."
            );
        }
    }
}

fn confirm_filevault_trade() -> bool {
    println!(
        "FileVault keeps the disk encrypted at rest, and a reboot then waits at the unlock screen. To let the server start after a reboot with no unlock, you can turn FileVault off and auto-login on. This removes encryption at rest. FileVault stays on if you decline."
    );
    print!("Turn FileVault off and enable auto-login? [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    if std::io::stdin().read_line(&mut answer).is_err() {
        return false;
    }
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

fn run_privileged(argv: &[String]) -> Result<(), String> {
    let status = std::process::Command::new("sudo")
        .args(argv)
        .status()
        .map_err(|why| format!("could not run sudo: {why}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("it exited with {status}"))
    }
}

pub fn hub_pair() -> Result<(), String> {
    let (_, content) = read_env_file()?;
    let url = pairing_url(&content)?;
    println!("{url}");
    if let Some(qr) = crate::render_qr(&url) {
        println!("{qr}");
    }
    Ok(())
}

fn make_workspace(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|why| {
        format!(
            "Could not make the workspace {}: {why}. Name a directory this account can write, or make it first.",
            dir.display()
        )
    })?;
    give_back_to_owner(dir);
    Ok(())
}

pub(crate) fn first_answer_settings(
    model: Option<&str>,
    host: Option<&str>,
    workspace: Option<&str>,
) -> Result<Vec<(&'static str, String)>, String> {
    let mut pairs = Vec::new();
    if let Some(repo) = model {
        let shaped = repo.split_once('/').is_some_and(|(owner, name)| {
            !owner.is_empty() && !name.is_empty() && !name.contains('/')
        });
        if !shaped && repo != CERTIFIED {
            return Err(format!(
                "--model takes a Hugging Face repo as owner/name, such as org/GLM-5.3-ds4-GGUF, or `{CERTIFIED}` for the model certified for this machine's memory. `{repo}` is neither."
            ));
        }
        reject_line_break(repo, "model name")?;
        pairs.push((MODEL_KEY, repo.to_string()));
    }
    if let Some(address) = host {
        if address.trim().parse::<std::net::Ipv4Addr>().is_err() {
            return Err(format!(
                "--host takes the IPv4 address your phone reaches this machine on, such as its Tailscale or LAN address. `{address}` is not an IPv4 address, and Whelk Server binds only IPv4."
            ));
        }
        pairs.push((HOST_KEY, address.trim().to_string()));
    }
    if let Some(dir) = workspace {
        let dir = dir.trim();
        if !Path::new(dir).is_absolute() {
            return Err(format!(
                "--workspace takes an absolute path on this machine, such as {}/Whelk. `{dir}` is not one.",
                owning_home()
                    .map(|home| home.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "/home/you".to_string())
            ));
        }
        reject_line_break(dir, "workspace")?;
        pairs.push((WORKSPACE_KEY, dir.to_string()));
    }
    Ok(pairs)
}

fn in_cgnat(ip: &std::net::Ipv4Addr) -> bool {
    let octets = ip.octets();
    octets[0] == 100 && (64..=127).contains(&octets[1])
}

fn tailnet_host() -> Option<std::net::Ipv4Addr> {
    let output = std::process::Command::new("tailscale")
        .arg("ip")
        .arg("-4")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.trim().parse::<std::net::Ipv4Addr>().ok())
        .filter(in_cgnat)
}

fn lan_host() -> Option<std::net::Ipv4Addr> {
    let socket = std::net::UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.connect(("8.8.8.8", 80)).ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if ip.is_private() => Some(ip),
        _ => None,
    }
}

fn detect_reachable_host() -> Option<std::net::Ipv4Addr> {
    tailnet_from_interfaces()
        .or_else(tailnet_host)
        .or_else(lan_host)
}

#[cfg(unix)]
fn tailnet_from_interfaces() -> Option<std::net::Ipv4Addr> {
    let addresses = nix::ifaddrs::getifaddrs().ok()?;
    first_cgnat(addresses.filter_map(|interface| {
        interface
            .address
            .as_ref()
            .and_then(nix::sys::socket::SockaddrStorage::as_sockaddr_in)
            .map(|address| address.ip())
    }))
}

#[cfg(not(unix))]
fn tailnet_from_interfaces() -> Option<std::net::Ipv4Addr> {
    None
}

fn first_cgnat<I>(addresses: I) -> Option<std::net::Ipv4Addr>
where
    I: IntoIterator<Item = std::net::Ipv4Addr>,
{
    addresses.into_iter().find(in_cgnat)
}

fn detected_host_setting(
    explicit: Option<&str>,
    detected: Option<std::net::Ipv4Addr>,
) -> DetectedHost {
    if explicit.is_some() {
        return DetectedHost::Explicit;
    }
    match detected {
        Some(ip) => DetectedHost::Found(ip),
        None => DetectedHost::Loopback,
    }
}

#[derive(Debug, PartialEq)]
enum DetectedHost {
    Explicit,
    Found(std::net::Ipv4Addr),
    Loopback,
}

fn unquoted(value: String) -> String {
    value
        .strip_prefix('\'')
        .and_then(|inner| inner.strip_suffix('\''))
        .map(|inner| inner.replace("'\\''", "'"))
        .unwrap_or(value)
}

fn has_engine(content: &str) -> bool {
    content.lines().any(|line| {
        let line = line.trim_start();
        !line.starts_with('#')
            && line.split_once('=').is_some_and(|(key, value)| {
                (key == "WHELK_MODEL_HOST_COMMAND"
                    || (key.starts_with("WHELK_SERVER_ENGINE_") && !key.ends_with("_ARGS")))
                    && !value.trim().trim_matches('\'').is_empty()
            })
    })
}

fn server_address(content: &str) -> std::net::SocketAddrV4 {
    let host = env_setting(content, HOST_KEY)
        .map(unquoted)
        .and_then(|raw| raw.trim().parse::<std::net::Ipv4Addr>().ok())
        .unwrap_or(std::net::Ipv4Addr::LOCALHOST);
    let port = env_setting(content, "WHELK_SERVER_PORT")
        .map(unquoted)
        .and_then(|raw| raw.trim().parse::<u16>().ok())
        .unwrap_or(41235);
    std::net::SocketAddrV4::new(host, port)
}

pub(crate) fn installed_hub() -> Option<(String, Option<String>)> {
    read_env_file()
        .ok()
        .map(|(_, content)| installed_hub_from(&content))
}

pub(crate) fn installed_hub_from(content: &str) -> (String, Option<String>) {
    let mut address = server_address(content);
    if address.ip().is_unspecified() {
        address.set_ip(std::net::Ipv4Addr::LOCALHOST);
    }
    (
        format!("http://{address}"),
        env_setting(content, "WHELK_SERVER_TOKEN").map(unquoted),
    )
}

fn pull_report(content: &str) -> Option<String> {
    let (base, token) = installed_hub_from(content);
    let hub = crate::hub::Hub { base, token };
    for _ in 0..PULL_REPORT_TRIES {
        if let Ok(config) = hub.get("/config") {
            let host = &config["model_host"];
            let reason = host["reason"].as_str().map(str::to_string);
            match host["state"].as_str() {
                Some("refused") => return reason,
                Some("pulling") if reason.as_deref().is_some_and(|r| r.contains(" GB)")) => {
                    return reason;
                }
                Some("starting" | "ready") => return None,
                _ => {}
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    None
}

pub(crate) fn first_answer_steps(content: &str, pull: Option<&str>) -> String {
    first_answer_steps_finding(content, pull, &engines_on_path(std::env::var_os("PATH")))
}

fn engines_on_path(path: Option<std::ffi::OsString>) -> Vec<(&'static str, std::path::PathBuf)> {
    let dirs: Vec<std::path::PathBuf> = path
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    ENGINES
        .iter()
        .filter_map(|(key, binary)| {
            dirs.iter()
                .map(|dir| dir.join(binary))
                .find(|candidate| candidate.is_file())
                .map(|found| (*key, found))
        })
        .collect()
}

fn first_answer_steps_finding(
    content: &str,
    pull: Option<&str>,
    found: &[(&'static str, std::path::PathBuf)],
) -> String {
    let mut lines = Vec::new();
    if let Some(repo) = env_setting(content, MODEL_KEY).map(unquoted) {
        let named = if repo == CERTIFIED {
            "the model certified for this machine's memory".to_string()
        } else {
            repo
        };
        lines.push(pull.map(str::to_string).unwrap_or_else(|| format!(
            "Whelk Server pulls {named}, checks every file against its published hash, and serves it when the pull is done. It reports the total size when it knows it. Watch it with `whelk server model`."
        )));
        if !has_engine(content) {
            lines.push(
                "No engine is set, so it serves a GGUF model with the llama-server it carries. An MLX model needs mlx_lm.server: set WHELK_SERVER_ENGINE_MLX to its path. Set WHELK_SERVER_ENGINE_DS4 to the path of ds4-server for a model made for ds4, or WHELK_MODEL_HOST_COMMAND to your own engine, then restart it.".to_string(),
            );
            for (key, path) in found {
                lines.push(format!(
                    "Found {} on this machine. To use it, add {key}={} to server.env.",
                    path.file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_default(),
                    path.display()
                ));
            }
        }
    } else {
        lines.push(
            "No model is named. Run `whelk server install --model <owner/name>` to have Whelk Server pull and serve one, or add your own model server as an upstream.".to_string(),
        );
    }
    if env_setting(content, WORKSPACE_KEY).is_none() {
        lines.push(
            "No workspace is named, so a paired device asks for a path on this machine when it arms a session. Run `whelk server install --workspace <dir>` to name one, and the pairing code carries it.".to_string(),
        );
    }
    match pairing_url(content) {
        Ok(url) => {
            lines.push(String::new());
            lines.push("Get the Whelk app first, on the device you pair. Apple: the App Store, or TestFlight for the beta. Android: Google Play, or the direct APK. Linux: the AppImage. The install page names each download: https://getwhelk.com/docs/install.".to_string());
            lines.push("Pair a phone: scan this code with its camera, or paste the link into Pair in the app. It carries this server's token, so show it only to your own devices.".to_string());
            lines.push(url.clone());
            if let Some(qr) = crate::render_qr(&url) {
                lines.push(qr);
            }
        }
        Err(why) => lines.push(why),
    }
    lines.join("\n")
}

pub(crate) fn pairing_url(content: &str) -> Result<String, String> {
    let address = server_address(content);
    if address.ip().is_loopback() || address.ip().is_unspecified() {
        return Err(
            "Whelk Server listens on loopback, which a phone cannot reach, so there is no pairing code yet. Run `whelk server install --host <address>` with the address your phone reaches this machine on, such as its Tailscale address."
                .to_string(),
        );
    }
    let token = env_setting(content, "WHELK_SERVER_TOKEN")
        .map(unquoted)
        .ok_or("server.env holds no WHELK_SERVER_TOKEN, so a phone could not authenticate. Set one with `openssl rand -hex 32`, then restart Whelk Server.")?;
    let made = whelk_core::pairing::encode_pairing_code(
        vec![whelk_core::pairing::RosterEntry {
            name: Some("Whelk Server".to_string()),
            urls: vec![format!("http://{address}")],
            token: Some(token),
            kind: Some(whelk_core::server_kind::KIND_WHELK_HUB.to_string()),
            workspace: env_setting(content, WORKSPACE_KEY).map(unquoted),
            device_key: device_public_key(),
        }],
        None,
        None,
        Vec::new(),
        None,
    );
    made.url.ok_or_else(|| {
        format!(
            "the server's address and token could not be written as a pairing code: {:?}",
            made.problem
        )
    })
}

/// The server's device public key, read from the licensing seed the server
/// wrote. The CLI runs on the server machine, so it reads the same seed and
/// derives the same key with whelk-core. All three pair paths then emit a
/// byte-identical code carrying the device key, which a free seat verifies.
fn device_public_key() -> Option<String> {
    device_public_key_at(device_key_seed_path()?)
}

fn device_public_key_at(path: PathBuf) -> Option<String> {
    let seed = std::fs::read_to_string(path).ok()?;
    whelk_core::seat::public_key_hex_for_seed(seed.trim())
}

fn device_key_seed_path() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("WHELK_LICENSING_PATH") {
        return Some(PathBuf::from(explicit).with_extension("device-key"));
    }
    std::env::var("HOME")
        .ok()
        .map(|home| PathBuf::from(home).join(".config/whelk/licensing.device-key"))
}

pub fn uninstall() -> Result<(), String> {
    if let Some(service) = Service::here() {
        if let Some(old) =
            env_file(&service).and_then(|env| migrate::OldInstall::find(&service, &env))
        {
            old.remove_service(&service);
        }
    }
    run_installer(None, true, false).map(|_| ())
}

fn adopt_old_install() -> Result<Option<migrate::OldInstall>, String> {
    let Some(service) = Service::here() else {
        return Ok(None);
    };
    let Some(env) = env_file(&service) else {
        return Ok(None);
    };
    let old = migrate::OldInstall::find(&service, &env);
    if let Some(old) = &old {
        migrate::migrate_env_file(&old.env, &env)?;
    }
    migrate_channel(&env)?;
    migrate::repair_update_unit(&service)?;
    Ok(old)
}

fn migrate_channel(env: &Path) -> Result<(), String> {
    let moved = migrate::migrate_channel_file(env)?;
    let asked = std::env::var(migrate::CHANNEL_KEY).ok();
    if moved && migrate::names_old_channel(asked.as_deref()) {
        std::env::set_var(migrate::CHANNEL_KEY, migrate::NEW_CHANNEL);
    }
    Ok(())
}

pub fn adopt_old_settings() -> Result<(), String> {
    adopt_old_install().map(|_| ())
}

fn run_installer(
    binary: Option<Option<&str>>,
    uninstall: bool,
    auto_update: bool,
) -> Result<Option<PathBuf>, String> {
    let Some(service) = Service::here() else {
        return Err(
            "This platform has neither a LaunchAgent nor a systemd user service, so there is \
             nothing to install into. Whelk Server runs in the foreground here."
                .to_string(),
        );
    };
    let staged = stage(&service)?;
    let resolved = match binary {
        Some(given) => match hub_binary(given) {
            Ok(path) => Some(path),
            Err(why) => {
                let _ = std::fs::remove_dir_all(&staged);
                return Err(why);
            }
        },
        None => None,
    };
    let script = staged.join(service.script());

    let mut command = std::process::Command::new("/bin/sh");
    command.arg(&script);
    if auto_update {
        command.env("WHELK_SERVER_AUTO_UPDATE", "1");
    }
    if uninstall {
        command.arg("--uninstall");
    } else if let Some(path) = &resolved {
        command.arg(path);
    }
    let status = command
        .status()
        .map_err(|why| format!("Could not run the installer: {why}"));
    let _ = std::fs::remove_dir_all(&staged);
    let status = status?;
    if !status.success() {
        return Err(format!(
            "The installer stopped with status {}. It says above what it objected to.",
            status.code().unwrap_or(-1)
        ));
    }
    Ok(resolved)
}

fn stage(service: &Service) -> Result<PathBuf, String> {
    let root = std::env::temp_dir().join(format!("whelk-install-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    create_private_dir(&root)?;
    for (name, body) in service.files() {
        let path = root.join(name);
        std::fs::write(&path, body)
            .map_err(|why| format!("Could not write {}: {why}", path.display()))?;
        if name.ends_with(".sh") {
            make_executable(&path)?;
        }
    }
    Ok(root)
}

#[cfg(unix)]
fn create_private_dir(root: &Path) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(root)
        .map_err(|why| format!("Could not prepare {}: {why}", root.display()))
}

#[cfg(not(unix))]
fn create_private_dir(root: &Path) -> Result<(), String> {
    std::fs::create_dir(root).map_err(|why| format!("Could not prepare {}: {why}", root.display()))
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
        .map_err(|why| format!("Could not make {} executable: {why}", path.display()))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

pub fn logs(follow: bool, filter: &crate::server_logs::Filter) -> Result<(), String> {
    let source = match Service::here() {
        Some(Service::LaunchAgent) => {
            let Some(home) = std::env::var_os("HOME") else {
                return Err("HOME is not set, so the log directory cannot be found.".to_string());
            };
            let path = PathBuf::from(home).join("Library/Logs/Whelk/whelk-server.log");
            if !path.exists() {
                return Err(format!(
                    "There is no log at {}. Whelk Server writes it once launchd has started it, so \
                     this usually means it is not installed. Run `whelk server install`.",
                    path.display()
                ));
            }
            crate::server_logs::Source::File(path)
        }
        Some(Service::Systemd) => crate::server_logs::Source::Journal("whelk-server"),
        None => {
            return Err(
                "This platform runs no Whelk Server service, so there is no service log to read."
                    .to_string(),
            )
        }
    };
    crate::server_logs::show(source, follow, filter)
}

fn run(mut command: std::process::Command) -> Result<(), String> {
    let status = command
        .status()
        .map_err(|why| format!("Could not run {:?}: {why}", command.get_program()))?;
    if status.success() || status.code() == Some(130) {
        return Ok(());
    }
    Err(format!(
        "{:?} stopped with status {}.",
        command.get_program(),
        status.code().unwrap_or(-1)
    ))
}

fn reject_line_break(value: &str, what: &str) -> Result<(), String> {
    if value.contains('\n') || value.contains('\r') {
        return Err(format!(
            "The {what} contains a line break, which cannot be written into the server's \
             environment file. Check what was pasted."
        ));
    }
    Ok(())
}

pub fn push(enable: Option<(&str, &str)>) -> Result<(), String> {
    if let Some((url, token)) = enable {
        reject_line_break(url, "relay URL")?;
        reject_line_break(token, "relay token")?;
    }
    let Some(service) = Service::here() else {
        return Err(
            "This platform runs no Whelk Server service, so there is no environment file to edit."
                .to_string(),
        );
    };
    let Some(path) = env_file(&service) else {
        return Err(
            "HOME is not set, so the server's environment file cannot be found.".to_string(),
        );
    };
    if !path.exists() {
        return Err(missing_env_file(&path));
    }
    let existing = std::fs::read_to_string(&path)
        .map_err(|why| format!("Could not read {}: {why}", path.display()))?;

    let rewritten = match enable {
        Some((url, token)) => set_both(&existing, url, token),
        None => clear_both(&existing),
    };

    let temporary = path.with_extension("env.writing");
    let mut handle = create_private_file(&temporary)
        .map_err(|why| format!("Could not write beside {}: {why}", path.display()))?;
    handle
        .write_all(rewritten.as_bytes())
        .and_then(|()| handle.sync_all())
        .map_err(|why| format!("Could not write {}: {why}", temporary.display()))?;
    copy_permissions(&path, &temporary)?;
    std::fs::rename(&temporary, &path)
        .map_err(|why| format!("Could not replace {}: {why}", path.display()))?;

    match enable {
        Some(_) => println!("Push is on in {}.", path.display()),
        None => println!("Push is off in {}.", path.display()),
    }
    println!("Restart the server for it to take effect: it reads its settings once, at startup.");
    Ok(())
}

#[cfg(unix)]
fn create_private_file(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn create_private_file(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::create(path)
}

#[cfg(unix)]
fn copy_permissions(from: &Path, to: &Path) -> Result<(), String> {
    let mode = std::fs::metadata(from)
        .map_err(|why| format!("Could not read the mode of {}: {why}", from.display()))?
        .permissions();
    std::fs::set_permissions(to, mode)
        .map_err(|why| format!("Could not set the mode of {}: {why}", to.display()))
}

#[cfg(not(unix))]
fn copy_permissions(_from: &Path, _to: &Path) -> Result<(), String> {
    Ok(())
}

const MODEL_KEY: &str = "WHELK_MODEL_HOST_MODEL";
const CERTIFIED: &str = "certified";
const ENGINES: &[(&str, &str)] = &[
    ("WHELK_SERVER_ENGINE_MLX", "mlx_lm.server"),
    ("WHELK_SERVER_ENGINE_DS4", "ds4-server"),
];
const PULL_REPORT_TRIES: u32 = 30;
const HOST_KEY: &str = "WHELK_SERVER_HOST";
const WORKSPACE_KEY: &str = "WHELK_SERVER_WORKSPACE";
const URL_KEY: &str = "WHELK_PUSH_RELAY_URL";
const TOKEN_KEY: &str = "WHELK_PUSH_RELAY_TOKEN";

fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub(crate) fn set_both(existing: &str, url: &str, token: &str) -> String {
    let mut out = String::new();
    let (mut wrote_url, mut wrote_token) = (false, false);
    for line in existing.lines() {
        if is_setting(line, URL_KEY) {
            out.push_str(&format!("{URL_KEY}={}\n", quoted(url)));
            wrote_url = true;
        } else if is_setting(line, TOKEN_KEY) {
            out.push_str(&format!("{TOKEN_KEY}={}\n", quoted(token)));
            wrote_token = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !wrote_url {
        out.push_str(&format!("{URL_KEY}={}\n", quoted(url)));
    }
    if !wrote_token {
        out.push_str(&format!("{TOKEN_KEY}={}\n", quoted(token)));
    }
    out
}

pub(crate) fn clear_both(existing: &str) -> String {
    let mut out = String::new();
    for line in existing.lines() {
        if is_setting(line, URL_KEY) || is_setting(line, TOKEN_KEY) {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn is_setting(line: &str, key: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        return false;
    }
    trimmed
        .strip_prefix(key)
        .is_some_and(|rest| rest.starts_with('='))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardening_never_trades_filevault_without_the_opt_in() {
        let declined = plan_hardening(Service::LaunchAgent, false);
        assert!(
            declined.iter().all(|step| !step.security_trade),
            "a declined or non-interactive install makes no security trade"
        );
        assert!(declined
            .iter()
            .any(|step| step.argv.first().map(String::as_str) == Some("pmset")));
        assert!(declined
            .iter()
            .any(|step| step.argv == ["systemsetup", "-setremotelogin", "on"]));
    }

    #[test]
    fn hardening_adds_the_filevault_trade_only_on_the_opt_in() {
        let opted = plan_hardening(Service::LaunchAgent, true);
        let trades: Vec<&HardenStep> = opted.iter().filter(|step| step.security_trade).collect();
        assert_eq!(trades.len(), 1, "exactly one step is the security trade");
        assert_eq!(trades[0].argv, ["fdesetup", "disable"]);
    }

    #[test]
    fn hardening_on_linux_inhibits_sleep_and_trades_nothing() {
        let steps = plan_hardening(Service::Systemd, true);
        assert!(steps.iter().all(|step| !step.security_trade));
        assert!(steps
            .iter()
            .any(|step| step.argv.contains(&"mask".to_string())
                && step.argv.contains(&"sleep.target".to_string())));
    }

    #[test]
    fn the_carried_installer_names_match_what_the_scripts_read() {
        let launchd = include_str!("../../whelk-server/packaging/install-launchagent.sh");
        assert!(launchd.contains("server.env.example"), "the example moved");
        assert!(launchd.contains("$LABEL.plist"), "the plist name moved");
        assert!(
            launchd.contains("LABEL=\"com.whelk.server\""),
            "the label moved"
        );

        let systemd = include_str!("../../whelk-server/packaging/install-systemd.sh");
        assert!(systemd.contains("server.env.example"), "the example moved");
        assert!(
            systemd.contains("UNIT_NAME=\"whelk-server.service\""),
            "the unit name moved"
        );
        assert!(
            systemd.contains("whelk-server-update.service"),
            "the update oneshot is carried but install-systemd.sh does not name it"
        );
        assert!(
            systemd.contains("whelk-server-update.timer"),
            "the update timer is carried but install-systemd.sh does not name it"
        );

        assert!(
            launchd.contains("LOG_DIR=\"$HOME/Library/Logs/Whelk\""),
            "the log directory moved, and logs() still reads the old one"
        );
    }

    #[test]
    fn staging_writes_the_three_files_the_script_needs() {
        for service in [Service::LaunchAgent, Service::Systemd] {
            let root = stage(&service).expect("staged");
            for (name, _) in service.files() {
                assert!(root.join(name).exists(), "{name} was not staged");
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(root.join(service.script()))
                    .expect("the script")
                    .permissions()
                    .mode();
                assert_eq!(mode & 0o100, 0o100, "the script is not executable");
            }
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn a_url_with_a_query_string_is_quoted() {
        let after = set_both("", "https://relay.example.com/wake?region=eu&v=2", "s3cret");
        assert!(
            after.contains("WHELK_PUSH_RELAY_URL='https://relay.example.com/wake?region=eu&v=2'"),
            "{after}"
        );
    }

    #[test]
    fn a_line_break_in_a_value_is_refused() {
        assert!(reject_line_break("a\nWHELK_SERVER_TOKEN=stolen", "relay token").is_err());
        assert!(reject_line_break("a\rb", "relay token").is_err());
        assert!(reject_line_break("https://relay.example.com/wake", "relay URL").is_ok());
    }

    #[test]
    fn command_substitution_is_not_executed() {
        let after = set_both("", "https://relay", "$(id)");
        assert!(after.contains("WHELK_PUSH_RELAY_TOKEN='$(id)'"), "{after}");
    }

    #[test]
    fn a_single_quote_is_escaped() {
        assert_eq!(quoted("a'b"), r"'a'\''b'");
    }

    #[test]
    fn setting_push_replaces_what_is_there() {
        let before =
            "WHELK_SERVER_TOKEN=abc\nWHELK_PUSH_RELAY_URL=https://old\nWHELK_PUSH_RELAY_TOKEN=old\n";
        let after = set_both(before, "https://new", "new");
        assert!(
            after.contains("WHELK_PUSH_RELAY_URL='https://new'"),
            "{after}"
        );
        assert!(after.contains("WHELK_PUSH_RELAY_TOKEN='new'"), "{after}");
        assert!(!after.contains("https://old"), "{after}");
        assert_eq!(after.matches("WHELK_PUSH_RELAY_URL=").count(), 1, "{after}");
        assert!(after.contains("WHELK_SERVER_TOKEN=abc"), "{after}");
    }

    #[test]
    fn a_commented_key_is_not_rewritten() {
        let before = "# WHELK_PUSH_RELAY_URL=\n# WHELK_PUSH_RELAY_TOKEN=\n";
        let after = set_both(before, "https://relay", "s3cret");
        assert!(after.contains("# WHELK_PUSH_RELAY_URL=\n"), "{after}");
        assert!(
            after.contains("WHELK_PUSH_RELAY_URL='https://relay'"),
            "{after}"
        );
        assert_eq!(
            after
                .lines()
                .filter(|l| l.starts_with("WHELK_PUSH_RELAY_URL="))
                .count(),
            1,
            "{after}"
        );
    }

    #[test]
    fn setting_push_appends_both_when_neither_is_set() {
        let after = set_both("WHELK_SERVER_TOKEN=abc\n", "https://relay", "s3cret");
        assert!(
            after.contains("WHELK_PUSH_RELAY_URL='https://relay'"),
            "{after}"
        );
        assert!(after.contains("WHELK_PUSH_RELAY_TOKEN='s3cret'"), "{after}");
    }

    #[test]
    fn clearing_push_removes_both_and_keeps_the_rest() {
        let before = "WHELK_SERVER_TOKEN=abc\nWHELK_PUSH_RELAY_URL=https://relay\n# a note\nWHELK_PUSH_RELAY_TOKEN=s3cret\n";
        let after = clear_both(before);
        assert!(!after.contains("WHELK_PUSH_RELAY_URL"), "{after}");
        assert!(!after.contains("WHELK_PUSH_RELAY_TOKEN"), "{after}");
        assert!(after.contains("WHELK_SERVER_TOKEN=abc"), "{after}");
        assert!(after.contains("# a note"), "{after}");
    }

    #[test]
    fn clearing_push_leaves_no_empty_assignment() {
        let after = clear_both("WHELK_PUSH_RELAY_URL=https://relay\n");
        assert!(!after.contains("WHELK_PUSH_RELAY_URL"), "{after}");
    }

    #[test]
    fn the_update_report_says_available_only_for_a_newer_release() {
        assert_eq!(
            update_report(Some("2026.9.0"), "2026.10.0", "live")["available"],
            true
        );
        assert_eq!(
            update_report(Some("2026.10.0"), "2026.10.0", "live")["available"],
            false
        );
        assert_eq!(
            update_report(Some("2026.11.0"), "2026.10.0", "live")["available"],
            false
        );
        let unknown = update_report(None, "2026.10.0", "beta");
        assert_eq!(unknown["available"], false);
        assert!(unknown["current"].is_null());
        assert_eq!(unknown["channel"], "beta");
        assert!(describe_update_check(&unknown).contains("version is unknown"));
        let report = update_report(Some("2026.9.0"), "2026.10.0", "live");
        assert!(describe_update_check(&report).contains("update is available: 2026.10.0"));
    }

    #[test]
    fn install_writes_the_model_and_the_host_it_was_given() {
        let pairs = first_answer_settings(
            Some("org/GLM-5.3-ds4"),
            Some(" 100.64.0.2 "),
            Some(" /srv/my work "),
        )
        .unwrap();
        assert_eq!(
            pairs,
            vec![
                (MODEL_KEY, "org/GLM-5.3-ds4".to_string()),
                (HOST_KEY, "100.64.0.2".to_string()),
                (WORKSPACE_KEY, "/srv/my work".to_string())
            ]
        );
        assert!(first_answer_settings(None, None, None).unwrap().is_empty());
    }

    #[test]
    fn host_detection_prefers_the_tailnet_then_the_lan_then_loopback() {
        assert!(in_cgnat(&"100.64.0.2".parse().unwrap()));
        assert!(in_cgnat(&"100.127.1.1".parse().unwrap()));
        assert!(!in_cgnat(&"100.128.0.1".parse().unwrap()));
        assert!(!in_cgnat(&"192.168.1.5".parse().unwrap()));
        assert_eq!(
            first_cgnat([
                "127.0.0.1".parse().unwrap(),
                "192.168.4.27".parse().unwrap(),
                "100.101.102.103".parse().unwrap(),
            ]),
            Some("100.101.102.103".parse().unwrap()),
            "interface detection picks the tailnet address over loopback and the LAN"
        );
        assert_eq!(
            first_cgnat([
                "127.0.0.1".parse().unwrap(),
                "192.168.4.27".parse().unwrap(),
            ]),
            None,
            "no tailnet address means no CGNAT match"
        );
        assert_eq!(
            detected_host_setting(Some("100.64.0.2"), None),
            DetectedHost::Explicit
        );
        assert_eq!(
            detected_host_setting(None, Some("192.168.1.5".parse().unwrap())),
            DetectedHost::Found("192.168.1.5".parse().unwrap())
        );
        assert_eq!(detected_host_setting(None, None), DetectedHost::Loopback);
    }

    #[test]
    fn install_takes_the_certified_keyword_in_place_of_a_repo() {
        let pairs = first_answer_settings(Some("certified"), None, None).unwrap();
        assert_eq!(pairs, vec![(MODEL_KEY, "certified".to_string())]);
        let steps = first_answer_steps_finding(
            "WHELK_SERVER_TOKEN=t\nWHELK_MODEL_HOST_MODEL=certified\nWHELK_SERVER_ENGINE_MLX=/x\n",
            None,
            &[],
        );
        assert!(
            steps.contains("the model certified for this machine's memory"),
            "{steps}"
        );
    }

    #[test]
    fn with_no_engine_set_the_steps_propose_an_engine_found_on_the_path() {
        let dir = std::env::temp_dir().join(format!("whelk-cli-engines-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mlx_lm.server"), "").unwrap();
        let found = engines_on_path(Some(dir.clone().into_os_string()));
        assert_eq!(
            found,
            vec![("WHELK_SERVER_ENGINE_MLX", dir.join("mlx_lm.server"))]
        );
        let steps = first_answer_steps_finding(
            "WHELK_SERVER_TOKEN=t\nWHELK_MODEL_HOST_MODEL=certified\n",
            None,
            &found,
        );
        assert!(
            steps.contains(&format!(
                "WHELK_SERVER_ENGINE_MLX={}",
                dir.join("mlx_lm.server").display()
            )),
            "{steps}"
        );
        let set = first_answer_steps_finding(
            "WHELK_SERVER_TOKEN=t\nWHELK_MODEL_HOST_MODEL=certified\nWHELK_SERVER_ENGINE_MLX=/x\n",
            None,
            &found,
        );
        assert!(!set.contains("Found mlx_lm.server"), "{set}");
        assert!(engines_on_path(None).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn install_refuses_a_model_or_a_host_it_cannot_use() {
        assert!(first_answer_settings(Some("just-a-name"), None, None).is_err());
        assert!(first_answer_settings(Some("a/b/c"), None, None).is_err());
        let why = first_answer_settings(None, Some("my-mac.local"), None).unwrap_err();
        assert!(why.contains("IPv4 address"), "{why}");
        for v6 in ["::1", "fd7a:115c:a1e0::1", "[fd00::2]"] {
            let why = first_answer_settings(None, Some(v6), None).unwrap_err();
            assert!(why.contains("IPv4"), "{v6}: {why}");
        }
        let why = first_answer_settings(None, None, Some("Whelk")).unwrap_err();
        assert!(why.contains("absolute path"), "{why}");
        assert!(first_answer_settings(None, None, Some("/srv/a\nWHELK_X=1")).is_err());
    }

    #[test]
    fn the_device_key_is_read_from_the_seed_file_and_derived() {
        let dir = std::env::temp_dir().join(format!("whelk-op-devkey-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let seed_path = dir.join("licensing.device-key");
        let seed = "11".repeat(32);
        std::fs::write(&seed_path, format!("{seed}\n")).unwrap();

        let got = device_public_key_at(seed_path.clone());
        assert!(got.is_some(), "a 32-byte seed derives a device public key");
        assert_eq!(
            got,
            whelk_core::seat::public_key_hex_for_seed(&seed),
            "the CLI derives the same key as the server from the shared seed"
        );
        assert_eq!(
            device_public_key_at(dir.join("absent.device-key")),
            None,
            "a missing seed yields no key, so pairing stays device-key-less, not a crash"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_pairing_code_carries_the_reachable_address_and_the_token() {
        let env =
            "WHELK_SERVER_TOKEN=abc123\nWHELK_SERVER_HOST='100.64.0.2'\nWHELK_SERVER_PORT=41300\n";
        let url = pairing_url(env).expect("a reachable server pairs");
        let code = whelk_core::pairing::decode_pairing_code(url)
            .code
            .expect("the code decodes");
        assert_eq!(code.servers.len(), 1);
        let server = &code.servers[0];
        assert_eq!(server.urls, vec!["http://100.64.0.2:41300".to_string()]);
        assert_eq!(server.token.as_deref(), Some("abc123"));
        assert_eq!(
            server.kind.as_deref(),
            Some(whelk_core::server_kind::KIND_WHELK_HUB)
        );
    }

    #[test]
    fn the_pairing_code_carries_the_workspace_install_named() {
        let env =
            "WHELK_SERVER_TOKEN=t\nWHELK_SERVER_HOST=100.64.0.2\nWHELK_SERVER_WORKSPACE='/srv/it'\\''s'\n";
        let code = whelk_core::pairing::decode_pairing_code(pairing_url(env).unwrap())
            .code
            .expect("the code decodes");
        assert_eq!(code.servers[0].workspace.as_deref(), Some("/srv/it's"));
        assert!(!first_answer_steps(env, None).contains("No workspace is named"));
        let steps = first_answer_steps(env, None);
        assert!(
            steps.contains("App Store") && steps.contains("getwhelk.com/docs/install"),
            "the first-boot steps name where to get the app: {steps}"
        );
        let bare = "WHELK_SERVER_TOKEN=t\nWHELK_SERVER_HOST=100.64.0.2\n";
        let code = whelk_core::pairing::decode_pairing_code(pairing_url(bare).unwrap())
            .code
            .expect("the code decodes");
        assert_eq!(code.servers[0].workspace, None);
        assert!(first_answer_steps(bare, None).contains("--workspace <dir>"));
    }

    #[test]
    fn the_installed_server_is_found_from_its_own_env_file() {
        let (base, token) = installed_hub_from(
            "WHELK_SERVER_TOKEN='abc'\nWHELK_SERVER_HOST=100.64.0.2\nWHELK_SERVER_PORT=41300\n",
        );
        assert_eq!(base, "http://100.64.0.2:41300");
        assert_eq!(token.as_deref(), Some("abc"));
        let (base, token) = installed_hub_from("WHELK_SERVER_HOST=0.0.0.0\n");
        assert_eq!(base, "http://127.0.0.1:41235");
        assert_eq!(token, None);
    }

    #[test]
    fn install_makes_the_workspace_it_names() {
        let root = std::env::temp_dir().join(format!("whelk-ws-{}", std::process::id()));
        let dir = root.join("nested/work");
        make_workspace(&dir).unwrap();
        assert!(dir.is_dir());
        make_workspace(&dir).expect("an existing workspace is kept");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_steps_carry_the_servers_pull_report_with_its_size() {
        let env =
            "WHELK_SERVER_TOKEN=t\nWHELK_MODEL_HOST_MODEL='org/m'\nWHELK_MODEL_HOST_COMMAND=x\n";
        let report = "Whelk Server pulls `org/m` (41.2 GB), checks every file against its published hash, then serves it.";
        let steps = first_answer_steps(env, Some(report));
        assert!(steps.contains("41.2 GB"), "{steps}");
        let refused =
            "pulling `org/m` needs 900.0 GB and the volume that holds /m has 10.0 GB free.";
        assert!(first_answer_steps(env, Some(refused)).contains("10.0 GB free"));
    }

    #[test]
    fn a_loopback_server_gets_the_fix_and_no_code() {
        let why = pairing_url("WHELK_SERVER_TOKEN=abc123\n").unwrap_err();
        assert!(why.contains("--host"), "{why}");
        let why =
            pairing_url("WHELK_SERVER_TOKEN=abc123\n# WHELK_SERVER_HOST=100.64.0.2\n").unwrap_err();
        assert!(
            why.contains("loopback"),
            "a commented host is not a host: {why}"
        );
        let why =
            pairing_url("WHELK_SERVER_TOKEN=abc123\nWHELK_SERVER_HOST=fd00::2\n").unwrap_err();
        assert!(
            why.contains("loopback"),
            "the server binds no IPv6 address, so it falls back to loopback: {why}"
        );
    }

    #[test]
    fn the_steps_name_the_missing_engine_only_when_none_is_set() {
        let carried = "the llama-server it carries";
        let bare = "WHELK_SERVER_TOKEN=t\nWHELK_MODEL_HOST_MODEL='org/m'\n";
        assert!(first_answer_steps(bare, None).contains(carried));
        let ds4 = format!("{bare}WHELK_SERVER_ENGINE_DS4=/opt/ds4-server\n");
        assert!(!first_answer_steps(&ds4, None).contains(carried));
        let general = format!("{bare}WHELK_MODEL_HOST_COMMAND=llama-server\n");
        assert!(!first_answer_steps(&general, None).contains(carried));
        let args_only = format!("{bare}WHELK_SERVER_ENGINE_DS4_ARGS=--x\n");
        assert!(first_answer_steps(&args_only, None).contains(carried));
    }
}

const ENDPOINT_KEY: &str = "WHELK_OVERLAY_ENDPOINT";
const PUBLIC_KEY_KEY: &str = "WHELK_OVERLAY_PUBLIC_KEY";
const INTERFACE_KEY: &str = "WHELK_OVERLAY_INTERFACE";
const WG_PATH_KEY: &str = "WHELK_WG_PATH";
const WG_QUICK_PATH_KEY: &str = "WHELK_WG_QUICK_PATH";
const LISTEN_PORT_KEY: &str = "WHELK_OVERLAY_LISTEN_PORT";
const KEY_PATH_KEY: &str = "WHELK_OVERLAY_KEY_PATH";
const MANAGE_KEY: &str = "WHELK_OVERLAY_MANAGE_INTERFACE";

fn env_setting(content: &str, key: &str) -> Option<String> {
    content
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.starts_with('#') {
                return None;
            }
            let (name, value) = line.split_once('=')?;
            (name.trim() == key).then(|| value.trim().to_string())
        })
        .next_back()
        .filter(|value| !value.is_empty())
}

fn is_managed(content: &str) -> bool {
    env_setting(content, MANAGE_KEY)
        .map(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
        .unwrap_or(false)
}

fn managed_conf_path(content: &str, interface: &str) -> Result<PathBuf, String> {
    let dir = match env_setting(content, KEY_PATH_KEY) {
        Some(key_path) => PathBuf::from(key_path)
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(".")),
        None => {
            let home = owning_home().ok_or(
                "HOME is not set, so there is nowhere the server keeps its interface configuration.",
            )?;
            PathBuf::from(&home).join(".config").join("whelk")
        }
    };
    Ok(dir.join(format!("{interface}.conf")))
}

fn managed_key_path(content: &str) -> Result<PathBuf, String> {
    match env_setting(content, KEY_PATH_KEY) {
        Some(key_path) => Ok(PathBuf::from(key_path)),
        None => {
            let home = owning_home()
                .ok_or("HOME is not set, so there is nowhere the server keeps its key.")?;
            Ok(PathBuf::from(&home)
                .join(".config")
                .join("whelk")
                .join("overlay-server.key"))
        }
    }
}

pub(crate) fn set_settings(existing: &str, pairs: &[(&str, &str)]) -> String {
    let mut out = String::new();
    let mut written: Vec<&str> = Vec::new();
    for line in existing.lines() {
        match pairs.iter().find(|(key, _)| is_setting(line, key)) {
            Some((key, value)) => {
                out.push_str(&format!("{key}={}\n", quoted(value)));
                written.push(key);
            }
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    for (key, value) in pairs {
        if !written.contains(key) {
            out.push_str(&format!("{key}={}\n", quoted(value)));
        }
    }
    out
}

pub(crate) fn clear_settings(existing: &str, keys: &[&str]) -> String {
    let mut out = String::new();
    for line in existing.lines() {
        if keys.iter().any(|key| is_setting(line, key)) {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

pub(crate) fn interface_config_path() -> Option<PathBuf> {
    let home = owning_home()?;
    Some(
        PathBuf::from(&home)
            .join(".config")
            .join("whelk")
            .join("whelk-server-net.conf"),
    )
}

pub(crate) fn interface_name(path: &Path) -> String {
    path.file_stem()
        .and_then(|it| it.to_str())
        .unwrap_or("whelk-server-net")
        .to_string()
}

fn wg_tool(name: &str) -> Result<(), String> {
    std::process::Command::new(name)
        .arg("--version")
        .output()
        .map(|_| ())
        .map_err(|_| {
            format!(
                "`{name}` is not on this machine, so the private network cannot be built. Install \
                 wireguard-tools: `brew install wireguard-tools` on macOS, or your distribution's \
                 package on Linux."
            )
        })
}

fn wg_quick(action: &str, path: &Path) -> Result<(), String> {
    let out = std::process::Command::new("wg-quick")
        .arg(action)
        .arg(path)
        .output()
        .map_err(|why| format!("Could not run `wg-quick {action}`: {why}"))?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(format!(
        "`wg-quick {action} {}` failed: {}. Bringing an interface up needs root, so run this with \
         sudo, or bring it up by hand and set {ENDPOINT_KEY} yourself.",
        path.display(),
        if said.is_empty() {
            "no message".to_string()
        } else {
            said
        }
    ))
}

const SUDOERS_PATH: &str = "/etc/sudoers.d/whelk-server-net";

pub(crate) fn sudoers_line(user: &str, wg: &str, interface: &str) -> String {
    format!("{user} ALL=(root) NOPASSWD: {wg} set {interface} peer *\n")
}

pub(crate) fn managed_sudoers_line(
    user: &str,
    wg: &str,
    wg_quick: &str,
    interface: &str,
    conf: &str,
) -> String {
    format!("{user} ALL=(root) NOPASSWD: {wg} set {interface} peer *, {wg_quick} up {conf}\n")
}

pub(crate) fn safe_for_sudoers(interface: &str, conf: &str) -> Result<(), String> {
    let interface_ok = (1..=15).contains(&interface.len())
        && interface
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '=' | '+' | '-'));
    if !interface_ok {
        return Err(format!(
            "WHELK_OVERLAY_INTERFACE={interface:?} is not a valid interface name. It must be 1 to \
             15 characters of letters, digits, or _.=+-. That value reaches a sudoers rule, so a \
             space, comma or newline in it is refused rather than written."
        ));
    }
    let conf_ok = !conf.is_empty()
        && conf
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | '=' | '+' | '-'));
    if !conf_ok {
        return Err(format!(
            "the interface configuration path {conf:?} contains a character that is not allowed in \
             a sudoers rule. Set WHELK_OVERLAY_KEY_PATH to a plain filesystem path with no spaces, \
             commas or newlines."
        ));
    }
    Ok(())
}

fn owning_user() -> Result<String, String> {
    invoking_user().ok_or_else(|| {
        "Run this with sudo rather than as root directly: the grant has to name the account the \
         server runs as, and SUDO_USER is how this reads it."
            .to_string()
    })
}

fn tool_path(name: &str) -> Result<String, String> {
    let out = std::process::Command::new("command")
        .args(["-v", name])
        .output()
        .or_else(|_| {
            std::process::Command::new("sh")
                .args(["-c", &format!("command -v {name}")])
                .output()
        })
        .map_err(|why| format!("Could not find `{name}`: {why}"))?;
    let found = String::from_utf8_lossy(&out.stdout).trim().to_string();
    match found.starts_with('/') {
        true => Ok(found),
        false => Err(format!(
            "`{name}` is not on this machine's PATH, so the server cannot be given permission to \
             run it. Install wireguard-tools and run this again."
        )),
    }
}

fn grant_peer_rights(interface: &str, wg: &str) -> Result<(), String> {
    let user = owning_user()?;
    write_sudoers(&sudoers_line(&user, wg, interface))
}

fn write_sudoers(line: &str) -> Result<(), String> {
    let staged = std::path::PathBuf::from("/etc/sudoers.d/.whelk-server-net.writing");
    whelk_core::secret_file::write_private_file(&staged, line)?;

    let checked = std::process::Command::new("visudo")
        .args(["-c", "-f"])
        .arg(&staged)
        .output()
        .map_err(|why| format!("Could not run `visudo` to check the grant: {why}"))?;
    if !checked.status.success() {
        let _ = std::fs::remove_file(&staged);
        return Err(format!(
            "The permission this would grant does not parse, so nothing was written: {}",
            String::from_utf8_lossy(&checked.stderr).trim()
        ));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o440))
            .map_err(|why| format!("Could not set the mode of the grant: {why}"))?;
    }
    std::fs::rename(&staged, SUDOERS_PATH).map_err(|why| {
        let _ = std::fs::remove_file(&staged);
        format!("Could not put the grant at {SUDOERS_PATH}: {why}")
    })
}

fn revoke_peer_rights() {
    let _ = std::fs::remove_file(SUDOERS_PATH);
}

pub fn net_enable(endpoint: Option<&str>, port: Option<&str>, managed: bool) -> Result<(), String> {
    let Some(endpoint) = endpoint.filter(|it| !it.trim().is_empty()) else {
        return Err(
            "Name the address your devices reach this machine on, with the port: `whelk server net \
             enable --endpoint mac-studio.local:51820`. Whelk does not guess it, because the \
             address your phone can reach is a thing only you know."
                .to_string(),
        );
    };
    reject_line_break(endpoint, "endpoint")?;
    if !endpoint.contains(':') {
        return Err(format!(
            "`{endpoint}` names no port. A client dials host:port, so write it as \
             `{endpoint}:{}`.",
            whelk_core::overlay::overlay_default_listen_port()
        ));
    }
    let listen_port = match port {
        Some(raw) => raw
            .trim()
            .parse::<u16>()
            .map_err(|_| format!("`{raw}` is not a port. It must be a number from 1 to 65535."))?,
        None => endpoint
            .rsplit(':')
            .next()
            .and_then(|it| it.parse::<u16>().ok())
            .unwrap_or_else(whelk_core::overlay::overlay_default_listen_port),
    };

    wg_tool("wg")?;
    wg_tool("wg-quick")?;

    if managed {
        let (_env_path, env_content) = read_env_file()?;
        let interface =
            env_setting(&env_content, INTERFACE_KEY).unwrap_or_else(|| "wg0".to_string());
        let conf = managed_conf_path(&env_content, &interface)?;
        safe_for_sudoers(&interface, &conf.to_string_lossy())?;
        let wg = tool_path("wg")?;
        let wg_quick = tool_path("wg-quick")?;
        let user = owning_user()?;
        write_sudoers(&managed_sudoers_line(
            &user,
            &wg,
            &wg_quick,
            &interface,
            &conf.to_string_lossy(),
        ))?;
        let port = listen_port.to_string();
        write_settings(&[
            (ENDPOINT_KEY, endpoint),
            (INTERFACE_KEY, &interface),
            (MANAGE_KEY, "1"),
            (WG_PATH_KEY, &wg),
            (WG_QUICK_PATH_KEY, &wg_quick),
            (LISTEN_PORT_KEY, &port),
        ])?;
        println!(
            "Managed mode is on. The server mints its own key and brings {interface} up on \
             every start."
        );
        println!(
            "Granted it `wg set {interface} peer` and `wg-quick up {}`, and set the endpoint \
             to {endpoint} on port {listen_port}.",
            conf.display()
        );
        println!("Start or restart the server to bring the network up.");
        return Ok(());
    }

    let Some(config) = interface_config_path() else {
        return Err("HOME is not set, so there is nowhere to write the interface.".to_string());
    };
    let Some(parent) = config.parent() else {
        return Err(format!("{} has no directory.", config.display()));
    };
    std::fs::create_dir_all(parent)
        .map_err(|why| format!("Could not make {}: {why}", parent.display()))?;

    let private_key = match std::fs::read_to_string(&config) {
        Ok(existing) => existing
            .lines()
            .find_map(|line| line.trim().strip_prefix("PrivateKey = "))
            .map(str::to_string)
            .ok_or_else(|| {
                format!(
                    "{} exists and names no PrivateKey. Move it aside and run this again: \
                     overwriting it would change this server's identity and every enrolled device \
                     would stop reaching it.",
                    config.display()
                )
            })?,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => {
            whelk_record::key::mint_server_overlay_key()
        }
        Err(why) => return Err(format!("Could not read {}: {why}", config.display())),
    };

    let public_key = whelk_core::overlay::overlay_public_key_for(private_key.clone())
        .map_err(|why| format!("The private key cannot be read: {why}"))?;

    whelk_core::secret_file::write_private_file(
        &config,
        &whelk_core::overlay::overlay_server_config(private_key, listen_port),
    )?;
    give_back_to_owner(&config);
    if let Some(parent) = config.parent() {
        give_back_to_owner(parent);
    }

    wg_quick("up", &config)?;

    let interface = interface_name(&config);
    let wg = tool_path("wg")?;
    grant_peer_rights(&interface, &wg)?;
    write_settings(&[
        (ENDPOINT_KEY, endpoint),
        (PUBLIC_KEY_KEY, &public_key),
        (INTERFACE_KEY, &interface),
        (WG_PATH_KEY, &wg),
    ])?;

    println!("The private network is on.");
    println!("  interface   {interface}");
    println!("  peer rights {SUDOERS_PATH}");
    println!(
        "  address     {}",
        whelk_core::overlay::overlay_server_address()
    );
    println!("  endpoint    {endpoint}");
    println!("  public key  {public_key}");
    println!();
    println!(
        "Restart the server so it reads these, then forward UDP {listen_port} to this machine. A \
         client can ask the router for you: press Open the port in its Private network settings, \
         or send /net open in a conversation."
    );
    Ok(())
}

pub fn net_disable() -> Result<(), String> {
    let (path, existing) = read_env_file()?;

    if is_managed(&existing) {
        let interface = env_setting(&existing, INTERFACE_KEY).unwrap_or_else(|| "wg0".to_string());
        let conf = managed_conf_path(&existing, &interface)?;
        if conf.exists() {
            wg_quick("down", &conf)?;
        }
        revoke_peer_rights();
        let rewritten = clear_settings(
            &existing,
            &[
                ENDPOINT_KEY,
                PUBLIC_KEY_KEY,
                INTERFACE_KEY,
                WG_PATH_KEY,
                WG_QUICK_PATH_KEY,
                LISTEN_PORT_KEY,
                MANAGE_KEY,
            ],
        );
        replace_env_file(&path, &rewritten)?;
        println!("The private network is off, and managed mode is cleared.");
        println!("The server's minted key is kept, so turning it on again keeps this server's");
        println!("identity and every enrolled device still reaches it.");
        return Ok(());
    }

    let Some(config) = interface_config_path() else {
        return Err("HOME is not set, so the interface cannot be found.".to_string());
    };
    if config.exists() {
        wg_quick("down", &config)?;
    }
    revoke_peer_rights();
    let rewritten = clear_settings(
        &existing,
        &[ENDPOINT_KEY, PUBLIC_KEY_KEY, INTERFACE_KEY, WG_PATH_KEY],
    );
    replace_env_file(&path, &rewritten)?;
    println!("The private network is off. The interface's key is kept at");
    println!("  {}", config.display());
    println!("so turning it on again keeps this server's identity and every enrolled device still");
    println!("reaches it. Delete that file to start over.");
    Ok(())
}

pub fn net_status() -> Result<(), String> {
    if let Ok((_path, content)) = read_env_file() {
        if is_managed(&content) {
            let interface =
                env_setting(&content, INTERFACE_KEY).unwrap_or_else(|| "wg0".to_string());
            let public_key = managed_key_path(&content)
                .ok()
                .and_then(|path| std::fs::read_to_string(path).ok())
                .map(|key| key.trim().to_string())
                .filter(|key| !key.is_empty())
                .and_then(|key| whelk_core::overlay::overlay_public_key_for(key).ok());
            let up = std::path::Path::new(&format!("/sys/class/net/{interface}")).exists();
            println!(
                "interface   {interface} ({}), managed by the server",
                if up { "up" } else { "down" }
            );
            println!(
                "peer rights {}",
                match std::path::Path::new(SUDOERS_PATH).exists() {
                    true => "granted",
                    false =>
                        "not granted, so no device can be given an address. Run `sudo whelk server \
                         net enable --managed --endpoint <host:port>` again",
                }
            );
            println!(
                "address     {}",
                whelk_core::overlay::overlay_server_address()
            );
            if let Some(endpoint) = env_setting(&content, ENDPOINT_KEY) {
                println!("endpoint    {endpoint}");
            }
            match public_key {
                Some(key) => println!("public key  {key}"),
                None => {
                    println!(
                        "public key  not minted yet; start the server once and it mints its key"
                    )
                }
            }
            return Ok(());
        }
    }

    let Some(config) = interface_config_path() else {
        return Err("HOME is not set, so the interface cannot be found.".to_string());
    };
    if !config.exists() {
        println!("This server runs no private network.");
        println!("Reach it from anywhere in one of two ways:");
        println!("  1. whelk server net enable --endpoint <host:port>   builds the Whelk private network.");
        println!("  2. Install Tailscale or Headscale here and on each device, then use the Tailscale address. Whelk builds no mesh, so a network behind CGNAT needs this path.");
        return Ok(());
    }
    let text = std::fs::read_to_string(&config)
        .map_err(|why| format!("Could not read {}: {why}", config.display()))?;
    let public_key = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("PrivateKey = "))
        .map(str::to_string)
        .and_then(|key| whelk_core::overlay::overlay_public_key_for(key).ok());
    let interface = interface_name(&config);
    let named = whelk_core::overlay::overlay_kernel_interface(interface.clone());
    let up = std::process::Command::new("wg")
        .args(["show", &named])
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false);

    println!(
        "interface   {interface} ({})",
        if up { "up" } else { "down" }
    );
    println!(
        "peer rights {}",
        match std::path::Path::new(SUDOERS_PATH).exists() {
            true => "granted",
            false =>
                "not granted, so no device can be given an address. Run `sudo whelk server net \
                 enable --endpoint <host:port>` again",
        }
    );
    println!(
        "address     {}",
        whelk_core::overlay::overlay_server_address()
    );
    match public_key {
        Some(key) => println!("public key  {key}"),
        None => println!("public key  unreadable, so no client can be given one"),
    }
    if !up {
        println!();
        println!("The interface is written and not up. Bring it up with:");
        println!("  sudo wg-quick up {}", config.display());
    }
    Ok(())
}

fn read_env_file() -> Result<(PathBuf, String), String> {
    let Some(service) = Service::here() else {
        return Err(
            "This platform runs no Whelk Server service, so there is no environment file to edit."
                .to_string(),
        );
    };
    let Some(path) = env_file(&service) else {
        return Err(
            "HOME is not set, so the server's environment file cannot be found.".to_string(),
        );
    };
    if !path.exists() {
        return Err(missing_env_file(&path));
    }
    let existing = std::fs::read_to_string(&path)
        .map_err(|why| format!("Could not read {}: {why}", path.display()))?;
    Ok((path, existing))
}

fn missing_env_file(path: &Path) -> String {
    let old = migrate::old_env_beside(path);
    if old.exists() {
        return format!(
            "The server on this machine is installed under its old name, with its settings in {}. \
             Run `whelk server update` first: it moves the settings to {} and the service to its \
             new name.",
            old.display(),
            path.display()
        );
    }
    format!(
        "There is no environment file at {}. Run `whelk server install` first: it writes one \
         from the template and generates a token.",
        path.display()
    )
}

fn replace_env_file(path: &Path, contents: &str) -> Result<(), String> {
    let temporary = path.with_extension("env.writing");
    let mut handle = create_private_file(&temporary)
        .map_err(|why| format!("Could not write beside {}: {why}", path.display()))?;
    handle
        .write_all(contents.as_bytes())
        .and_then(|()| handle.sync_all())
        .map_err(|why| format!("Could not write {}: {why}", temporary.display()))?;
    copy_permissions(path, &temporary)?;
    std::fs::rename(&temporary, path)
        .map_err(|why| format!("Could not replace {}: {why}", path.display()))?;
    give_back_to_owner(path);
    Ok(())
}

fn write_settings(pairs: &[(&str, &str)]) -> Result<(), String> {
    let (path, existing) = read_env_file()?;
    let rewritten = set_settings(&existing, pairs);
    replace_env_file(&path, &rewritten)
}

const DOWNLOADS: &str = "https://downloads.getwhelk.com";

fn channel_named(asked: Option<String>) -> String {
    asked
        .map(|it| it.trim().to_ascii_lowercase())
        .filter(|it| matches!(it.as_str(), "live" | "beta" | "nightly"))
        .unwrap_or_else(|| "live".to_string())
}

#[derive(Debug, PartialEq)]
struct HubAsset {
    kind: &'static str,
    name: &'static str,
    engine: &'static str,
    cli: &'static str,
}

fn hub_asset_for(os: &str, arch: &str) -> Option<HubAsset> {
    let (kind, name, engine, cli) = match (os, arch) {
        ("linux", "x86_64") => (
            "server-linux",
            "whelk-server-linux-x86_64",
            "whelk-llama-linux-x86_64.tar.gz",
            "whelk-cli-linux-x86_64",
        ),
        ("linux", "aarch64") => (
            "server-linux",
            "whelk-server-linux-aarch64",
            "whelk-llama-linux-aarch64.tar.gz",
            "whelk-cli-linux-aarch64",
        ),
        ("macos", "x86_64" | "aarch64") => (
            "server-macos",
            "whelk-server",
            "whelk-llama-macos.tar.gz",
            "whelk-cli-macos",
        ),
        _ => return None,
    };
    Some(HubAsset {
        kind,
        name,
        engine,
        cli,
    })
}

fn cli_release(asset: &HubAsset, channel: &str) -> Option<Release> {
    let pointer = pointer_url(DOWNLOADS, asset, channel);
    let latest: serde_json::Value = ureq::get(&pointer)
        .call()
        .ok()?
        .body_mut()
        .read_json()
        .ok()?;
    let (version, url, sha256) = channel_platform(&latest, asset.cli).ok()?;
    Some(Release {
        kind: asset.kind,
        name: asset.cli,
        channel: channel.to_string(),
        version,
        url,
        sha256,
    })
}

fn place_cli(cli: &Release, dir: &Path) -> Result<PathBuf, String> {
    let tmp = dir.join(format!(".whelk.cli.{}", std::process::id()));
    download_verified(cli, RELEASE_SIGNING_KEY, &tmp).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    make_executable(&tmp)?;
    let target = dir.join("whelk");
    let previous = dir.join(".whelk.previous");
    let _ = std::fs::remove_file(&previous);
    let had = std::fs::symlink_metadata(&target).is_ok();
    if had {
        std::fs::rename(&target, &previous)
            .map_err(|why| format!("Could not set the old whelk CLI aside: {why}"))?;
    }
    match std::fs::rename(&tmp, &target) {
        Ok(()) => {
            let _ = std::fs::remove_file(&previous);
            give_back_to_owner(&target);
            Ok(target)
        }
        Err(why) => {
            let _ = std::fs::remove_file(&tmp);
            if had {
                let _ = std::fs::rename(&previous, &target);
            }
            Err(format!(
                "Could not put the whelk CLI at {}: {why}",
                target.display()
            ))
        }
    }
}

fn place_fetched_cli(asset: &HubAsset, channel: &str, server: &Path) {
    let Some(dir) = server.parent() else {
        return;
    };
    match cli_release(asset, channel) {
        Some(cli) => match place_cli(&cli, dir) {
            Ok(target) => println!(
                "Placed the whelk CLI {} beside the server at {}.",
                cli.version,
                target.display()
            ),
            Err(why) => println!(
                "Note: the whelk CLI was not placed beside the server ({why}). The server is \
                 installed; run `whelk server update` again to retry."
            ),
        },
        None => println!(
            "Note: the {channel} channel names no {} yet, so the whelk CLI was not placed beside \
             the server. The admin page serves pair, model and update meanwhile.",
            asset.cli
        ),
    }
}

fn copy_running_cli_beside(server: &Path) {
    let Some(dir) = server.parent() else {
        return;
    };
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let target = dir.join("whelk");
    if exe == target {
        return;
    }
    match std::fs::copy(&exe, &target) {
        Ok(_) => {
            let _ = make_executable(&target);
            give_back_to_owner(&target);
            println!("Placed the whelk CLI beside the server at {}.", target.display());
        }
        Err(why) => println!(
            "Note: could not place the whelk CLI beside the server ({why}). The server is installed."
        ),
    }
}

fn this_hub_asset() -> Result<HubAsset, String> {
    hub_asset_for(std::env::consts::OS, std::env::consts::ARCH).ok_or_else(|| {
        format!(
            "No Whelk Server binary is published for {} on {}. The published ones are Linux \
             x86_64 and aarch64, and one universal macOS build. Run the container image \
             instead, or pass --binary <path>.",
            std::env::consts::OS,
            std::env::consts::ARCH
        )
    })
}

fn pointer_url(downloads: &str, asset: &HubAsset, channel: &str) -> String {
    format!("{downloads}/{}/{channel}/latest.json", asset.kind)
}

fn signed_comment(release: &Release) -> String {
    format!(
        "{}/{} {} {}",
        release.kind, release.channel, release.version, release.name
    )
}

fn version_key(version: &str) -> (Vec<u64>, bool) {
    let before_build = version.split('+').next().unwrap_or(version);
    let is_release = !before_build.contains('-');
    let core = before_build.split('-').next().unwrap_or(before_build);
    let numbers = core
        .split('.')
        .filter_map(|part| part.parse::<u64>().ok())
        .collect();
    (numbers, is_release)
}

fn newer(candidate: &str, running: &str) -> bool {
    let (candidate_core, candidate_release) = version_key(candidate);
    let (running_core, running_release) = version_key(running);
    match candidate_core.cmp(&running_core) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => candidate_release && !running_release,
    }
}

fn channel_platform(
    latest: &serde_json::Value,
    asset: &str,
) -> Result<(String, String, String), String> {
    let version = latest
        .get("version")
        .and_then(serde_json::Value::as_str)
        .ok_or("the channel pointer names no version")?
        .to_string();
    let entry = latest
        .get("platforms")
        .and_then(|platforms| platforms.get(asset))
        .ok_or_else(|| format!("the channel pointer has no {asset} build"))?;
    let url = entry
        .get("url")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| format!("the {asset} entry names no url"))?
        .to_string();
    let sha256 = entry
        .get("sha256")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| format!("the {asset} entry names no sha256"))?
        .to_string();
    Ok((version, url, sha256))
}

fn systemd_exec_path() -> Option<PathBuf> {
    let shown = std::process::Command::new("systemctl")
        .args([
            "--user",
            "show",
            "whelk-server",
            "-p",
            "ExecStart",
            "--value",
        ])
        .output()
        .ok()?;
    let value = String::from_utf8_lossy(&shown.stdout);
    let path = value
        .split("path=")
        .nth(1)?
        .split([' ', ';'])
        .next()?
        .trim();
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}

fn launch_agent_exec_path(plist: &str) -> Option<PathBuf> {
    let path = plist.split("exec \"").nth(1)?.split('"').next()?.trim();
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}

fn service_exec_path(service: &Service) -> Option<PathBuf> {
    match service {
        Service::Systemd => systemd_exec_path(),
        Service::LaunchAgent => {
            let home = owning_home()?;
            let plist = PathBuf::from(home).join("Library/LaunchAgents/com.whelk.server.plist");
            launch_agent_exec_path(&std::fs::read_to_string(plist).ok()?)
        }
    }
}

fn inside_app_bundle(path: &Path) -> bool {
    path.components()
        .any(|part| part.as_os_str().to_string_lossy().ends_with(".app"))
}

pub(crate) fn server_stack(verb: &str, dir: Option<&str>) -> Result<std::process::Output, String> {
    let service = Service::here().ok_or(
        "This platform runs no Whelk Server service. Run `whelk-server stack` in the environment of the server instead.",
    )?;
    let binary = installed_hub_binary(&service)?;
    let (_, content) = read_env_file()?;
    let mut command = std::process::Command::new(&binary);
    command
        .arg("stack")
        .arg(verb)
        .args(dir)
        .env_clear()
        .envs(std::env::var_os("PATH").map(|path| ("PATH", path)))
        .envs(owning_home().map(|home| ("HOME", home)))
        .envs(env_assignments(&content));
    command.output().map_err(|why| {
        format!(
            "Could not run {} stack {verb}: {why}. Check that the whelk-server binary is installed.",
            binary.display()
        )
    })
}

fn env_assignments(content: &str) -> Vec<(String, String)> {
    content
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let line = line.strip_prefix("export ").unwrap_or(line);
            let (name, value) = line.split_once('=')?;
            let name = name.trim();
            (!name.is_empty() && !name.contains(char::is_whitespace))
                .then(|| (name.to_string(), unquoted(value.trim().to_string())))
        })
        .collect()
}

fn installed_hub_binary(service: &Service) -> Result<PathBuf, String> {
    if let Some(path) = service_exec_path(service) {
        return Ok(path);
    }
    let found = std::process::Command::new("sh")
        .args(["-c", "command -v whelk-server"])
        .output()
        .map_err(|why| format!("Could not look for the whelk-server binary: {why}"))?;
    let path = String::from_utf8_lossy(&found.stdout).trim().to_string();
    if path.is_empty() {
        return Err(
            "There is no whelk-server service to update. Install one first with \
             `whelk server install`."
                .to_string(),
        );
    }
    Ok(PathBuf::from(path))
}

fn download_to(url: &str, path: &Path) -> Result<(), String> {
    let mut response = ureq::get(url)
        .call()
        .map_err(|why| format!("Could not download {url}: {why}"))?;
    let mut reader = response.body_mut().as_reader();
    let mut file = create_private_file(path)
        .map_err(|why| format!("Could not create {}: {why}", path.display()))?;
    std::io::copy(&mut reader, &mut file)
        .map_err(|why| format!("Could not write {}: {why}", path.display()))?;
    Ok(())
}

fn download_text(url: &str) -> Result<String, String> {
    ureq::get(url)
        .call()
        .map_err(|why| format!("Could not download {url}: {why}"))?
        .body_mut()
        .read_to_string()
        .map_err(|why| format!("Could not read {url}: {why}"))
}

const RELEASE_SIGNING_KEY: &str = "RWQof2d6E1vZlPwcvChl4E4FDMiPP8Y35oFnpKxk8r9wOrVUFwfYmi9k";

fn verified_digest(
    sidecar: &str,
    signature: &str,
    public_key: &str,
    expected_comment: &str,
) -> Result<String, String> {
    let key = PublicKey::from_base64(public_key)
        .map_err(|why| format!("The embedded release key is unreadable: {why}"))?;
    let signature = Signature::decode(signature)
        .map_err(|why| format!("The release signature is malformed: {why}"))?;
    key.verify(sidecar.as_bytes(), &signature, false).map_err(|_| {
        "The signature does not verify against the Whelk release key. The download was tampered \
         with, or it was not signed by Whelk. It was not installed."
            .to_string()
    })?;
    if signature.trusted_comment() != expected_comment {
        return Err(format!(
            "The signature vouches for \"{}\", not \"{expected_comment}\". A rollback or a \
             wrong-architecture binary was served. It was not installed.",
            signature.trusted_comment()
        ));
    }
    sidecar
        .split_whitespace()
        .next()
        .map(str::to_string)
        .ok_or_else(|| "The signed digest was empty. It was not installed.".to_string())
}

fn verify_release_signature(
    release: &Release,
    digest: &str,
    public_key: &str,
) -> Result<(), String> {
    let url = &release.url;
    let sidecar = download_text(&format!("{url}.sha256")).map_err(|why| {
        format!(
            "Could not fetch the signed digest beside {url}, so the download's provenance is \
             unproven. It was not installed. {why}"
        )
    })?;
    let signature = download_text(&format!("{url}.sha256.minisig")).map_err(|why| {
        format!(
            "Could not fetch the signature beside {url}, so the download's provenance is \
             unproven. It was not installed. {why}"
        )
    })?;
    let expected_comment = signed_comment(release);
    let signed = verified_digest(&sidecar, &signature, public_key, &expected_comment)?;
    if !digest.eq_ignore_ascii_case(&signed) {
        return Err(format!(
            "The download hashed {digest}, but the signature vouches for {signed}. It was not \
             installed."
        ));
    }
    Ok(())
}

fn restart_service(service: &Service) -> Result<(), String> {
    let command = match service {
        Service::Systemd => {
            let mut command = std::process::Command::new("systemctl");
            command.args(["--user", "restart", "whelk-server"]);
            command
        }
        Service::LaunchAgent => {
            let mut command = std::process::Command::new("sh");
            command.args([
                "-c",
                "launchctl kickstart -k \"gui/$(id -u)/com.whelk.server\"",
            ]);
            command
        }
    };
    run(command)
}

pub fn update_check(running: Option<&str>) -> Result<serde_json::Value, String> {
    let asset = this_hub_asset()?;
    let channel = asked_channel();
    let (binary, _, _) = latest_release(DOWNLOADS, &asset, channel.clone())?;
    Ok(update_report(running, &binary.version, &channel))
}

fn update_report(running: Option<&str>, latest: &str, channel: &str) -> serde_json::Value {
    serde_json::json!({
        "current": running,
        "latest": latest,
        "available": running.is_some_and(|running| newer(latest, running)),
        "channel": channel,
    })
}

pub fn describe_update_check(report: &serde_json::Value) -> String {
    let text = |key: &str| report[key].as_str().unwrap_or("unknown");
    if report["available"].as_bool().unwrap_or(false) {
        format!(
            "An update is available: {}. Whelk Server is at {}. Run `whelk server update`.",
            text("latest"),
            text("current")
        )
    } else if report["current"].is_null() {
        format!(
            "The latest release on the {} channel is {}. The server did not answer, so its version is unknown.",
            text("channel"),
            text("latest")
        )
    } else {
        format!(
            "Whelk Server is at {}, and the latest release is {}. Nothing to do.",
            text("current"),
            text("latest")
        )
    }
}

pub fn update(
    force: bool,
    running: Option<&str>,
    loops: u64,
    probe: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    let service = Service::here().ok_or(
        "This platform runs Whelk Server under neither systemd nor launchd, so there is no \
         service to update. Run the container image, and pull a new image to update it.",
    )?;
    let asset = this_hub_asset()?;
    if let Some(env) = env_file(&service) {
        migrate_channel(&env)?;
    }
    let (binary, engine, sidecar) = latest_release(DOWNLOADS, &asset, asked_channel())?;
    let version = binary.version.clone();
    let old = env_file(&service)
        .and_then(|env| migrate::OldInstall::find(&service, &env))
        .filter(migrate::OldInstall::has_service);

    if let Some(running) = running {
        if old.is_none() && !force && !newer(&version, running) {
            println!(
                "Whelk Server is at {running}, and the latest release is {version}. \
                 Nothing to do."
            );
            return Ok(());
        }
    }
    if loops > 0 && !force {
        return Err(format!(
            "{loops} loop(s) are running, and the update restarts the server, which would \
             interrupt them. Wait until they finish, or re-run with --force."
        ));
    }
    if let Some(old) = old {
        return update_from_old_name(&service, &old, &binary, &engine, &sidecar, probe);
    }

    let installed = installed_hub_binary(&service)?;
    if inside_app_bundle(&installed) {
        return Err(format!(
            "Whelk Server runs from inside an app at {}. Update the app instead: replacing a \
             file inside it would break the app's signature.",
            installed.display()
        ));
    }
    let directory = installed
        .parent()
        .ok_or("The installed binary has no directory to stage the new one beside.")?;
    let stage = directory.join(format!(".whelk-server.update.{}", std::process::id()));

    let staged = stage_release(&binary, &engine, RELEASE_SIGNING_KEY, &stage)?;
    if let Ok(existing) = std::fs::metadata(&installed) {
        std::fs::set_permissions(&staged.binary, existing.permissions())
            .map_err(|why| format!("Could not set the mode on the new binary: {why}"))?;
    }
    let placed = place_release(&staged, &installed);
    let _ = std::fs::remove_dir_all(&stage);
    let replaced = placed?;
    restart_service(&service)?;
    if let Err(why) = probe() {
        let restored = restore(&replaced);
        let _ = restart_service(&service);
        return Err(format!(
            "Whelk Server {version} was installed but did not answer after the restart ({why}). {}",
            if restored {
                format!("The previous binary and engine were put back and restarted; {} is still running the version it was.", installed.display())
            } else {
                format!(
                    "The previous binary or engine could not be put back; check {} and {}.",
                    installed.display(),
                    engine_dir(directory).display()
                )
            }
        ));
    }
    discard(&replaced);
    place_sidecar(&sidecar, RELEASE_SIGNING_KEY, directory);
    place_fetched_cli(&asset, &asked_channel(), &installed);
    println!(
        "Whelk Server, its llama-server and the whelk CLI updated to {version}, restarted, and answering."
    );
    Ok(())
}

fn update_from_old_name(
    service: &Service,
    old: &migrate::OldInstall,
    binary: &Release,
    engine: &Release,
    sidecar: &Option<Release>,
    probe: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    let version = &binary.version;
    let home = owning_home().ok_or("HOME is not set, so the old install cannot be found.")?;
    let previous = old.previous_binary(Path::new(&home));
    if inside_app_bundle(&previous) {
        return Err(format!(
            "Whelk Server runs from inside an app at {}. Update the app instead: replacing a \
             file inside it would break the app's signature.",
            previous.display()
        ));
    }
    let directory = previous
        .parent()
        .ok_or("The installed binary has no directory to stage the new one beside.")?
        .to_path_buf();
    let target = directory.join("whelk-server");
    let had_new_service = migrate::new_service_file(service).is_some_and(|file| file.exists());
    let stage = directory.join(format!(".whelk-server.update.{}", std::process::id()));
    let staged = stage_release(binary, engine, RELEASE_SIGNING_KEY, &stage)?;
    if let Ok(existing) = std::fs::metadata(&previous) {
        std::fs::set_permissions(&staged.binary, existing.permissions())
            .map_err(|why| format!("Could not set the mode on the new binary: {why}"))?;
    }
    if let Some(env) = env_file(service) {
        migrate::migrate_env_file(&old.env, &env)?;
    }
    old.stop(service);
    let placed = place_release(&staged, &target);
    let _ = std::fs::remove_dir_all(&stage);
    let replaced = placed.inspect_err(|_| old.start(service))?;
    let target_text = target.display().to_string();
    let started = run_installer(Some(Some(&target_text)), false, old.timer).and_then(|_| probe());
    if let Err(why) = started {
        if !had_new_service {
            migrate::remove_new_service(service);
        }
        let restored = restore(&replaced);
        if replaced.binary.is_none() {
            let _ = std::fs::remove_file(&target);
        }
        old.start(service);
        return Err(format!(
            "Whelk Server {version} did not start under its new name ({why}). The service under \
             the old name was started again with its own binary and settings{}. Fix the cause, \
             then run `whelk server update` again.",
            if restored {
                String::new()
            } else {
                format!(
                    ", but the engine at {} could not be put back",
                    engine_dir(&directory).display()
                )
            }
        ));
    }
    discard(&replaced);
    place_sidecar(sidecar, RELEASE_SIGNING_KEY, &directory);
    old.retire(service, Some(&target));
    if let Ok(asset) = this_hub_asset() {
        place_fetched_cli(&asset, &binary.channel, &target);
    }
    println!("Whelk Server and its llama-server updated to {version}, restarted, and answering.");
    Ok(())
}

#[cfg(test)]
mod update_tests {
    use super::*;

    #[test]
    fn the_channel_is_live_unless_named_otherwise() {
        assert_eq!(channel_named(None), "live");
        assert_eq!(channel_named(Some(" Beta ".to_string())), "beta");
        assert_eq!(
            channel_named(Some("nightly-ish".to_string())),
            "live",
            "an unknown channel is not a channel"
        );
        assert_eq!(channel_named(Some("alpha".to_string())), "live");
    }

    #[test]
    fn each_platform_reads_its_own_kind_and_channel_pointer() {
        let linux = hub_asset_for("linux", "aarch64").unwrap();
        assert_eq!(
            pointer_url(DOWNLOADS, &linux, "live"),
            "https://downloads.getwhelk.com/server-linux/live/latest.json"
        );
        let mac = hub_asset_for("macos", "x86_64").unwrap();
        assert_eq!(mac, hub_asset_for("macos", "aarch64").unwrap());
        assert_eq!(
            pointer_url(DOWNLOADS, &mac, "beta"),
            "https://downloads.getwhelk.com/server-macos/beta/latest.json"
        );
        assert_eq!(hub_asset_for("linux", "riscv64"), None);
        assert_eq!(hub_asset_for("windows", "x86_64"), None);
    }

    #[test]
    fn the_signed_comment_binds_kind_channel_version_and_asset() {
        let linux = hub_asset_for("linux", "x86_64").unwrap();
        let release = |name| Release {
            kind: linux.kind,
            name,
            channel: "nightly".to_string(),
            version: "2026.11.0-1400".to_string(),
            url: String::new(),
            sha256: String::new(),
        };
        assert_eq!(
            signed_comment(&release(linux.name)),
            "server-linux/nightly 2026.11.0-1400 whelk-server-linux-x86_64"
        );
        assert_eq!(
            signed_comment(&release(linux.engine)),
            "server-linux/nightly 2026.11.0-1400 whelk-llama-linux-x86_64.tar.gz"
        );
    }

    #[test]
    fn every_platform_names_its_engine_beside_its_binary() {
        for (os, arch, engine) in [
            ("linux", "x86_64", "whelk-llama-linux-x86_64.tar.gz"),
            ("linux", "aarch64", "whelk-llama-linux-aarch64.tar.gz"),
            ("macos", "aarch64", "whelk-llama-macos.tar.gz"),
            ("macos", "x86_64", "whelk-llama-macos.tar.gz"),
        ] {
            assert_eq!(hub_asset_for(os, arch).unwrap().engine, engine);
        }
    }

    #[test]
    fn every_platform_names_its_whelk_cli_beside_its_binary() {
        for (os, arch, cli) in [
            ("linux", "x86_64", "whelk-cli-linux-x86_64"),
            ("linux", "aarch64", "whelk-cli-linux-aarch64"),
            ("macos", "aarch64", "whelk-cli-macos"),
            ("macos", "x86_64", "whelk-cli-macos"),
        ] {
            assert_eq!(hub_asset_for(os, arch).unwrap().cli, cli);
        }
    }

    #[test]
    fn the_engine_directory_is_the_one_every_artifact_and_the_server_use() {
        let pattern = format!("\"{ENGINE_DIR}\"");
        assert!(include_str!("../../whelk-server/src/engine.rs")
            .contains(&format!("BUNDLED_DIR: &str = {pattern}")));
        assert!(include_str!("../../scripts/build-llama-server.sh")
            .contains(&format!("ENGINE_DIR={ENGINE_DIR}\n")));
        assert!(include_str!("../../whelk-server/Dockerfile")
            .contains(&format!("/usr/local/bin/{ENGINE_DIR}\n")));
        assert_eq!(engine_dir(Path::new("/b")), PathBuf::from("/b/whelk-llama"));
    }

    #[test]
    fn a_fetched_server_lands_in_the_users_local_bin() {
        assert_eq!(
            fetched_binary_path(Path::new("/home/ada")),
            PathBuf::from("/home/ada/.local/bin/whelk-server")
        );
    }

    #[test]
    fn the_launch_agent_names_the_binary_it_runs() {
        let plist = include_str!("../../whelk-server/packaging/com.whelk.server.plist")
            .replace("__BINARY__", "/Users/ada/.local/bin/whelk-server");
        assert_eq!(
            launch_agent_exec_path(&plist),
            Some(PathBuf::from("/Users/ada/.local/bin/whelk-server"))
        );
        assert_eq!(launch_agent_exec_path("<plist/>"), None);
    }

    #[test]
    fn a_server_inside_an_app_is_not_replaced_in_place() {
        assert!(inside_app_bundle(Path::new(
            "/Applications/Whelk.app/Contents/Helpers/whelk-server"
        )));
        assert!(!inside_app_bundle(Path::new(
            "/Users/ada/.local/bin/whelk-server"
        )));
    }

    #[test]
    fn a_higher_version_is_newer_and_an_equal_or_lower_one_is_not() {
        assert!(newer("2026.9.0", "2026.8.0"));
        assert!(newer("2026.8.1", "2026.8.0"));
        assert!(newer("2026.10.0", "2026.9.0"));
        assert!(!newer("2026.8.0", "2026.8.0"));
        assert!(!newer("2026.8.0", "2026.9.0"));
    }

    #[test]
    fn a_prerelease_never_sorts_above_the_release_it_precedes() {
        assert!(!newer("2026.9.0-beta.1", "2026.9.0"));
        assert!(newer("2026.9.0", "2026.9.0-beta.1"));
        assert!(newer("2026.9.0", "2026.8.0-beta.3"));
        assert!(!newer("2026.9.0-beta.1", "2026.9.0-beta.1"));
    }

    #[test]
    fn a_beta_or_nightly_build_sorts_below_the_live_release_of_its_version() {
        assert!(newer("2026.11.0-1400", "2026.10.0"));
        assert!(!newer("2026.10.0-1359", "2026.10.0"));
        assert!(newer("2026.10.0", "2026.10.0-1359"));
    }

    #[test]
    fn build_metadata_is_ignored() {
        assert!(!newer("2026.9.0+42", "2026.9.0+7"));
        assert!(!newer("2026.9.0", "2026.9.0+7"));
    }

    #[test]
    fn the_channel_pointer_yields_version_url_and_hash_for_an_arch() {
        let latest = serde_json::json!({
            "version": "2026.9.0",
            "platforms": {
                "whelk-server-linux-x86_64": {
                    "url": "https://downloads.example/whelk-server-linux-x86_64",
                    "sha256": "abc123"
                }
            }
        });
        let (version, url, sha256) =
            channel_platform(&latest, "whelk-server-linux-x86_64").unwrap();
        assert_eq!(version, "2026.9.0");
        assert_eq!(url, "https://downloads.example/whelk-server-linux-x86_64");
        assert_eq!(sha256, "abc123");
    }

    #[test]
    fn a_pointer_without_this_arch_names_the_arch_it_lacks() {
        let latest = serde_json::json!({ "version": "2026.9.0", "platforms": {} });
        let problem = channel_platform(&latest, "whelk-server-linux-aarch64").unwrap_err();
        assert!(problem.contains("whelk-server-linux-aarch64"));
    }
}

#[cfg(test)]
mod published_layout_tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/server-release");
    const TEST_KEY: &str = include_str!("../tests/fixtures/server-release/test.pub.key");

    fn downloads_host() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
        let base = format!("http://{}", listener.local_addr().unwrap());
        let served = base.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                if reader.read_line(&mut request).is_err() {
                    continue;
                }
                let mut header = String::new();
                while reader
                    .read_line(&mut header)
                    .map(|n| n > 2)
                    .unwrap_or(false)
                {
                    header.clear();
                }
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
                let answer = match std::fs::read(format!("{FIXTURE}{path}")) {
                    Ok(body) if path.ends_with("latest.json") => (
                        "200 OK",
                        String::from_utf8(body)
                            .unwrap()
                            .replace("https://downloads.getwhelk.com", &served)
                            .into_bytes(),
                    ),
                    Ok(body) => ("200 OK", body),
                    Err(_) => ("404 Not Found", Vec::new()),
                };
                let mut stream = stream;
                let _ = write!(
                    stream,
                    "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    answer.0,
                    answer.1.len()
                );
                let _ = stream.write_all(&answer.1);
            }
        });
        base
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("whelk-layout-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("whelk-server")
    }

    #[test]
    fn install_and_update_fetch_and_verify_each_published_server_and_engine() {
        let downloads = downloads_host();
        for (os, arch) in [
            ("linux", "x86_64"),
            ("linux", "aarch64"),
            ("macos", "aarch64"),
        ] {
            let asset = hub_asset_for(os, arch).unwrap();
            let (binary, engine, _) = latest_release(&downloads, &asset, "nightly".to_string())
                .unwrap_or_else(|why| panic!("{os} {arch}: {why}"));
            assert_eq!(binary.version, "2026.11.0-1400");
            assert_eq!(engine.version, "2026.11.0-1400");
            let stage = scratch(&format!("{os}-{arch}")).with_file_name("stage");
            let staged = stage_release(&binary, &engine, TEST_KEY.trim(), &stage)
                .unwrap_or_else(|why| panic!("{os} {arch}: {why}"));
            let published = format!(
                "{FIXTURE}/{}/nightly/2026.11.0-1400/{}",
                asset.kind, asset.name
            );
            assert_eq!(
                std::fs::read(&staged.binary).unwrap(),
                std::fs::read(published).unwrap()
            );
            assert!(staged.engine.join(ENGINE_PROGRAM).is_file());
        }
    }

    #[test]
    fn a_server_signed_for_another_channel_is_refused_and_removed() {
        let downloads = downloads_host();
        let asset = hub_asset_for("macos", "x86_64").unwrap();
        let (mut release, _, _) =
            latest_release(&downloads, &asset, "nightly".to_string()).unwrap();
        release.channel = "live".to_string();
        let into = scratch("wrong-channel");
        let problem = download_verified(&release, TEST_KEY.trim(), &into).unwrap_err();
        assert!(problem.contains("server-macos/nightly"), "{problem}");
        assert!(!into.exists());
    }

    #[test]
    fn an_engine_that_does_not_match_the_pointer_is_refused_and_nothing_is_staged() {
        let downloads = downloads_host();
        let asset = hub_asset_for("linux", "aarch64").unwrap();
        let (binary, mut engine, _) =
            latest_release(&downloads, &asset, "nightly".to_string()).unwrap();
        engine.sha256 = "0".repeat(64);
        let stage = scratch("wrong-engine").with_file_name("stage");
        let problem = stage_release(&binary, &engine, TEST_KEY.trim(), &stage)
            .err()
            .expect("a tampered engine is refused");
        assert!(problem.contains("not the 000"), "{problem}");
        assert!(!stage.exists());
    }

    #[test]
    fn a_download_that_does_not_match_the_pointer_is_refused_and_removed() {
        let downloads = downloads_host();
        let asset = hub_asset_for("linux", "x86_64").unwrap();
        let (mut release, _, _) =
            latest_release(&downloads, &asset, "nightly".to_string()).unwrap();
        release.sha256 = "0".repeat(64);
        let into = scratch("wrong-digest");
        let problem = download_verified(&release, TEST_KEY.trim(), &into).unwrap_err();
        assert!(problem.contains("not the 000"), "{problem}");
        assert!(!into.exists());
    }

    #[test]
    fn a_release_published_before_the_engine_names_the_way_out() {
        let latest = serde_json::json!({
            "version": "2026.10.0",
            "platforms": {
                "whelk-server": { "url": "https://downloads.example/whelk-server", "sha256": "abc" }
            }
        });
        let asset = hub_asset_for("macos", "aarch64").unwrap();
        let problem = releases_from(&latest, &asset, "live".to_string())
            .err()
            .expect("a release with no engine is refused");
        assert!(problem.contains("whelk-llama-macos.tar.gz"), "{problem}");
        assert!(problem.contains("WHELK_SERVER_CHANNEL"), "{problem}");
    }

    #[test]
    fn the_sidecar_is_optional_in_the_channel_pointer() {
        let asset = hub_asset_for("macos", "aarch64").unwrap();
        let without = serde_json::json!({
            "version": "2026.11.0",
            "platforms": {
                "whelk-server": { "url": "https://d.example/whelk-server", "sha256": "a" },
                "whelk-llama-macos.tar.gz": { "url": "https://d.example/e.tar.gz", "sha256": "b" }
            }
        });
        let (_, _, sidecar) = releases_from(&without, &asset, "live".to_string()).unwrap();
        assert!(
            sidecar.is_none(),
            "a pointer without the sidecar yields none"
        );

        let with = serde_json::json!({
            "version": "2026.11.0",
            "platforms": {
                "whelk-server": { "url": "https://d.example/whelk-server", "sha256": "a" },
                "whelk-llama-macos.tar.gz": { "url": "https://d.example/e.tar.gz", "sha256": "b" },
                "whelk-egress-proxy.tar": { "url": "https://d.example/s.tar", "sha256": "c" }
            }
        });
        let (_, _, sidecar) = releases_from(&with, &asset, "live".to_string()).unwrap();
        let sidecar = sidecar.expect("a pointer with the sidecar yields some");
        assert_eq!(sidecar.name, "whelk-egress-proxy.tar");
        assert_eq!(sidecar.sha256, "c");
    }

    #[test]
    fn a_channel_nothing_has_published_names_the_way_out() {
        let downloads = downloads_host();
        let asset = hub_asset_for("linux", "aarch64").unwrap();
        let problem = latest_release(&downloads, &asset, "beta".to_string())
            .err()
            .expect("no beta pointer in the fixture");
        assert!(problem.contains("WHELK_SERVER_CHANNEL"), "{problem}");
    }

    fn installed_beside(name: &str) -> (PathBuf, Staged) {
        let root = scratch(name);
        let directory = root.with_file_name("bin");
        std::fs::create_dir_all(engine_dir(&directory)).unwrap();
        std::fs::write(directory.join("whelk-server"), "old server").unwrap();
        std::fs::write(engine_dir(&directory).join(ENGINE_PROGRAM), "old engine").unwrap();
        let stage = root.with_file_name("stage");
        std::fs::create_dir_all(stage.join("unpacked").join(ENGINE_DIR)).unwrap();
        std::fs::write(stage.join("whelk-server"), "new server").unwrap();
        std::fs::write(
            stage.join("unpacked").join(ENGINE_DIR).join(ENGINE_PROGRAM),
            "new engine",
        )
        .unwrap();
        let staged = Staged {
            binary: stage.join("whelk-server"),
            engine: stage.join("unpacked").join(ENGINE_DIR),
        };
        (directory, staged)
    }

    fn read(path: PathBuf) -> String {
        std::fs::read_to_string(path).unwrap_or_default()
    }

    #[test]
    fn placing_a_release_replaces_the_binary_and_the_engine_together() {
        let (directory, staged) = installed_beside("place");
        let replaced = place_release(&staged, &directory.join("whelk-server")).unwrap();
        assert_eq!(read(directory.join("whelk-server")), "new server");
        assert_eq!(
            read(engine_dir(&directory).join(ENGINE_PROGRAM)),
            "new engine"
        );
        discard(&replaced);
        assert!(!directory.join(".whelk-server.previous").exists());
        assert!(!directory.join(".whelk-llama.previous").exists());
    }

    #[test]
    fn a_release_that_does_not_answer_puts_back_the_binary_and_the_engine() {
        let (directory, staged) = installed_beside("restore");
        let replaced = place_release(&staged, &directory.join("whelk-server")).unwrap();
        assert!(restore(&replaced));
        assert_eq!(read(directory.join("whelk-server")), "old server");
        assert_eq!(
            read(engine_dir(&directory).join(ENGINE_PROGRAM)),
            "old engine"
        );
    }

    #[test]
    fn a_server_installed_before_it_carried_an_engine_gains_one_and_loses_it_on_restore() {
        let (directory, staged) = installed_beside("first-engine");
        std::fs::remove_dir_all(engine_dir(&directory)).unwrap();
        let replaced = place_release(&staged, &directory.join("whelk-server")).unwrap();
        assert_eq!(
            read(engine_dir(&directory).join(ENGINE_PROGRAM)),
            "new engine"
        );
        assert!(restore(&replaced));
        assert!(!engine_dir(&directory).exists());
        assert_eq!(read(directory.join("whelk-server")), "old server");
    }
}

#[cfg(test)]
mod net_tests {
    use super::*;

    #[test]
    fn the_grant_names_one_command_on_one_interface() {
        let line = sudoers_line("alice", "/opt/homebrew/bin/wg", "whelk-server-net");
        assert_eq!(
            line,
            "alice ALL=(root) NOPASSWD: /opt/homebrew/bin/wg set whelk-server-net peer *\n"
        );
        assert!(
            line.contains(" peer *"),
            "wg set <iface> * also permits `private-key <path>`, which reads any file as root: \
             {line}"
        );
        assert!(
            !line.contains("ALL=(ALL)") && !line.contains(" ALL\n"),
            "the server is given one command, never a shell: {line}"
        );
        assert!(
            line.contains(" set whelk-server-net "),
            "the grant is bound to the interface this server made: {line}"
        );
    }

    #[test]
    fn the_grant_reaches_no_setting_but_a_peer() {
        let line = sudoers_line("alice", "/usr/bin/wg", "whelk-server-net");
        for reachable in ["private-key", "preshared-key", "listen-port", "fwmark"] {
            assert!(
                !line.contains(&format!(" {reachable}")),
                "the grant must not reach `wg set {reachable}`: {line}"
            );
        }
    }

    #[test]
    fn the_grant_reaches_no_other_interface() {
        let line = sudoers_line("alice", "/usr/bin/wg", "whelk-server-net");
        assert!(
            !line.contains("wg set *"),
            "a grant over every interface would let this reach a tunnel it did not make: {line}"
        );
    }

    #[test]
    fn a_user_name_that_is_not_one_is_refused_rather_than_written() {
        for hostile in [
            "root",
            "",
            "  ",
            "alice ALL=(ALL) NOPASSWD: /bin/sh",
            "a\nb",
        ] {
            std::env::set_var("SUDO_USER", hostile);
            assert!(
                owning_user().is_err(),
                "`{hostile}` reached the grant, and a name is not checked anywhere else"
            );
        }
        std::env::set_var("SUDO_USER", "alice");
        assert_eq!(owning_user().expect("an ordinary name"), "alice");
        std::env::remove_var("SUDO_USER");
    }

    #[test]
    fn a_setting_already_there_is_replaced_rather_than_repeated() {
        let existing = "WHELK_SERVER_TOKEN=abc\nWHELK_OVERLAY_ENDPOINT='old:51820'\n";
        let out = set_settings(existing, &[(ENDPOINT_KEY, "new:51820")]);
        assert_eq!(out.matches(ENDPOINT_KEY).count(), 1, "{out}");
        assert!(out.contains("WHELK_OVERLAY_ENDPOINT='new:51820'"), "{out}");
        assert!(out.contains("WHELK_SERVER_TOKEN=abc"), "{out}");
    }

    #[test]
    fn a_setting_that_is_absent_is_appended() {
        let out = set_settings("WHELK_SERVER_TOKEN=abc\n", &[(PUBLIC_KEY_KEY, "key=")]);
        assert!(out.contains("WHELK_OVERLAY_PUBLIC_KEY='key='"), "{out}");
    }

    #[test]
    fn a_commented_line_is_not_a_setting_and_survives() {
        let existing = "# WHELK_OVERLAY_ENDPOINT=example\n";
        let out = set_settings(existing, &[(ENDPOINT_KEY, "real:51820")]);
        assert!(out.contains("# WHELK_OVERLAY_ENDPOINT=example"), "{out}");
        assert!(out.contains("WHELK_OVERLAY_ENDPOINT='real:51820'"), "{out}");
    }

    #[test]
    fn clearing_removes_every_named_setting_and_nothing_else() {
        let existing =
            "WHELK_SERVER_TOKEN=abc\nWHELK_OVERLAY_ENDPOINT='a'\nWHELK_OVERLAY_PUBLIC_KEY='b'\n";
        let out = clear_settings(existing, &[ENDPOINT_KEY, PUBLIC_KEY_KEY, INTERFACE_KEY]);
        assert!(!out.contains(ENDPOINT_KEY), "{out}");
        assert!(!out.contains(PUBLIC_KEY_KEY), "{out}");
        assert!(out.contains("WHELK_SERVER_TOKEN=abc"), "{out}");
    }

    #[test]
    fn a_value_with_a_quote_in_it_cannot_break_out_of_the_line() {
        let out = set_settings("", &[(ENDPOINT_KEY, "it's:51820")]);
        assert!(out.contains(r#"'it'\''s:51820'"#), "{out}");
    }

    #[test]
    fn the_interface_is_named_for_the_file_that_configures_it() {
        assert_eq!(
            interface_name(Path::new("/home/x/.config/whelk/whelk-server-net.conf")),
            "whelk-server-net"
        );
    }

    #[test]
    fn an_endpoint_nobody_gave_is_refused_rather_than_guessed() {
        let refusal = net_enable(None, None, false).expect_err("refused");
        assert!(refusal.contains("--endpoint"), "{refusal}");
        let blank = net_enable(Some("  "), None, false).expect_err("refused");
        assert!(blank.contains("--endpoint"), "{blank}");
    }

    #[test]
    fn an_endpoint_with_no_port_says_which_port_to_write() {
        let refusal = net_enable(Some("mac-studio.local"), None, false).expect_err("refused");
        assert!(refusal.contains("mac-studio.local:51820"), "{refusal}");
    }

    #[test]
    fn a_port_that_is_not_a_number_is_refused_before_anything_is_written() {
        let refusal =
            net_enable(Some("mac-studio.local:51820"), Some("http"), false).expect_err("refused");
        assert!(refusal.contains("not a port"), "{refusal}");
    }

    #[test]
    fn an_endpoint_carrying_a_line_break_is_refused() {
        let refusal = net_enable(Some("host:51820\nWHELK_SERVER_TOKEN=stolen"), None, false)
            .expect_err("refused");
        assert!(refusal.contains("line break"), "{refusal}");
    }

    #[test]
    fn the_managed_grant_adds_wg_quick_up_for_the_servers_own_conf() {
        let line = managed_sudoers_line(
            "alice",
            "/usr/bin/wg",
            "/usr/bin/wg-quick",
            "wg0",
            "/home/alice/.config/whelk/wg0.conf",
        );
        assert_eq!(
            line,
            "alice ALL=(root) NOPASSWD: /usr/bin/wg set wg0 peer *, \
             /usr/bin/wg-quick up /home/alice/.config/whelk/wg0.conf\n"
        );
        assert!(
            line.contains("wg-quick up /home/alice/.config/whelk/wg0.conf"),
            "managed mode grants the exact conf path the server brings up, not a wildcard"
        );
        assert!(
            !line.contains("wg-quick up *"),
            "the grant must name the one conf, never any argument"
        );
    }

    #[test]
    fn the_stack_command_reads_every_assignment_in_the_env_file() {
        let content = "# WHELK_UPSTREAMS=commented\nWHELK_UPSTREAMS=lmstudio\nexport WHELK_FEEDS='https://a.example/feed'\n\nnot an assignment\n";
        assert_eq!(
            env_assignments(content),
            vec![
                ("WHELK_UPSTREAMS".to_string(), "lmstudio".to_string()),
                (
                    "WHELK_FEEDS".to_string(),
                    "https://a.example/feed".to_string()
                ),
            ]
        );
    }

    #[test]
    fn env_setting_reads_the_last_uncommented_assignment() {
        let content = "# WHELK_OVERLAY_INTERFACE=commented\nWHELK_OVERLAY_INTERFACE=wg7\nWHELK_OVERLAY_MANAGE_INTERFACE=1\n";
        assert_eq!(
            env_setting(content, INTERFACE_KEY).as_deref(),
            Some("wg7"),
            "a commented line must not win, and the real value must be read"
        );
        assert_eq!(env_setting(content, "WHELK_MISSING"), None);
        assert!(is_managed(content));
        assert!(!is_managed("WHELK_OVERLAY_MANAGE_INTERFACE=0\n"));
    }

    #[test]
    fn a_clean_interface_and_conf_are_safe_for_the_grant() {
        assert!(safe_for_sudoers("wg0", "/home/alice/.config/whelk/wg0.conf").is_ok());
        assert!(safe_for_sudoers("whelk-net", "/var/lib/whelk/keys/whelk-net.conf").is_ok());
    }

    #[test]
    fn an_interface_or_path_that_could_inject_the_grant_is_refused() {
        // Both come from a file the server can write, so a value carrying the
        // characters a sudoers rule is delimited by must never reach the line.
        assert!(
            safe_for_sudoers("wg0 peer */\nevil ALL=(root) NOPASSWD: ALL", "/x/wg0.conf").is_err()
        );
        assert!(safe_for_sudoers("wg0, x", "/x/wg0.conf").is_err());
        assert!(safe_for_sudoers("wg0 x", "/x/wg0.conf").is_err());
        assert!(safe_for_sudoers("", "/x/wg0.conf").is_err());
        assert!(safe_for_sudoers("thisnameiswaytoolong", "/x/wg0.conf").is_err());
        assert!(safe_for_sudoers("wg0", "/x/wg0.conf, evil").is_err());
        assert!(safe_for_sudoers("wg0", "/x/wg0.conf up /etc/wg.conf").is_err());
        assert!(safe_for_sudoers("wg0", "/x/wg0.conf\nevil").is_err());
    }

    #[test]
    fn the_managed_conf_path_follows_the_key_path_the_server_reads() {
        let content = "WHELK_OVERLAY_KEY_PATH=/var/lib/whelk/keys/overlay-server.key\n";
        let conf = managed_conf_path(content, "wg0").expect("path");
        assert_eq!(
            conf,
            PathBuf::from("/var/lib/whelk/keys/wg0.conf"),
            "the conf sits beside the server key, named for the interface"
        );
    }
}

#[cfg(test)]
mod signature_tests {
    use super::*;

    const TEST_KEY: &str = include_str!("../tests/fixtures/minisign/test.pub.key");
    const GOOD_SIDECAR: &str = include_str!("../tests/fixtures/minisign/good.sha256");
    const GOOD_SIG: &str = include_str!("../tests/fixtures/minisign/good.sha256.minisig");
    const GOOD_COMMENT: &str = "server-linux 2026.9.0 whelk-server-linux-x86_64";

    fn test_key() -> &'static str {
        TEST_KEY.trim()
    }

    #[test]
    fn a_valid_signature_yields_the_signed_digest() {
        let digest =
            verified_digest(GOOD_SIDECAR, GOOD_SIG, test_key(), GOOD_COMMENT).expect("verifies");
        assert_eq!(digest, GOOD_SIDECAR.split_whitespace().next().unwrap());
    }

    #[test]
    fn a_tampered_digest_is_refused() {
        let mut chars: Vec<char> = GOOD_SIDECAR.chars().collect();
        chars[0] = if chars[0] == 'a' { 'b' } else { 'a' };
        let tampered: String = chars.into_iter().collect();
        assert!(verified_digest(&tampered, GOOD_SIG, test_key(), GOOD_COMMENT).is_err());
    }

    #[test]
    fn a_tampered_signature_is_refused() {
        let payload = GOOD_SIG.lines().nth(1).expect("signature line");
        let flipped: String = {
            let mut c: Vec<char> = payload.chars().collect();
            let i = c.len() / 2;
            c[i] = if c[i] == 'A' { 'B' } else { 'A' };
            c.into_iter().collect()
        };
        let swapped = GOOD_SIG.replacen(payload, &flipped, 1);
        assert!(verified_digest(GOOD_SIDECAR, &swapped, test_key(), GOOD_COMMENT).is_err());
    }

    #[test]
    fn a_signature_from_the_wrong_key_is_refused() {
        assert!(
            verified_digest(GOOD_SIDECAR, GOOD_SIG, RELEASE_SIGNING_KEY, GOOD_COMMENT).is_err()
        );
    }

    #[test]
    fn an_older_version_in_the_signed_comment_is_refused() {
        let expected = "server-linux 2026.10.0 whelk-server-linux-x86_64";
        assert!(verified_digest(GOOD_SIDECAR, GOOD_SIG, test_key(), expected).is_err());
    }

    #[test]
    fn the_wrong_architecture_in_the_signed_comment_is_refused() {
        let expected = "server-linux 2026.9.0 whelk-server-linux-aarch64";
        assert!(verified_digest(GOOD_SIDECAR, GOOD_SIG, test_key(), expected).is_err());
    }

    #[test]
    fn a_rewritten_trusted_comment_fails_the_signature_not_the_comparison() {
        let forged = "server-linux 2026.10.0 whelk-server-linux-x86_64";
        let edited = GOOD_SIG.replacen(
            "trusted comment: server-linux 2026.9.0 whelk-server-linux-x86_64",
            &format!("trusted comment: {forged}"),
            1,
        );
        assert_ne!(
            edited, GOOD_SIG,
            "the trusted comment line must have changed"
        );
        assert!(
            verified_digest(GOOD_SIDECAR, &edited, test_key(), forged).is_err(),
            "editing the signed comment must break the signature even when the caller's \
             expected comment matches the edit"
        );
    }

    #[test]
    fn the_embedded_key_matches_the_published_manifest_key() {
        let manifest = include_str!("../../scripts/manifest-signing-key.json");
        let json: serde_json::Value = serde_json::from_str(manifest).expect("manifest json");
        assert_eq!(
            json["public_key"].as_str().expect("public_key"),
            RELEASE_SIGNING_KEY,
            "the embedded release key drifted from scripts/manifest-signing-key.json"
        );
    }
}
