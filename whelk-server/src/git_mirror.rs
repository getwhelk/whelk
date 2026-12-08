use std::path::{Path, PathBuf};
use std::process::Stdio;

use bytes::Bytes;
use http_body_util::{BodyExt, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::header::{HeaderName, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio_stream::wrappers::ReceiverStream;

use crate::http::{json, ResponseBody};
use crate::products::{MirrorTarget, Products};

const FETCH_BODY_CAP: u64 = 64 * 1024 * 1024;
const PUSH_BODY_SLACK: u64 = 1024 * 1024;
const HEAD_CAP: usize = 16 * 1024;
const NOTE_CAP: usize = 4 * 1024;
const HOOKS_DIR: &str = "mirror-hooks";
const REALM: &str = "Basic realm=\"Whelk Server mirror\", charset=\"UTF-8\"";

const PRE_RECEIVE: &str = r#"#!/bin/sh
while read -r old new ref; do
  case $old in *[!0]*) ;; *) continue ;; esac
  case $new in
    *[!0]*) ;;
    *) echo "Whelk Server refused to delete $ref. This mirror keeps each ref. Set mirror.allow_rewrite in the product manifest to allow a delete." >&2; exit 1 ;;
  esac
  case $ref in
    refs/tags/*) ;;
    *) git merge-base --is-ancestor "$old" "$new" 2>/dev/null && continue ;;
  esac
  echo "Whelk Server refused to rewrite $ref. This mirror takes only a fast-forward push. Set mirror.allow_rewrite in the product manifest to allow a rewrite." >&2
  exit 1
done
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Fetch,
    Push,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub repo: String,
    pub path_info: String,
    pub service: Service,
    pub advertise: bool,
}

fn service_named(name: &str) -> Option<Service> {
    match name {
        "git-upload-pack" => Some(Service::Fetch),
        "git-receive-pack" => Some(Service::Push),
        _ => None,
    }
}

pub fn parse(method: &Method, rest: &[&str], query: Option<&str>) -> Option<Call> {
    let (first, tail) = rest.split_first()?;
    let repo = first.strip_suffix(".git")?;
    let (service, advertise) = match (method, tail) {
        (&Method::GET, ["info", "refs"]) => {
            let named = query?
                .split('&')
                .find_map(|pair| pair.strip_prefix("service="))?;
            (service_named(named)?, true)
        }
        (&Method::POST, [name]) => (service_named(name)?, false),
        _ => return None,
    };
    Some(Call {
        repo: repo.to_string(),
        path_info: format!("/{}", rest.join("/")),
        service,
        advertise,
    })
}

pub fn credential(header: Option<&str>) -> Option<String> {
    let header = header?.trim();
    if let Some(token) = header.strip_prefix("Bearer ") {
        return Some(token.trim().to_string());
    }
    let encoded = header.strip_prefix("Basic ")?;
    let decoded =
        whelk_core::codec::base64_decode(encoded.trim(), whelk_core::codec::Alphabet::Standard)?;
    let pair = String::from_utf8(decoded).ok()?;
    pair.split_once(':').map(|(_, secret)| secret.to_string())
}

fn git_program() -> PathBuf {
    crate::config::setting("GIT")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("git"))
}

fn git_command() -> tokio::process::Command {
    let mut command = tokio::process::Command::new(git_program());
    command.env_clear();
    if let Some(path) = std::env::var_os("PATH") {
        command.env("PATH", path);
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .kill_on_drop(true);
    command
}

pub fn config_env(
    target: &MirrorTarget,
    hooks: &Path,
    limit: Option<u64>,
) -> Vec<(String, String)> {
    let hooks_path = if target.allow_rewrite {
        "/dev/null".to_string()
    } else {
        hooks.display().to_string()
    };
    let mut entries = vec![
        ("http.receivepack".to_string(), "true".to_string()),
        ("core.hooksPath".to_string(), hooks_path),
    ];
    if let Some(limit) = limit {
        entries.push(("receive.maxInputSize".to_string(), limit.to_string()));
    }
    let mut env = vec![("GIT_CONFIG_COUNT".to_string(), entries.len().to_string())];
    for (at, (key, value)) in entries.into_iter().enumerate() {
        env.push((format!("GIT_CONFIG_KEY_{at}"), key));
        env.push((format!("GIT_CONFIG_VALUE_{at}"), value));
    }
    env
}

pub(crate) fn make_private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn write_hook(dir: &Path) -> std::io::Result<()> {
    make_private_dir(dir)?;
    let path = dir.join("pre-receive");
    if std::fs::read_to_string(&path).is_ok_and(|text| text == PRE_RECEIVE) {
        return Ok(());
    }
    let temp = dir.join("pre-receive.tmp");
    std::fs::write(&temp, PRE_RECEIVE)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o700))?;
    }
    std::fs::rename(temp, path)
}

async fn ensure_repo(target: &MirrorTarget) -> Result<PathBuf, String> {
    let path = target.root.join(format!("{}.git", target.repo));
    if path.join("HEAD").exists() {
        return Ok(path);
    }
    make_private_dir(&target.root).map_err(|e| {
        format!(
            "could not make the mirror directory {}: {e}. Check that this server's user can write there.",
            target.root.display()
        )
    })?;
    let made = git_command()
        .args(["init", "--bare", "--quiet"])
        .arg(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .map_err(|e| {
            format!(
                "could not start {}: {e}. Install git for this server's user, or set WHELK_SERVER_GIT to its path.",
                git_program().display()
            )
        })?;
    if !made.success() {
        return Err(format!(
            "git could not make the bare repo {} ({made}). Check that this server's user can write there.",
            path.display()
        ));
    }
    make_private_dir(&path)
        .map_err(|e| format!("could not set the mode of {}: {e}.", path.display()))?;
    Ok(path)
}

pub fn size_of(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => size_of(&entry.path()),
            Ok(kind) if kind.is_file() => entry.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

fn unauthorized() -> Response<ResponseBody> {
    let mut response = json(
        StatusCode::UNAUTHORIZED,
        serde_json::json!({
            "error": "this mirror needs the product's own token. Send it as the password, or as the bearer, from the product's WHELK_SERVER_TOKEN."
        }),
    );
    response.headers_mut().insert(
        hyper::header::WWW_AUTHENTICATE,
        HeaderValue::from_static(REALM),
    );
    response
}

fn fault(why: String) -> Response<ResponseBody> {
    crate::log_warn!("{why}");
    json(
        StatusCode::INTERNAL_SERVER_ERROR,
        serde_json::json!({ "error": why }),
    )
}

pub async fn serve(
    products: &Products,
    req: Request<Incoming>,
    name: &str,
    rest: &[&str],
) -> Response<ResponseBody> {
    let lfs = crate::git_lfs::parse(req.method(), rest);
    let call = parse(req.method(), rest, req.uri().query());
    let Some(repo) = lfs
        .as_ref()
        .map(|l| l.repo.clone())
        .or_else(|| call.as_ref().map(|c| c.repo.clone()))
    else {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({
                "error": "a product mirror answers git smart HTTP only. Use a git client with the remote <server>/products/<name>/git/<repo>.git."
            }),
        );
    };
    let authorization = req
        .headers()
        .get(hyper::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let Some(target) = credential(authorization.as_deref())
        .and_then(|secret| products.mirror(name, &repo, &secret))
    else {
        return unauthorized();
    };
    let Some(call) = call else {
        let Some(lfs) = lfs else {
            return unauthorized();
        };
        return crate::git_lfs::serve(target, lfs, authorization.unwrap_or_default(), req).await;
    };
    let repo = match ensure_repo(&target).await {
        Ok(repo) => repo,
        Err(why) => return fault(why),
    };
    let hooks = target
        .root
        .parent()
        .map(|dir| dir.join(HOOKS_DIR))
        .unwrap_or_else(|| target.root.join(HOOKS_DIR));
    if let Err(e) = write_hook(&hooks) {
        return fault(format!(
            "could not write the mirror hook in {}: {e}. Check that this server's user can write there.",
            hooks.display()
        ));
    }
    let limit = if call.service == Service::Push && !call.advertise {
        let lfs = target.lfs.clone();
        let used = tokio::task::spawn_blocking(move || {
            size_of(&repo) + crate::git_lfs::stored_bytes(&lfs)
        })
        .await
        .unwrap_or(u64::MAX);
        if used >= target.max_bytes {
            return json(
                StatusCode::PAYLOAD_TOO_LARGE,
                serde_json::json!({
                    "error": format!(
                        "the mirror {} of the product {} holds {used} bytes, and its cap is {} bytes. Raise mirror.max_repo_mb in the product manifest, or run git gc in the source repo.",
                        target.repo, target.product, target.max_bytes
                    )
                }),
            );
        }
        Some(target.max_bytes - used)
    } else {
        None
    };
    run_backend(target, call, &hooks, limit, req).await
}

async fn run_backend(
    target: MirrorTarget,
    call: Call,
    hooks: &Path,
    limit: Option<u64>,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    let (parts, body) = req.into_parts();
    let mut command = git_command();
    command
        .arg("http-backend")
        .env("GIT_PROJECT_ROOT", &target.root)
        .env("GIT_HTTP_EXPORT_ALL", "1")
        .env("PATH_INFO", &call.path_info)
        .env("REQUEST_METHOD", parts.method.as_str())
        .env("QUERY_STRING", parts.uri.query().unwrap_or(""))
        .env("REMOTE_USER", &target.product)
        .envs(config_env(&target, hooks, limit))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (variable, header) in [
        ("CONTENT_TYPE", "content-type"),
        ("CONTENT_LENGTH", "content-length"),
        ("HTTP_CONTENT_ENCODING", "content-encoding"),
        ("HTTP_GIT_PROTOCOL", "git-protocol"),
    ] {
        if let Some(value) = parts.headers.get(header).and_then(|v| v.to_str().ok()) {
            command.env(variable, value);
        }
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            return fault(format!(
                "could not start {} http-backend: {e}. Install git for this server's user, or set WHELK_SERVER_GIT to its path.",
                git_program().display()
            ))
        }
    };
    let cap = limit.map_or(FETCH_BODY_CAP, |limit| limit + PUSH_BODY_SLACK);
    tokio::spawn(feed(body, child.stdin.take(), cap));
    let note = tokio::spawn(read_note(child.stderr.take()));
    let Some(mut stdout) = child.stdout.take() else {
        return fault("git http-backend gave no output pipe.".to_string());
    };
    let Some((head, first)) = read_head(&mut stdout).await else {
        let _ = child.kill().await;
        let why = note.await.unwrap_or_default();
        return fault(format!(
            "git http-backend gave no answer for the mirror {} of the product {}: {why}",
            target.repo, target.product
        ));
    };
    let (status, headers) = parse_head(&head);
    let (sender, receiver) = tokio::sync::mpsc::channel(8);
    tokio::spawn(async move {
        let mut chunk = first;
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            if !chunk.is_empty() && sender.send(Ok(Frame::data(chunk))).await.is_err() {
                return;
            }
            chunk = match stdout.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(read) => Bytes::copy_from_slice(&buffer[..read]),
            };
        }
        let exit = child.wait().await;
        let why = note.await.unwrap_or_default();
        let (product, repo) = (&target.product, &target.repo);
        match exit {
            Ok(exit) if exit.success() => {
                if call.service == Service::Push && !call.advertise {
                    crate::log_info!("product {product} sent a push to its mirror {repo}");
                }
            }
            Ok(exit) => {
                crate::log_warn!("the mirror {repo} of product {product} ended ({exit}): {why}")
            }
            Err(e) => crate::log_warn!("the mirror {repo} of product {product} was not read: {e}"),
        }
    });
    let mut response = Response::builder().status(status);
    for (name, value) in headers {
        response = response.header(name, value);
    }
    response
        .body(
            StreamBody::new(ReceiverStream::<Result<Frame<Bytes>, std::io::Error>>::new(
                receiver,
            ))
            .boxed(),
        )
        .unwrap_or_else(|_| fault("git http-backend gave a header that is not valid.".to_string()))
}

async fn feed(mut body: Incoming, stdin: Option<tokio::process::ChildStdin>, cap: u64) {
    let Some(mut stdin) = stdin else {
        return;
    };
    let mut sent = 0u64;
    while let Some(Ok(frame)) = body.frame().await {
        let Ok(data) = frame.into_data() else {
            continue;
        };
        sent += data.len() as u64;
        if sent > cap || stdin.write_all(&data).await.is_err() {
            break;
        }
    }
}

async fn read_note(stderr: Option<tokio::process::ChildStderr>) -> String {
    let Some(mut stderr) = stderr else {
        return String::new();
    };
    let mut kept = Vec::new();
    let mut buffer = [0u8; 4096];
    while let Ok(read @ 1..) = stderr.read(&mut buffer).await {
        let room = NOTE_CAP.saturating_sub(kept.len()).min(read);
        kept.extend_from_slice(&buffer[..room]);
    }
    String::from_utf8_lossy(&kept).trim().replace('\n', " ")
}

async fn read_head(stdout: &mut (impl AsyncRead + Unpin)) -> Option<(String, Bytes)> {
    let mut seen = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        let read = stdout.read(&mut buffer).await.ok()?;
        if read == 0 {
            return None;
        }
        seen.extend_from_slice(&buffer[..read]);
        let end = [&b"\r\n\r\n"[..], &b"\n\n"[..]]
            .iter()
            .filter_map(|mark| {
                seen.windows(mark.len())
                    .position(|w| w == *mark)
                    .map(|at| (at, at + mark.len()))
            })
            .min();
        if let Some((head, body)) = end {
            let text = String::from_utf8_lossy(&seen[..head]).into_owned();
            return Some((text, Bytes::copy_from_slice(&seen[body..])));
        }
        if seen.len() > HEAD_CAP {
            return None;
        }
    }
}

pub fn parse_head(head: &str) -> (StatusCode, Vec<(HeaderName, HeaderValue)>) {
    let mut status = StatusCode::OK;
    let mut headers = Vec::new();
    for line in head.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("status") {
            status = value
                .split_whitespace()
                .next()
                .and_then(|code| code.parse::<u16>().ok())
                .and_then(|code| StatusCode::from_u16(code).ok())
                .unwrap_or(StatusCode::BAD_GATEWAY);
        } else if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.trim().as_bytes()),
            HeaderValue::from_str(value),
        ) {
            headers.push((name, value));
        }
    }
    (status, headers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::products::{Availability, Backoff};
    use std::net::SocketAddr;

    const TOKEN: &str = "5f1e0c9a8b7d6e5f4a3b2c1d0e9f8a7b6c5d4e3f2a1b0c9d8e7f6a5b4c3d2e1f";
    const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    struct Scratch {
        dir: PathBuf,
        addr: SocketAddr,
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Scratch {
        fn remote(&self, secret: Option<&str>, repo: &str) -> String {
            let login = secret.map(|s| format!("mirror:{s}@")).unwrap_or_default();
            format!("http://{login}{}/products/app/git/{repo}.git", self.addr)
        }

        fn mirror_repo(&self, repo: &str) -> PathBuf {
            self.dir.join(format!("products/app/mirror/{repo}.git"))
        }

        async fn git(&self, cwd: &Path, args: &[&str]) -> (bool, String) {
            let output = tokio::process::Command::new("git")
                .args(args)
                .current_dir(cwd)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_TERMINAL_PROMPT", "0")
                .env("GIT_AUTHOR_NAME", "Whelk Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
                .env("GIT_COMMITTER_NAME", "Whelk Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
                .output()
                .await
                .expect("git runs");
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            (output.status.success(), text)
        }

        async fn source(&self) -> PathBuf {
            let source = self.dir.join("source");
            std::fs::create_dir_all(&source).unwrap();
            let (made, said) = self.git(&source, &["init", "--quiet", "-b", "main"]).await;
            assert!(made, "{said}");
            self.commit(&source, "one").await;
            source
        }

        async fn commit(&self, source: &Path, text: &str) {
            std::fs::write(source.join("file.txt"), text).unwrap();
            assert!(self.git(source, &["add", "file.txt"]).await.0);
            assert!(self.git(source, &["commit", "--quiet", "-m", text]).await.0);
        }

        async fn head(&self, cwd: &Path, git_dir: &Path, name: &str) -> String {
            let dir = git_dir.display().to_string();
            self.git(cwd, &["--git-dir", &dir, "rev-parse", name])
                .await
                .1
                .trim()
                .to_string()
        }
    }

    async fn scratch(mirror: serde_json::Value) -> Scratch {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "whelk-mirror-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let product = dir.join("products/app");
        std::fs::create_dir_all(&product).unwrap();
        let manifest = serde_json::json!({
            "name": "app",
            "service": { "image": format!("ghcr.io/example/app@sha256:{DIGEST}") },
            "mirror": mirror,
        });
        std::fs::write(product.join("product.json"), manifest.to_string()).unwrap();
        std::fs::write(product.join("server.token"), TOKEN).unwrap();
        let products = Products::new(
            Some(dir.join("products")),
            Availability::Unavailable("no runtime in this test.".into()),
            Backoff::default(),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let products = products.clone();
                tokio::spawn(async move {
                    let service = hyper::service::service_fn(move |req: Request<Incoming>| {
                        let products = products.clone();
                        async move {
                            let path = req.uri().path().to_string();
                            let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
                            let response = match parts.as_slice() {
                                ["products", name, "git", rest @ ..] => {
                                    serve(&products, req, name, rest).await
                                }
                                _ => json(StatusCode::NOT_FOUND, serde_json::json!({})),
                            };
                            Ok::<_, std::convert::Infallible>(response)
                        }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        Scratch { dir, addr }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_real_git_client_pushes_and_fetches_with_the_product_token() {
        let s = scratch(serde_json::json!({ "repos": ["main"] })).await;
        let source = s.source().await;
        let (pushed, said) = s
            .git(
                &source,
                &["push", "--quiet", &s.remote(Some(TOKEN), "main"), "main"],
            )
            .await;
        assert!(pushed, "{said}");
        let mirror = s.mirror_repo("main");
        assert_eq!(
            s.head(&source, &mirror, "refs/heads/main").await,
            s.head(&source, &source.join(".git"), "HEAD").await
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for dir in [&mirror, &s.dir.join("products/app/mirror")] {
                let mode = std::fs::metadata(dir).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o700, "{}", dir.display());
            }
        }
        let header = format!("http.extraHeader=Authorization: Bearer {TOKEN}");
        let copy = s.dir.join("copy");
        let copy_text = copy.display().to_string();
        let (cloned, said) = s
            .git(
                &s.dir,
                &[
                    "-c",
                    &header,
                    "clone",
                    "--quiet",
                    "--branch",
                    "main",
                    &s.remote(None, "main"),
                    &copy_text,
                ],
            )
            .await;
        assert!(cloned, "{said}");
        assert_eq!(
            std::fs::read_to_string(copy.join("file.txt")).unwrap(),
            "one"
        );

        let mut noise = vec![0u8; 3 * 1024 * 1024];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut noise).unwrap();
        std::fs::write(source.join("noise.bin"), &noise).unwrap();
        assert!(s.git(&source, &["add", "noise.bin"]).await.0);
        assert!(s.git(&source, &["commit", "--quiet", "-m", "big"]).await.0);
        let (pushed, said) = s
            .git(
                &source,
                &["push", "--quiet", &s.remote(Some(TOKEN), "main"), "main"],
            )
            .await;
        assert!(
            pushed,
            "a push larger than one HTTP buffer streams through: {said}"
        );
        let (pulled, said) = s
            .git(&copy, &["-c", &header, "pull", "--quiet", "--ff-only"])
            .await;
        assert!(pulled, "{said}");
        assert_eq!(std::fs::read(copy.join("noise.bin")).unwrap(), noise);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_fetch_and_a_push_without_the_token_are_refused() {
        let s = scratch(serde_json::json!({ "repos": ["main"] })).await;
        let source = s.source().await;
        for secret in [None, Some("not-the-token"), Some(&TOKEN[1..])] {
            let (pushed, _) = s
                .git(
                    &source,
                    &["push", "--quiet", &s.remote(secret, "main"), "main"],
                )
                .await;
            assert!(!pushed, "a push with {secret:?} must be refused");
            let (listed, said) = s
                .git(&source, &["ls-remote", &s.remote(secret, "main")])
                .await;
            assert!(!listed, "a fetch with {secret:?} must be refused");
            assert!(
                ["401", "Authentication failed", "could not read Username"]
                    .iter()
                    .any(|sign| said.contains(sign)),
                "{said}"
            );
        }
        let (listed, _) = s
            .git(&source, &["ls-remote", &s.remote(Some(TOKEN), "other")])
            .await;
        assert!(!listed, "a repo the manifest does not name is refused");
        assert!(!s.mirror_repo("main").exists());
        assert!(!s.mirror_repo("other").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_force_push_a_delete_and_a_moved_tag_are_refused_by_default() {
        let s = scratch(serde_json::json!({ "repos": ["main"] })).await;
        let source = s.source().await;
        let remote = s.remote(Some(TOKEN), "main");
        assert!(s.git(&source, &["tag", "v1"]).await.0);
        assert!(s.git(&source, &["branch", "side"]).await.0);
        let (pushed, said) = s
            .git(&source, &["push", "--quiet", &remote, "main", "side", "v1"])
            .await;
        assert!(pushed, "{said}");
        s.commit(&source, "two").await;
        assert!(
            s.git(&source, &["push", "--quiet", &remote, "main"])
                .await
                .0,
            "a fast-forward is taken"
        );
        let mirror = s.mirror_repo("main");
        let kept = s.head(&source, &mirror, "refs/heads/main").await;

        assert!(
            s.git(
                &source,
                &["commit", "--quiet", "--amend", "-m", "rewritten"]
            )
            .await
            .0
        );
        let (forced, said) = s.git(&source, &["push", "--force", &remote, "main"]).await;
        assert!(!forced, "a force-push must be refused");
        assert!(
            said.contains("refused to rewrite refs/heads/main"),
            "{said}"
        );
        assert_eq!(s.head(&source, &mirror, "refs/heads/main").await, kept);

        let (deleted, said) = s.git(&source, &["push", &remote, ":refs/heads/side"]).await;
        assert!(!deleted, "a delete must be refused");
        assert!(said.contains("refused to delete refs/heads/side"), "{said}");

        assert!(s.git(&source, &["tag", "--force", "v1"]).await.0);
        let (moved, said) = s.git(&source, &["push", "--force", &remote, "v1"]).await;
        assert!(!moved, "a moved tag must be refused");
        assert!(said.contains("refused to rewrite refs/tags/v1"), "{said}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_manifest_that_allows_a_rewrite_takes_a_force_push_and_a_delete() {
        let s = scratch(serde_json::json!({ "repos": ["main"], "allow_rewrite": true })).await;
        let source = s.source().await;
        let remote = s.remote(Some(TOKEN), "main");
        assert!(s.git(&source, &["branch", "side"]).await.0);
        assert!(
            s.git(&source, &["push", "--quiet", &remote, "main", "side"])
                .await
                .0
        );
        assert!(
            s.git(
                &source,
                &["commit", "--quiet", "--amend", "-m", "rewritten"]
            )
            .await
            .0
        );
        let (forced, said) = s
            .git(&source, &["push", "--force", "--quiet", &remote, "main"])
            .await;
        assert!(forced, "{said}");
        assert_eq!(
            s.head(&source, &s.mirror_repo("main"), "refs/heads/main")
                .await,
            s.head(&source, &source.join(".git"), "HEAD").await
        );
        assert!(
            s.git(&source, &["push", "--quiet", &remote, ":refs/heads/side"])
                .await
                .0
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_push_over_the_size_cap_is_refused_and_lands_nothing() {
        let s = scratch(serde_json::json!({ "repos": ["main"], "max_repo_mb": 1 })).await;
        let source = s.source().await;
        let remote = s.remote(Some(TOKEN), "main");
        assert!(
            s.git(&source, &["push", "--quiet", &remote, "main"])
                .await
                .0,
            "a small push fits"
        );
        let mut noise = vec![0u8; 3 * 1024 * 1024];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut noise).unwrap();
        std::fs::write(source.join("noise.bin"), &noise).unwrap();
        assert!(s.git(&source, &["add", "noise.bin"]).await.0);
        assert!(s.git(&source, &["commit", "--quiet", "-m", "big"]).await.0);
        let mirror = s.mirror_repo("main");
        let before = s.head(&source, &mirror, "refs/heads/main").await;
        let (pushed, said) = s.git(&source, &["push", &remote, "main"]).await;
        assert!(!pushed, "a push over the cap must be refused");
        assert!(said.contains("maximum allowed size"), "{said}");
        assert_eq!(s.head(&source, &mirror, "refs/heads/main").await, before);
        assert!(size_of(&mirror) < 1024 * 1024);

        std::fs::write(mirror.join("filler"), vec![0u8; 1024 * 1024]).unwrap();
        let (pushed, said) = s.git(&source, &["push", &remote, "main"]).await;
        assert!(!pushed);
        assert!(said.contains("413"), "a full mirror answers 413: {said}");
    }

    async fn call(
        addr: SocketAddr,
        method: Method,
        path: &str,
        secret: Option<&str>,
        body: Vec<u8>,
    ) -> (StatusCode, Vec<u8>) {
        let stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let (mut sender, connection) =
            hyper::client::conn::http1::handshake(hyper_util::rt::TokioIo::new(stream))
                .await
                .unwrap();
        tokio::spawn(connection);
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(hyper::header::HOST, addr.to_string())
            .header(hyper::header::CONTENT_TYPE, "application/vnd.git-lfs+json");
        if let Some(secret) = secret {
            request = request.header(hyper::header::AUTHORIZATION, format!("Bearer {secret}"));
        }
        let response = sender
            .send_request(
                request
                    .body(http_body_util::Full::new(Bytes::from(body)))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, bytes.to_vec())
    }

    fn noise(length: usize) -> (Vec<u8>, String) {
        let mut bytes = vec![0u8; length];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).unwrap();
        let oid = ring::digest::digest(&ring::digest::SHA256, &bytes)
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        (bytes, oid)
    }

    const LFS: &str = "/products/app/git/main.git/info/lfs/objects";

    fn batch(operation: &str, oid: &str, size: usize) -> Vec<u8> {
        serde_json::json!({
            "operation": operation,
            "transfers": ["basic"],
            "objects": [{ "oid": oid, "size": size }],
        })
        .to_string()
        .into_bytes()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_lfs_batch_api_takes_a_checked_upload_and_serves_it_back() {
        let s = scratch(serde_json::json!({ "repos": ["main"] })).await;
        let (bytes, oid) = noise(200_000);
        let batch_path = format!("{LFS}/batch");
        let post = |body| call(s.addr, Method::POST, &batch_path, Some(TOKEN), body);

        let (status, answer) = post(batch("download", &oid, bytes.len())).await;
        assert_eq!(status, StatusCode::OK);
        let answer: serde_json::Value = serde_json::from_slice(&answer).unwrap();
        assert_eq!(
            answer["objects"][0]["error"]["code"], 404,
            "never uploaded: {answer}"
        );

        let (status, answer) = post(batch("upload", &oid, bytes.len())).await;
        assert_eq!(status, StatusCode::OK);
        let answer: serde_json::Value = serde_json::from_slice(&answer).unwrap();
        let actions = &answer["objects"][0]["actions"];
        let href = actions["upload"]["href"].as_str().unwrap().to_string();
        assert_eq!(
            href,
            format!("http://{}{LFS}/{oid}/{}", s.addr, bytes.len())
        );
        assert_eq!(
            actions["upload"]["header"]["Authorization"],
            format!("Bearer {TOKEN}")
        );
        let path = href.split_once(&s.addr.to_string()).unwrap().1.to_string();

        let mut wrong = bytes.clone();
        wrong[0] ^= 1;
        let (status, said) = call(s.addr, Method::PUT, &path, Some(TOKEN), wrong).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            String::from_utf8_lossy(&said)
        );
        let (status, _) = call(s.addr, Method::PUT, &path, Some(TOKEN), bytes[1..].to_vec()).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "a short upload is refused"
        );
        let stored = s.dir.join(format!(
            "products/app/mirror-lfs/main/{}/{}/{oid}",
            &oid[..2],
            &oid[2..4]
        ));
        assert!(!stored.exists(), "a refused upload keeps nothing");

        let (status, _) = call(s.addr, Method::PUT, &path, None, bytes.clone()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, _) = call(s.addr, Method::PUT, &path, Some(TOKEN), bytes.clone()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(std::fs::read(&stored).unwrap(), bytes);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let lfs = s.dir.join("products/app/mirror-lfs");
            for dir in [
                lfs.clone(),
                lfs.join("main"),
                stored.parent().unwrap().to_path_buf(),
            ] {
                let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o700, "{}", dir.display());
            }
        }

        let pointer = serde_json::json!({ "oid": oid, "size": bytes.len() }).to_string();
        let (status, _) = call(
            s.addr,
            Method::POST,
            &format!("{LFS}/verify"),
            Some(TOKEN),
            pointer.into_bytes(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (_, answer) = post(batch("upload", &oid, bytes.len())).await;
        let answer: serde_json::Value = serde_json::from_slice(&answer).unwrap();
        assert!(
            answer["objects"][0].get("actions").is_none(),
            "a kept object needs no upload"
        );

        let (_, answer) = post(batch("download", &oid, bytes.len())).await;
        let answer: serde_json::Value = serde_json::from_slice(&answer).unwrap();
        let href = answer["objects"][0]["actions"]["download"]["href"]
            .as_str()
            .unwrap();
        let path = href.split_once(&s.addr.to_string()).unwrap().1.to_string();
        let (status, got) = call(s.addr, Method::GET, &path, Some(TOKEN), vec![]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(got, bytes);
        let (status, _) = call(s.addr, Method::GET, &path, Some("not-the-token"), vec![]).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (_, other) = noise(10);
        let (status, _) = call(
            s.addr,
            Method::GET,
            &format!("{LFS}/{other}"),
            Some(TOKEN),
            vec![],
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "an object never uploaded is refused"
        );
        let (status, _) = call(
            s.addr,
            Method::POST,
            &format!("{LFS}/batch"),
            None,
            batch("download", &oid, bytes.len()),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn lfs_bytes_and_git_bytes_share_the_mirror_cap() {
        let s = scratch(serde_json::json!({ "repos": ["main"], "max_repo_mb": 2 })).await;
        let put = |oid: &str, length: usize| format!("{LFS}/{oid}/{length}");
        let (big, big_oid) = noise(3 * 1024 * 1024);
        let body = batch("upload", &big_oid, big.len());
        let (status, said) = call(
            s.addr,
            Method::POST,
            &format!("{LFS}/batch"),
            Some(TOKEN),
            body,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::PAYLOAD_TOO_LARGE,
            "{}",
            String::from_utf8_lossy(&said)
        );
        assert_eq!(
            refused_unread(s.addr, &put(&big_oid, big.len()), big.len()).await,
            StatusCode::PAYLOAD_TOO_LARGE,
            "a direct upload whose address names a size over the cap is refused before its body is read"
        );

        let (fits, fits_oid) = noise(1536 * 1024);
        let (status, _) = call(
            s.addr,
            Method::PUT,
            &put(&fits_oid, fits.len()),
            Some(TOKEN),
            fits,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "an upload under the cap is kept");

        let source = s.source().await;
        let (blob, _) = noise(700 * 1024);
        std::fs::write(source.join("blob.bin"), &blob).unwrap();
        assert!(s.git(&source, &["add", "blob.bin"]).await.0);
        assert!(s.git(&source, &["commit", "--quiet", "-m", "blob"]).await.0);
        let (pushed, said) = s
            .git(&source, &["push", &s.remote(Some(TOKEN), "main"), "main"])
            .await;
        assert!(!pushed, "the LFS bytes count against a git push");
        assert!(said.contains("maximum allowed size"), "{said}");

        std::fs::write(s.mirror_repo("main").join("filler"), vec![0u8; 400 * 1024]).unwrap();
        let (more, more_oid) = noise(300 * 1024);
        assert_eq!(
            refused_unread(s.addr, &put(&more_oid, more.len()), more.len()).await,
            StatusCode::PAYLOAD_TOO_LARGE,
            "the git bytes count against an upload"
        );
    }

    async fn refused_unread(addr: SocketAddr, path: &str, length: usize) -> StatusCode {
        use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _};
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let head = format!(
            "PUT {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Length: {length}\r\n\r\n"
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        let mut line = String::new();
        let mut reader = tokio::io::BufReader::new(stream);
        tokio::time::timeout(
            std::time::Duration::from_secs(30),
            reader.read_line(&mut line),
        )
        .await
        .expect("the server answers before the body arrives")
        .unwrap();
        line.split(' ')
            .nth(1)
            .and_then(|code| StatusCode::from_bytes(code.as_bytes()).ok())
            .unwrap_or_else(|| panic!("no status line: {line:?}"))
    }

    async fn entries(dir: &Path, wanted: usize) -> bool {
        for _ in 0..500 {
            let found = std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0);
            if found == wanted {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        false
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_dropped_upload_leaves_nothing_and_a_stale_partial_is_swept() {
        use tokio::io::AsyncWriteExt as _;
        let s = scratch(serde_json::json!({ "repos": ["main"], "max_repo_mb": 1 })).await;
        let (bytes, oid) = noise(512 * 1024);
        let mut stream = tokio::net::TcpStream::connect(s.addr).await.unwrap();
        let head = format!(
            "PUT {LFS}/{oid}/{length} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Length: {length}\r\n\r\n",
            length = bytes.len(),
            addr = s.addr,
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        stream.write_all(&bytes[..100_000]).await.unwrap();
        let tmp = s.dir.join("products/app/mirror-lfs/main/tmp");
        assert!(
            entries(&tmp, 1).await,
            "the partial upload is written to tmp"
        );
        drop(stream);
        assert!(entries(&tmp, 0).await, "a dropped upload leaves nothing");
        assert!(!s
            .dir
            .join(format!("products/app/mirror-lfs/main/{}", &oid[..2]))
            .exists());

        std::fs::write(tmp.join("stale"), vec![0u8; 2 * 1024 * 1024]).unwrap();
        let (small, small_oid) = noise(10 * 1024);
        let path = format!("{LFS}/{small_oid}/{}", small.len());
        let (status, _) = call(s.addr, Method::PUT, &path, Some(TOKEN), small).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "a partial upload does not count toward the cap"
        );
        assert_eq!(
            crate::git_lfs::sweep_partial_uploads(&s.dir.join("products")),
            1
        );
        assert!(
            !tmp.join("stale").exists(),
            "the start sweep removes a stale partial"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_real_git_lfs_client_pushes_and_clones_its_objects() {
        let s = scratch(serde_json::json!({ "repos": ["main"] })).await;
        if !s.git(&s.dir, &["lfs", "version"]).await.0 {
            eprintln!("git-lfs is not installed here, so the batch protocol tests above carry the LFS proof.");
            return;
        }
        let source = s.source().await;
        let header = format!("http.extraHeader=Authorization: Bearer {TOKEN}");
        assert!(s.git(&source, &["lfs", "install", "--local"]).await.0);
        assert!(s.git(&source, &["lfs", "track", "*.bin"]).await.0);
        let (one, one_oid) = noise(1024 * 1024);
        let (two, _) = noise(300 * 1024);
        std::fs::write(source.join("one.bin"), &one).unwrap();
        std::fs::write(source.join("two.bin"), &two).unwrap();
        assert!(
            s.git(&source, &["add", ".gitattributes", "one.bin", "two.bin"])
                .await
                .0
        );
        assert!(s.git(&source, &["commit", "--quiet", "-m", "lfs"]).await.0);
        let remote = s.remote(None, "main");
        let (pushed, said) = s
            .git(
                &source,
                &[
                    "-c",
                    &header,
                    "-c",
                    "lfs.locksverify=false",
                    "push",
                    &remote,
                    "main",
                ],
            )
            .await;
        assert!(pushed, "{said}");
        let stored = s.dir.join(format!(
            "products/app/mirror-lfs/main/{}/{}/{one_oid}",
            &one_oid[..2],
            &one_oid[2..4]
        ));
        assert_eq!(std::fs::read(&stored).unwrap(), one);

        let copy = s.dir.join("copy");
        let copy_text = copy.display().to_string();
        let (cloned, said) = s
            .git(
                &s.dir,
                &[
                    "-c",
                    &header,
                    "-c",
                    "filter.lfs.process=git-lfs filter-process",
                    "-c",
                    "filter.lfs.smudge=git-lfs smudge -- %f",
                    "-c",
                    "filter.lfs.clean=git-lfs clean -- %f",
                    "-c",
                    "filter.lfs.required=true",
                    "clone",
                    "--quiet",
                    "--branch",
                    "main",
                    &remote,
                    &copy_text,
                ],
            )
            .await;
        assert!(cloned, "{said}");
        assert_eq!(std::fs::read(copy.join("one.bin")).unwrap(), one);
        assert_eq!(std::fs::read(copy.join("two.bin")).unwrap(), two);

        let (listed, said) = s.git(&source, &["lfs", "ls-files"]).await;
        assert!(listed && said.contains("one.bin"), "{said}");
    }

    #[test]
    fn the_token_comes_from_the_bearer_or_the_basic_password() {
        assert_eq!(credential(Some("Bearer abc")).as_deref(), Some("abc"));
        assert_eq!(
            credential(Some("Basic bWlycm9yOmFiYw==")).as_deref(),
            Some("abc")
        );
        assert_eq!(credential(Some("Basic !!")), None);
        assert_eq!(credential(None), None);
    }

    #[test]
    fn only_the_smart_protocol_routes_are_served() {
        let get = |rest: &[&str], query| parse(&Method::GET, rest, query);
        let call = get(
            &["main.git", "info", "refs"],
            Some("service=git-receive-pack"),
        )
        .unwrap();
        assert_eq!(call.repo, "main");
        assert_eq!(call.service, Service::Push);
        assert!(call.advertise);
        assert_eq!(call.path_info, "/main.git/info/refs");
        assert!(get(&["main.git", "info", "refs"], None).is_none());
        assert!(get(&["main.git", "HEAD"], None).is_none());
        assert!(get(&["main.git", "objects", "info", "packs"], None).is_none());
        assert!(get(&["main", "info", "refs"], Some("service=git-upload-pack")).is_none());
        assert!(parse(&Method::POST, &["main.git", "git-upload-pack"], None).is_some());
        assert!(parse(&Method::POST, &["main.git", "git-upload-archive"], None).is_none());
    }

    #[test]
    fn the_backend_environment_carries_no_token() {
        let target = MirrorTarget {
            product: "app".into(),
            root: PathBuf::from("/p/app/mirror"),
            lfs: PathBuf::from("/p/app/mirror-lfs/main"),
            repo: "main".into(),
            allow_rewrite: false,
            max_bytes: 10,
        };
        let env = config_env(&target, Path::new("/p/app/mirror-hooks"), Some(10));
        assert!(env
            .iter()
            .all(|(k, v)| !k.contains(TOKEN) && !v.contains(TOKEN)));
        assert!(env.contains(&("GIT_CONFIG_VALUE_1".into(), "/p/app/mirror-hooks".into())));
        assert!(env.contains(&("GIT_CONFIG_VALUE_2".into(), "10".into())));
    }

    #[test]
    fn a_cgi_head_gives_the_status_and_the_headers() {
        let (status, headers) =
            parse_head("Status: 403 Forbidden\r\nContent-Type: text/plain\r\nExpires: x");
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(headers.len(), 2);
        assert_eq!(parse_head("Content-Type: a").0, StatusCode::OK);
    }
}
