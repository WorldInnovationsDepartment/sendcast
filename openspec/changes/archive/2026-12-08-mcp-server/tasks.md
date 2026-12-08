# Tasks

## 1. The switch

- [x] 1.1 Add `App::mcp_enabled()` (missing row or anything but `"false"` means on) and `set_mcp_enabled`; verify a unit test covers default on, off and on again
- [x] 1.2 Add the `set-mcp-server` operation (`{enabled: bool}`, area `instance`, returns `status`) and `mcp_enabled` and `mcp_url` in `Status`; verify `cargo test ops::` passes and `sendcast help set-mcp-server` prints its input
- [x] 1.3 Add `set-mcp-server` to the Instance table in `docs/cli.md`; verify the table lists every operation (existing docs check, or by reading `sendcast tools`)

## 2. Protocol core

- [x] 2.1 Create `src/mcp/mod.rs` with `handle(message, &dyn Exec)`: initialize (version negotiation), ping, tools/list, tools/call, JSON-RPC errors; verify unit tests for each method, each supported version, an unknown method and an unknown tool
- [x] 2.2 Map operations to tools (name, description, inputSchema, readOnlyHint; `set-mcp-server` left out) and results to text plus `structuredContent`, failures to `isError` with the `{"errors": [...]}` JSON; verify tests that the tool list matches the registry minus the switch, and that a failed `validate-post` returns `unknown_account` with its hint

## 3. HTTP endpoint

- [x] 3.1 Route `POST /mcp` (and 405 for `GET`/`DELETE`) in `src/server.rs`: switch check, bearer token only, Origin check, `MCP-Protocol-Version` check, 202 for notifications; verify tests for a call with a token, no token (401), a session cookie only (401), a foreign Origin (403), a notification (202), and switched off (`mcp_disabled`)

## 4. Standard input and output command

- [x] 4.1 Add `sendcast mcp` in `src/cli/mod.rs`: refuse arguments and token flags, resolve the target, check the switch (local setting, or `status` for a remote instance, absent means on), then read and answer line by line; verify a test that drives the loop with in-memory input against a local app and against a served remote instance (staging a local file and scheduling with it)
- [x] 4.2 List `mcp` in `sendcast tools` and the usage text; verify `tools_lists_every_operation_with_a_purpose` still passes and `sendcast tools` shows `mcp`
- [x] 4.3 Run the built binary with a scripted initialize, tools/list and tools/call on standard input; verify that standard output holds only JSON-RPC lines

## 5. Settings screen

- [x] 5.1 Add the MCP section to `templates/settings.html` and `SettingsPage` (state badge, switch button, stdio and HTTP configs using the public address) and wire the button in `static/app.js` to `set-mcp-server`; verify a web test that the page shows the switch, `"args": ["mcp"]` and `<public address>/mcp`, and that toggling through the API changes the badge

## 6. Documentation

- [x] 6.1 Write `docs/mcp.md`: what it is, configs for Claude Desktop, Claude Code and Cursor (stdio and HTTP), the switch, and that it is not a security boundary; verify each command and config in it matches the code (names, paths, flags)
- [x] 6.2 Add "Works in Claude and Cursor" with the one config snippet to the README's "For agents" section and link `docs/mcp.md` from the documentation table; mention MCP in `docs/security.md` next to API tokens; verify the security-limits web test still passes

## 7. Integration checks

- [x] 7.1 Run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test`; verify all pass
- [x] 7.2 Connect a real client (`claude mcp add` with the stdio command against a local instance), list tools and run `status`; verify the answer matches `sendcast status`

## Workflow follow-up

- Pull request: this is both a UI and a logic change, so per `AGENTS.md` it needs a GIF of the settings section (`docs/demo/mcp-server.gif`) and a Mermaid diagram of the MCP flow.
- Archive the change and sync the `mcp-server` spec after review.
