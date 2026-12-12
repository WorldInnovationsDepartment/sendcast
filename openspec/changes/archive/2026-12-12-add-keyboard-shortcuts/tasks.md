# Tasks

## 1. Commands and keys

- [x] 1.1 Add the command registry, platform modifier and key matching (single keys, chords, `g` sequences with a 1 s window, typing guard, `Esc` to leave a field) to `static/app.js`; verify with `tests/browser/shortcuts.spec.mjs` cases "g then c opens the calendar", "typing c in a field changes nothing" and "Esc then g h goes home"
- [x] 1.2 Register go-to commands, `c` new post (focuses the text field on arrival) and the corner sequence hint; verify the "c opens a new post with the text field focused" and "g shows the hint" tests pass

## 2. Sheet, palette and key hints

- [x] 2.1 Build the `?` sheet from the registry, grouped Anywhere, Go to, Lists, Write, Calendar; verify the "? opens the sheet" test, including typing `?` without Shift on a layout event
- [x] 2.2 Build the ⌘K/Ctrl+K palette (combobox, filter, ↑↓ ↵ Esc, "No command matches.", confirm step for commands marked confirm); verify the "palette runs Go to calendar" and "nothing matches" tests
- [x] 2.3 Add `data-command` to the nav links in `templates/base.html` (the script declares `aria-keyshortcuts`) and the hover/focus key hint; verify the "hovering calendar shows G C" test and that `cargo test` still passes the CSP test (no inline style)

## 3. Screen commands

- [x] 3.1 In `static/composer.js` register Schedule (⌘↵), Save draft (⌘S) and Publish now (palette only, confirm), each clicking its existing button; add `data-command` to the buttons in `templates/compose.html`; verify the "⌘↵ schedules from the text field", "⌘S saves a draft" and "publish now asks first" tests
- [x] 3.2 List cursor on home, the calendar list and drafts: `j`/`k`/`↓`/`↑` focus rows, `↵` opens, `r` retries; verify the "j j enter opens the second post" and "r retries the focused failed target" tests
- [x] 3.3 Calendar: add `today_link` to the calendar handler and `data-key-*` links to `templates/calendar.html`; `←`/`→` in month view, `t`, `1`, `2`; verify the "→ keeps the account filter" test and `cargo test`

## 4. Docs and demo

- [x] 4.1 Mention `?` and ⌘K in `README.md` (no page under `docs/` describes the web screens); verify the text renders and names the same keys as the sheet
- [x] 4.2 Record `docs/demo/keyboard-shortcuts.gif` (about 10–15 s, under 3 MB) showing `?`, `g c`, `c`, ⌘K and `j`/`k`; verify the file size
- [x] 4.3 Run the whole browser suite and `cargo test`; verify both pass

## Workflow follow-up

- Open the pull request with the GIF embedded.
- Archive the change after review.
