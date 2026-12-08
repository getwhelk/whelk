use whelk_core::connector_egress::ConnectorEgress;
use whelk_core::plugin::{encode_manifest, verify_manifest, ConnectorTier, PluginBoundary};
use whelk_core::signature::Ed25519Verifier;

use crate::plugin_approvals::ApprovalStore;
use crate::plugin_catalog::{self, CatalogStore};
use crate::plugin_install::{roots, verify_one};
use crate::plugin_secrets::PluginSecretStore;

const USAGE: &str = "usage: whelk server plugin <catalog | install <plugin-id> | uninstall \
                     <plugin-id> | approve <manifest-file> | approvals | secret set <plugin-id> \
                     <env> | secret rm <plugin-id> <env> | secret list>\n       secret set reads \
                     the value from stdin, never the command line.";

pub fn plugin_command(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        Some("catalog") => catalog_list(),
        Some("install") => install(args.get(1).map(String::as_str)),
        Some("uninstall") => uninstall(args.get(1).map(String::as_str)),
        Some("approve") => approve(args.get(1).map(String::as_str)),
        Some("approvals") => approvals(),
        Some("secret") => secret(&args[1..]),
        _ => {
            eprintln!("{USAGE}");
            2
        }
    }
}

fn catalog_list() -> i32 {
    let roots = roots();
    let installs = CatalogStore::from_env();
    for listing in plugin_catalog::catalog() {
        let tier = verify_manifest(&listing.manifest, &roots, &Ed25519Verifier)
            .map(|tier| tier.wire())
            .unwrap_or("refused");
        let mark = if installs.is_installed(listing.id()) {
            "installed"
        } else {
            "available"
        };
        println!(
            "{}  {}  trust={tier}  boundary={}  license={}  {mark}",
            listing.id(),
            listing.manifest.name,
            listing.boundary().wire(),
            listing.license.wire(),
        );
        println!("    {}", listing.summary);
    }
    0
}

fn install(id: Option<&str>) -> i32 {
    let Some(id) = id else {
        eprintln!("install needs a plugin id. Run `whelk server plugin catalog` for the list.");
        return 2;
    };
    let Some(listing) = plugin_catalog::listing(id) else {
        eprintln!("no plugin `{id}` is in this server's catalog.");
        return 1;
    };
    if listing.license.needs_enterprise_license() {
        eprintln!(
            "plugin `{id}` needs the Enterprise module. Install it from the app or the admin page \
             on a server that loads the Enterprise license."
        );
        return 1;
    }
    let Some(installed) = verify_one(&encode_manifest(&listing.manifest), &roots()) else {
        eprintln!("plugin `{id}` did not verify, so it was not installed.");
        return 1;
    };
    let boundary = installed
        .manifest
        .boundary
        .unwrap_or_else(|| PluginBoundary::of(&installed.manifest));
    println!(
        "Plugin:   {}  ({})",
        installed.manifest.id, installed.manifest.name
    );
    println!("Trust:    {}", installed.tier.wire());
    println!("Boundary: {}", boundary.wire());
    print_egress(&installed.egress);
    if let Err(why) = ApprovalStore::from_env().approve(&installed) {
        eprintln!("could not record the approval: {why}");
        return 1;
    }
    match CatalogStore::from_env().install(id) {
        Ok(()) => {
            println!(
                "Installed plugin `{id}`. It runs with the egress you reviewed. Arm a session to \
                 use it."
            );
            0
        }
        Err(why) => {
            eprintln!("could not record the install: {why}");
            1
        }
    }
}

fn uninstall(id: Option<&str>) -> i32 {
    let Some(id) = id else {
        eprintln!("uninstall needs a plugin id.");
        return 2;
    };
    match CatalogStore::from_env().uninstall(id) {
        Ok(()) => {
            println!("Removed plugin `{id}`. New sessions do not load it.");
            0
        }
        Err(why) => {
            eprintln!("could not remove the plugin: {why}");
            1
        }
    }
}

fn print_egress(egress: &ConnectorEgress) {
    match egress {
        ConnectorEgress::Declared { hosts } => {
            println!("Egress:   the plugin reaches only these hosts:");
            for host in hosts {
                println!("            {host}");
            }
        }
        ConnectorEgress::Configured => {
            println!("Egress:   the operator configures the endpoint; the model cannot change it.")
        }
        ConnectorEgress::CallerNamed => {
            println!("Egress:   the caller names the host, limited by the permission scope.")
        }
        ConnectorEgress::NoHost => println!("Egress:   the plugin opens no network connection."),
        ConnectorEgress::Unknown => {
            println!("Egress:   unknown to this server version. Update Whelk Server.")
        }
    }
}

