# Proposal

## Why

Coolify, Plausible, Umami, Ghostfolio, Typefully, Buffer and Postiz all advertise an MCP server, and people now pick tools by whether they plug into Claude or Cursor. Sendcast already has every operation defined once, with typed inputs, descriptions and examples, so it can offer the same tools over MCP without new business logic. Then the landing page can say "works in Claude and Cursor" and show one config snippet.

## What Changes

- New command `sendcast mcp`: an MCP server over standard input and output. It works on the local data folder, or on a running instance when `SENDCAST_URL` and an API token are set, exactly as the CLI does. The client config is `{"command": "sendcast", "args": ["mcp"]}`.
- New endpoint `POST /mcp` on the instance: the same MCP server over Streamable HTTP, answering with plain JSON (no event stream). It needs an API token (`Authorization: Bearer`) and refuses requests from other sites.
- Tools: every operation becomes a tool with the same name, description, input schema and example. Read-only operations are marked read-only. A failed call returns the same structured errors (`code`, `path`, `message`, `hint`) as the API and CLI.
- A setting turns the MCP server on or off. It is **on by default**. It can be changed on the settings screen, with the new operation `set-mcp-server`, or from the CLI. `status` shows whether it is on. When it is off, `/mcp` and `sendcast mcp` refuse with an error that says how to turn it back on.
- The settings screen gets an "MCP server" section with the switch and ready-to-copy configs for Claude Desktop, Claude Code and Cursor.
- New guide `docs/mcp.md`; the README, the CLI reference and the configuration docs mention MCP.

## Capabilities

### New Capabilities
- `mcp-server`: Sendcast's operations offered as MCP tools over standard input and output and over HTTP, with the on/off setting and the settings screen section.

### Modified Capabilities

## Impact

- New module `src/mcp/` (protocol handling shared by both transports); `src/cli/mod.rs` (`mcp` command, the tool list); `src/server.rs` (route `/mcp`); `src/ops/defs.rs` (`set-mcp-server`, `mcp_enabled` in `status`).
- `templates/settings.html`, `src/web/mod.rs`, `static/app.js`: the MCP section and its switch.
- Uses the existing `settings` table; no migration. No new dependency: JSON-RPC is handled with `serde_json`.
- Docs: new `docs/mcp.md`; `README.md`, `docs/cli.md`.
- The switch is a convenience, not a security boundary: an API token still opens the HTTP API when MCP is off.
