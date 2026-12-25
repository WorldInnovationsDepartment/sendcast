# post-comments Specification

## Purpose
Lets a target carry a comment that its account posts under its own published post, with links to the other targets of the same post that are filled in once those targets are published.

## Requirements

### Requirement: A target can carry a comment
A target SHALL accept an optional comment with non-empty text, given as `comment.text` on the target in every interface. The comment SHALL be saved, validated, edited and cancelled together with its target, and a target without a comment SHALL behave as before.

#### Scenario: Comment saved with the post
- **WHEN** a post is scheduled with an X target whose comment text is "Full story on my site"
- **THEN** `get-post` shows the X target with that comment in state `waiting`

#### Scenario: Empty comment
- **WHEN** a target's comment text is empty or only spaces
- **THEN** validation fails at `targets[<account>].comment.text` and says a comment needs text

#### Scenario: Comment changed after publishing
- **WHEN** a post is saved again with a different comment, or a new one, for a target that is already published and whose comment is not posting or posted
- **THEN** the comment is replaced (or added, or removed) and waits again, and the published target is untouched

#### Scenario: Posted comment changed
- **WHEN** a post is saved again with a different comment for a target whose comment is `posting` or `posted`
- **THEN** the save is refused with `comment_not_editable` at `targets[<account>].comment`

#### Scenario: Mistyped link
- **WHEN** a comment contains `{link:` that is not a whole link (for example `{link: git_site}`), or a post's own text contains a link
- **THEN** validation fails with `comment_link_malformed` at the comment, or `link_outside_comment` at the part's text

### Requirement: Only connectors that take comments accept one
A comment SHALL be accepted only for a target whose connector declares that it takes comments. Validation SHALL check the comment text against that declaration's length and counting.

#### Scenario: Connector without comments
- **WHEN** a Telegram target carries a comment
- **THEN** validation fails at `targets[<account>].comment` and names the platforms that take comments

#### Scenario: Comment too long
- **WHEN** a LinkedIn target's comment is longer than LinkedIn's comment limit
- **THEN** validation fails and reports the limit and the counted length

### Requirement: A comment can link to another target of the same post
Comment text SHALL accept `{link:<ref>}`, where `<ref>` is the account id of another target of the same post, or a connector id that exactly one other target of the post uses. When the comment is posted, each link SHALL be replaced with the published address of that target.

#### Scenario: Link to the site article
- **WHEN** an X target's comment is "Full story: {link:git_site}" and the post's site target is published at `https://site.example/2027/01/story/`
- **THEN** the reply posted on X reads "Full story: https://site.example/2027/01/story/"

#### Scenario: Unknown or ambiguous link
- **WHEN** a comment links to an account that is not a target of the post, or to a connector id that two targets of the post use
- **THEN** validation fails, names the link, and lists the targets it can link to

#### Scenario: Link to itself
- **WHEN** a comment links to its own target
- **THEN** validation fails and says a comment cannot link to its own post

### Requirement: Links count with an assumed length
Validation SHALL count a link in a comment as the platform counts an address whose length is not known yet: 23 characters on X, and 100 characters on platforms that count characters.

#### Scenario: X comment with a link
- **WHEN** an X comment is "Read it: {link:git_site}"
- **THEN** its counted length is 32 (9 for "Read it: " and 23 for the link)

### Requirement: A comment is posted after its post and every linked post are published
A comment SHALL wait until its own target is published and every target it links to is published, then SHALL be posted as soon as possible. While it waits, it SHALL say which targets it waits for.

#### Scenario: The site publishes later
- **WHEN** the X target is published and the linked site target is still publishing
- **THEN** the comment stays `waiting` and names the site target, and is posted once the site target is published

#### Scenario: No links
- **WHEN** a target with a comment that has no links is published
- **THEN** the comment is posted right after

#### Scenario: The site's page is not built yet
- **WHEN** a linked target's connector says its published address answers only after a while (a site built after the commit) and the address does not answer yet
- **THEN** the comment stays `scheduled` without using an attempt and says it waits for that address, checks again every minute, and fails after 30 minutes saying the page did not answer

#### Scenario: Linked target failed
- **WHEN** a linked target fails
- **THEN** the comment keeps waiting and says the linked target failed and can be retried, and is posted if that retry publishes it

### Requirement: A comment is cancelled with its post or a linked post
A comment SHALL be cancelled when its own target or a target it links to is cancelled, and SHALL record which target's cancellation caused it.

#### Scenario: Linked target cancelled
- **WHEN** the site target a comment links to is cancelled
- **THEN** the comment becomes `cancelled` with a reason naming the site target

### Requirement: Each comment reports its state
Each comment SHALL report one of `waiting`, `scheduled`, `posting`, `posted`, `failed`, `needs_attention` or `cancelled`. It SHALL also report its attempts, and once posted its platform id, address and time. A failed or stuck comment SHALL give a reason. A comment's state SHALL never change its target's state.

#### Scenario: Comment refused by the platform
- **WHEN** the platform refuses a comment with a permanent error
- **THEN** the comment is `failed` with the platform's reason, and its target stays `published`

#### Scenario: Comment posted
- **WHEN** a comment is posted
- **THEN** it is `posted` with the platform's id, its address and the time it was posted

### Requirement: A comment is never posted twice
A comment's progress SHALL be saved before the request that posts it. If the instance stops after that request was sent and before its answer was saved, or the answer to that request is lost (a timeout or broken connection after it left), the comment SHALL become `needs_attention` instead of being posted again. Only an answer from the platform, or a failure before the request left, allows another attempt.

#### Scenario: Answer lost after sending
- **WHEN** the connection breaks after the comment request was sent
- **THEN** the comment is `needs_attention` and is not sent again until someone retries it

#### Scenario: Restart during the comment request
- **WHEN** the service restarts after a comment request was sent and before its answer was saved
- **THEN** the comment is `needs_attention` and says to check the post before retrying

### Requirement: Only the attempt holding a comment records its outcome
Every write about a comment's attempt (progress, heartbeat, outcome) SHALL be conditional on that attempt's own claim, so a stale task cannot record an outcome after its claim was taken back.

#### Scenario: Stale task after a suspend
- **WHEN** a comment's claim ran out while the machine slept, the comment was claimed again, and the first task then finishes
- **THEN** the first task's outcome is not recorded, and the comment's state is the second attempt's

### Requirement: Comment failures are retried or reported like publishing failures
A temporary failure SHALL be retried with increasing waits up to the publishing attempt limit. A refused credential SHALL trigger one refresh and one repeat, then mark the account for reconnection and the comment `needs_attention`. A platform still processing the post SHALL be asked again until the connector's processing limit.

#### Scenario: Rate limited
- **WHEN** the platform answers a comment with a rate limit
- **THEN** the comment is `scheduled` again after the wait the platform asked for

#### Scenario: Video still processing
- **WHEN** YouTube is still processing the video when its comment is due
- **THEN** the comment is tried again later and is posted once processing ends

### Requirement: A failed comment can be retried on request
An operation `retry-comment` SHALL take a target id and post that target's `failed` or `needs_attention` comment again with fresh attempts. It SHALL refuse a comment in any other state, and the composer SHALL offer the same action.

#### Scenario: Retry after fixing the cause
- **WHEN** a person runs `sendcast retry-comment --target-id tgt_123` for a failed comment
- **THEN** the comment is posted again, or waits again if a linked target is not published

#### Scenario: Retry a posted comment
- **WHEN** `retry-comment` is given a target whose comment is `posted`
- **THEN** it is refused and says only failed or needs-attention comments can be retried
