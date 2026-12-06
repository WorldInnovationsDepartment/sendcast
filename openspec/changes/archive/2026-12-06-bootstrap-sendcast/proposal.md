# Proposal

## Why

Self-hosted post schedulers are either full-featured and heavy or light and bare. Postiz gives account groups and a web composer, but its stack (Next.js, NestJS, Temporal, Postgres, Redis, Elasticsearch) used about 3.1 GB of memory on Railway and cost about $0.73 a day for one person's posting. siar, a single Rust binary, shows the same job fits in tens of megabytes, but it has no account groups and no composer, and only one of the networks needed here has been run live.

Sendcast is a new project that combines the two: the posting experience of Postiz in one small Rust binary that a person can start on a Raspberry Pi or a cheap server in minutes, and that an agent can drive as easily as a person can.

## What Changes

This is the first change in an empty repository. It defines the first usable version of Sendcast.

- A single Rust binary with an embedded SQLite database and a local media folder. No other services are required at run time.
- Posts follow the Postiz model: one post has shared content and one target per account; any target can carry its own content instead. Targets are independent of each other.
- Account groups: named sets of connected accounts ("Personal", "Music") that select their accounts in one step.
- A web composer and a calendar, served by the binary itself, with no Node.js at build or run time.
- Scheduling, drafts, publish now, edit and cancel before publishing, retries on temporary failures, and automatic token refresh.
- Text, images and video. Media is streamed from disk in small pieces, never held whole in memory.
- A connector contract: each connector declares its fields, limits and media rules once, and the composer, validation, HTTP API and CLI are all derived from that declaration.
- Three first connectors: LinkedIn (personal profile), X (including hand-written threads) and git-site (commits a markdown file with its images and video to a GitHub repository, for static sites).
- One set of operations exposed two ways: an HTTP API and a CLI in which every operation is a command that prints JSON, with structured errors that name the field, the problem and the fix. The CLI is how an agent on the same machine (the author's Hermes agent) drives Sendcast; an agent skill file ships with the project.
- A first-run setup and a guided flow for connecting accounts, so a new person can start their own instance without reading source code.
- A stated memory budget, checked by a repeatable measurement.
- Licence AGPL-3.0. The code is written from scratch; Postiz and siar are studied for architecture and platform behaviour only, and no code is copied from either.

Out of scope for this change: analytics, comments and direct messages, automations, teams and multiple users, billing, AI writing features, LinkedIn Company Pages, WordPress and other connectors, cloud media storage, an MCP server (agents use the CLI in this version), deleting posts that are already published, and any link between targets (one target using another target's result).

## Capabilities

### New Capabilities

- `posts`: the post and target model, shared and per-target content, drafts, editing, cancelling and target states.
- `scheduling`: publishing at a set time or now, claims that prevent double posting, retries, missed posts and recovery after a restart.
- `accounts`: connecting, checking and disconnecting accounts, encrypted credential storage, token refresh and the guided connection flow.
- `account-groups`: named sets of accounts and how they select targets.
- `connector-contract`: what every connector declares and implements, and how validation and the user-facing surfaces derive from it.
- `linkedin-connector`: publishing text, images and video to a LinkedIn personal profile.
- `x-connector`: publishing posts, threads, images and video to X.
- `git-site-connector`: publishing an article with images and video to a static site by committing to a GitHub repository.
- `media`: uploading, storing, validating, streaming and cleaning up media files.
- `web-composer`: the composer, the calendar and the account and group screens.
- `agent-interface`: the HTTP API and the CLI, their shared operations, self-description, structured errors and the agent skill file.
- `instance-access`: first-run setup, sign-in, API tokens, network binding and the recorded security limits.
- `resource-footprint`: the single-binary packaging and the memory budget.

### Modified Capabilities

None. The repository has no existing specs.

## Impact

- New repository `sendcast` (AGPL-3.0): Rust source, embedded web assets, documentation and CI.
- External systems: the LinkedIn, X and GitHub APIs. Each person who runs Sendcast needs their own LinkedIn and X developer apps and a GitHub token for their site repository.
- The first real deployment is the author's Raspberry Pi 4 (4 GB), reached over Tailscale; it replaces the Postiz project on Railway.
- The author's site repository (`danylovorvul.com`: markdown with a YAML header under `content/blog/`, media under `static/`, deployed by a GitHub Actions workflow on push) is the reference site for the git-site connector.
- Security: the first version is built for one person on a private network. Its limits are recorded in the `instance-access` spec and in the design's risks.
