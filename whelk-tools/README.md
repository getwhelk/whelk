# whelk-tools

This crate holds the **agent tools** of Whelk Server. These are the functions
that the model calls to act on a workspace (`docs/server-api.md` §7). The read
path has `read_file`, `list_dir`, `grep` and `glob`. The mutating tools are
permission-gated: `write_file`, `edit_file`, `bash`, `run_code`, `run_tests`,
`run_build` and the job tools `job_start`, `job_output`, `job_wait` and
`job_stop`.

The file tools use `serde` and `std`. `grep` and `glob` also use `ignore` to
walk the workspace and `regex` to match a line. `bash` runs inside the OS isolation of
[`whelk-sandbox`](../whelk-sandbox), not on the host. That isolation scopes the
filesystem to the workspace, denies network egress, and applies an executable
allowlist. The path jail of the file tools cannot confine a subprocess.

## Shape

A [`Tool`] has a `name`, a `description` and a JSON `parameters_schema`, so
the hub can advertise it to the model. The tool runs against a **workspace
root** and returns a result string for the model:

```rust
let out = whelk_tools::execute("read_file", &args_json, workspace)?;
```

`read_tools()` returns the read-path set. `execute(name, args, workspace)`
dispatches by name.

## Safety

Every path that a tool touches goes through `resolve_in_workspace`, which
confines the path to the workspace:

- It rejects absolute paths and `..` escapes lexically.
- For an existing target, it checks the symlink-resolved path again against the
  canonical workspace root. Thus a symlink inside cannot point out.

For the file tools, this path jail is the only defense. They run in the
server process, not under `whelk-sandbox`. The OS isolation confines `bash` and
`run_code`, the two tools that start programs. On a host with no kernel
backend, `available_tools()` holds back those two tools. It does not offer a
tool that refuses every call.

Read limits prevent one call from sending too much data to the model or the hub:

- `read_file`: a window of at most 2,000 lines and 128 KiB, from any line of a
  file of any size. A line is cut after 2,000 characters. The last line of the
  result gives the total line count and the offset of the next window.
- `list_dir`: 500 entries.
- `grep`: 100 matches by default and 500 at most. The result gives the count of
  the matches that it did not show. A line is cut after 300 characters.
- `glob`: 500 paths.
- `grep` and `glob` skip hidden files (`.git`), the paths that `.gitignore`
  names, each directory that holds a `CACHEDIR.TAG` (`target/`), binary files
  and symlinks.

## Test

```bash
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

CI is the `rust` job in `.github/workflows/ci.yml`. It runs
`scripts/test-rust-workspace.sh` over every crate in the workspace.
