# Design

## Context

The web screens are server-rendered templates plus two plain scripts: `static/app.js` on every page (exposes `window.sendcast`) and `static/composer.js` on the composer only. The Content-Security-Policy is `script-src 'self'; style-src 'self'`, so there can be no inline scripts or `style=""` attributes; setting properties through `element.style` from a script is allowed. There is no keyboard handling today. The stylesheet is one Hallmark-built file on brand tokens; the shortcut styles are already drafted at its end, stamped as a component.

## Goals / Non-Goals

**Goals:**
- Keys a Linear user's hands already know, and keys that match the person's content review board by action type.
- One source of truth for commands, so the sheet, palette and hints cannot drift.
- No change to what a click does: every shortcut presses the same button or follows the same link.

**Non-Goals:**
- Searching posts or accounts from the palette (needs a new API operation).
- Remapping keys, or anything on touch-only devices.
- Shortcuts for the CLI.

## Decisions

**Alignment by action type.** Keys follow one meaning per kind of action, across Sendcast, Linear and the review board (`~/my/content/_shared/tools/review-board`):

| Action type | Keys | Review board |
|---|---|---|
| Move in a list | `j` `k` `↓` `↑` | same |
| Switch view | `1` `2` | `1`–`4` tabs |
| Commit the main action | ⌘↵ | ⌘↵ from the text box |
| Leave a field | `Esc` | same |
| Sheet of keys | `?` | same |
| Act on the selected row | `r` retry | `a` `c` `x` `n` (decisions) |
| Create | `c` | (none) |
| Go to | `g` + letter | (none) |

`x`, `a` and `n` stay unbound so that, if Sendcast ever gains a destructive, approve or note action, they mean what they mean on the board. `c` is the one shared letter: on the board it is a decision on the selected item, here it is create, as in Linear. They never apply at the same time because Sendcast has no decisions on a row.

**A command registry in `app.js`.** `sendcast.commands` holds `{ id, name, group, keys, when, run, confirm }`. `keys` is a list of chords such as `['g','c']` or `['mod','Enter']`; `mod` renders ⌘ on macOS (`navigator.platform`/`userAgentData`) and Ctrl elsewhere. `when()` decides availability per screen (`body[data-page]`). `composer.js` registers its three commands via `sendcast.command(...)` when it boots. Alternative considered: declaring shortcuts in templates with data attributes. Rejected: the palette needs commands that have no element (go to, new post).

**Matching keys.** One `keydown` listener on `document`. Single printable keys compare `event.key` lowercased (so `?` matches on any layout, and Caps Lock does not matter). Modifier chords compare `event.key` plus `metaKey` on macOS or `ctrlKey` elsewhere. Sequences: after `g`, a pending state with a 1000 ms timer; the next key either completes a sequence or drops it. Typing guard: ignore non-modifier shortcuts when `event.target` is `input, textarea, select, [contenteditable]` or when Alt/⌘/Ctrl is held; modifier chords listed for the composer still fire in fields.

**Sheet and palette are native `<dialog>`s**, built once by script and shown with `showModal()`: focus trapping, `Esc` and the backdrop come from the browser. The palette is an ARIA combobox: the input owns `aria-activedescendant` pointing at the selected `role=option` row. Confirmation for Publish now replaces the list with "Publish to N accounts now? ↵ to confirm, Esc to go back."

**Key hints read `data-command`.** Templates put `data-command="<id>"` on the nav links and composer buttons; the script looks the command up, declares single chords as `aria-keyshortcuts` (a sequence such as `g c` has no ARIA form; the hint and sheet name it), and the hint shows the registry name and keys. One floating `.keytip` is positioned through custom properties set on `element.style` (CSP-safe), hidden under `@media (hover: none)`.

**List cursor uses real focus.** `j`/`k` move focus to the row's primary link (`.what a`, or the row's first link) and add `.at-cursor` to the row for the grain marker, so `↵` is the browser's own link activation and screen readers follow. `r` clicks the row's `[data-op=retry-target]` button.

**Calendar `t` needs a link to this month.** The calendar handler gains `today_link` (current view, current month, same filters); the template exposes prev, next, today, month and list links as `data-key-*` attributes on the toolbar so the script follows them.

## Risks / Trade-offs

- [⌘S/⌘K collide with browser shortcuts] → `preventDefault` only on screens where the command applies; ⌘K is free in all major browsers except Firefox's search focus, which the page takes over while focused, as Linear does.
- [`r` retry is a write] → it does exactly what the Retry button does, which needs no confirmation today.
- [Screen readers use single letters for navigation] → letter keys only act when focus is on the page body or a link/button, never in browse-mode fields; `aria-keyshortcuts` announces them.
- [The calendar list view has no month arrows] → `←`/`→` act only in the month view.
