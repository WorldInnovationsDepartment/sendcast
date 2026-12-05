# Spec Delta

## Purpose

Defines the web screens a person uses in Sendcast: the composer for writing and scheduling posts, the calendar, and the screens for accounts and groups.

## ADDED Requirements

### Requirement: Write one post for several accounts
The composer SHALL let a person pick accounts one by one or by group, write shared text, attach media, and choose to publish now, schedule for a time or save a draft.

#### Scenario: Schedule to a group
- **WHEN** a person chooses a group, writes text, picks a time and schedules
- **THEN** a post with one target per account of the group is scheduled for that time

#### Scenario: Save a draft
- **WHEN** a person saves without a time
- **THEN** the post is kept as a draft and can be reopened from the calendar or the draft list

### Requirement: Give a target its own content
For each selected account, the composer SHALL let the person switch the target to its own text and media, and switch it back to the shared content.

#### Scenario: Different text for X
- **WHEN** the person switches the X target to its own content and edits it
- **THEN** the shared text and the other targets are unchanged

#### Scenario: Back to shared
- **WHEN** the person switches a target back to the shared content
- **THEN** the person confirms that the target's own text will be dropped, and the target shows the shared text again

### Requirement: Each target shows its connector's fields
For each selected account, the composer SHALL show the options, counters and media rules its connector declares, and only those.

#### Scenario: Site target selected
- **WHEN** a site account is selected
- **THEN** title, slug, description, tags and cover fields appear for that target

#### Scenario: Thread on X
- **WHEN** the person adds a part to an X target
- **THEN** a second text box appears for that target with its own counter and media

### Requirement: Problems are shown while writing
The composer SHALL show, for each target, its counted length against its limit and its validation problems while the person writes. Scheduling SHALL be blocked while any target has an error, and the blocking errors SHALL be listed.

#### Scenario: Over the limit
- **WHEN** the text passes one target's limit
- **THEN** that target's counter and error appear within a second, and the others stay valid

#### Scenario: Schedule with an error
- **WHEN** the person tries to schedule while one target has an error
- **THEN** nothing is scheduled, and the error is shown next to its target

### Requirement: Preview each target
The composer SHALL show a plain preview of each target with the text, media and thread parts it will publish.

#### Scenario: Preview a thread
- **WHEN** an X target has three parts
- **THEN** its preview shows three posts in order with their media

### Requirement: Calendar of posts
The system SHALL show a calendar with month and list views of drafts with a planned time, scheduled posts and published posts, with each post's targets and their states. The calendar SHALL be filterable by account and by group.

#### Scenario: Open a scheduled post
- **WHEN** the person selects a scheduled post in the calendar
- **THEN** it opens in the composer for editing

#### Scenario: Failed target visible
- **WHEN** a post has a failed target
- **THEN** the calendar marks the post, and the target shows its reason and a retry action

### Requirement: Posts that need attention are listed
The system SHALL show, on the first screen, every target in the state `failed`, `needs_attention` or `partial` and every account that needs reconnecting.

#### Scenario: Account needs reconnecting
- **WHEN** an account is in the state `reconnect_required`
- **THEN** the first screen shows it with a reconnect action

### Requirement: Manage accounts and groups in the browser
The system SHALL provide screens to connect, check and disconnect accounts, to enter platform app keys, and to create, edit and delete groups.

#### Scenario: Add an account to a group
- **WHEN** the person adds a connected account to a group on the groups screen
- **THEN** the group shows the account, and the composer selects it when that group is chosen

### Requirement: The screens work without external resources
The web screens SHALL load every script, style and font from the Sendcast instance itself and SHALL be usable on a phone-width screen.

#### Scenario: No internet except the platforms
- **WHEN** the browser can reach the instance but no other website
- **THEN** every screen loads and works

#### Scenario: Phone
- **WHEN** the composer is opened on a 390-pixel-wide screen
- **THEN** a post can be written, given media and scheduled without horizontal scrolling
