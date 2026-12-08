# OpenCode `/event` fixtures

These fixtures come from a live local `opencode serve` on 2026-07-20, **server
version 1.14.29**. The server drove LM Studio (`qwen3-coder-next-mlx`) on Apple
silicon. The opencode server API changes quickly and gives no stability
guarantees (ARCHITECTURE survey, roadmap 2026-07-20). Thus each fixture has the
version of its capture. When you increase the supported server versions,
capture the fixtures again. Do not edit them by hand. Keep the old fixtures
until Whelk stops support for that version.

| Fixture                            | Turn                                                                                                       |
| ---------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| `opencode_text_turn.sse`           | Text-only reply, no tools                                                                                  |
| `opencode_tool_turn.sse`           | Full tool loop (list dir → count → answer), incl. `session.diff`, `step-start/finish`                      |
| `opencode_diff_turn.sse`           | File-edit tool loop: `file.edited` + repeated `session.diff` + `patch`. It tests the workspace diff viewer |
| `opencode_permission_ask.sse`      | `permission.asked` (bash, with `always` patterns) parks the turn                                           |
| `opencode_permission_resume.sse`   | Grant (`once`) → tool `running`→`completed` → streamed answer → idle                                       |
| `opencode_error_unknown_model.sse` | `session.error` UnknownError (model not in opencode's registry)                                            |
| `opencode_error_api.sse`           | `session.error` APIError (provider 400, `isRetryable: false`)                                              |

To capture the fixtures again:

1. Run `opencode serve --port <p>` in a scratch project.
2. Send `curl -N /event` to a file.
3. Drive turns with `POST /session` + `POST /session/:id/message` (a model
   override for each message).
4. Answer permissions with `POST /session/:id/permissions/:permID`.
