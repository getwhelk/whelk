use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::bash::{map_error, shell_spec};
use crate::{Limits, Tool, ToolError};

const MAX_RUNNING_PER_WORKSPACE: usize = 4;
const MAX_FINISHED_PER_WORKSPACE: usize = 8;
const DEFAULT_JOB_SECS: u64 = 3600;
const DEFAULT_WAIT_SECS: u64 = 60;
const FAST_POLL_SECS: u64 = 3;
const OUTPUT_BYTES: u64 = 32 * 1024;
const MAX_LOG_BYTES: u64 = 256 * 1024 * 1024;
const REAP_EVERY: Duration = Duration::from_secs(1);

enum State {
    Running,
    Exited(Option<i32>),
    TimedOut(u64),
    TooMuchOutput,
    Stopped,
}

struct Job {
    workspace: PathBuf,
    child: Child,
    scratch: PathBuf,
    log: PathBuf,
    command: String,
    started: Instant,
    deadline: Instant,
    secs: u64,
    state: State,
    group_done: bool,
}

impl Job {
    fn group(&self) -> i32 {
        self.child.id() as i32
    }

    fn refresh(&mut self) {
        if matches!(self.state, State::Running) {
            if let Ok(Some(status)) = self.child.try_wait() {
                self.state = State::Exited(status.code());
            }
        }
        if !self.group_live() {
            return;
        }
        if Instant::now() >= self.deadline {
            self.kill();
            if matches!(self.state, State::Running) {
                self.state = State::TimedOut(self.secs);
            }
        } else if std::fs::metadata(&self.log).is_ok_and(|meta| meta.len() > MAX_LOG_BYTES) {
            self.kill();
            if matches!(self.state, State::Running) {
                self.state = State::TooMuchOutput;
            }
        }
    }

    fn group_live(&mut self) -> bool {
        if !self.group_done && !whelk_sandbox::group_alive(self.group()) {
            self.group_done = true;
        }
        !self.group_done
    }

    fn kill(&mut self) {
        if !self.group_done {
            whelk_sandbox::kill_group(self.group());
        }
        let _ = self.child.wait();
        self.group_done = true;
    }

    fn finished(&self) -> bool {
        !matches!(self.state, State::Running) && self.group_done
    }

    fn status(&self) -> String {
        let status = self.state_text();
        if matches!(self.state, State::Running) || self.group_done {
            status
        } else {
            format!(
                "{status}; processes it started still run until it is stopped or reaches its limit"
            )
        }
    }

