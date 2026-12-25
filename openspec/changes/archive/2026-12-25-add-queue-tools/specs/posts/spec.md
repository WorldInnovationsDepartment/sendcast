## ADDED Requirements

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
