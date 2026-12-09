# Design

## Context

Every action in Sendcast is an operation in `src/ops/defs.rs`. The registry turns each operation into an HTTP route, a CLI command and an MCP tool, and the web screens call the same operations through `/api/v1`. Media enters through `MediaStore::ingest`, which streams bytes to disk, sniffs the real type and records dimensions. Media never attached to a post is deleted after 7 days. Secrets are sealed with `Vault::seal` (platform app keys in `platform_apps` are the model). The Site (git) connector already has a `cover` option that names an attached image, and the composer shows "Use as cover" for it.

We checked the CLIs on a real machine:

1. `codex exec --skip-git-repo-check --sandbox workspace-write -C <dir> "<prompt>… save it as image.png in the current directory"` produced a 1536x1024 PNG in about 37 s. Codex also keeps a copy under `~/.codex/generated_images/<session id>/` and prints `session id: …` on stderr.
2. `agy --mode accept-edits --sandbox --print-timeout 300s -p "<prompt>"` in a folder reached agy's `image-generator` subagent. The backend answered HTTP 500 twice, and agy then exited 0 with an explanation on stdout. Success can only be judged by the image file, not by the exit code.

The UI direction follows a consult with a design reviewer: one inline panel in the static shared section, never a dialog, because `render()` rebuilds the target cards on every chip toggle and would destroy a panel inside a card.

## Goals / Non-Goals

**Goals:**
- One code path for the web panel, the CLI, the API and MCP.
- A two-minute CLI run neither blocks the composer nor relies on one long HTTP request.
- Tests run without network access or real CLIs.

**Non-Goals:**
- Editing, inpainting, reference images, several variants per run, style presets, prompt history.
- A model, quality or cost picker in the UI. The model can be set through the operation only.
- Text drawn onto the cover, and automatically written alternative text.
- Stopping a running job (it ends by itself or at its time limit).

## Decisions

1. **A module `src/images.rs` with a `Provider` enum, not a trait object registry.** There are four fixed providers with two kinds (key, command). A `match` keeps each one at about 40 lines. Connectors use traits because there are 40 of them and tests swap them; here the swap point is the endpoint URL or the command path.
2. **Jobs live in memory on `App` (`images: ImageJobs`), not in the database.** A job is at most 5 minutes long and its result is a media record, which is already durable. A restart loses a running job. The composer then reports "the run was lost" and the prompt stays. A `tokio::sync::Semaphore` of one permit is taken before the job starts, so a second request fails at once with `image_busy`. Finished jobs are kept for one hour, then dropped on the next access.
   - Alternative: a `jobs` table with the scheduler picking them up. That is more machinery for something that cannot be resumed anyway (a half-finished CLI run is gone).
3. **`generate-image` has `wait` (default true).** The CLI, MCP and scripts get the result in one call. The composer sends `wait: false` and polls `get-image-job` every 2 s, and keeps the job id in `sessionStorage` so a reload resumes the run. The shared HTTP client's 300 s timeout already covers a waiting call. The CLI in remote mode uses the same client.
4. **Provider settings in a new table `image_providers` (migration 0003)**: `provider` (primary key), `secret` (sealed key or NULL), `key_hint` (last four characters), `command` (path or NULL), `model` (or NULL), `updated_at`. The default is the `settings` row `image_provider`. Sealed BLOBs do not fit the TEXT `settings` table, and a table keeps `list-image-providers` to one query.
5. **Endpoints**:
   - OpenAI: `POST {base}/v1/images/generations` with `{"model": "gpt-image-1", "prompt", "size", "n": 1}` and `Authorization: Bearer`. The answer carries `data[0].b64_json`. Sizes: wide 1536x1024, square 1024x1024, tall 1024x1536.
   - Google: `POST {base}/v1beta/models/{model}:generateContent` with `x-goog-api-key`, `{"contents":[{"parts":[{"text": prompt}]}], "generationConfig": {"responseModalities": ["IMAGE"], "imageConfig": {"aspectRatio": "16:9"|"1:1"|"9:16"}}}`. The default model is `gemini-2.5-flash-image`. The image is the first `inlineData` part.
   - `base` comes from `SENDCAST_OPENAI_URL` / `SENDCAST_GOOGLE_AI_URL` (defaults are the public hosts). Tests point them at a `Standin`, and the same variables serve people who go through a proxy.
   - Status mapping: 401/403 → `image_key_refused`, 429 → `image_rate_limited`, 400 with a safety or policy message → `image_prompt_refused`, others → `image_failed` with the provider's message, trimmed. The key never goes into an error.
6. **Command providers** run with `tokio::process::Command`, `kill_on_drop(true)`, stdin closed, in `data/tmp/imagegen-<id>/` (removed afterwards). The prompt says to save `image.png` in the current folder. After exit we take the newest `.png`, `.jpg`, `.jpeg` or `.webp` in the folder. For codex only, we fall back to `~/.codex/generated_images/<session id>/` from the printed session id. The image is ingested through `MediaStore::ingest_path`. When no image is found, the last 6 non-empty output lines go into `no_image`. Output that mentions login or sign-in becomes `image_not_signed_in`.
   - Lookup: the saved path, else `PATH`, then `~/.local/bin`, `~/.npm-global/bin`, `/opt/homebrew/bin` and `/usr/local/bin`. A systemd service has a thin `PATH`, which is why the usual folders are added.
   - `tokio` gains the `process` feature.
7. **Shape over ratio in the interface.** Providers support different sizes, so the panel offers Wide, Square and Tall and shows the real pixel size of the result.
8. **Composer panel** in `templates/compose.html` under the upload label, driven by a new block in `static/composer.js`:
   - Results are media records already, so Keep only pushes `{id}` into `state.media` and sets `options[acc].cover` for selected targets whose connector's `options_schema` has a `cover` property. It also pushes the image into part 0 of a target with its own content.
   - Discard only removes the tile; the 7-day cleanup removes the unattached file.
   - Providers come in the composer's boot JSON and are re-read on `visibilitychange`, so setting one up in another tab shows at once.
9. **Settings section** posts to the operations through `app.js`'s `api()`, like the MCP toggle, so the forms need no new server routes. The settings view gets the provider list for the first render.
10. **Name and alternative text.** The file is named from the prompt's first words (`paper-planes-over-a-teal.png`). The alternative text is the `alt` input, else none. The composer leaves the alt field empty for the person to fill.

## Risks / Trade-offs

- [A CLI changes its flags or output] → Only `exec`/`-p`, the working folder and the image file are relied on. A missing image is reported with the CLI's own last lines, so a breaking change is readable. The command path can be overridden.
- [agy's backend fails, as we saw] → It is reported as `no_image` with agy's explanation. The person can choose another provider in the panel.
- [Running a CLI from a web request on a shared machine] → Only the signed-in owner or an API token can start one. The prompt goes in as one argument, never through a shell. The working folder is fresh and empty, and there is one run at a time.
- [Generated images fill storage] → They count against the storage limit like uploads, and unattached ones are cleaned after 7 days.
- [`gpt-image-1` and `gemini-2.5-flash-image` get renamed] → The model is a per-provider setting through `set-image-provider --model`.
- [A restart during a run loses it] → Accepted. The composer says the run was lost and keeps the prompt.

## Migration Plan

Migration 0003 only adds a table. Rolling back to an older binary leaves the table unused. Nothing changes for instances that never set up a provider.