    fn state_text(&self) -> String {
        match self.state {
            State::Running => "running".to_string(),
            State::Exited(Some(code)) => format!("exited with code {code}"),
            State::Exited(None) => "killed by a signal".to_string(),
            State::TimedOut(secs) => format!("stopped after {secs}s, its time limit"),
            State::TooMuchOutput => format!(
                "stopped after {} MiB of output, the most a job may write",
                MAX_LOG_BYTES / (1024 * 1024)
            ),
            State::Stopped => "stopped on request".to_string(),
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if matches!(self.state, State::Running) || self.group_live() {
            self.kill();
        }
        let _ = std::fs::remove_dir_all(&self.scratch);
        if let Some(folder) = self.log.parent() {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

fn table() -> &'static Mutex<HashMap<String, Job>> {
    static JOBS: OnceLock<Mutex<HashMap<String, Job>>> = OnceLock::new();
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn with_job<T>(
    id: &str,
    workspace: &Path,
    act: impl FnOnce(&str, &mut Job) -> T,
) -> Result<T, ToolError> {
    let mut jobs = table()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match jobs.get_mut(id) {
        Some(job) if job.workspace == workspace => {
            job.refresh();
            Ok(act(id, job))
        }
        _ => Err(ToolError::NotFound(format!(
            "{id} is not a job of this session. job_start returns the id."
        ))),
    }
}

pub fn stop_every_job() {
    let stopped: Vec<Job> = table()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .drain()
        .map(|(_, job)| job)
        .collect();
    drop(stopped);
}

pub fn stop_all(workspace: &Path) {
    let stopped: Vec<Job> = {
        let mut jobs = table()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let ids: Vec<String> = jobs
            .iter()
            .filter(|(_, job)| job.workspace == workspace)
            .map(|(id, _)| id.clone())
            .collect();
        ids.iter().filter_map(|id| jobs.remove(id)).collect()
    };
    drop(stopped);
}

fn start_reaper() {
    static REAPER: OnceLock<()> = OnceLock::new();
    REAPER.get_or_init(|| {
        std::thread::spawn(|| loop {
            std::thread::sleep(REAP_EVERY);
            table()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .values_mut()
                .for_each(Job::refresh);
        });
    });
}

fn reclaim_finished(jobs: &mut HashMap<String, Job>, workspace: &Path) {
    let mut finished: Vec<(Instant, String)> = jobs
        .iter_mut()
        .filter(|(_, job)| job.workspace == workspace)
        .filter_map(|(id, job)| {
            job.refresh();
            job.finished().then(|| (job.started, id.clone()))
        })
        .collect();
    if finished.len() < MAX_FINISHED_PER_WORKSPACE {
        return;
    }
    finished.sort();
    let surplus = finished.len() + 1 - MAX_FINISHED_PER_WORKSPACE;
    for (_, id) in finished.into_iter().take(surplus) {
        jobs.remove(&id);
    }
}

fn running_in(jobs: &HashMap<String, Job>, workspace: &Path) -> usize {
    jobs.values()
        .filter(|job| job.workspace == workspace && !job.finished())
        .count()
}

fn report(id: &str, job: &Job, since: u64) -> String {
    let mut text = String::new();
    let mut next = since;
    if let Ok(mut file) = std::fs::File::open(&job.log) {
        let length = file.metadata().map(|m| m.len()).unwrap_or(0);
        let from = since.min(length).max(length.saturating_sub(OUTPUT_BYTES));
        if from > since {
            text.push_str(&format!("({} earlier bytes not shown)\n", from - since));
        }
        let mut bytes = Vec::new();
        if file.seek(SeekFrom::Start(from)).is_ok()
            && (&mut file)
                .take(length - from)
                .read_to_end(&mut bytes)
                .is_ok()
        {
            text.push_str(&String::from_utf8_lossy(&bytes));
        }
        next = length;
    }
    format!(
        "{id} ({}): {}\noutput from byte {since}:\n{}\nnext offset: {next}",
        job.command,
        job.status(),
        if text.trim().is_empty() {
            "(no new output)"
        } else {
            text.trim_end()
        }
    )
}

pub struct Finished {
    pub failed: bool,
    pub report: String,
}

pub fn poll_finished(
    id: &str,
    workspace: &Path,
    since: u64,
) -> Result<Option<Finished>, ToolError> {
    with_job(id, workspace, |id, job| {
        if matches!(job.state, State::Running) {
            None
        } else {
            Some(Finished {
                failed: !matches!(job.state, State::Exited(Some(0))),
                report: report(id, job, since),
            })
        }
    })
}

fn parse<T: for<'de> Deserialize<'de>>(args: &serde_json::Value) -> Result<T, ToolError> {
    serde_json::from_value(args.clone()).map_err(|e| ToolError::InvalidArguments(e.to_string()))
}

#[derive(Deserialize)]
struct StartArgs {
    command: String,
    #[serde(default)]
    timeout_secs: Option<u64>,
}

#[derive(Deserialize)]
struct ReadArgs {
    id: String,
    #[serde(default)]
    since: Option<u64>,
    #[serde(default)]
    timeout_secs: Option<u64>,
}

pub struct JobStart;
pub struct JobOutput;
pub struct JobWait;
pub struct JobStop;

impl JobStart {
    pub const NAME: &'static str = "job_start";
}
impl JobOutput {
    pub const NAME: &'static str = "job_output";
}
impl JobWait {
    pub const NAME: &'static str = "job_wait";
    pub const DEFER_MARKER: &'static str = "\u{0}whelk-job-defer:";
}
impl JobStop {
    pub const NAME: &'static str = "job_stop";
}

impl Tool for JobStart {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn description(&self) -> &'static str {
        "Start a long bash command in the background, in the same sandbox as bash, and return \
         its job id at once. Use it for a full test suite or a build that runs for many minutes. \
         Read its output with job_output, wait for it with job_wait, and stop it with job_stop."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "command": { "type": "string", "description": "The command line to run (executed with `bash -c`)." },
                "timeout_secs": { "type": "integer", "description": "Optional. The job is stopped after this many seconds (default 3600). The server sets the most it allows." }
            },
            "required": ["command"]
        })
    }

    fn requires_permission(&self) -> bool {
        true
    }

    fn execute(&self, args: &serde_json::Value, workspace: &Path) -> Result<String, ToolError> {
        self.execute_with(args, workspace, Limits::default())
    }

    fn execute_with(
        &self,
        args: &serde_json::Value,
        workspace: &Path,
        limits: Limits,
    ) -> Result<String, ToolError> {
        let args: StartArgs = parse(args)?;
        let secs = limits.timeout_secs(args.timeout_secs, DEFAULT_JOB_SECS);
        let too_many = |running: usize| {
            ToolError::InvalidArguments(format!(
                "{running} jobs already run in this workspace. Wait for one or stop one first."
            ))
        };
        {
            let jobs = table()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let running = running_in(&jobs, workspace);
            if running >= MAX_RUNNING_PER_WORKSPACE {
                return Err(too_many(running));
            }
        }
        let spec = shell_spec(&args.command, workspace, limits, secs)?;
        let spawned = whelk_sandbox::spawn_logged(&spec).map_err(map_error)?;
        let job = Job {
            workspace: workspace.to_path_buf(),
            child: spawned.child,
            scratch: spawned.scratch,
            log: spawned.log,
            command: args.command.clone(),
            started: Instant::now(),
            deadline: Instant::now() + Duration::from_secs(secs),
            secs,
            state: State::Running,
            group_done: false,
        };
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = format!("job-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        {
            let mut jobs = table()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let running = running_in(&jobs, workspace);
            if running >= MAX_RUNNING_PER_WORKSPACE {
                drop(jobs);
                drop(job);
                return Err(too_many(running));
            }
            reclaim_finished(&mut jobs, workspace);
            jobs.insert(id.clone(), job);
        }
        start_reaper();
        Ok(format!(
            "Started {id}: {}. It is stopped after {secs}s. Read its output with job_output, or wait for it with job_wait.",
            args.command
        ))
    }

