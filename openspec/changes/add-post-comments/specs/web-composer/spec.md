# Spec Delta

## ADDED Requirements

### Requirement: Write a comment for each target
Each target card whose connector takes comments SHALL offer a comment field with its own counter, problems and warnings, and an "Insert link to …" button for every other selected account. Cards of connectors without comments SHALL show no comment field.

#### Scenario: Link the X comment to the site
- **WHEN** the person selects an X account and a site account, opens the X card's comment and presses "Insert link to" the site
- **THEN** `{link:<site account id>}` is inserted, the counter counts it as 23, and the preview shows the comment with the site's name in place of the link

#### Scenario: Comment problems
- **WHEN** the comment is longer than the platform allows
- **THEN** the card shows the problem under the comment field and scheduling is refused

### Requirement: The comment's state is shown with its target
An edited post's target card SHALL show its comment's state, its reason when it waits, failed or needs attention, a link to the posted comment, and a retry button for a failed or needs-attention comment. The calendar's list SHALL show the same state beside the target.

#### Scenario: Waiting for the site
- **WHEN** the X target is published and its comment waits for the site
- **THEN** the X card says the comment is waiting for the site account

#### Scenario: Retry from the composer
- **WHEN** the person presses "Retry comment" on a failed comment
- **THEN** the comment is scheduled again and the card shows its new state
