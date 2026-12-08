use std::process::ExitCode;

use crate::tree::Tree;

mod account_tokens;
mod apple_copy;
mod args;
mod catalog_keys;
mod changelog_feed;
mod changelog_page;
mod colophon;
mod connector_lists;
mod copy;
mod doc_attachment;
mod docs_site;
mod docs_tech;
mod downloads;
mod facts;
mod font_licenses;
mod html;
mod html_entities;
mod isolation;
mod ktlint_rules;
mod ledger;
mod ledger_prose;
mod licensing;
mod manifest_key;
mod migrations;
mod no_google;
mod no_source;
mod notices;
mod pre_push;
mod pricing;
mod pyformat;
mod pyvalue;
mod scripts;
mod server_image;
mod settings_keys;
mod signing;
mod signing_pins;
mod site_chrome;
mod site_ledger;
mod spelling;
mod store_assets;
mod text;
mod tokens;
mod tracked_sources;
mod train;
mod translations;
mod tuck;
mod tuck_icon;
mod unused_deps;
mod versions;
mod voice;
mod workflows;
mod xcode_filelists;
mod xml;

pub struct Gate {
    pub name: &'static str,
    pub in_gates: bool,
    pub gate_args: &'static [&'static str],
    pub run: fn(&Tree, &[String]) -> Outcome,
}

pub const ALL: &[Gate] = &[
    Gate {
        name: "lint-licensing",
        in_gates: true,
        gate_args: &[],
        run: licensing::run,
    },
    Gate {
        name: "lint-copy",
        in_gates: true,
        gate_args: &[],
        run: copy::run,
    },
    Gate {
        name: "lint-facts",
        in_gates: true,
        gate_args: &[],
        run: facts::run,
    },
    Gate {
        name: "lint-catalog-keys",
        in_gates: true,
        gate_args: &[],
        run: catalog_keys::run,
    },
    Gate {
        name: "lint-ledger",
        in_gates: true,
        gate_args: &[],
        run: ledger::run,
    },
    Gate {
        name: "lint-spelling",
        in_gates: true,
        gate_args: &[],
        run: spelling::run,
    },
    Gate {
        name: "lint-pricing",
        in_gates: true,
        gate_args: &[],
        run: pricing::run,
    },
    Gate {
        name: "lint-translations",
        in_gates: true,
        gate_args: &[],
        run: translations::run,
    },
    Gate {
        name: "lint-font-licenses",
        in_gates: true,
        gate_args: &[],
        run: font_licenses::run,
    },
    Gate {
        name: "lint-connector-lists",
        in_gates: true,
        gate_args: &[],
        run: connector_lists::run,
    },
    Gate {
        name: "lint-site-ledger",
        in_gates: true,
        gate_args: &[],
        run: site_ledger::run,
    },
    Gate {
        name: "lint-colophon",
        in_gates: true,
        gate_args: &[],
        run: colophon::run,
    },
    Gate {
        name: "lint-notices",
        in_gates: true,
        gate_args: &[],
        run: notices::run,
    },
    Gate {
        name: "lint-versions",
        in_gates: true,
        gate_args: &[],
        run: versions::run,
    },
    Gate {
        name: "lint-workflows",
        in_gates: true,
        gate_args: &[],
        run: workflows::run,
    },
    Gate {
        name: "lint-no-source",
        in_gates: true,
        gate_args: &[],
        run: no_source::run,
    },
    Gate {
        name: "lint-manifest-key",
        in_gates: true,
        gate_args: &[],
        run: manifest_key::run,
    },
    Gate {
        name: "lint-signing-pins",
        in_gates: false,
        gate_args: &[],
        run: signing_pins::run,
    },
    Gate {
        name: "lint-signing",
        in_gates: true,
        gate_args: &[],
        run: signing::run,
    },
    Gate {
        name: "lint-no-google",
        in_gates: false,
        gate_args: &[],
        run: no_google::run,
    },
    Gate {
        name: "lint-voice",
        in_gates: true,
        gate_args: &[],
        run: voice::run,
    },
    Gate {
        name: "lint-settings-keys",
        in_gates: true,
        gate_args: &[],
        run: settings_keys::run,
    },
    Gate {
        name: "lint-migrations",
        in_gates: true,
        gate_args: &[],
        run: migrations::run,
    },
    Gate {
        name: "lint-isolation",
        in_gates: true,
        gate_args: &[],
        run: isolation::run,
    },
    Gate {
        name: "test-doc-attachment",
        in_gates: true,
        gate_args: &[],
        run: doc_attachment::run_cases,
    },
    Gate {
        name: "lint-doc-attachment",
        in_gates: true,
        gate_args: &[],
        run: doc_attachment::run_lint,
    },
    Gate {
        name: "lint-ktlint-rules",
        in_gates: true,
        gate_args: &[],
        run: ktlint_rules::run,
    },
    Gate {
        name: "lint-scripts",
        in_gates: true,
        gate_args: &[],
        run: scripts::run,
    },
    Gate {
        name: "lint-server-image",
        in_gates: true,
        gate_args: &[],
        run: server_image::run,
    },
    Gate {
        name: "test-pre-push",
        in_gates: true,
        gate_args: &[],
        run: pre_push::run,
    },
    Gate {
        name: "lint-unused-deps",
        in_gates: true,
        gate_args: &[],
        run: unused_deps::run,
    },
    Gate {
        name: "build-docs-site",
        in_gates: true,
        gate_args: &["--check"],
        run: docs_site::run,
    },
    Gate {
        name: "build-xcode-filelists",
        in_gates: true,
        gate_args: &["--check"],
        run: xcode_filelists::run,
    },
    Gate {
        name: "build-site-chrome",
        in_gates: true,
        gate_args: &["--check"],
        run: site_chrome::run,
    },
    Gate {
        name: "build-tokens",
        in_gates: true,
        gate_args: &["--check"],
        run: tokens::run,
    },
    Gate {
        name: "build-tuck",
        in_gates: true,
        gate_args: &["--check"],
        run: tuck::run,
    },
    Gate {
        name: "build-account-tokens",
        in_gates: true,
        gate_args: &["--check"],
        run: account_tokens::run,
    },
    Gate {
        name: "build-tuck-icon",
        in_gates: true,
        gate_args: &["--check"],
        run: tuck_icon::run,
    },
    Gate {
        name: "build-store-assets",
        in_gates: true,
        gate_args: &["--check"],
        run: store_assets::run,
    },
    Gate {
        name: "build-docs-tech",
        in_gates: true,
        gate_args: &["--check"],
        run: docs_tech::run,
    },
    Gate {
        name: "build-changelog-feed",
        in_gates: true,
        gate_args: &["--check"],
        run: changelog_feed::run,
    },
    Gate {
        name: "build-changelog-page",
        in_gates: true,
        gate_args: &["--check"],
        run: changelog_page::run,
    },
    Gate {
        name: "build-downloads",
        in_gates: true,
        gate_args: &["--check"],
        run: downloads::run,
    },
];

