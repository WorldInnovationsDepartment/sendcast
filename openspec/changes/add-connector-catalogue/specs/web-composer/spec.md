# Spec Delta

## ADDED Requirements

### Requirement: Options with platform values are offered as choices
For an option whose values come from the platform, the composer SHALL list the values fetched for the target's account and SHALL let the person type a value when the list cannot be fetched.

#### Scenario: Choose a board
- **WHEN** a person selects a Pinterest target and opens its board field
- **THEN** the field lists that account's boards by name

#### Scenario: Values unavailable
- **WHEN** the board list cannot be fetched
- **THEN** the field accepts a typed value and says the list could not be loaded

### Requirement: The connection screen shows the verification label and limits first
The connection screen SHALL show each connector's verification label and, before the setup steps, the limits and risks from its guide's "Before you start" section.

#### Scenario: Unverified connector
- **WHEN** a person opens the TikTok connection screen
- **THEN** it shows "Not yet verified in Sendcast" and the audit limit before any setup step

### Requirement: Choose accounts after a login
After a login that finds several accounts for a connector that declares a choice, the screens SHALL list the found accounts with their names and pictures and save the ones the person selects.

#### Scenario: Pages listed
- **WHEN** a Facebook login finds five Pages
- **THEN** the person sees the five Pages, selects two and saves them

### Requirement: Warnings that do not block are shown per target
The composer SHALL show a connector's warnings, such as an audit limit on a public video, next to the target they concern without preventing scheduling.

#### Scenario: Private upload warning
- **WHEN** a YouTube target is set to public
- **THEN** the composer shows the audit warning and the post can still be scheduled
