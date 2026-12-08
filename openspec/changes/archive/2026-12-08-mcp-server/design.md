# Design

## Context

Every operation is defined once in `src/ops` (name, summary, notes, area, input and output JSON Schemas, example, `writes`, handler). The HTTP API (`/api/v1/<op>`), the OpenAPI document and the CLI are all generated from that list. The CLI already knows how to run an operation either in-process on the local data folder or against a remote instance (`cli::run_op`), and it streams a local file up when `stage-media` names a path. Instance-wide settings live in the `settings` key/value table (`App::setting`, `App::set_setting`), the way the time zone does. Logs go to standard error, so standard output is free for protocol messages.

## Goals / Non-Goals

**Goals:**
- One MCP implementation shared by the standard-input command and the HTTP endpoint.
- Nothing to keep in step by hand: tools come from the operation registry.
- No new dependency and no measurable memory cost while idle.

**Non-Goals:**
- MCP resources, prompts, sampling, or server-to-client notifications.
- The event-stream part of Streamable HTTP (`GET /mcp`, SSE answers) and sessions (`Mcp-Session-Id`).
- OAuth for MCP clients. Clients send the API token as a bearer header; a claude.ai connector that needs OAuth is not supported in this change.
- Batched JSON-RPC requests (dropped in protocol version 2025-06-18).

## Decisions

### 1. A transport-free core: `mcp::handle(message, caller) -> Option<response>`
`src/mcp/mod.rs` parses one JSON-RPC message and returns the response, or nothing for a notification. Running a tool is delegated to an `Exec` trait with one method, `call(op, input) -> Result<Value, Error>`. The HTTP endpoint gives it an executor holding the `Arc<App>`. The stdio command gives it an executor holding the CLI `Target`. For a local target it opens `App` once and keeps it, rather than once per call as the CLI does, and it wakes a running instance after writes the way the CLI does. For a remote target it calls `cli::run_op`, so `stage-media` with a path still streams the file.
*Alternative:* the stdio command proxies raw JSON-RPC to the instance's `/mcp`. Rejected: a local file path given to `stage-media` would then be read on the instance's machine, not the agent's.

### 2. Tools are the registry, minus the switch
`tools/list` maps each `Op` to `{name, title, description: summary + notes, inputSchema: op.input, annotations: {readOnlyHint: !writes}}`. `set-mcp-server` is left out, so an agent cannot cut its own connection. No `outputSchema`: MCP requires it to be an object, and several operations return arrays. The result is returned as one text item holding the pretty JSON the CLI prints. When the result is an object it is also returned as `structuredContent`.
Errors from the operation become `{isError: true, content: [{type: text, text: {"errors": [...]}}]}`. That is the CLI's error shape, so the agent can read the code, path and hint. An unknown tool name is a JSON-RPC error `-32602`. An unknown method is `-32601`, and a malformed message is `-32700` or `-32600`.

### 3. Protocol version negotiation
Supported: `2025-06-18` (latest), `2025-03-26` and `2024-11-05`. When the client asks for one of these, the server answers with it; otherwise it answers with `2025-06-18`. On HTTP, an `MCP-Protocol-Version` header naming an unsupported version gets status 400. A missing header is accepted, as the spec allows.

### 4. HTTP endpoint: stateless, JSON only, token only
`POST /mcp` checks the token first (so a caller without one learns nothing, not even whether MCP is on), then the switch, then `Origin` and the protocol version header, reads the body (4 MB cap, like the API), and answers `200 application/json`, or `202` with no body for notifications. `GET` and `DELETE` answer 405, which tells a Streamable HTTP client that this server offers no event stream and no sessions.
Authentication needs an `Authorization: Bearer` token checked by `auth::check_token`. A session cookie is not accepted, so a browser tricked by another site cannot call tools. As extra protection against DNS rebinding, a request whose `Origin` header is present and is not the instance's own is refused with 403. A refused request gets the `{"errors": [...]}` body like the API, not JSON-RPC, because it never reached the protocol layer.
*Alternative:* accepting session cookies with the API's same-origin check. Rejected because nothing in the browser needs MCP.

### 5. The switch: `settings.mcp_enabled`, absent means on
`App::mcp_enabled()` reads the key and treats a missing row, or any value but `"false"`, as on, so existing instances get MCP without a migration. The `set-mcp-server {enabled: bool}` operation writes it and returns `status`. `Status` gains `mcp_enabled` and `mcp_url` (`<public_url>/mcp`).
`sendcast mcp` checks the switch once at start. With a local target it reads the setting. With a remote target it calls `status`; when the field is absent (an older instance), it treats the server as on. When the switch is off, the command prints the `mcp_disabled` error JSON on standard error and exits with status 5 (conflict), so the client shows that the server failed to start, with the reason in its log.
*Alternative:* an environment variable. Rejected because the request was for a setting the owner can change on the settings screen, without a restart.

### 6. Standard input and output framing
The command reads one JSON message per line and writes one compact JSON message per line, flushing after each. A request is handled before the next line is read, so answers keep their order; operations are short except publishing, and MCP clients wait on each call anyway. It ends when standard input closes. Arguments other than none are refused; a token flag gets the CLI's `token_in_argument` error.

### 7. Settings screen
A new "MCP server" section shows a badge (on/off) and a button that calls `set-mcp-server` through `static/app.js`, the same way the time zone form calls `set-time-zone`. It also shows two configs in `<pre>` blocks:
1. stdio: `{"mcpServers": {"sendcast": {"command": "sendcast", "args": ["mcp"], "env": {"SENDCAST_URL": "<public_url>"}}}}`, with the note to keep the token in `~/.config/sendcast/token`.
2. HTTP: `claude mcp add --transport http sendcast <public_url>/mcp --header "Authorization: Bearer <token>"`.

## Risks / Trade-offs

- [Agents get full control through one token] → This is the same reach the API token already gives, and it is documented in `docs/security.md` and `docs/mcp.md`. The switch lets an owner who does not use MCP turn it off.
- [The switch is not a security boundary: the API stays open to the same token] → `docs/mcp.md` says so plainly.
- [Some clients insist on OAuth discovery after a 401] → A token sent from the start never triggers a 401. The guide shows the header-based config for each client.
- [Large tool list (about 37 tools) costs context in the client] → Descriptions are the existing one-line summaries. Deferring tools is left to clients.
- [Protocol drift as MCP revises] → Version negotiation falls back to the newest version we know, and tests pin each supported version.

## Migration Plan

None. No schema change; a missing `mcp_enabled` row means on. Rolling back removes the command and the route; a leftover settings row is ignored.
