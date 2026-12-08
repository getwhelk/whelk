use std::path::{Path, PathBuf};

use crate::model_store::Manifest;

#[derive(Debug, PartialEq, Eq)]
pub struct EngineSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub families: &'static [(&'static str, &'static str)],
    pub format: &'static str,
    pub marker: &'static str,
    pub args: &'static [&'static str],
    pub health: &'static str,
}

pub const KNOWN: &[EngineSpec] = &[
    EngineSpec {
        id: "ds4",
        label: "ds4-server",
        families: &[
            ("deepseekv4flash", "DeepSeek V4 Flash"),
            ("deepseekv4pro", "DeepSeek V4 PRO"),
            ("deepseekv41flash", "DeepSeek V4.1 Flash"),
            ("glm52", "GLM 5.2"),
            ("glm53", "GLM 5.3"),
            ("qwen38flashnext", "Qwen 3.8 Flash Next"),
        ],
        format: "GGUF files made for it",
        marker: "ds4",
        args: &[
            "--model",
            "{model}",
            "--host",
            "127.0.0.1",
            "--port",
            "{port}",
        ],
        health: "/v1/models",
    },
    EngineSpec {
        id: "mlx",
        label: "mlx_lm.server",
        families: &[],
        format: "MLX weights",
        marker: "mlx",
        args: &[
            "--model",
            "{repo}",
            "--host",
            "127.0.0.1",
            "--port",
            "{port}",
        ],
        health: "/v1/models",
    },
];

pub static BUNDLED: EngineSpec = EngineSpec {
    id: "llama",
    label: "llama-server",
    families: &[],
    format: "GGUF weights",
    marker: "gguf",
    args: &[
        "--model",
        "{model}",
        "--host",
        "127.0.0.1",
        "--port",
        "{port}",
        "--alias",
        "{repo}",
        "--offline",
        "--no-ui",
        "--cache-reuse",
        "256",
    ],
    health: "/v1/models",
};

pub const BUNDLED_DIR: &str = "whelk-llama";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bundled {
    Present(PathBuf),
    Absent(PathBuf),
    Unknown,
}

pub fn bundled(exe: Option<PathBuf>) -> Bundled {
    let Some(dir) = exe.as_deref().and_then(Path::parent) else {
        return Bundled::Unknown;
    };
    let program = dir.join(BUNDLED_DIR).join(BUNDLED.label);
    if program.is_file() {
        Bundled::Present(program)
    } else {
        Bundled::Absent(program)
    }
}

pub const GENERAL: &str = "general";
pub const GENERAL_HEALTH: &str = "/v1/models";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub spec: &'static EngineSpec,
    pub binary: PathBuf,
    pub args: Vec<String>,
}

impl Installed {
    fn command(&self, model: &Path, model_dir: &Path, repo: &str, port: u16) -> Vec<String> {
        let line: Vec<String> = std::iter::once(self.binary.display().to_string())
            .chain(self.args.iter().cloned())
            .collect();
        filled(&line, model, model_dir, repo, port)
    }

    fn names_a_file(&self) -> bool {
        self.args.iter().any(|arg| arg.contains("{model}"))
    }
}

fn filled(line: &[String], model: &Path, model_dir: &Path, repo: &str, port: u16) -> Vec<String> {
    let model = model.display().to_string();
    let model_dir = model_dir.display().to_string();
    let port = port.to_string();
    let values = [
        ("{model}", model.as_str()),
        ("{model_dir}", model_dir.as_str()),
        ("{repo}", repo),
        ("{port}", port.as_str()),
    ];
    line.iter().map(|arg| fill(arg, &values)).collect()
}

fn general_command(general: &[String], model: Option<(&Manifest, &Path)>, port: u16) -> Choice {
    let names = |key: &str| general.iter().any(|arg| arg.contains(key));
    let Some((manifest, dir)) = model else {
        if ["{model}", "{model_dir}", "{repo}"].into_iter().any(names) {
            return Choice::Refused("WHELK_MODEL_HOST_COMMAND holds {model}, {model_dir} or {repo}, and no model is named, so Whelk Server cannot fill it. Name a model in WHELK_MODEL_HOST_MODEL, or take the placeholder out, then restart Whelk Server.".to_string());
        }
        let port = port.to_string();
        return Choice::General {
            command: general
                .iter()
                .map(|arg| fill(arg, &[("{port}", port.as_str())]))
                .collect(),
        };
    };
    let file = if names("{model}") {
        match weights(manifest) {
            Weights::File(file) => dir.join(file),
            Weights::Missing => dir.to_path_buf(),
            Weights::Refused(why) => return Choice::Refused(why),
        }
    } else {
        dir.to_path_buf()
    };
    Choice::General {
        command: filled(general, &file, dir, &manifest.repo, port),
    }
}

