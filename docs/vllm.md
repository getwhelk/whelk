# Whelk on vLLM

This page tells an operator how to run Whelk Server in front of vLLM. It makes
tool calls match the schema. A model on vLLM defaults can still send a tool call
that breaks the schema. Constrained decoding fixes this.

Ubicloud measured the same model two ways. On vLLM defaults it matched the
schema on 92% of tool calls. With constrained decoding it matched on 100%. The
steps on this page turn that result into setup you can follow.

## The shape

vLLM serves the model. Whelk Server sits in front of it. The client reaches
Whelk Server, and Whelk Server reaches vLLM over loopback.

```
   phone / laptop                    the box
   ─────────────                     ───────
   Whelk client  ──── tailnet ────▶  whelk-server       :41235
                                        │
                                        └── loopback ──▶ vLLM   :8000
```

vLLM speaks the OpenAI-compatible API. Whelk Server reaches it as an upstream.
Read `docs/server-colocation.md` first, because vLLM binds every interface
unless you set `--host 127.0.0.1`.

## The pinned vLLM version

Whelk validated tool-call accuracy on vLLM 0.8.5. The file
`whelk-server/vllm.pin` holds this version. Run that version for the result on
this page. A later version can change the tool-call behavior, so the guard below
checks each change.

## Point Whelk Server at vLLM

Run vLLM on loopback. Then set the upstream on Whelk Server.

```bash
# Run vLLM with constrained decoding and tool calls on.
vllm serve <model> \
  --host 127.0.0.1 --port 8000 \
  --guided-decoding-backend xgrammar \
  --enable-auto-tool-choice \
  --tool-call-parser hermes \
  --tool-strict-level schema
```

```bash
# Point Whelk Server at the vLLM upstream.
WHELK_UPSTREAMS=vllm
WHELK_UPSTREAM_VLLM_URL=http://127.0.0.1:8000/v1
```

Restart Whelk Server to apply the settings. Whelk Server serves the model at
`http://127.0.0.1:41235/v1`. The client reaches that address over the tailnet.

## The flags that make tool calls match the schema

- `--guided-decoding-backend xgrammar` turns on constrained decoding. This is the
  flag that forces each token to the grammar of the schema.
- `--tool-strict-level schema` holds each tool call to the tool's JSON schema. A
  call with a missing property, a wrong type, or a value outside an enum cannot
  leave the model.
- `--enable-auto-tool-choice` and `--tool-call-parser` let vLLM read the model's
  tool call and return it in the OpenAI shape.

## The speculative decoding warning

Do not run speculative decoding with constrained decoding. Speculative decoding
drafts tokens with a small model and checks them with the large model. The
grammar check and the draft check do not agree, so vLLM drops the grammar. The
tool call then breaks the schema again, and the 92% result returns. Turn off
`--speculative-config` when you run with a grammar.

## Tool-call support caveats

- The tool-call parser is specific to the model family. Hermes, Mistral and
  Llama each need their own `--tool-call-parser` value. Read the vLLM docs for
  the value that matches your model.
- Constrained decoding adds a small latency to the first token of a tool call.
  The schema match is worth the cost.
- Whelk Server validates each tool call against its schema and retries the model
  on a failure. This covers an engine with no constrained decoding.
  Constrained decoding on vLLM avoids the retry, so the turn is faster.

## The guard on each vLLM upgrade

A change to `whelk-server/vllm.pin` is a vLLM upgrade. The guard reruns the
schema-accuracy runner and fails when a version drops tool-call accuracy below
the good-enough bar.

- `eval-harness/vllm-tool-accuracy.json` records the measured accuracy, the bar,
  and the version it was measured on.
- The test `eval-harness/tests/vllm_tool_accuracy.rs` fails when the record is
  below the bar, when the record does not match the pinned version, or when the
  recorded samples do not score as the record claims.
- The runner measures accuracy against a live vLLM on the hub, not in CI, because
  a model eval needs a GPU. The operator reruns the runner after an
  upgrade and writes the new record.
