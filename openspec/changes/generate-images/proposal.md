# Proposal

## Why

A blog article published through Sendcast (for example to a personal site through the Site (git) connector) needs a cover image, and today the writer has to leave the composer, make one in another tool, download it and upload it again. Image models are now good enough for covers, and many writers already have an OpenAI or Google key, or the `codex` or `agy` CLI signed in on the machine that runs Sendcast. Sendcast can generate the cover where the post is written, and give agents the same command.

## What Changes

- New image generation: a prompt and a shape (wide, square, tall) produce one image, stored as ordinary Sendcast media, ready to attach to any post and to use as a site article's cover.
- Four providers, set up once per instance:
  - OpenAI, with an API key entered in Sendcast (stored encrypted, never shown again).
  - Google (Gemini image model), with an API key entered in Sendcast.
  - The `codex` CLI on the instance's machine, using its built-in image generation and its own sign-in.
  - The `agy` (Antigravity) CLI on the instance's machine, using its own sign-in.
  CLIs are found on the machine without any input; a path can be given when they are not on the service's search path. One ready provider is the default.
- New operations, so the web screens, the CLI, the HTTP API and MCP all share them: `list-image-providers`, `set-image-provider`, `remove-image-provider`, `generate-image` and `get-image-job`. Generation runs as a job: callers can wait for it or poll it, because a CLI provider takes one to two minutes.
- Settings gets an "Image generation" section: each provider with its state, key entry for OpenAI and Google, the found path for each CLI, and the default choice.
- The composer gets a "Generate image" panel in the shared content, and a "Generate cover" button on targets whose connector takes a cover. The prompt is pre-filled from the post, the run shows progress and survives a reload, and the result can be kept (attached, and set as the cover where there is one), tried again or discarded.
- Documentation: a page on image generation, the new configuration variables and the agent skill file.

## Capabilities

### New Capabilities
- `image-generation`: image providers and their setup, generating an image from a prompt as a job, storing the result as media, and the limits, errors and privacy rules of generation.

### Modified Capabilities
- `web-composer`: adds requirements for generating an image from the composer, keeping it as an attachment or cover, and the Settings section that sets up providers.

## Impact

- New server module for providers and jobs; one database migration for provider settings (keys sealed with the existing vault).
- `src/ops/defs.rs`: five new operations in a new `images` area, which also become CLI commands and MCP tools.
- `templates/settings.html`, `templates/compose.html`, `static/composer.js`, `static/app.css`, `src/web/mod.rs`.
- Outbound HTTPS to `api.openai.com` and `generativelanguage.googleapis.com` only when those providers are used; child processes for `codex` and `agy` only when those are used. Only the prompt is sent.
- Tokio's `process` feature is turned on to run the CLIs. No new crate.
- Tests: Rust tests with stand-ins for both APIs and fake CLI scripts; browser tests for Settings and the composer; a demo GIF.
