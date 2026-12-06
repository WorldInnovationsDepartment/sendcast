# Design

## Context

See `proposal.md` for the motivation. The repository is empty, so this design sets the first architecture.

What shapes it:

- **Memory comes first.** The reference machine is a Raspberry Pi 4 with 4 GB that already runs other software. The budget is in `specs/resource-footprint/spec.md`.
- **One person per instance.** There are no users, roles or tenants. Each person brings their own LinkedIn and X developer apps and a GitHub token.
- **Agent and person are equal.** Everything the web screens do goes through the same operations the API and CLI expose. The first agent user is the author's Hermes agent, running on the same machine and calling the CLI.
- **Two projects were studied, not copied.** Both are AGPL-3.0, and Sendcast is AGPL-3.0 too, but the decision is to write every line from the platforms' own documentation.
  - Postiz (read at v2.26.1): three Node processes behind nginx, Temporal for timers and retries, one worker per provider, Redis for short-lived login state. Its post model (shared content, per-channel override, "customers" and "sets" for grouping) is the one Sendcast follows.
  - siar (read at its 2026-11-23 state): one Rust binary, SQLite in WAL mode, an in-process scheduler with atomic claims, encrypted tokens, a platform description file, MCP plus CLI. Its runtime shape is the one Sendcast follows.
- **Platform details below are from memory of the public documentation and have not been re-checked.** Each connector's first task is to confirm them against the current official documentation and record the result.

## Goals / Non-Goals

**Goals:**

- One static binary: web screens, database engine, scheduler and connectors inside.
- A connector is one module. Nothing outside it changes when one is added.
- One definition per operation and per connector, from which the API description, CLI commands and help, validation and composer fields are generated.
- No whole file in memory, ever.
- A crash or restart never publishes anything twice.

**Non-Goals:**

- Loading connectors at run time (plugins). Connectors are compiled in.
- An MCP server. Agents use the CLI in this version.
- Multiple users, teams, approvals.
- Waiting for or checking a site's build after a git-site commit.
- Image or video conversion. Sendcast checks media and sends it as it is.
- Any dependency between targets of one post.
- Serving `https` itself.

## Decisions

### 1. One Rust crate, one process

```
+------------------------- sendcast (one process) --------------------------+
|                                                                           |
|  web screens (HTML rendered on the server, small scripts, all embedded)   |
|       |                                                                   |
|  HTTP API ------+                                                         |
|  CLI -----------+--> operations --> core (posts, targets, groups,         |
|                          ^                 accounts, validation)          |
|                          |                      |                         |
|                          |                 scheduler (one timer)          |
|                   connector registry            |                         |
|                   linkedin | x | git_site <-----+                         |
|                          |                                                |
|            vault (encrypted secrets)   media store (files on disk)        |
+---------------------------------------------------------------------------+
                 |                                |
            sendcast.db (SQLite, WAL)        media/ folder
```

- A single crate with modules (`core`, `store`, `scheduler`, `connectors`, `ops`, `api`, `web`, `cli`, `vault`, `media`). A workspace adds ceremony with no benefit at this size; the module boundaries are enforced by visibility.
- Async runtime: Tokio with two worker threads. HTTP server: axum. HTTP client: reqwest with rustls and streaming bodies.
- Alternative considered: a blocking design with a thread per job (as siar appears to use). It is simpler, but streaming uploads from the browser and long platform polls fit an async runtime better, and the measured cost is what the budget test is for.

### 2. SQLite, bundled, one writer

