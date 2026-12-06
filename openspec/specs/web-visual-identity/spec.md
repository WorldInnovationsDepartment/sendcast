# web-visual-identity Specification

## Purpose
Defines how the Sendcast web screens look and signal state: the brand colours and modes, the type roles, the target strip that shows each target's state as a grain, the motion of a sent grain, and the brand assets the instance serves.

## Requirements

### Requirement: Screens use the brand palette
The web screens SHALL draw every colour from the brand palette (Wafer `#14181d`, Sand `#e8dcc2`, Paper `#f3f0e8`, Signal `#ff6a2b`, Dim `#2a3038`), plus one red for failures and the neutrals derived from these, all declared once as named tokens.

#### Scenario: No colour outside the tokens
- **WHEN** the stylesheet is inspected
- **THEN** every colour value outside the token declarations refers to a token

### Requirement: Colour mode follows the system
The screens SHALL use the dark scheme (Wafer ground) when the browser prefers dark or states no preference, and the light scheme (Paper ground) when it prefers light. There SHALL be no in-app toggle, and form controls SHALL render in the active scheme.

#### Scenario: Dark preference
- **WHEN** a screen is opened in a browser that prefers dark
- **THEN** the page ground is Wafer and the text is Sand

#### Scenario: Light preference
- **WHEN** a screen is opened in a browser that prefers light
- **THEN** the page ground is Paper and the text is Wafer

#### Scenario: Native controls follow the scheme
- **WHEN** the composer's date and time field is opened in dark mode
- **THEN** the browser draws its picker in the dark scheme

### Requirement: Signal orange is reserved
Signal orange SHALL mark only the primary action of a screen, the current day in the calendar, and targets that were published since the person last looked. It SHALL NOT be used for warnings, links, body text or decoration, and in the light scheme it SHALL appear only as a fill.

#### Scenario: Warning states are not orange
- **WHEN** a target is `partial`, `publishing` or `processing`, or an account is `reconnect_soon`
- **THEN** its state is shown by a text label and form, not in orange or amber

#### Scenario: Primary action on the composer
- **WHEN** the composer is shown
- **THEN** Schedule is the only control filled in Signal orange

### Requirement: Text stays readable in both schemes
Body text, labels and state labels SHALL have a contrast of at least 4.5:1 against their ground, and large text and controls at least 3:1, in both schemes.

#### Scenario: Muted text in light mode
- **WHEN** muted hint text is shown on Paper
- **THEN** its contrast against Paper is at least 4.5:1

### Requirement: Type roles
The screens SHALL set prose, labels and post text in the system sans-serif face, and times, counters, state labels and navigation in a monospace face served by the instance.

#### Scenario: Times are monospace
- **WHEN** the calendar list shows a post's time
- **THEN** the time is set in the monospace face with tabular figures

#### Scenario: Post text is not monospace
- **WHEN** a person types in the composer's text field
- **THEN** the text is set in the system sans-serif face

### Requirement: Grain geometry
Grains, controls, badges and chips SHALL have square corners rounded by at most 4 px; no element SHALL be drawn as a pill or a circle. Grains in a strip SHALL keep the logo's proportion of grain to gap (4:1).

#### Scenario: No pills
- **WHEN** a state badge or an account chip is shown
- **THEN** its corner radius is 4 px or less

### Requirement: Every post shows a target strip
Wherever a post is listed (the first screen, the calendar list, month cells and the composer's account selection), the screens SHALL show one grain per target, in the post's target order, with a text alternative naming each target's account and state.

#### Scenario: Post with three targets
- **WHEN** a post with three targets appears in the calendar list
- **THEN** its strip shows three grains, and assistive technology reads each account and its state

#### Scenario: Strip without colour
- **WHEN** the strip is viewed in greyscale
- **THEN** queued, sent and failed grains can still be told apart by position or form

### Requirement: Grain encodes target state
A grain SHALL show its target's state. A draft, scheduled or publishing target SHALL sit on the grid in Sand (Wafer in light mode). A published target SHALL sit one pitch up and one pitch to the right of its place. A failed or needs-attention target SHALL be hollow, outlined in red, on the grid. A cancelled target SHALL be an empty slot.

#### Scenario: Partial post
- **WHEN** a post has two published targets and one failed target
- **THEN** two grains sit displaced up and to the right, and one hollow red grain stays on the grid

#### Scenario: Cancelled target
- **WHEN** a target is cancelled
- **THEN** its place in the strip shows an empty slot in Dim

### Requirement: Fresh sends play the leave once
A target published after the person's last visit SHALL be marked fresh by the server. A fresh grain SHALL move from its place to its displaced position once, in Signal orange, within 300 ms, then settle to its normal colour. The last-visit time SHALL advance whenever a signed-in screen is viewed.

#### Scenario: Post published while away
- **WHEN** a target is published and the person opens the first screen afterwards
- **THEN** that target's grain plays the leave once in orange and settles

#### Scenario: Second visit
- **WHEN** the person reloads the same screen
- **THEN** the grain is shown displaced, without the motion and not in orange

### Requirement: Motion degrades to the final state
Motion SHALL animate only position and opacity. With reduced motion requested, or with scripting off, every grain SHALL appear directly in its final state, and all content SHALL be visible.

#### Scenario: Reduced motion
- **WHEN** reduced motion is requested and a fresh target is shown
- **THEN** the grain appears displaced at once, with no movement

#### Scenario: Scripting off
- **WHEN** scripting is disabled and the calendar is opened
- **THEN** every post, target strip and state label is visible

### Requirement: Today in the month view
The month view SHALL mark the current day in the instance's time zone with a single Signal grain off the grid at the cell's top-right corner. At phone widths, month cells SHALL show target strips without post text, and choosing a day SHALL show that day's posts in full.

#### Scenario: Phone month view
- **WHEN** the calendar month view is opened 390 pixels wide
- **THEN** each day with posts shows its strips, there is no horizontal scrolling, and choosing a day lists its posts with time and text

### Requirement: Keyboard focus is always visible
Every interactive element SHALL show a visible focus indicator as soon as it receives keyboard focus, with a contrast of at least 3:1 against its ground in both schemes.

#### Scenario: Tab through the composer
- **WHEN** a person moves through the composer with the Tab key
- **THEN** each chip, field and button shows its focus indicator immediately

### Requirement: The instance serves its brand assets
The instance SHALL serve the brand symbol, the favicon set, the app icons and a web manifest itself, and the header SHALL show the brand symbol at 24 px or more, linked to the first screen and labelled "Sendcast".

#### Scenario: Favicon offline
- **WHEN** the browser can reach the instance and no other site
- **THEN** the tab shows the Sendcast favicon

#### Scenario: Header link
- **WHEN** a signed-in person activates the header symbol
- **THEN** the first screen opens, and assistive technology announces it as "Sendcast"

### Requirement: Instance footer
Signed-in screens SHALL end with a one-line footer showing the running version, the instance's uptime, and its resident memory when the operating system reports it.

#### Scenario: On Linux
- **WHEN** a signed-in screen is opened on a Linux instance
- **THEN** the footer shows the version, the uptime and the resident memory in megabytes

#### Scenario: Memory not available
- **WHEN** the operating system does not report resident memory
- **THEN** the footer shows the version and uptime and leaves memory out
