# Tasks

## 1. Providers and their settings

- [x] 1.1 Add migration `0003_image_providers.sql` (table `image_providers`) and register it in `src/store/mod.rs`; verify `cargo test store` passes and a new instance has the table
- [x] 1.2 Turn on tokio's `process` feature and add `SENDCAST_OPENAI_URL` / `SENDCAST_GOOGLE_AI_URL` to `Config` with the public defaults, documented in `docs/configuration.md`; verify `cargo test config` passes
- [x] 1.3 Create `src/images.rs` with the `Provider` enum, sealed key storage (`key_hint` = last four), command lookup (saved path, PATH, usual folders), `list`, `set` (key, command, model, make_default) and `remove`, and the default rule (chosen, else the only ready one; not-ready default refused); verify with unit tests for the key never leaving sealed storage, a missing command path, the single-ready default and a refused default

## 2. Generation and jobs

- [x] 2.1 Implement the OpenAI and Google calls (sizes and aspect ratios per shape, status-to-error mapping, no key in messages) and ingest the result as media named from the prompt; verify with `Standin` tests: a wide request's body, a stored PNG, 401 → `image_key_refused`, 429 → `image_rate_limited`
- [x] 2.2 Implement the command providers (fresh working folder removed afterwards, prompt as one argument, newest image file, codex session fallback, `no_image` with the last output lines, `image_not_signed_in`, time limit with the process killed); verify with fake executable scripts in tests: success, no image, and a hang past a shortened limit
- [x] 2.3 Add in-memory jobs on `App` (one-permit semaphore → `image_busy`, wait or return at once, finished jobs kept 1 hour, key and command time limits); verify with tests: poll to `done`, unknown job not found, a second start while running is refused
- [x] 2.4 Add the operations `list-image-providers`, `set-image-provider`, `remove-image-provider`, `generate-image` and `get-image-job` in a new `images` area with examples; verify `cargo test ops` passes (the registry's example checks) and `sendcast help generate-image` lists the inputs
- [x] 2.5 Document image generation in `docs/images.md` (providers, setup in Settings and the CLI, privacy, limits, errors) and add the commands to `docs/cli.md` and the agent skill file; verify `cargo test --test skill_file` passes

## 3. Settings section

- [x] 3.1 Add the "Image generation" section (`id="images"`) to `templates/settings.html` with the provider rows, key forms, command path field, default radios and the privacy line, wired in `static/app.js` to the operations, with styles in `static/app.css`; verify with a browser test that saves a key, shows the hint and an empty field, and chooses a default that persists after a reload

## 4. Composer panel

- [x] 4.1 Add the test instance flag `--images` (a fake codex script that writes a PNG after a short delay) in `examples/test_instance.rs`, and pass the providers in the composer's boot JSON; verify the instance starts and `list-image-providers` shows codex ready
- [x] 4.2 Add the "Generate image" button and inline panel (prompt pre-filled from the post, shape radios, provider choice when several are ready, progress with elapsed time and a live status, poll every 2 s, resume from `sessionStorage`, errors as an alert, empty state linking to `/settings#images`) in `templates/compose.html`, `static/composer.js` and `static/app.css`; verify with browser tests for opening, the prefilled prompt, the empty state, the progress and the error display
- [x] 4.3 Add results (up to four, Keep / Try again / Discard, real size shown), "Keep as cover" setting the cover of cover-taking targets (and part 0 of own content), and the "Generate cover" button on such targets; verify with a browser test where a site target gets a generated cover and shows no cover error, and one where Try again keeps both results
- [x] 4.4 Check the panel at phone width and by keyboard (Ctrl/Cmd+Enter generates, focus moves to Keep) in browser tests in `images.spec.mjs` (phone width and keyboard); verify they pass

## 5. Integration and demo

- [x] 5.1 Generate a real cover with the local codex CLI through `sendcast generate-image` against a running instance, and try agy; record the results in the pull request notes
- [x] 5.2 Record the demo GIF of generating a blog cover in the composer to `docs/demo/generate-images.gif` (about 10 to 15 s, under 3 MB); verify the file exists and plays
- [x] 5.3 Run `cargo fmt --check`, `cargo clippy --all-targets`, `cargo test` and the full browser suite (`npx playwright test` in `tests/browser`); verify all pass

## 6. Codex skills

- [x] 6.1 List codex's skills with the codex provider (`$CODEX_HOME/skills`, `.system`, `~/.agents/skills`), accept `skill` on `generate-image` and ask codex to use `$<name>`; refuse unknown skills and skills with other providers; verify with tests in `src/images_tests.rs`
- [x] 6.2 Add the "Codex skill" choice to the composer panel, remembered in the browser, with the skill named on each result; verify with a browser test in `images.spec.mjs`
- [x] 6.3 Document skills in `docs/images.md` and the agent skill file, and re-record the demo with a skill

## Workflow follow-up

- Archive the change after review.
- Open a pull request with the demo GIF and a Mermaid diagram of the generation flow, as `AGENTS.md` asks.
