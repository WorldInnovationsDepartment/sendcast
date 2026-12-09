# Design

## Context

See proposal.md for why. Today media enters through `stage-media` (a path read on the instance, or a web address it downloads) and through `POST /api/v1/media/upload`, which streams a raw body into `Media::ingest` and needs an API token or a session. The CLI in remote mode uses that upload for local paths, and so does `sendcast mcp` over standard input and output. The HTTP MCP endpoint (`POST /mcp`) reads at most 4 MB per request and has no way to carry a file. Short-lived secrets already follow one pattern: random URL-safe tokens from `auth::random_token`, stored as SHA-256 hashes (`auth::sha256_hex`), with expired rows purged on the next write (`pending_logins`).

The agent that uses MCP over HTTP (Claude Code, Codex, Cursor) can usually run shell commands on its own machine, so `curl` is there. It does not have the API token: the token lives in the client's MCP config.

## Goals / Non-Goals

**Goals:**
- A file of any size the instance accepts (500 MB video included) goes from the agent's machine to the instance in one command, streamed.
- No API token on the agent's machine, and no token in the command the agent runs or in its transcript.
- A leaked link is worth little: one upload, 15 minutes.

**Non-Goals:**
- Base64 file contents inside a tool call (see Decision 1).
- Resumable or chunked uploads.
- A browser page for the link. It is meant for a command, not a person.
- Changing where `stage-media` reads paths, or the instance's sandbox.

## Decisions

### 1. A one-time upload link, not file contents in the tool call
`create-upload-link` returns `{url, expires_at, command}`. The agent runs `command` with its file, `curl` streams the file to `url`, and the answer is the media record, whose `id` goes into the post.
*Alternative:* an `upload-media` tool taking `{name, base64}`. Rejected: the model has to write every byte out as text (a 1 MB image is about 1.4 million characters), and `/mcp` caps a request at 4 MB, so it fails for video.
*Alternative:* the agent runs the CLI in remote mode. It works today, but it needs a token file on the agent's machine, which is what this change avoids.

### 2. Links are stored, single-use rows, not signed URLs
New table `upload_links (token_hash TEXT PRIMARY KEY, alt TEXT, created_at INTEGER, expires_at INTEGER)` in migration `0003_upload_links.sql`. Making a link stores `sha256(token)`, the optional `alt` and `now + 900`, after deleting expired rows. Using a link runs `DELETE ... WHERE token_hash = ? AND expires_at >= now` in one write transaction and proceeds only when one row was removed. So two uploads racing for the same link cannot both get in, and the link is spent before the body is read. A failed upload does not give it back: the agent makes a new one.
*Alternative:* HMAC-signed URLs like `links.rs`. Rejected: they cannot be made single-use without storing something anyway, and a link that can be replayed for 15 minutes lets anyone who sees it fill the storage.

### 3. Route and file name
`PUT` and `POST` on `/api/v1/media/upload/link/{token}` and `/api/v1/media/upload/link/{token}/{name}`. `url` ends with `/`, so `curl -T ./cover.jpg <url>` puts to `<url>cover.jpg` and the media gets the file's name with no extra flag. `?name=` overrides it, for clients other than `curl`. The returned `command` is `curl -sS --fail-with-body -T '<file>' '<url>'`, with `<file>` as the placeholder the agent replaces. `-T` uses `PUT` and streams the file, unlike `--data-binary @file`, which reads it into memory first. The link route has its own path segment (`link/`), so it cannot collide with the token-authenticated `POST /api/v1/media/upload`. The `{token}` handler never looks at `Authorization` or cookies.

### 4. Where the code lives
`src/core/upload_links.rs`: `create(app, alt) -> UploadLink` and `take(app, token) -> Result<Option<Option<String>>>` (the row's alt). `src/api/mod.rs`: the handler, which calls `take`, refuses with 404 `No such upload link` when nothing matched, then shares the body-to-`ingest` code with the existing `upload` handler. The operation goes into the `media` area of `src/ops/defs.rs`. The URL is built from `config.public_url`. No https requirement: the agent, not a platform, fetches it, and over Tailscale the address is already https.

### 5. Pointing agents at it
`stage-media`'s `file_unreadable` error gains a hint: "The path is read on the machine running Sendcast. For a file on your own computer, call create-upload-link and run the command it returns." The MCP instructions say the same in one sentence. `stage-media`'s path description says "on the machine running the instance; for a file on your computer use create-upload-link".

## Risks / Trade-offs

- [The link sits in the agent's transcript and shell history] → It works once and for 15 minutes, and it can only add a file, never read one. Unused uploads are deleted after 7 days by the existing cleanup.
- [Upload size] → `ingest` already enforces the storage limit and file types. Uploads stay streamed in bounded chunks.
- [The public address is not reachable from the agent's machine (for example `http://127.0.0.1:8484` on another computer)] → The link is still made; the command fails to connect and the agent sees curl's error. `docs/mcp.md` says the public address must be reachable from the agent's machine.
- [A client without a shell] → It can still use `stage-media` with a web address. Out of scope here.

## Migration Plan

Migration `0003` adds one table; nothing existing changes. Rolling back to an older binary works: its `migrate` skips every migration at or below the stored version and does not refuse a newer one, so the extra table is simply unused.