    fn preview(&self, args: &serde_json::Value, workspace: &Path) -> Option<String> {
        let args: StartArgs = parse(args).ok()?;
        Some(format!(
            "$ {} &\nin {}",
            args.command.trim(),
            workspace.display()
        ))
    }
}

impl Tool for JobOutput {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn description(&self) -> &'static str {
        "Read a background job's status and its output since a byte offset. Pass the `next \
         offset` from the last read as `since` to get only new output."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "The id job_start returned." },
                "since": { "type": "integer", "description": "Optional byte offset to read from (default 0)." }
            },
            "required": ["id"]
        })
    }

    fn execute(&self, args: &serde_json::Value, workspace: &Path) -> Result<String, ToolError> {
        let args: ReadArgs = parse(args)?;
        with_job(&args.id, workspace, |id, job| {
            report(id, job, args.since.unwrap_or(0))
        })
    }
}

impl Tool for JobWait {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn description(&self) -> &'static str {
        "Wait for a background job to finish. If it finishes in a few seconds, return its status \
         and its output since a byte offset at once. If it runs longer, the server waits for it \
         in the background and continues the session when it finishes, so you are free to do \
         other work or stop."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "The id job_start returned." },
                "since": { "type": "integer", "description": "Optional byte offset to read from (default 0)." },
                "timeout_secs": { "type": "integer", "description": "Optional. How many seconds to wait inline before the server takes over the wait in the background. The server caps this at a few seconds." }
            },
            "required": ["id"]
        })
    }

    fn execute(&self, args: &serde_json::Value, workspace: &Path) -> Result<String, ToolError> {
        self.execute_with(args, workspace, Limits::default())
    }

    fn execute_with(
        &self,
        args: &serde_json::Value,
        workspace: &Path,
        limits: Limits,
    ) -> Result<String, ToolError> {
        let args: ReadArgs = parse(args)?;
        let fast = limits
            .timeout_secs(args.timeout_secs, DEFAULT_WAIT_SECS)
            .min(FAST_POLL_SECS);
        let until = Instant::now() + Duration::from_secs(fast);
        loop {
            let running = with_job(&args.id, workspace, |_, job| {
                matches!(job.state, State::Running)
            })?;
            if !running {
                return with_job(&args.id, workspace, |id, job| {
                    report(id, job, args.since.unwrap_or(0))
                });
            }
            if Instant::now() >= until {
                return Ok(format!("{}{}", Self::DEFER_MARKER, args.id));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

impl Tool for JobStop {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn description(&self) -> &'static str {
        "Stop a background job and its child processes, and return its last output."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "The id job_start returned." }
            },
            "required": ["id"]
        })
    }

    fn execute(&self, args: &serde_json::Value, workspace: &Path) -> Result<String, ToolError> {
        let args: ReadArgs = parse(args)?;
        with_job(&args.id, workspace, |id, job| {
            if matches!(job.state, State::Running) {
                job.kill();
                job.state = State::Stopped;
            }
            report(id, job, args.since.unwrap_or(0))
        })
    }
}

#[cfg(test)]
mod defer_tests {
    use super::*;
    use crate::Tool;

    fn started_id(text: &str) -> String {
        text.split_whitespace()
            .nth(1)
            .unwrap_or_default()
            .trim_end_matches(':')
            .to_string()
    }

    #[test]
    fn a_job_that_outlives_the_fast_poll_defers_with_its_id() {
        if whelk_sandbox::skip_when_nested() {
            return;
        }
        let ws = std::env::temp_dir().join(format!("whelk-jobs-defer-{}", std::process::id()));
        std::fs::create_dir_all(&ws).unwrap();
        let ws = std::fs::canonicalize(&ws).unwrap();

        let started = JobStart
            .execute(&serde_json::json!({ "command": "sleep 300" }), &ws)
            .expect("the job started");
        let id = started_id(&started);

        let waited = JobWait
            .execute(&serde_json::json!({ "id": id, "timeout_secs": 1 }), &ws)
            .expect("the wait returned");
        assert_eq!(
            waited,
            format!("{}{id}", JobWait::DEFER_MARKER),
            "a job longer than the fast poll defers and carries its id"
        );

        let finished = poll_finished(&id, &ws, 0).expect("the job is known");
        assert!(finished.is_none(), "the job still runs after the defer");

        stop_every_job();
        let _ = std::fs::remove_dir_all(&ws);
    }
}