pub fn bundled_file(bundled: &Bundled, file: &Path, alias: &str, port: u16) -> Choice {
    let program = match bundled {
        Bundled::Present(path) => path.clone(),
        Bundled::Absent(path) => {
            return Choice::Refused(format!(
                "The carried llama-server is not at {}, so a local GGUF cannot be served. Reinstall Whelk Server, or name a model in WHELK_MODEL_HOST_MODEL.",
                path.display()
            ));
        }
        Bundled::Unknown => {
            return Choice::Refused("Whelk Server cannot find the carried llama-server, so a local GGUF cannot be served.".to_string());
        }
    };
    let dir = file.parent().unwrap_or_else(|| Path::new("."));
    let line: Vec<String> = std::iter::once(program.display().to_string())
        .chain(BUNDLED.args.iter().map(|arg| arg.to_string()))
        .collect();
    Choice::Specific {
        engine: &BUNDLED,
        command: filled(&line, file, dir, alias, port),
    }
}

fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    'next: while let Some(ch) = rest.chars().next() {
        for (key, value) in values {
            if let Some(after) = rest.strip_prefix(key) {
                out.push_str(value);
                rest = after;
                continue 'next;
            }
        }
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    out
}

pub fn env_key(spec: &EngineSpec) -> String {
    format!("WHELK_SERVER_ENGINE_{}", spec.id.to_ascii_uppercase())
}

pub fn installed(lookup: impl Fn(&str) -> Option<String>) -> Vec<Installed> {
    KNOWN
        .iter()
        .filter_map(|spec| {
            let key = env_key(spec);
            let raw = lookup(&key)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())?;
            let binary = PathBuf::from(&raw);
            if !binary.is_file() {
                crate::log_warn!(
                    "{key}={raw:?} names no file, so Whelk Server does not start {}. Install {} and set {key} to the path of its binary, or unset {key}.",
                    spec.label,
                    spec.label
                );
                return None;
            }
            let args = lookup(&format!("{key}_ARGS"))
                .map(|raw| raw.split_whitespace().map(str::to_string).collect::<Vec<_>>())
                .filter(|args| !args.is_empty())
                .unwrap_or_else(|| spec.args.iter().map(|arg| arg.to_string()).collect());
            Some(Installed { spec, binary, args })
        })
        .collect()
}

