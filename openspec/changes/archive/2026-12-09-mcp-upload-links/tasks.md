# Tasks

## 1. Upload links

- [x] 1.1 Add migration `0003_upload_links.sql` (table `upload_links`: `token_hash` primary key, `alt`, `created_at`, `expires_at`, index on `expires_at`) and register it in `src/store/mod.rs`; verify `cargo test store::` passes
- [x] 1.2 Add `src/core/upload_links.rs` with `create(app, alt)` (purge expired, store the token's SHA-256, 15-minute expiry, return `{url, expires_at, command}` built from the public address) and `take(app, token)` (one-transaction delete of a live row, returning its alt); verify unit tests: a link is taken once, an expired link is refused, an unknown link is refused, and the URL ends with `/`

## 2. Operation and endpoint

- [x] 2.1 Add the `create-upload-link` operation (area `media`, input `{alt?}`, writes) in `src/ops/defs.rs`; verify `cargo test ops::` passes and the API refuses it without a token (401)
- [x] 2.2 Route `PUT`/`POST /api/v1/media/upload/link/{token}` and `.../{token}/{name}` in `src/api/mod.rs`, sharing the body-to-ingest code with the existing upload, with no token check; add the OpenAPI entry in `src/ops/mod.rs`; verify API tests: upload without a token stores the file with the link's alt and the path's name, a second use gets 404 and stores nothing, an expired link gets 404, `?name=` overrides the name, and a rejected file still spends the link
- [x] 2.3 Check the returned command with a real `curl -T` against a test server; verify the media record comes back and the stored name is the file's name

## 3. Pointing agents at it

- [x] 3.1 Add the `create-upload-link` hint to `stage-media`'s `file_unreadable` error and path description, and one sentence to the MCP instructions in `src/mcp/mod.rs`; verify an MCP test that `stage-media` with a missing path fails with that hint and that `initialize` instructions name `create-upload-link`
- [x] 3.2 Add an MCP-over-HTTP test: `create-upload-link` through `/mcp`, upload to the returned URL, schedule a post with the media id; verify it passes
- [x] 3.3 Document it in `docs/mcp.md` (sending local files over HTTP, reachability of the public address) and add the operation to the media table in `docs/cli.md`; verify the docs name the same operation, route and command as the code

## 4. Integration

- [x] 4.1 Run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test`; verify all pass