- `rusqlite` with the bundled SQLite, WAL mode, a capped page cache, one writer connection behind a queue and a small pool of readers.
- Migrations are numbered SQL files embedded in the binary and applied at start.
- Tables: `accounts`, `platform_apps`, `groups`, `group_accounts`, `posts`, `targets`, `target_attempts`, `media`, `post_media`, `api_tokens`, `sessions`, `oauth_states`, `settings`.
- A target row holds its state, its override content, its options (JSON, validated against the connector's schema), its progress (JSON, owned by the connector) and its result.
- Alternative considered: `sqlx`. It brings compile-time query checks but a larger dependency tree and a pool designed for server databases.

### 3. The connector contract

A connector is a Rust type that implements one trait and registers itself in a static list.

| Part | What it provides |
|---|---|
| Descriptor | Identifier, name, login type, login fields, text limits, media rules, thread support, the time limit for processing, and an options type |
| Options type | A Rust struct with `serde` and `schemars` derives. Its JSON Schema drives the composer fields, API validation and CLI flags |
| `connect` | Starts a browser login (returns the address to open) or checks entered credentials |
| `complete_login` | Exchanges the code and returns the accounts the login covers |
| `refresh` | Renews access when the platform supports it |
| `check` | Calls the platform to confirm the credentials work |
| `validate` | Checks beyond the declaration (counted length on X, slug conflict on a site) |
| `publish` | Runs the publishing steps, reporting progress, and returns the result |

- `publish` receives a context that gives it: an HTTP client, a reader for each media file that yields bounded chunks, and a `save_progress` call. Progress is saved after every step that changes the platform's state (an upload registered, a thread part published), so a retry continues and never repeats.
- Errors are one enum with four classes: `Temporary`, `Invalid`, `Credentials`, `Unknown`. The scheduler decides what to do from the class alone.
- Each `publish` call runs as its own task with a panic boundary, so a bug in one connector fails one target.
- This is the "FastAPI and Pydantic" idea applied here: typed definitions are written once, and schemas, documentation and forms come out of them.
- Alternative considered: a JSON description file per platform (as siar has). A Rust type gives the same schema and is checked by the compiler.

### 4. One operation registry for the API and the CLI

- Each operation is defined once: a name, a description, an input struct, an output struct, an example and a handler.
- From that list the program builds: the HTTP routes under `/api/v1`, an OpenAPI document, and the CLI subcommands with their help.
- The web screens call the same handlers. A test compares the screen actions with the operation list.
- Errors use one shape everywhere: `code`, `path`, `message`, `hint`. Validation collects every problem before answering.
- CLI: every operation is a command (`sendcast schedule-post ...`) that prints JSON. `sendcast tools` lists the commands and `sendcast help <command>` prints one command's inputs and an example. With `SENDCAST_URL` and `SENDCAST_API_TOKEN` set, the CLI calls that instance's API; without them it works on the local data directory and starts no scheduler. Long text is read with `@file`, and media is staged from a path.
- The repository ships an agent skill file (`skills/sendcast/SKILL.md`) that teaches an agent the workflow: list accounts and groups, stage media, validate, then schedule.
- MCP is left out of this version. The registry already holds what an MCP tool list needs (name, description, input schema, handler), so adding it later is one new adapter and no change to operations.

### 5. Scheduler: one timer and atomic claims

- One task sleeps until the earliest of: the next due target, the next token refresh, the next processing poll, the next cleanup. A change to any of these wakes it. There is no fixed polling interval.
- A target is claimed with a single conditional update (`state = 'scheduled'` and due and not claimed). Only the process whose update changed a row publishes it. This also covers two processes on one data directory.
- Retry rule: `Temporary` errors wait 30 seconds, then double, up to 5 attempts. `Invalid` fails at once. `Credentials` triggers one refresh and one repeat, then `needs_attention`.
- At start, targets left in `publishing` are handed to their connector's progress: if the progress proves nothing was sent, they go back to `scheduled`; otherwise they become `needs_attention`.
- Overdue targets are published when they are within the grace period (12 hours by default) and marked "missed" otherwise.
- At most two targets publish at once, to bound memory.

### 6. Media: stream in, stream out

- Uploads from the browser are written to a temporary file chunk by chunk, hashed on the way, then moved into `media/` under their hash.
- Type detection reads the first bytes. Image dimensions and video duration come from small pure-Rust header parsers. There is no ffmpeg and no image decoding of whole files.
- Connectors read media through a chunk reader with a fixed buffer (1 to 4 MB, set by the connector).
- The composer shows images at reduced size using the browser; the server does not make thumbnails.
- Cleanup runs once a day from the scheduler's timer.
- Trade-off: without conversion, a video the platform refuses is reported as an error and the person converts it themselves.

### 7. Web screens without Node

- Pages are rendered on the server from templates compiled into the binary (`askama`).
- Interactivity uses a small amount of hand-written JavaScript plus `htmx`, both stored in the repository and embedded. There is no build step for the front end.
- The composer asks the validation operation as the person types (debounced) and renders the per-target counters and errors from the answer, so the browser holds no copy of the rules.
- Alternative considered: a single-page app (React or Svelte). It gives a richer editor but needs Node to build, and the composer's needs here are forms, counters and previews.

### 8. Secrets

- A 32-byte key is generated at first start and stored as a file in the data directory with owner-only permissions. It can be supplied through an environment variable instead.
- Tokens, app secrets and entered credentials are encrypted with an authenticated cipher (XChaCha20-Poly1305) before they are stored, each with its own nonce.
- The owner's password is hashed with Argon2id, with parameters sized so that one hash fits the memory budget. API tokens are random and stored as SHA-256 hashes.
- Logs pass through a filter that drops authorization headers and known secret fields.

### 9. Access: local by default, private network recommended

- Default listening address: `127.0.0.1:8484`.
- `SENDCAST_PUBLIC_URL` is the one public address. It drives redirect addresses and cookie settings.
- Recommended setup for a personal instance: run on an always-on machine and publish it to the owner's own devices with Tailscale Serve, which provides `https` on a private address. Platform logins work because the redirect happens in the owner's browser, and none of the three first connectors needs a platform to reach the instance.
- Other documented setups: on the same laptop (`http://127.0.0.1:8484`), and behind the person's own reverse proxy with `https`.
- Sessions use a cookie that scripts cannot read, restricted to same-site requests. State-changing requests also check the request's origin.
- Failed sign-ins are delayed with a growing wait, kept in memory.

### 10. LinkedIn connector (personal profile)

- Login: OAuth 2.0 authorization code with the "Sign In with LinkedIn using OpenID Connect" and "Share on LinkedIn" products; scopes `openid`, `profile`, `w_member_social`.
- Publishing: the versioned Posts API. Images and video are registered, uploaded to the addresses LinkedIn returns, then referenced from the post. Video is uploaded in the parts LinkedIn dictates and finalised with the part identifiers, then polled until it is available.
- Refresh tokens are issued only to some apps. The connector uses one when present and otherwise relies on the `reconnect_soon` warning; access lasts about 60 days.
- Company Pages need a separately approved LinkedIn product and are left out.

### 11. X connector

- Login: OAuth 2.0 with PKCE; scopes `tweet.read`, `tweet.write`, `users.read`, `media.write`, `offline.access`. Refresh tokens are replaced on every use and saved in the same database transaction as the new access token.
- Publishing: the v2 post endpoint; a thread is a chain of replies. Media goes through the v2 chunked upload (start, append pieces, finish, poll status).
- Length is counted with X's weighted rules (links count as 23). The rules live in the connector with test vectors.
- Progress records the identifier of every published part. A retry continues from the first unpublished part.
- Each person's X app needs an access level that allows posting. X changes its access levels and prices; the setup guide links to X's current page instead of quoting them.

### 12. git-site connector (GitHub)

- Login: a fine-grained personal access token limited to one repository with read and write access to its contents. The setup guide tells the person to create exactly that.
- Publishing uses the Git Data API so that everything lands in one commit: create a blob per file, create a tree on top of the branch head, create the commit, move the branch. If the branch moved in the meantime, the tree and commit are rebuilt on the new head and the move is tried again; the branch is never forced.
- Blobs are sent as base64 inside JSON. The request body is produced by a streaming encoder that reads the file in chunks, so a video does not sit in memory.
- Layout settings per site, with the author's site as the documented example:

| Setting | Example |
|---|---|
| Article path | `content/blog/{slug}.md` |
| Image path | `static/images/{slug}-{name}` |
| Video path | `static/video/{slug}-{name}` |
| Public media prefix | `/static/` |
| Header template | YAML with `title`, `date`, `tags`, `description`, `template`, `cover_image`, `cover_alt` |
| Commit message | `Publish "{title}"` |
| Article address | `https://danylovorvul.com/blog/{slug}/` |

- Header values are written through a YAML encoder, not by string substitution, so quotes and colons stay valid.
- "Insert into text" produces a markdown image for images and an HTML `<video>` element for video, pointing at the public address the file will have.
- Size limit per file: 25 MB by default, adjustable per site up to GitHub's 100 MB limit for a single file. The author's existing videos are 3 to 7 MB.
- Only GitHub is supported. The connector's Git host is behind a small internal interface so that GitLab or Gitea can be added later as part of the same connector.

### 13. Packaging and releases

- CI (GitHub Actions) builds static Linux binaries for x86-64 and 64-bit ARM (musl), a macOS ARM binary, and a two-architecture container image.
- An install script downloads the right binary; the documentation also has a systemd unit and the Tailscale Serve steps.
- The memory measurement is a script that starts the binary against stand-in platforms, loads 1,000 posts, uploads and publishes a 500 MB file, and reads resident memory from the operating system. It runs in CI on Linux and fails the build above the budget.

## Risks / Trade-offs

- [The instance is not hardened for the open internet: one password, no second factor, no built-in `https`, no outside security review] → Local-only by default, a start-up warning when exposed without `https`, the limits stated in `docs/security.md` and linked from the settings screen. The author's own instance stays on a private Tailscale address.
- [The secret key sits beside the database, so someone who copies the whole data directory or controls the machine can read every token] → Documented as a limit. The key can be supplied from the environment instead, which protects database backups that leave the machine.
- [An API token gives an agent full control, including publishing] → Tokens are named and revocable, and never returned by any operation. Narrower tokens (for example draft-only) are a later change.
- [X may change or price its API so that a personal app cannot post] → The connector is isolated; the guide points to X's current terms; LinkedIn and git-site do not depend on it.
- [LinkedIn gives no refresh token to most personal apps, so the person must reconnect about every 60 days] → `reconnect_soon` appears 7 days ahead on the first screen.
- [A crash during an upload leaves a target in `needs_attention` and needs a person] → Chosen on purpose: a missed post is better than a double post.
- [No media conversion means some videos are refused by a platform] → Validation checks the declared size, duration and container before scheduling; the platform's own reason is shown when it still refuses.
- [The memory budget (40 MB idle, 96 MB peak) is a target set before any code exists] → It is measured from the first runnable build. If a dependency breaks it, the dependency is replaced or the budget is changed openly in the spec.
- [A wrong git-site layout could commit files to the wrong place on a live site] → The layout is validated when saved, a "test connection" shows the exact paths a sample article would get, and existing files are never overwritten unless the target is marked as an update.
- [The author's repository token can change the whole site] → A fine-grained token for one repository with contents access only; the token is encrypted at rest.
- [Platform API details in this design are unverified] → Each connector group starts by confirming them and writing `docs/connectors/<name>.md`.
- [A solo project with three live integrations is a lot to keep working] → Stand-in platforms give offline tests for every connector; a short live checklist is run before each release.

## Migration Plan

There is nothing to migrate inside Sendcast. For the author's own move away from Postiz:

1. Build a release and install it on the Raspberry Pi as a systemd service.
2. Publish it with Tailscale Serve and set `SENDCAST_PUBLIC_URL`.
3. Add the Sendcast redirect addresses to the LinkedIn and X developer apps and connect the accounts.
4. Connect the site repository and publish one test article to a branch.
5. Stop the Postiz project on Railway once posting works; keep its data until then.

Rollback is stopping the service: Sendcast changes nothing outside its data directory, apart from posts it published and commits it made.

## Open Questions

- Whether to add a macOS x86-64 build. It depends on demand.
- The project's domain and website. Not needed to build or run it.