fn tokens(repo: &str) -> Vec<String> {
    let name = repo.rsplit('/').next().unwrap_or(repo);
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

fn spans(tokens: &[String], key: &str) -> bool {
    (0..tokens.len()).any(|start| {
        let mut joined = String::new();
        tokens[start..].iter().any(|token| {
            joined.push_str(token);
            joined == key
        })
    })
}

pub fn supports(spec: &EngineSpec, repo: &str) -> bool {
    let tokens = tokens(repo);
    tokens.iter().any(|token| token == spec.marker)
        && (spec.families.is_empty() || spec.families.iter().any(|(key, _)| spans(&tokens, key)))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Weights {
    Missing,
    File(String),
    Refused(String),
}

fn shard_of(path: &str) -> Option<(String, u32, u32)> {
    let lower = path.to_ascii_lowercase();
    let stem = lower.strip_suffix(".gguf")?;
    let (left, total) = stem.rsplit_once("-of-")?;
    let (prefix, index) = left.rsplit_once('-')?;
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if !digits(index) || !digits(total) {
        return None;
    }
    Some((
        path[..prefix.len()].to_string(),
        index.parse().ok()?,
        total.parse().ok()?,
    ))
}

fn is_weights(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    name.ends_with(".gguf") && !name.contains("mmproj") && !name.contains("imatrix")
}

pub fn weights(manifest: &Manifest) -> Weights {
    let mut models: std::collections::BTreeMap<String, Vec<(u32, u32, &str)>> =
        std::collections::BTreeMap::new();
    for path in manifest.files.iter().map(|f| f.path.as_str()) {
        if !is_weights(path) {
            continue;
        }
        match shard_of(path) {
            Some((prefix, index, total)) => {
                models.entry(prefix).or_default().push((index, total, path))
            }
            None => models
                .entry(path.to_string())
                .or_default()
                .push((1, 1, path)),
        }
    }
    let repo = &manifest.repo;
    let mut chosen = Vec::new();
    for (name, mut parts) in models {
        parts.sort();
        let total = parts[0].1;
        let complete = parts.len() as u32 == total
            && parts
                .iter()
                .enumerate()
                .all(|(i, (index, of, _))| *index == i as u32 + 1 && *of == total);
        if !complete {
            return Weights::Refused(format!(
                "`{repo}` holds {} of the {total} parts of `{name}`, so the engine cannot load it. Pull the repo again so that every part is present, then restart Whelk Server.",
                parts.len()
            ));
        }
        chosen.push(parts[0].2.to_string());
    }
    match chosen.len() {
        0 => Weights::Missing,
        1 => Weights::File(chosen.remove(0)),
        _ => Weights::Refused(format!(
            "`{repo}` holds more than one GGUF model ({}), so Whelk Server cannot tell which one to serve. Pull a repo that holds one model, or name the file as {{model_dir}}/<file> in the engine's _ARGS setting or in WHELK_MODEL_HOST_COMMAND, then restart Whelk Server.",
            chosen.join(", ")
        )),
    }
}

pub fn supports_sentence(spec: &EngineSpec) -> String {
    let families: Vec<&str> = spec.families.iter().map(|(_, label)| *label).collect();
    let what = if families.is_empty() {
        "a model".to_string()
    } else {
        families.join(", ")
    };
    format!(
        "{} serves {what} from {}, in a repo whose name says \"{}\"",
        spec.label, spec.format, spec.marker
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Specific {
        engine: &'static EngineSpec,
        command: Vec<String>,
    },
    General {
        command: Vec<String>,
    },
    Refused(String),
}

pub fn choose(
    installed: &[Installed],
    general: &[String],
    bundled: &Bundled,
    model: Option<(&Manifest, &Path)>,
    port: u16,
) -> Choice {
    if let Some((manifest, dir)) = model {
        for engine in installed {
            if !supports(engine.spec, &manifest.repo) {
                continue;
            }
            if !engine.names_a_file() {
                return Choice::Specific {
                    engine: engine.spec,
                    command: engine.command(dir, dir, &manifest.repo, port),
                };
            }
            match weights(manifest) {
                Weights::File(file) => {
                    return Choice::Specific {
                        engine: engine.spec,
                        command: engine.command(&dir.join(file), dir, &manifest.repo, port),
                    };
                }
                Weights::Refused(why) => return Choice::Refused(why),
                Weights::Missing => {}
            }
        }
    }
    if !general.is_empty() {
        return general_command(general, model, port);
    }
    let Some((manifest, dir)) = model else {
        return Choice::Refused(no_model());
    };
    match (bundled, weights(manifest)) {
        (Bundled::Present(program), Weights::File(file)) => {
            let line: Vec<String> = std::iter::once(program.display().to_string())
                .chain(BUNDLED.args.iter().map(|arg| arg.to_string()))
                .collect();
            Choice::Specific {
                engine: &BUNDLED,
                command: filled(&line, &dir.join(file), dir, &manifest.repo, port),
            }
        }
        (_, Weights::Refused(why)) => Choice::Refused(why),
        (bundled, weights) => Choice::Refused(refusal(&manifest.repo, bundled, &weights)),
    }
}

fn no_model() -> String {
    "no model is named, so the llama-server that Whelk Server carries has nothing to serve. Name a model in WHELK_MODEL_HOST_MODEL, or set WHELK_MODEL_HOST_COMMAND to an engine that names its own model, then restart Whelk Server.".to_string()
}

fn refusal(repo: &str, bundled: &Bundled, weights: &Weights) -> String {
    let known: Vec<String> = KNOWN
        .iter()
        .map(|spec| format!("{}, set in {}", supports_sentence(spec), env_key(spec)))
        .collect();
    let carried = match (bundled, weights) {
        (Bundled::Present(_), _) | (_, Weights::Missing) => format!(
            "`{repo}` holds no GGUF weights, so the llama-server that Whelk Server carries cannot serve it"
        ),
        (Bundled::Absent(path), _) => format!(
            "the llama-server that Whelk Server carries is not at {}, so the install is incomplete. Run `whelk server update --force` to put it back",
            path.display()
        ),
        (Bundled::Unknown, _) => "Whelk Server cannot read the path of its own binary, so it cannot find the llama-server that it carries".to_string(),
    };
    format!(
        "{carried}. No installed engine serves `{repo}`, and WHELK_MODEL_HOST_COMMAND is not set. {}. Set WHELK_MODEL_HOST_COMMAND to your own engine, or name a GGUF model in WHELK_MODEL_HOST_MODEL, then restart Whelk Server.",
        known.join(". ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_store::ModelFile;

    fn manifest(repo: &str, files: &[&str]) -> Manifest {
        Manifest {
            repo: repo.to_string(),
            commit: "a".repeat(40),
            license: None,
            files: files
                .iter()
                .map(|path| ModelFile {
                    path: path.to_string(),
                    size: 1,
                    sha256: None,
                    git_sha1: None,
                })
                .collect(),
            pulled_at: 1,
        }
    }

    fn ds4() -> Installed {
        Installed {
            spec: &KNOWN[0],
            binary: PathBuf::from("/opt/ds4/ds4-server"),
            args: KNOWN[0].args.iter().map(|a| a.to_string()).collect(),
        }
    }

    fn general() -> Vec<String> {
        vec!["llama-server".to_string(), "--flag".to_string()]
    }

    #[test]
    fn a_model_made_for_ds4_is_served_by_ds4_on_the_hosts_port() {
        let model = manifest(
            "someone/GLM-5.2-ds4-GGUF",
            &["glm-5.2-00002-of-00002.gguf", "glm-5.2-00001-of-00002.gguf"],
        );
        let dir = Path::new("/models/glm");
        let choice = choose(
            &[ds4()],
            &general(),
            &Bundled::Unknown,
            Some((&model, dir)),
            8091,
        );
        assert_eq!(
            choice,
            Choice::Specific {
                engine: &KNOWN[0],
                command: vec![
                    "/opt/ds4/ds4-server".to_string(),
                    "--model".to_string(),
                    "/models/glm/glm-5.2-00001-of-00002.gguf".to_string(),
                    "--host".to_string(),
                    "127.0.0.1".to_string(),
                    "--port".to_string(),
                    "8091".to_string(),
                ],
            },
            "the first shard of a split GGUF is the one an engine opens"
        );
    }

    #[test]
    fn every_family_ds4_supports_is_recognized_in_a_repo_name() {
        for repo in [
            "org/DeepSeek-V4-Flash-ds4",
            "org/DeepSeek-V4-PRO-ds4",
            "org/DeepSeek-V4.1-Flash-ds4",
            "org/GLM-5.3-ds4",
            "org/Qwen3.8-Flash-Next-ds4",
        ] {
            assert!(supports(&KNOWN[0], repo), "{repo} is a model ds4 serves");
        }
    }

    #[test]
    fn the_marker_and_the_family_match_only_whole_tokens_of_the_repo_name() {
        for repo in [
            "cards4u/GLM-5.2-GGUF",
            "ds4/GLM-5.2-GGUF",
            "org/GLM-5.25-ds4",
            "org/GLM-5.2-ds40",
            "org/XGLM-5.2-ds4",
            "org/DeepSeek-V4.1-Flash-ds4-fake/../GLM",
            "org/DeepSeek-V4-Flashy-ds4",
        ] {
            assert!(!supports(&KNOWN[0], repo), "{repo} is not a ds4 model");
        }
        assert!(supports(&KNOWN[0], "org/GLM5.2-ds4-Q4"));
    }

    #[test]
    fn the_weights_skip_projectors_and_importance_matrices() {
        let model = manifest(
            "org/GLM-5.2-ds4",
            &[
                "a-mmproj-f16.gguf",
                "glm-imatrix.gguf",
                "z-glm.gguf",
                "README.md",
            ],
        );
        assert_eq!(weights(&model), Weights::File("z-glm.gguf".to_string()));
    }

    #[test]
    fn a_sharded_set_is_opened_at_its_first_part() {
        let model = manifest(
            "org/GLM-5.2-ds4",
            &[
                "q4/glm-00003-of-00003.gguf",
                "q4/glm-00001-of-00003.gguf",
                "q4/glm-00002-of-00003.gguf",
            ],
        );
        assert_eq!(
            weights(&model),
            Weights::File("q4/glm-00001-of-00003.gguf".to_string())
        );
    }

    #[test]
    fn an_incomplete_shard_set_is_refused_with_the_fix() {
        let model = manifest(
            "org/GLM-5.2-ds4",
            &["glm-00002-of-00003.gguf", "glm-00003-of-00003.gguf"],
        );
        let Weights::Refused(why) = weights(&model) else {
            panic!("a set with no first part cannot load");
        };
        assert!(why.contains("2 of the 3 parts"), "{why}");
    }

    #[test]
    fn two_models_in_one_repo_are_refused_rather_than_guessed() {
        let model = manifest("org/GLM-5.2-ds4", &["glm-q4.gguf", "glm-q8.gguf"]);
        let Choice::Refused(why) = choose(
            &[ds4()],
            &general(),
            &Bundled::Unknown,
            Some((&model, Path::new("/m"))),
            8091,
        ) else {
            panic!("an ambiguous repo is refused");
        };
        assert!(why.contains("glm-q4.gguf, glm-q8.gguf"), "{why}");
        assert!(why.contains("_ARGS"), "{why}");
    }

    #[test]
    fn a_value_that_holds_a_placeholder_is_not_filled_again() {
        let model = manifest("org/GLM-5.2-ds4", &["glm.gguf"]);
        let mut engine = ds4();
        engine.args = vec!["{model}".to_string(), "{model_dir}:{port}".to_string()];
        let Choice::Specific { command, .. } = choose(
            &[engine],
            &[],
            &Bundled::Unknown,
            Some((&model, Path::new("/m/{port}"))),
            8091,
        ) else {
            panic!("ds4 serves it");
        };
        assert_eq!(command[1], "/m/{port}/glm.gguf");
        assert_eq!(command[2], "/m/{port}:8091");
    }

    #[test]
    fn a_general_gguf_of_a_supported_family_falls_back_to_the_general_engine() {
        let model = manifest("org/GLM-5.2-GGUF", &["glm.gguf"]);
        let choice = choose(
            &[ds4()],
            &general(),
            &Bundled::Unknown,
            Some((&model, Path::new("/m"))),
            8091,
        );
        assert_eq!(choice, Choice::General { command: general() });
    }

    #[test]
    fn a_ds4_repo_with_no_gguf_file_is_not_given_to_ds4() {
        let model = manifest("org/GLM-5.2-ds4", &["model.safetensors"]);
        let choice = choose(
            &[ds4()],
            &general(),
            &Bundled::Unknown,
            Some((&model, Path::new("/m"))),
            8091,
        );
        assert_eq!(choice, Choice::General { command: general() });
    }

    #[test]
    fn a_model_ds4_supports_falls_back_when_ds4_is_not_installed() {
        let model = manifest("org/GLM-5.2-ds4", &["glm.gguf"]);
        let choice = choose(
            &[],
            &general(),
            &Bundled::Unknown,
            Some((&model, Path::new("/m"))),
            8091,
        );
        assert_eq!(choice, Choice::General { command: general() });
    }

    #[test]
    fn an_unsupported_model_with_no_general_engine_is_refused_with_the_fix() {
        let model = manifest("org/Llama-4-GGUF", &["llama.gguf"]);
        let Choice::Refused(why) = choose(
            &[ds4()],
            &[],
            &Bundled::Unknown,
            Some((&model, Path::new("/m"))),
            8091,
        ) else {
            panic!("no engine serves this model");
        };
        assert!(why.contains("`org/Llama-4-GGUF`"), "{why}");
        assert!(why.contains("WHELK_MODEL_HOST_COMMAND"), "{why}");
        assert!(why.contains("WHELK_SERVER_ENGINE_DS4"), "{why}");
    }

    #[test]
    fn no_model_named_uses_the_general_engine() {
        assert_eq!(
            choose(&[ds4()], &general(), &Bundled::Unknown, None, 8091),
            Choice::General { command: general() }
        );
        assert!(matches!(
            choose(&[ds4()], &[], &Bundled::Unknown, None, 8091),
            Choice::Refused(_)
        ));
    }

    #[test]
    fn an_engine_path_that_names_no_file_is_not_installed() {
        let found = installed(|key| {
            (key == "WHELK_SERVER_ENGINE_DS4").then(|| "/no/such/ds4-server".to_string())
        });
        assert!(found.is_empty());
    }

    #[test]
    fn an_installed_engine_takes_the_operators_arguments_when_given() {
        let binary = std::env::current_exe().expect("the test binary is a file");
        let path = binary.display().to_string();
        let found = installed(|key| match key {
            "WHELK_SERVER_ENGINE_DS4" => Some(path.clone()),
            "WHELK_SERVER_ENGINE_DS4_ARGS" => Some("-m {model} -p {port}".to_string()),
            _ => None,
        });
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].binary, binary);
        assert_eq!(found[0].args, vec!["-m", "{model}", "-p", "{port}"]);

        let defaults = installed(|key| (key == "WHELK_SERVER_ENGINE_DS4").then(|| path.clone()));
        assert_eq!(defaults[0].args.len(), KNOWN[0].args.len());
    }

    fn mlx() -> Installed {
        Installed {
            spec: &KNOWN[1],
            binary: PathBuf::from("/usr/local/bin/mlx_lm.server"),
            args: KNOWN[1].args.iter().map(|a| a.to_string()).collect(),
        }
    }

    #[test]
    fn an_mlx_model_is_served_by_mlx_lm_under_its_repo_name() {
        let model = manifest(
            "lmstudio-community/Qwen3.8-27B-MLX-4bit",
            &["config.json", "model-00001-of-00003.safetensors"],
        );
        let dir = Path::new("/models/qwen");
        assert_eq!(
            choose(
                &[ds4(), mlx()],
                &general(),
                &Bundled::Unknown,
                Some((&model, dir)),
                8091
            ),
            Choice::Specific {
                engine: &KNOWN[1],
                command: [
                    "/usr/local/bin/mlx_lm.server",
                    "--model",
                    "lmstudio-community/Qwen3.8-27B-MLX-4bit",
                    "--host",
                    "127.0.0.1",
                    "--port",
                    "8091",
                ]
                .map(str::to_string)
                .to_vec(),
            }
        );
    }

    #[test]
    fn mlx_lm_and_ds4_never_take_each_others_models() {
        assert!(supports(&KNOWN[1], "mlx-community/GLM-5.2-4bit-mlx"));
        assert!(!supports(&KNOWN[1], "someone/GLM-5.2-ds4-GGUF"));
        assert!(!supports(&KNOWN[1], "org/smlx-model"));
        assert!(!supports(&KNOWN[0], "mlx-community/GLM-5.2-4bit-mlx"));
        assert!(supports_sentence(&KNOWN[1]).contains("MLX weights"));
    }

    #[test]
    fn the_general_command_is_filled_like_a_known_engine() {
        let line = |text: &str| text.split(' ').map(str::to_string).collect::<Vec<_>>();
        let mlx = manifest("org/Qwen-MLX", &["config.json"]);
        assert_eq!(
            choose(
                &[],
                &line("mlx_lm.server --model {repo} --port {port}"),
                &Bundled::Unknown,
                Some((&mlx, Path::new("/m/q"))),
                8091
            ),
            Choice::General {
                command: line("mlx_lm.server --model org/Qwen-MLX --port 8091")
            }
        );
        let gguf = manifest("org/Qwen-GGUF", &["q.gguf"]);
        assert_eq!(
            choose(
                &[],
                &line("llama-server -m {model} --port {port}"),
                &Bundled::Unknown,
                Some((&gguf, Path::new("/m/g"))),
                8091
            ),
            Choice::General {
                command: line("llama-server -m /m/g/q.gguf --port 8091")
            }
        );
        assert_eq!(
            choose(
                &[],
                &line("serve {model_dir}"),
                &Bundled::Unknown,
                Some((&mlx, Path::new("/m/q"))),
                1
            ),
            Choice::General {
                command: line("serve /m/q")
            }
        );
    }

    #[test]
    fn a_model_placeholder_with_no_model_is_refused_and_a_port_alone_is_filled() {
        let line = |text: &str| text.split(' ').map(str::to_string).collect::<Vec<_>>();
        assert!(matches!(
            choose(&[], &line("mlx_lm.server --model {repo}"), &Bundled::Unknown, None, 8091),
            Choice::Refused(why) if why.contains("WHELK_MODEL_HOST_MODEL")
        ));
        assert_eq!(
            choose(
                &[],
                &line("my-engine --port {port}"),
                &Bundled::Unknown,
                None,
                8091
            ),
            Choice::General {
                command: line("my-engine --port 8091")
            }
        );
    }

    fn carried() -> Bundled {
        Bundled::Present(PathBuf::from("/opt/whelk/whelk-llama/llama-server"))
    }

    #[test]
    fn with_no_engine_set_a_gguf_model_is_served_by_the_carried_llama_server() {
        let model = manifest("org/Qwen3-8B-GGUF", &["README.md", "qwen3-8b-q4_k_m.gguf"]);
        assert_eq!(
            choose(
                &[],
                &[],
                &carried(),
                Some((&model, Path::new("/m/q"))),
                8091
            ),
            Choice::Specific {
                engine: &BUNDLED,
                command: [
                    "/opt/whelk/whelk-llama/llama-server",
                    "--model",
                    "/m/q/qwen3-8b-q4_k_m.gguf",
                    "--host",
                    "127.0.0.1",
                    "--port",
                    "8091",
                    "--alias",
                    "org/Qwen3-8B-GGUF",
                    "--offline",
                    "--no-ui",
                    "--cache-reuse",
                    "256",
                ]
                .map(str::to_string)
                .to_vec(),
            }
        );
    }

    #[test]
    fn the_operators_general_command_wins_over_the_carried_engine() {
        let model = manifest("org/Qwen3-8B-GGUF", &["q.gguf"]);
        assert_eq!(
            choose(
                &[],
                &general(),
                &carried(),
                Some((&model, Path::new("/m"))),
                8091
            ),
            Choice::General { command: general() }
        );
    }

    #[test]
    fn an_installed_engine_wins_over_the_carried_engine_for_a_model_it_supports() {
        let model = manifest("org/GLM-5.2-ds4", &["glm.gguf"]);
        let Choice::Specific { engine, .. } = choose(
            &[ds4()],
            &[],
            &carried(),
            Some((&model, Path::new("/m"))),
            8091,
        ) else {
            panic!("ds4 serves it");
        };
        assert_eq!(engine.id, "ds4");
    }

    #[test]
    fn a_model_with_no_gguf_weights_is_refused_with_the_engine_that_serves_it() {
        let model = manifest("org/Qwen-MLX", &["config.json", "model.safetensors"]);
        let Choice::Refused(why) =
            choose(&[], &[], &carried(), Some((&model, Path::new("/m"))), 8091)
        else {
            panic!("llama-server reads no MLX weights");
        };
        assert!(why.contains("holds no GGUF weights"), "{why}");
        assert!(why.contains("WHELK_SERVER_ENGINE_MLX"), "{why}");
        assert!(why.contains("WHELK_MODEL_HOST_COMMAND"), "{why}");
    }

    #[test]
    fn two_gguf_models_are_refused_by_the_carried_engine_too() {
        let model = manifest("org/Qwen-GGUF", &["q4.gguf", "q8.gguf"]);
        let Choice::Refused(why) =
            choose(&[], &[], &carried(), Some((&model, Path::new("/m"))), 8091)
        else {
            panic!("an ambiguous repo is refused");
        };
        assert!(why.contains("q4.gguf, q8.gguf"), "{why}");
    }

    #[test]
    fn a_missing_carried_engine_is_refused_with_its_path_and_the_repair() {
        let model = manifest("org/Qwen-GGUF", &["q.gguf"]);
        let absent = Bundled::Absent(PathBuf::from("/opt/whelk/whelk-llama/llama-server"));
        let Choice::Refused(why) = choose(&[], &[], &absent, Some((&model, Path::new("/m"))), 8091)
        else {
            panic!("there is no engine to start");
        };
        assert!(why.contains("/opt/whelk/whelk-llama/llama-server"), "{why}");
        assert!(why.contains("whelk server update --force"), "{why}");
    }

    #[test]
    fn the_carried_engine_is_found_in_its_directory_beside_the_binary() {
        let root = std::env::temp_dir().join(format!("whelk-bundled-{}", std::process::id()));
        let program = root.join(BUNDLED_DIR).join("llama-server");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        let exe = root.join("whelk-server");
        assert_eq!(bundled(Some(exe.clone())), Bundled::Absent(program.clone()));
        std::fs::write(&program, "").unwrap();
        assert_eq!(bundled(Some(exe)), Bundled::Present(program));
        assert_eq!(bundled(None), Bundled::Unknown);
        std::fs::remove_dir_all(root).unwrap();
    }
}
