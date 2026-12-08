use crate::{headers, Body, Reply, Store, NPM_SCOPE};

const IMMUTABLE: &str = "public, max-age=31536000, immutable";
const SHORT: &str = "public, max-age=300";

fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('/')
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
}

fn safe_file(file: &str) -> bool {
    file.ends_with(".tgz") && !file.contains('/') && !file.contains("..")
}

pub async fn route(rest: &str, head: bool, store: &impl Store) -> Reply {
    let Some(tail) = rest.strip_prefix(&format!("{NPM_SCOPE}/")) else {
        return crate::not_found();
    };
    if let Some((name, file)) = tail.split_once("/-/") {
        if !safe_name(name) || !safe_file(file) {
            return crate::not_found();
        }
        return tarball(name, file, head, store).await;
    }
    if tail.contains('/') || !safe_name(tail) {
        return crate::not_found();
    }
    packument(tail, head, store).await
}

async fn packument(name: &str, head: bool, store: &impl Store) -> Reply {
    let key = format!("npm/{NPM_SCOPE}/{name}/packument.json");
    match store.get(&key).await {
        Ok(Some(bytes)) => {
            let mut out = headers("application/json", SHORT);
            out.push(("content-length", bytes.len().to_string()));
            Reply {
                status: 200,
                headers: out,
                body: if head {
                    Body::Empty
                } else {
                    Body::Bytes(bytes)
                },
            }
        }
        Ok(None) => crate::not_found(),
        Err(problem) => store_error(store, problem),
    }
}

async fn tarball(name: &str, file: &str, head: bool, store: &impl Store) -> Reply {
    let key = format!("npm/{NPM_SCOPE}/{name}/-/{file}");
    match store.size(&key).await {
        Ok(Some(size)) => {
            let mut out = headers("application/octet-stream", IMMUTABLE);
            out.push(("content-length", size.to_string()));
            Reply {
                status: 200,
                headers: out,
                body: if head { Body::Empty } else { Body::Stream(key) },
            }
        }
        Ok(None) => crate::not_found(),
        Err(problem) => store_error(store, problem),
    }
}

fn store_error(store: &impl Store, problem: String) -> Reply {
    store.log(&problem);
    crate::plain(502, "the download store could not be reached")
}
