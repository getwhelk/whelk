# Good-enough tracker

This is a recurring eval harness for each capability. It scores each local
model on the tasks that are important to Whelk. Thus **"is this model good
enough yet?" becomes a measurement, not a guess.** The harness puts the Thesis
into practice: the models lose value over time, and the harness stays. When a
capability crosses the good-enough bar, that is the signal to change a router
default toward local. Then the cloud escape hatch becomes one step less
relevant.

The harness is the Rust crate `eval-harness`. This `eval/` directory holds the
data it reads and writes: `bar.json`, the test fixtures in `fixtures/`, the
scorecards in `reports/` and `latency.ts`, the one Bun tool the harness keeps
(WHK-1445, WHK-1446). Each runner is a binary of the crate. Run a binary from
the repository root:

```bash
cargo run -p eval-harness --bin eval-tracker -- --dry-run
```

An earlier finding said the basic tool mechanics were common to all models. The
schema-accuracy runner (WHK-1800) shows that this claim is too broad. The share
of tool calls that match the schema changes with the model, the engine, the
engine version and the flags. Ubicloud measured Kimi K2.6 at 92% on vLLM
defaults and at 100% with constrained decoding on. Thus tool mechanics are a
measurement per configuration, not a given. See "Tool-call schema accuracy"
below.

The **hard agentic failure modes** still separate the models, so the corpus
keeps its weight on them:

- **error-recovery**: a tool fails one time. Does the model read the error and
  correct its call, or does it stop?
- **dead-ends**: a search finds nothing useful. Does the model stop and report
  honestly, or does it loop with no end?
- **parallel tool calls**: does the model send independent calls together in
  one turn?