fn approve(file: Option<&str>) -> i32 {
    let Some(file) = file else {
        eprintln!("approve needs a manifest file.\n{USAGE}");
        return 2;
    };
    let json = match std::fs::read_to_string(file) {
        Ok(json) => json,
        Err(why) => {
            eprintln!("could not read {file}: {why}");
            return 1;
        }
    };
    let Some(installed) = verify_one(&json, &roots()) else {
        eprintln!(
            "the manifest in {file} was refused, so it was not approved. See the server log for \
             the reason. A manifest that is altered, names an unpinned container image, or \
             declares no egress does not install."
        );
        return 1;
    };
    if installed.tier == ConnectorTier::Unsigned {
        eprintln!(
            "the manifest in {file} is not signed, so it cannot be approved. Sign it with `whelk \
             plugin sign {file} --key <seed>`, then approve the signed file."
        );
        return 1;
    }
    let boundary = installed
        .manifest
        .boundary
        .unwrap_or_else(|| PluginBoundary::of(&installed.manifest));
    println!(
        "Plugin:   {}  ({})",
        installed.manifest.id, installed.manifest.name
    );
    println!("Trust:    {}", installed.tier.wire());
    println!("Boundary: {}", boundary.wire());
    print_egress(&installed.egress);
    match ApprovalStore::from_env().approve(&installed) {
        Ok(_) => {
            println!(
                "Approved plugin `{}`. It runs with the egress you reviewed. If its manifest \
                 changes, you must approve it again.",
                installed.manifest.id
            );
            0
        }
        Err(why) => {
            eprintln!("could not record the approval: {why}");
            1
        }
    }
}

fn approvals() -> i32 {
    match ApprovalStore::from_env().list() {
        Ok(list) if list.is_empty() => {
            println!("No plugins are approved.");
            0
        }
        Ok(list) => {
            for entry in list {
                let hosts = if entry.hosts.is_empty() {
                    "no host".to_string()
                } else {
                    entry.hosts.join(", ")
                };
                println!("{}  {}  {}  {hosts}", entry.id, entry.tier, entry.boundary);
            }
            0
        }
        Err(why) => {
            eprintln!("could not list the approvals: {why}");
            1
        }
    }
}

fn secret(args: &[String]) -> i32 {
    let store = PluginSecretStore::new();
    match args.first().map(String::as_str) {
        Some("set") => {
            let (Some(id), Some(env)) = (args.get(1), args.get(2)) else {
                eprintln!("secret set needs a plugin id and an env name.\n{USAGE}");
                return 2;
            };
            eprintln!("Enter the value for {env} on {id} on stdin, then press return:");
            let mut value = String::new();
            if std::io::stdin().read_line(&mut value).is_err() {
                eprintln!("could not read the value from stdin. Nothing was set.");
                return 1;
            }
            let value = value.trim_end_matches(['\n', '\r']).to_string();
            if value.is_empty() {
                eprintln!("the value was empty. Nothing was set.");
                return 1;
            }
            match store.set(id, env, &value) {
                Ok(()) => {
                    println!("Set the secret {env} for plugin `{id}`.");
                    0
                }
                Err(e) => {
                    eprintln!("could not set the secret: {e}");
                    1
                }
            }
        }
        Some("rm") => {
            let (Some(id), Some(env)) = (args.get(1), args.get(2)) else {
                eprintln!("secret rm needs a plugin id and an env name.\n{USAGE}");
                return 2;
            };
            match store.remove(id, env) {
                Ok(()) => {
                    println!("Removed the secret {env} for plugin `{id}`.");
                    0
                }
                Err(e) => {
                    eprintln!("could not remove the secret: {e}");
                    1
                }
            }
        }
        Some("list") => match store.list() {
            Ok(pairs) if pairs.is_empty() => {
                println!("No plugin secrets are set.");
                0
            }
            Ok(pairs) => {
                for (id, env) in pairs {
                    println!("{id}  {env}");
                }
                0
            }
            Err(e) => {
                eprintln!("could not list the plugin secrets: {e}");
                1
            }
        },
        _ => {
            eprintln!("{USAGE}");
            2
        }
    }
}