pub struct Outcome {
    pub ok: bool,
    pub lines: Vec<String>,
    pub errors: Vec<String>,
    pub status: u8,
}

impl Outcome {
    pub fn pass(lines: Vec<String>) -> Outcome {
        Outcome {
            ok: true,
            lines,
            errors: Vec::new(),
            status: 0,
        }
    }

    pub fn fail(lines: Vec<String>) -> Outcome {
        Outcome {
            ok: false,
            lines,
            errors: Vec::new(),
            status: 1,
        }
    }

    pub fn refuse(errors: Vec<String>) -> Outcome {
        Outcome {
            ok: false,
            lines: Vec::new(),
            errors,
            status: 1,
        }
    }

    pub fn usage(problem: String) -> Outcome {
        Outcome {
            ok: false,
            lines: Vec::new(),
            errors: vec![problem],
            status: 2,
        }
    }

    pub fn from_findings(findings: Vec<String>, noun: &str, clean: &str) -> Outcome {
        if findings.is_empty() {
            return Outcome::pass(vec![clean.to_string()]);
        }
        let count = findings.len();
        let mut lines = findings;
        lines.push(String::new());
        lines.push(format!("{count} {noun}(s)."));
        Outcome::fail(lines)
    }

    pub fn print(&self) {
        for line in &self.lines {
            println!("{line}");
        }
        for line in &self.errors {
            eprintln!("{line}");
        }
    }

    pub fn code(&self) -> ExitCode {
        ExitCode::from(self.status)
    }
}