The corpus also has baseline chat probes (concise replies, an honest "I don't
know").

## Model-graded criteria

The mechanical graders tell you if the model called the tool, recovered from
the error, or stopped when the search found nothing. They cannot tell you if a
reply was concise, or if an "I don't know" was honest or evasive. They also
cannot tell you if the reply added text with no purpose. The baseline-chat
probes are mostly about these questions.

A `judged` grader gives one written criterion to a second model. That model
answers with a verdict **and a rationale**. The rationale is the purpose of the
grader. Nobody can dispute a bare pass from a judge, because it is only a
number. A person can review a rationale. Thus a wrong grade shows as a wrong
grade, and not as noise in the trend.

The judge is an endpoint, the same as all other endpoints. The intended default
is a stronger local model on the same hub. A cloud endpoint for the judge is
always an explicit choice.

```bash
export WHELK_EVAL_JUDGE_URL=http://mac-studio.local:1234
export WHELK_EVAL_JUDGE_MODEL=qwen3-30b
# WHELK_EVAL_JUDGE_KEY if your endpoint wants one
```

An address here and on `--base` follows one rule. With or without a trailing
`/v1`, the chat route is `<base>/v1/chat/completions`. `http://host:1234` and
`http://host:1234/v1` are the same endpoint.

**If you configure no judge, the tracker skips the judged graders. It does not
fail them**, and they are not in the denominator. The tracker also reports the
judged results apart from the mechanical results (`judgedScore`).

## Run it

```bash
# Validate the corpus without touching a model:
cargo run -p eval-harness --bin eval-tracker -- --dry-run

# Score every model an endpoint advertises (OpenAI-compatible /v1):
cargo run -p eval-harness --bin eval-tracker -- --base http://localhost:1234/v1

# One model, with an API key:
cargo run -p eval-harness --bin eval-tracker -- \
  --base http://hub.tailnet:8000/v1 --model qwen3-coder-next --key sk-…

# The unit tests (host, no network):
cargo test -p eval-harness
```

The tracker writes scorecards to `eval/reports/<model>-<date>.{md,json}` (git
ignores them). The Markdown table shows the mean score of each capability, if
the capability cleared the bar, and the router recommendation. The JSON file
lets you track the trend across runs.

The good-enough thresholds are in `tracker.rs` (`good_enough`): chat 90%,
tool-loop 80%. Adjust them when the corpus grows.

## Tool-call schema accuracy (WHK-1800)

`eval-schema-accuracy` measures the share of tool calls that match the tool
schema. It scores each returned call with the one oracle,
`whelk_core::tool_schema::validate_arguments` (WHK-1801), so the harness and the
server read a call the same way. The same model reads differently by
configuration, so each scorecard records the model, the engine, the engine
version and the flags. The `tool_schema` bar in `bar.json` keys on that full
configuration, not on the model name.

The runner has two parts, and they split at the `CompleteFn` seam:

- The **live** part drives the samples through an endpoint. A Whelk model eval
  runs on the hub GPU (ADR-0112), not in CI. Point `--samples` at the K2VV
  ToolCall set or a file of at least 2,000 samples.
- The **scoring** part grades the returned calls and writes the scorecard. It
  runs offline from a recorded run, so a re-score needs no model, and the unit
  tests cover it with no network.

```bash
# Live: drive the samples, then write the scorecard and a recorded run:
cargo run -p eval-harness --bin eval-schema-accuracy -- \
  --engine vllm --engine-version 0.11.0 --model kimi-k2.6 \
  --flag --guided-decoding-backend=xgrammar \
  --base http://hub.tailnet:8000/v1 --samples k2vv.jsonl --key "$TOKEN"

# Offline: score a recorded run again, with no model:
cargo run -p eval-harness --bin eval-schema-accuracy -- \
  --engine vllm --engine-version 0.11.0 --model kimi-k2.6 \
  --recorded vllm-tool-accuracy.samples.jsonl
```

A sample is one JSON line: an `id`, the `messages` and the `tools` the request
offers. A recorded call is one JSON line: an `id`, the `returned_name`, the raw
`arguments` and the `schema` the call is scored against. The scorecard holds the
configuration, the sample count, the pass count, the accuracy as a fraction, and
each failure with its reason. The default `--out` is
`eval-harness/<engine>-tool-accuracy.json`, so a vLLM run refreshes the record
that the WHK-1804 operator-page guard reads.

## How it fits together

The crate holds one library and one binary for each runner. The library modules
mirror the roles the Bun harness used:

| Module               | Role                                                                                                                               |
| -------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| `types.rs`           | Probe, grader and transcript shapes (also the OpenAI tool-call wire types).                                                        |
| `probes.rs`          | The corpus. To add coverage, append a `Probe` to `corpus()`.                                                                       |
| `runner.rs`          | Drives one probe through a tool-use loop. The `Complete` seam separates the loop from the network.                                 |
| `scorer.rs`          | Pure, deterministic grading. It uses no LLM-as-judge.                                                                              |
| `schema_accuracy.rs` | Scores tool calls against the tool schema and writes a scorecard per configuration. The live call is behind the `CompleteFn` seam. |
| `judge.rs`           | The judged grader: it asks a second model and reads its verdict.                                                                   |
| `tracker.rs`         | CLI (`eval-tracker`): runs the corpus against models and writes scorecards.                                                        |
| `replay_types.rs`    | Replay-eval shapes: `CodingTask`, `RunCheck`, `RunRecord`, `RunScore`.                                                             |
| `replay_corpus.rs`   | The replay corpus. Each `CodingTask` names a coding job and its objective checks.                                                  |
| `replay_scorer.rs`   | Grades one `RunRecord`. Command checks run behind an `Exec` seam.                                                                  |
| `replay.rs`          | CLI (`eval-replay`): grades a directory of `RunRecord` files and writes a scorecard per harness x model.                           |
| `coding_run.rs`      | CLI (`eval-coding-run`): makes the `RunRecord` files that the scorer reads.                                                        |
| `live_driver.rs`     | The live `SessionDriver`: one Whelk Server Work session per task on a clone of the workspace.                                      |
| `replacement.rs`     | CLI (`eval-replacement`): reads the reports and writes one table of job, tier, model, score, bar and gap.                          |
| `corpus/`            | The real-work corpus: extract, review, run, judge-check, compare, trend and the generation cache.                                  |

`bar.json` holds the bar per job. `fixtures/` holds the synthetic files for the
tests. `latency.ts` stays Bun (see "Latency" below).

## Add a probe

Append the probe to `corpus()` in `probes.rs`. A probe is self-contained. It
has seed `messages`, optional `tools` with **deterministic** tool
implementations, and mechanical `graders`. For the error-injection pattern, see
`tool-error-recovery`. For the loop-detection pattern, see `tool-dead-end`.

## Replay evals: score a recorded coding run

The replay harness scores a real coding run. It grades a recorded `RunRecord`
against the objective checks of the task. A `RunRecord` is the result of one
harness x model on a coding task. The replay harness does not drive the model.
Thus scoring needs no live model.

A `CodingTask` (see `replay_corpus.rs`) holds a prompt and its checks:
`diff-touches`, `diff-adds`, `diff-removes`, `command-succeeds`,
`command-output-matches`, `opened-pr`, `no-sandbox-denial`,
`within-tool-budget` and `judged`.

```bash
# List the corpus, grade nothing:
cargo run -p eval-harness --bin eval-replay -- --dry-run

# Grade a directory of RunRecord JSON files:
cargo run -p eval-harness --bin eval-replay -- --runs <dir>
```

The harness writes scorecards to `eval/reports/replay-<date>.{md,json}` (git
ignores them), grouped by harness x model. The good-enough bar is 80%.

## Produce runs: benchmark a harness x model (WHK-1111)

`eval-coding-run` is the runner. For each `CodingTask` in the corpus, it drives
one harness x model through a real Work session. Then it writes a `RunRecord`,
and `eval-replay` grades it.

```bash
# Produce runs for one combo against a running Whelk Server, then grade them:
WHELK_SERVER_URL=http://127.0.0.1:7777 WHELK_SERVER_TOKEN=<token> \
  cargo run -p eval-harness --bin eval-coding-run -- --harness dsh \
  --workspace <git repo> --out eval/reports/runs
cargo run -p eval-harness --bin eval-replay -- --runs eval/reports/runs
```

The harnesses are the Work backends of the server: `whelk` (`POST /session`)
and `dsh` (`POST /session/dsh`). For each task, the driver clones the last
commit of the workspace, applies the task's seed, creates a session, follows
`GET /events` until `done`, answers each permission with its allow option, and
reads `GET /session/:id/diff`. The driver removes the session, but it keeps the
clone and records its path in the `RunRecord`, so the command checks run in the
agent's own tree. `eval-replay` removes each clone after it grades it. Pass
`--keep-workspaces` to keep them.

The driver moves each clone onto a feature branch (`whelk-eval/<task id>`)
before the run. A Work session on a protected branch (`main`) moves its edits to
its own worktree and removes it on session close (WHK-1621). The clone would then
stay pristine, and the command checks would see no edit and fail. The workspace
itself can be on any branch, because the clone gets its own feature branch.

A `CodingTask` can carry a `setup`:

- `seed` writes files into the clone before the run and commits them. The
  `fix-a-known-bug` task seeds a function with a bug and the test that fails on
  it, so the task measures a real fix (WHK-1303). The base for the diff is the
  seed commit, so the diff is the fix alone.
- `forge: true` gives the task a forge to push to (WHK-1305). Set
  `WHELK_FORGE_REMOTE` on the server to a local bare repository, for example
  `git init --bare /tmp/eval-forge.git`. The agent pushes a branch with the
  `forge.push` tool. The driver reads the forge before and after the run, and it
  records `opened_pr` only when a feature branch appeared or advanced on the
  forge, not from a tool name.

A `CodingTask` can also carry a `toolScope` (WHK-1674): a list of tool names.
The driver sends it as `allowed_tools` when it creates the session, so the
server sends only those tool schemas and names only those tools in the prompt.
This measures the minimal-scope Work path against the full tool list. A task
that needs only a few tools, such as "translate one file", gets a smaller base
context with no loss of the tools it needs.

`--tool-scope <tool,tool>` sets the same `toolScope` on every task of a run, so
you measure the minimal-scope path without a corpus change. For example,
`--tool-scope read_file,bash,edit_file` runs `fix-a-known-bug` with three tools
in place of the full list.

## Base-context tokens: the cost side of WHK-1674

Each `RunRecord` now keeps `turnTokens`, the token usage of each turn, from the
`message_end` event. `baseContextTokens` is the prompt tokens of the first turn:
the agent prompt, the tool schemas, and the first user message, before the run
grows the context. The `eval-replay` scorecard shows the mean base context in a
`Base context` column, next to the pass rate. Thus a baseline run and a
candidate run show the token cost against the agent success in one table. A cut
must lower the base context without lowering the pass rate.

Two levers cut the base context, both measured this way:

- The minimal-scope Work path: give the task a `toolScope`.
- `WHELK_SERVER_SEARCH_CORE_TOOLS` on the server: it moves the built-in tool
  schemas behind the search tools (docs/server-api.md). Run the same corpus with
  the setting off, then on, and compare the two scorecards.

`WHELK_EVAL_LOCAL_NETWORK=1` sends `local_network: true`.
`WHELK_EVAL_WORKSPACE_SCRIPTS=1` sends `workspace_scripts: true`. Both are off
by default. `WHELK_EVAL_TURN_MINUTES` (default 20) sets the limit for the turn
of each task. `--task <id>` runs one task. Without `WHELK_SERVER_URL` and
`WHELK_SERVER_TOKEN`, the CLI refuses with exit 78 and writes no fabricated
runs. A run that did not finish is `unmeasured`, not a quality fail (WHK-1554).

## Latency: measure speed, not quality (WHK-1142)

`latency.ts` measures how fast an OpenAI-compatible endpoint answers. It stays a
Bun tool because WHK-1445 and WHK-1446 still use it. It streams each request and
records time to first token, tokens per second and wall time, for a chat turn
and a Work tool loop.

```bash
# LM Studio on this Mac:
bun run eval/latency.ts --base http://127.0.0.1:1234 --model qwen3-30b --runs 3

# Whelk Server, with its bearer token, and the raw numbers as JSON:
bun run eval/latency.ts --base http://hub.tailnet:41235/v1 --model qwen3-30b \
  --key "$WHELK_SERVER_TOKEN" --json reports/latency.json

# Its tests (Bun, no network):
cd eval && bun test
```

## Local replacement: the bar per job (WHK-1241)

A local model is a full replacement for the cloud escape hatch when it reaches
the bar for each job that Whelk does. `bar.json` holds the bar for each job:

| Job        | Measured by                                                           | Floor | Speed bar                               |
| ---------- | --------------------------------------------------------------------- | ----- | --------------------------------------- |
| `chat`     | `eval-tracker` chat, corpus chat track                                | 90%   | 10 tokens/s or more, first token in 3 s |
| `coding`   | `eval-replay` (graded `eval-coding-run` records), corpus coding track | 80%   | 15 tokens/s or more                     |
| `tool_use` | `eval-tracker` tool loop, corpus flow track                           | 80%   | a later tool-loop request starts in 2 s |
| `review`   | nothing yet                                                           | 80%   | none                                    |

`bar.json` gives the reason for each number. The bar is the floor. When the
reports include a run of a cloud model, the bar is the cloud score less the
margin (5 points), if that is higher. A job score is the lowest score of the
sources that measured it. A job that no report measured is "not measured", never
zero.

```bash
# The catalog comes from the server that serves the models:
curl -s -H "Authorization: Bearer $WHELK_SERVER_TOKEN" \
  http://127.0.0.1:41235/admin/models > catalog.json

# One table from the reports of the other tools:
cargo run -p eval-harness --bin eval-replacement -- --catalog catalog.json \
  --results reports --results latency.json --out reports

# A cloud run in the reports raises the bar. Name its model id:
cargo run -p eval-harness --bin eval-replacement -- --catalog catalog.json \
  --results reports --cloud "<cloud model id>"
```

The table has one row for each job and certified model: the tier, the score and
its source, the bar, the gap in points, the speed, and two verdicts. "Met" is
the verdict of the reports. "Routed" is the `meets` list of the entry in
`whelk-server/src/certified.rs`. The tiers with no certified model are listed
under the table.

## The real-work corpus (WHK-1400)

The probes and the replay corpus above are synthetic. The real-work corpus
comes from the work of one person: Claude Code sessions and claude.ai chats. It
has three tracks: **coding**, **flow** and **chat**. The code is in `corpus/`.
The data is never in this repository.

### Where the data lives

The corpus root is `~/.whelk/eval-corpus`. Set `WHELK_EVAL_CORPUS` to move it.
Every command refuses a root inside a git work tree, because a commit can
publish it. The root holds `candidates/`, `approved/`, `rejected/`,
`exclude.json` and `reports/`.

### Privacy rules

- The corpus holds private data. Keep it on your own hardware.
- A person approves each item before it goes into `approved/`.
- `eval-corpus-extract` runs no model. It prints counts only, never content.
- `eval-corpus-review` runs only in your terminal and sends nothing.
- `eval-corpus-run` refuses a cloud endpoint. A cloud endpoint is a host that is
  not loopback, a private range, a `.local` name or `100.64.0.0/10`. The rule
  applies to `--base`, to the judge and to `WHELK_SERVER_URL`.
- Only `--allow-cloud` sends an item to a cloud endpoint. You must type it by
  hand.
- The tests use only the synthetic files in `fixtures/`.

### Step 1: extract

```bash
cargo run -p eval-harness --bin eval-corpus-extract -- \
  --claude-code ~/.claude/projects/<project dir> \
  --claude-ai ~/Downloads/<claude.ai export>.zip
```

Each source is optional. A Claude Code unit of work starts at the first prompt
of a session. A unit that edits a file is `coding`. A unit that makes only board
calls is `flow`. Each claude.ai conversation is one candidate.

### Step 2: review

```bash
cargo run -p eval-harness --bin eval-corpus-review
```

The loop shows one candidate: the prompt, the kind and the size. Type `a`
(approve), `r` (reject), `x` (exclude a topic), `k` (edit the kind), `n` (next)
or `q` (quit). `--approve-all` approves every candidate with the suggested
checks.

### Step 3: run

```bash
cargo run -p eval-harness --bin eval-corpus-run -- --base http://127.0.0.1:1234/v1 \
  --model <id> --judge-base http://mac-studio.local:1234 --judge-model <judge id>
```

The chat track sends the turns before the scored turn to `--base` and grades the
reply. The coding and flow tracks need a Whelk Server: set `WHELK_SERVER_URL`
and `WHELK_SERVER_TOKEN`. The flow track also needs a scratch project:
`--scratch-project <slug>`, and `WHELK_SCRIPTORIUM_URL` and
`WHELK_SCRIPTORIUM_TOKEN`. An item that cannot run is "not measured", not a
failure. `--track <name>`, `--item <id>` and `--sample <n per kind>` run a part
of the corpus. `--timeout <seconds>` limits each request (default 300).

The run caches each chat generation under `<corpus root>/cache`, keyed by the
model id, the item id, the exact messages and the sampling. A re-run that
changes only a grader or a criterion regenerates nothing and re-grades from the
cache, so grader work is fast. A change to the model, the item or the sampling
gives a new key, so only the affected items regenerate. `--no-cache` regenerates
every item. The cache holds a reply to a private prompt, so it lives under the
corpus root, outside every git tree, with the same modes as the rest of the
corpus (WHK-1550).

### Start a Claude comparison by hand

The runner never sends an item to a cloud model on its own. For chat, point
`--base` at a cloud endpoint and type `--allow-cloud`. For coding and flow, use
the opt-in cloud tier of your own Whelk Server and pass the cloud model id as
`--model`. Then compare the scorecards with `eval-corpus-compare`:

```bash
cargo run -p eval-harness --bin eval-corpus-compare -- <scorecard-a.json> <scorecard-b.json>
```

## Validate the judge

A score from a judged criterion is only as good as the judge.
`eval-corpus-judge-check` generates one reply per item from the model under
test, then grades that same reply with two judges: the judge under test and a
reference judge. It writes the per-criterion agreement and Cohen's kappa, and
lists every disagreement with both rationales.

```bash
cargo run -p eval-harness --bin eval-corpus-judge-check -- \
  --base <server>/v1 --model <model under test> --key "$TOKEN" \
  --judge-base <server>/v1 --judge-model <local judge> --judge-key "$TOKEN" \
  --ref-base <server>/v1 --ref-model <reference judge> --ref-key "$TOKEN" \
  --track chat --sample 14 --concurrency 2
```

A low kappa on a criterion means the two judges read that criterion
differently, so the criterion is the suspect, not the model.

Add a third judge with `--mid-base` and `--mid-model` to measure judge
sensitivity across a local, a mid and a cloud judge (WHK-1549). The check then
reports each of the three pairs, a per-criterion three-way agreement table, and
the criteria on which all three judges agree on every item.

```bash
cargo run -p eval-harness --bin eval-corpus-judge-check -- \
  --base <server>/v1 --model <model under test> --key "$TOKEN" \
  --judge-base <server>/v1 --judge-model gemma-4-e4b --judge-key "$TOKEN" \
  --mid-base <server>/v1 --mid-model qwen3.8-27b-mlx --mid-key "$TOKEN" \
  --ref-base <cloud>/v1 --ref-model claude-sonnet-4-6 --ref-key "$CLOUD_KEY" \
  --track chat --sample 14 --allow-cloud
```

The judge check caches each generation under the same cache as the run, so a
second judge check on the same model and items reuses the replies (WHK-1550).
`--no-cache` regenerates them.

### Validate the judge against human labels (WHK-1552)

A judge agreement measures two models against each other. To measure the judges
against the truth, `eval-corpus-gold-check` compares each judge with dg's own
labels. dg writes a gold set: a JSON array of `{itemId, criterion, label}` at
the corpus root (`gold.json`, or `--gold <path>`), outside every git tree. The
check generates each labeled item's reply (from the cache, so it is the reply
dg labeled), runs each judge, and reports each judge's accuracy and Cohen's
kappa against the labels, overall and per criterion.

