# posts Specification

## Purpose
Defines what a post is in Sendcast: its shared content, its per-account targets, and the states a target moves through from draft to published.

## Requirements

### Requirement: A post has shared content and one target per account
A post SHALL hold shared content (text, media and a scheduled time) and one target for each account it is sent to. A post SHALL have at most one target per account and MAY have a single target.

#### Scenario: Post to several accounts
- **WHEN** a post is created with shared text and three accounts
- **THEN** the post has three targets, and each target publishes the shared text

#### Scenario: Same account listed twice
- **WHEN** a post is created with the same account listed twice
- **THEN** the request is rejected with an error that names the duplicated account

### Requirement: A target can carry its own content
A target SHALL be able to override the shared text, the shared media and the connector options for its account. A target without an override SHALL use the shared content.

#### Scenario: One target overridden
- **WHEN** a post has shared text "A" and its X target has its own text "B"
- **THEN** the X target publishes "B" and every other target publishes "A"

#### Scenario: Override removed
- **WHEN** the override on a target is removed before publishing
- **THEN** that target publishes the shared content again

### Requirement: Targets are independent
Each target SHALL be validated, published, retried and reported on its own. The outcome of one target SHALL NOT change the content or the outcome of another target of the same post.

#### Scenario: One target fails
- **WHEN** a post has a LinkedIn target and an X target, and the X target fails
- **THEN** the LinkedIn target is still published, and only the X target is reported as failed

### Requirement: Posts can be saved as drafts
A post SHALL be savable as a draft with no scheduled time. A draft SHALL NOT be published until it is scheduled or published on request. A draft MAY be saved while its content is still invalid for its targets.

#### Scenario: Save an invalid draft
- **WHEN** a draft is saved with text that is too long for one of its targets
- **THEN** the draft is saved, and the validation problems are returned with it

#### Scenario: Schedule an invalid draft
- **WHEN** a draft with validation errors is scheduled
- **THEN** the request is rejected, and the errors are returned for each target

### Requirement: Each target reports its state
Each target SHALL be in exactly one state: `draft`, `scheduled`, `publishing`, `processing`, `published`, `partial`, `failed`, `needs_attention` or `cancelled`. A published target SHALL record the time it was published and the address of the published item when the platform provides one. A failed target SHALL record the reason.

#### Scenario: Published target
- **WHEN** a target is published
- **THEN** its state is `published`, and it records the publish time and the address of the published item

#### Scenario: Post summary
- **WHEN** a post has one published target and one failed target
- **THEN** the post reports both states separately and does not report itself as fully published

### Requirement: Posts can be edited and cancelled before publishing
A target in the state `draft`, `scheduled`, `failed` or `needs_attention` SHALL be editable, reschedulable and cancellable. A target in the state `publishing`, `processing`, `published` or `partial` SHALL NOT be editable.

#### Scenario: Reschedule
- **WHEN** the scheduled time of a scheduled post is changed
- **THEN** every target not yet started uses the new time

#### Scenario: Edit while publishing
- **WHEN** an edit is requested for a target that is in the state `publishing`
- **THEN** the edit is rejected with an error that names the target and its state

#### Scenario: Cancel
- **WHEN** a scheduled post is cancelled
- **THEN** its unstarted targets become `cancelled` and are never published

### Requirement: Times are unambiguous
A scheduled time given through the API or CLI SHALL carry a UTC offset. A time without an offset SHALL be rejected. The composer SHALL show and accept times in the instance's configured time zone.

#### Scenario: Time without offset
- **WHEN** a post is scheduled for `2027-01-10T08:00:00` with no offset
- **THEN** the request is rejected with an error that asks for an offset and shows an example

### Requirement: Editing part of a post
Sendcast SHALL let a caller change the time, shared text, files, and one account's text, options and comment of posts that have not started, leaving everything not named as it is. All edits of one call SHALL be saved together, or none.

#### Scenario: Swapping a file
- **WHEN** an edit swaps file A for file B in a scheduled post
- **THEN** B replaces A in the shared content and in every account's own content, and the time, texts, options and state stay

#### Scenario: One bad edit
- **WHEN** one of several edits has a problem
- **THEN** no post is changed and the problem's path names the edit

#### Scenario: An older version
- **WHEN** an edit gives a revision and the post changed since
- **THEN** it is refused with `stale_revision`

### Requirement: A started post is never rescheduled by a save
Sendcast SHALL NOT write a save when the state of one of the post's targets changed while the save was being checked.

#### Scenario: Publishing starts during the check
- **WHEN** the scheduler starts a target while a change to its post is being checked
- **THEN** the save is refused with `post_moved_on` and the target is published once
