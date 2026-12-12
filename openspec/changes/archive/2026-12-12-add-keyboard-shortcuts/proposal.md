# Proposal

## Why

Every action in the web screens needs the mouse: writing a post means reaching for "write", scheduling means reaching for the button, and moving through what needs attention means clicking row by row. People who live in Linear expect a keyboard path, and the keys should feel known from the first day: the same letters as Linear, and the same keys for the same kind of action as the person's own content review board.

## What Changes

- A **command** list for the web screens, each command with its **shortcut** (see `GLOSSARY.md`), drives three things so they can never disagree: the `?` sheet, the ⌘K palette and the key hints.
- `?` (Shift+/ on a US layout, wherever `?` is on others) opens a "Keyboard shortcuts" sheet listing every command by group.
- ⌘K (Ctrl+K off macOS) opens a palette, "Type a command…", that finds and runs any command available on the screen. Publish now runs only from the palette and asks to confirm.
- Go to a screen with `g` then a letter: `g h` home, `g c` calendar, `g p` performance, `g a` accounts, `g g` groups, `g s` settings. A corner hint lists the letters while Sendcast waits for the second key.
- `c` starts a new post from any screen.
- In the composer: ⌘↵ schedules, ⌘S saves a draft, also from inside the text field.
- In lists (needs attention, coming up, the calendar list, drafts): `j`/`k` and `↓`/`↑` move between rows, `↵` opens the row, `r` retries a failed target in it.
- In the calendar: `←`/`→` move a month, `t` returns to this month, `1` month view, `2` list view.
- Hovering a nav link or button with a shortcut shows its keys after a short delay.
- Letter keys do nothing while typing; `Esc` leaves the field, then closes an open sheet or palette.
- Nothing changes on touch screens, and no key can be remapped.

## Capabilities

### New Capabilities
- `keyboard-shortcuts`: the commands of the web screens, the keys that run them, and how a person discovers them (the sheet, the palette, the sequence hint and key hints).

### Modified Capabilities

## Impact

- `static/app.js`: the command list, the key handling, the sheet, palette, hint and key hints.
- `static/composer.js`: registers Schedule, Save draft and Publish now as commands.
- `static/app.css`: styles for keys, the sheet, the palette, the hint and the list cursor (already drafted with the existing tokens).
- `templates/base.html`, `home.html`, `calendar.html`: `aria-keyshortcuts` on links and buttons that have a shortcut, data hooks for list rows and month navigation.
- `tests/browser/shortcuts.spec.mjs`: new browser tests.
- `docs/demo/keyboard-shortcuts.gif`: the PR demo; `README.md` mentions `?`.
- No server, API or storage change.