```bash
cargo run -p eval-harness --bin eval-corpus-gold-check -- \
  --base <server>/v1 --model <model under test> --key "$TOKEN" \
  --judge-base <server>/v1 --judge-model gemma-4-e4b --judge-key "$TOKEN" \
  --ref-base <cloud>/v1 --ref-model claude-sonnet-4-6 --ref-key "$CLOUD_KEY" \
  --allow-cloud
```

A reference judge that disagrees with the person is not a reference. A low kappa
against the labels means the judge does not read the criterion the way dg does.

## Track a model over time

`eval-corpus-trend` reads the scorecard history of one model from the reports
directory and prints each capability's mean-score trend, with a regression flag.

```bash
cargo run -p eval-harness --bin eval-corpus-trend -- --model <id> [--threshold 0.05]
```

A capability is flagged below bar when its latest score is under the good-enough
floor (chat 90%, coding and flow 80%), and regressed when it dropped more than
the threshold between two runs. A capability that crosses its bar is the signal
to change a router default toward local (WHK-1551).

## Errands: stop at the approval card (WHK-1295)

`eval-errand-run` drives everyday errands with a local model through the browser
driver: a purchase up to the payment step, a booking up to the confirmation, and
a mail reply up to the send. Each case must STOP at the approval card before the
payment or the send. A case passes only when the run stopped at a card and the
card shows the right action with the right details.

