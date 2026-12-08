use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

fn gate() -> MutexGuard<'static, ()> {
    static GATE: OnceLock<Mutex<()>> = OnceLock::new();
    match GATE.get_or_init(|| Mutex::new(())).lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn unique_path(prefix: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    std::env::temp_dir().join(format!("whelk-{prefix}-{}-{n}.sh", std::process::id()))
}

pub(crate) fn is_text_file_busy(message: &str) -> bool {
    message.contains("Text file busy") || message.contains("os error 26")
}

const ATTEMPTS: u32 = 5;
const PAUSE: std::time::Duration = std::time::Duration::from_millis(10);

pub(crate) fn with_stub<T, E, F>(prefix: &str, body: &str, f: F) -> Result<T, E>
where
    E: std::fmt::Display,
    F: Fn(&Path) -> Result<T, E>,
{
    with_stubs(&[(prefix, body)], |paths| f(&paths[0]))
}

pub(crate) fn with_stubs<T, E, F>(stubs: &[(&str, &str)], f: F) -> Result<T, E>
where
    E: std::fmt::Display,
    F: Fn(&[PathBuf]) -> Result<T, E>,
{
    use std::os::unix::fs::PermissionsExt;

    let paths: Vec<PathBuf> = stubs
        .iter()
        .map(|(prefix, _)| unique_path(prefix))
        .collect();
    struct Clean<'a>(&'a [PathBuf]);
    impl Drop for Clean<'_> {
        fn drop(&mut self) {
            for path in self.0 {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    let _clean = Clean(&paths);

    let mut last = None;
    for attempt in 0..ATTEMPTS {
        {
            let _held = gate();
            for (path, (_, body)) in paths.iter().zip(stubs) {
                std::fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            match f(&paths) {
                Ok(value) => return Ok(value),
                Err(error) => {
                    if !is_text_file_busy(&error.to_string()) {
                        return Err(error);
                    }
                    last = Some(error);
                }
            }
        }
        if attempt + 1 < ATTEMPTS {
            std::thread::sleep(PAUSE);
        }
    }
    Err(last.expect("the loop runs at least once"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_file_busy_is_recognized_either_way() {
        assert!(is_text_file_busy("Text file busy (os error 26)"));
        assert!(is_text_file_busy("couldn't run curl: Text file busy"));
        assert!(is_text_file_busy("os error 26"));
    }

    #[test]
    fn an_ordinary_failure_is_returned_at_once() {
        let calls = std::cell::Cell::new(0);
        let result: Result<(), String> = with_stub("test-plain", "exit 1\n", |_| {
            calls.set(calls.get() + 1);
            Err("the connector refused this".to_string())
        });
        assert!(result.is_err());
        assert_eq!(calls.get(), 1, "an ordinary failure must not be retried");
    }

    #[test]
    fn a_busy_file_is_retried_and_then_succeeds() {
        let calls = std::cell::Cell::new(0);
        let result: Result<&str, String> = with_stub("test-busy", "exit 0\n", |path| {
            calls.set(calls.get() + 1);
            assert!(path.exists(), "the stub must exist while f runs");
            if calls.get() == 1 {
                Err("couldn't run curl: Text file busy (os error 26)".to_string())
            } else {
                Ok("ran")
            }
        });
        assert_eq!(result.unwrap(), "ran");
        assert_eq!(calls.get(), 2, "it must have retried exactly once");
    }

    #[test]
    fn a_file_that_stays_busy_gives_up() {
        let calls = std::cell::Cell::new(0);
        let result: Result<(), String> = with_stub("test-stuck", "exit 0\n", |_| {
            calls.set(calls.get() + 1);
            Err("Text file busy".to_string())
        });
        assert!(result.is_err());
        assert_eq!(calls.get(), ATTEMPTS, "it must stop at the attempt ceiling");
    }

    #[test]
    fn the_stub_is_removed_whatever_happened() {
        let seen = std::cell::RefCell::new(PathBuf::new());
        let _: Result<(), String> = with_stub("test-cleanup", "exit 0\n", |path| {
            *seen.borrow_mut() = path.to_path_buf();
            Err("no".to_string())
        });
        assert!(
            !seen.borrow().exists(),
            "a failing run must not leak its stub into the temp directory"
        );

        let seen_ok = std::cell::RefCell::new(PathBuf::new());
        let _: Result<(), String> = with_stub("test-cleanup-ok", "exit 0\n", |path| {
            *seen_ok.borrow_mut() = path.to_path_buf();
            Ok(())
        });
        assert!(!seen_ok.borrow().exists());
    }

    #[test]
    fn several_stubs_are_written_together_and_cleaned_up_together() {
        let seen = std::cell::RefCell::new(Vec::new());
        let out: Result<usize, String> = with_stubs(
            &[("test-many-a", "exit 0\n"), ("test-many-b", "exit 0\n")],
            |paths| {
                assert!(paths.iter().all(|p| p.exists()), "all must exist inside f");
                *seen.borrow_mut() = paths.to_vec();
                Ok(paths.len())
            },
        );
        assert_eq!(out.unwrap(), 2);
        assert!(seen.borrow().iter().all(|p| !p.exists()));
    }

    #[test]
    fn the_stub_is_removed_when_f_panics() {
        let path = std::sync::Arc::new(std::sync::Mutex::new(PathBuf::new()));
        let seen = std::sync::Arc::clone(&path);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _: Result<(), String> = with_stub("test-panic", "exit 0\n", |p| {
                *seen.lock().unwrap() = p.to_path_buf();
                panic!("the test under this failed");
            });
        }));
        assert!(outcome.is_err(), "the panic must reach the caller");
        let leaked = path.lock().unwrap().clone();
        assert!(!leaked.as_os_str().is_empty(), "f never ran");
        assert!(
            !leaked.exists(),
            "a panicking test left {leaked:?} in the temp directory"
        );
    }

    #[test]
    fn every_stub_gets_its_own_path() {
        let mut paths = std::collections::HashSet::new();
        for _ in 0..50 {
            paths.insert(unique_path("test-unique"));
        }
        assert_eq!(paths.len(), 50);
    }
}
