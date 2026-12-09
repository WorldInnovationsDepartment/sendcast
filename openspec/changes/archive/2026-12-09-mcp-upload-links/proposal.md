# Proposal

## Why

An agent connected to Sendcast over HTTP MCP (`<public address>/mcp`) cannot publish a file that sits on its own computer. A tool call carries only text, so `stage-media` gets a path string and reads it on the instance's machine, where the file does not exist. Today the only way around it is to copy the file to the instance over ssh into the data folder, the one place its sandbox can read. Images, video and PDFs should go from the agent's machine to the instance without ssh and without putting an API token on that machine.

## What Changes

- New operation `create-upload-link` (so also an MCP tool, an API call and a CLI command). It returns a one-time upload address that works for a short time, plus a ready `curl` command that sends a local file to it. The optional input `alt` is applied to the stored image.
- New endpoint `PUT`/`POST /api/v1/media/upload/{token}`. It takes the raw file as the body (`?name=` gives the file name), streams it into media like the existing upload, and returns the stored media record. The link signs the request in, so no API token is sent. A link works once, and stops working after 15 minutes.
- When `stage-media` cannot read a `path`, its error says that the path is read on the instance's machine and names `create-upload-link` for files on the caller's computer.
- The MCP server's instructions mention `create-upload-link` for local files.
- Rejected: sending file contents as base64 inside a tool call. The agent would have to write every byte of the file out as text, and the MCP endpoint caps a request at 4 MB, so it fails for video and is slow and costly for images.

## Capabilities

### New Capabilities
<!-- none -->

### Modified Capabilities
- `media`: media can also enter through a one-time upload link, made by an operation, that needs no API token.
- `mcp-server`: an MCP client on another machine can send a local file through an upload link; the instructions and the `stage-media` error point at it.

## Impact

- Code: `src/ops/defs.rs` (new operation, `stage-media` hint), `src/api/mod.rs` (link upload route, OpenAPI entry in `src/ops/mod.rs`), a new table and migration `0003_upload_links.sql` in `src/store`, `src/mcp/mod.rs` (instructions).
- API: one new operation and one new route; nothing existing changes.
- Docs: `docs/mcp.md`, `docs/cli.md` operation table.
- No new dependency.
