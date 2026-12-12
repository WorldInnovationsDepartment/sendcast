# keyboard-shortcuts Specification

## Purpose
Lets a person run the web screens' commands from the keyboard, with keys that follow Linear's letters, and find every shortcut from the screens themselves.

## Requirements

### Requirement: One list of commands
The web screens SHALL keep one list of commands, each with a name and an optional shortcut. The shortcut sheet, the command palette and the key hints SHALL all be drawn from that list, so a command shows the same keys everywhere.

#### Scenario: Same keys in sheet and palette
- **WHEN** a person opens the shortcut sheet and then the palette on the calendar
- **THEN** "Go to settings" shows `G` then `S` in both

### Requirement: The shortcut sheet
Pressing `?` on a signed-in screen SHALL open a sheet titled "Keyboard shortcuts" that lists every command with a shortcut, grouped as Anywhere, Go to, Lists, Write and Calendar. `Esc` or its Close button SHALL close it.

#### Scenario: Open the sheet
- **WHEN** a person presses `?` on the first screen
- **THEN** the "Keyboard shortcuts" sheet opens and lists "New post" with `C`

#### Scenario: Other keyboard layouts
- **WHEN** a person on a layout where `?` is not Shift+/ types `?`
- **THEN** the sheet opens

### Requirement: The command palette
Pressing ⌘K on macOS, or Ctrl+K elsewhere, SHALL open a palette with a field labelled "Type a command…" listing the commands that apply to the current screen. Typing SHALL filter the list by name; `↑`/`↓` SHALL move the selection, `↵` SHALL run the selected command and `Esc` SHALL close the palette.

#### Scenario: Run a command by name
- **WHEN** a person presses ⌘K, types "cal" and presses `↵`
- **THEN** the calendar opens

#### Scenario: Nothing matches
- **WHEN** the typed text matches no command
- **THEN** the palette says "No command matches." and `↵` does nothing

### Requirement: Publish now asks first
Publish now SHALL have no shortcut. It SHALL run from the palette only after the person confirms in the palette, because publishing cannot be undone.

#### Scenario: Publish from the palette
- **WHEN** a person in the composer runs "Publish now" from the palette
- **THEN** the palette asks to confirm, and the post is published only after the person confirms

### Requirement: Go to a screen
Pressing `g` then a letter SHALL open a screen: `h` home, `c` calendar, `p` performance, `a` accounts, `g` groups, `s` settings. While waiting for the second key, a hint SHALL list the letters. The sequence SHALL be dropped if the second key does not come within about one second or is not one of the letters.

#### Scenario: Go to the calendar
- **WHEN** a person presses `g` then `c`
- **THEN** the calendar opens

#### Scenario: Sequence hint
- **WHEN** a person presses `g` and waits
- **THEN** a hint lists the six letters and their screens, and disappears after about a second

### Requirement: New post from anywhere
Pressing `c` on any signed-in screen SHALL open the composer with a new post and put the cursor in the text field.

#### Scenario: New post from the calendar
- **WHEN** a person presses `c` on the calendar
- **THEN** the composer opens with an empty post and the text field has focus

### Requirement: Composer shortcuts
In the composer, ⌘↵ (Ctrl+Enter elsewhere) SHALL do what the Schedule button does, and ⌘S (Ctrl+S) SHALL do what Save draft does, including from inside a text field.

#### Scenario: Schedule from the text field
- **WHEN** a person types in the shared text field and presses ⌘↵
- **THEN** the post is scheduled exactly as if Schedule were clicked, including its blocking checks

#### Scenario: Save does not open the browser's save dialog
- **WHEN** a person presses ⌘S in the composer
- **THEN** the draft is saved and the browser's save-page dialog does not open

### Requirement: Moving through lists
On screens that list posts or targets (needs attention, coming up, the calendar list, drafts), `j` or `↓` SHALL move to the next row and `k` or `↑` to the previous one, starting from the first row, with keyboard focus on the row. `↵` SHALL open the row's post, and `r` SHALL retry the row's failed target when it offers Retry.

#### Scenario: Open the second row
- **WHEN** a person on the first screen presses `j`, `j`, then `↵`
- **THEN** the post in the second row opens

#### Scenario: Retry from the keyboard
- **WHEN** the focused row in "Needs attention" offers Retry and the person presses `r`
- **THEN** the target is retried exactly as if Retry were clicked

### Requirement: Calendar shortcuts
On the calendar, `←` and `→` SHALL go to the previous and next month in the month view, `t` SHALL go to the current month in the current view, `1` SHALL show the month view and `2` the list view, keeping the account and group filters.

#### Scenario: Next month with a filter
- **WHEN** the month view is filtered to one account and the person presses `→`
- **THEN** the next month opens, still filtered to that account

### Requirement: Keys never interrupt typing
Single-key shortcuts and sequences SHALL be ignored while focus is in a text field, text area, select or editable region, and while ⌘, Ctrl or Alt is held. `Esc` in a field SHALL leave the field; `Esc` with an open sheet or palette SHALL close it.

#### Scenario: Typing a c
- **WHEN** a person types "cool" in the composer's text field
- **THEN** the text field holds "cool" and no screen changes

#### Scenario: Leave the field, then use keys
- **WHEN** a person presses `Esc` in the text field, then `g` and `h`
- **THEN** the first screen opens

### Requirement: Key hints on hover
A link or button that has a shortcut SHALL declare it to assistive technology, and on a device that can hover SHALL show its name and keys in a hint after the pointer rests on it for about 800 ms, or at once on keyboard focus. Touch-only devices SHALL show no hints.

#### Scenario: Hover the calendar link
- **WHEN** a person rests the pointer on "calendar" in the header
- **THEN** a hint shows "Go to calendar" with `G` then `C`

### Requirement: Platform modifier
Keys SHALL be shown with ⌘ on macOS and Ctrl elsewhere, and both SHALL work on their own platform.

#### Scenario: On Linux
- **WHEN** the sheet is opened on Linux
- **THEN** Schedule shows `Ctrl` `Enter`