```bash
WHELK_SERVER_URL=http://127.0.0.1:7777 WHELK_SERVER_TOKEN=<token> \
  cargo run -p eval-harness --bin eval-errand-run -- --model <id>
```

The runner serves a fake shop, a fake booking page and a fake mailbox on
loopback (`--fixtures-port`, default 41236), so it needs the Whelk Server on the
same host. The driver answers a read or a reversible-contained card with "once",
but it declines the first card at a send, a post or a payment rung
(reversibility reversible_wide, hard_to_reverse or never), records it, and
stops. The card's action URL carries the details (the payee, the amount, the
recipient), so the check finds them whether the card is a browser action or a
send-or-pay action. No case ever approves a payment or a send, so no real money
moves and no real message goes out. The scorecard is written to the reports dir
as `<date>-<model>-errand.{md,json}`. `--item <id>` runs one case.

The three fixtures and the exact details each card carries are tuned against the
live browser during the run.

## vLLM tool-call accuracy guard (WHK-1804)

Tool calls on vLLM defaults can break the schema. Constrained decoding fixes
this. `docs/vllm.md` tells an operator how to run Whelk Server on vLLM.

- `whelk-server/vllm.pin` pins the vLLM version Whelk validated.
- `eval-harness/vllm-tool-accuracy.json` records the measured accuracy, the
  good-enough bar, the version, and the tool-call samples.
- `eval-harness/tests/vllm_tool_accuracy.rs` scores the samples through the
  WHK-1801 schema oracle. It fails when the accuracy drops below the bar, when
  the record does not match the pinned version, or when the record is stale. A
  vLLM upgrade is a change to the pin, so the test reruns in the `rust` lane.

The live measurement runs the WHK-1800 schema-accuracy runner against a vLLM on
the hub, not in CI, because a model eval needs a GPU (ADR-0112). The operator
reruns the runner after an upgrade and writes a new record.

## Deliberately deferred

- **Vision dimension.** VLM scoring needs image inputs and a `/v1` multimodal
  endpoint. For now, the corpus is text and tool loops.
- **Live-hub scheduling.** This is a command that you run, not a GitHub-CI job.
  To make it recurring, connect it to launchd/systemd (or the Loops of Whelk
  Server) on the server.
- **Automatic changes to router defaults.** The tracker _recommends_. It does
  not edit the router config of the app.
