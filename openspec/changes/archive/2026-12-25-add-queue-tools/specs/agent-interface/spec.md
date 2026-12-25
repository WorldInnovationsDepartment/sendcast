## ADDED Requirements

### Requirement: Short queue listing
Sendcast SHALL list coming posts in short rows, soonest first, with search and pages.

#### Scenario: A full queue
- **WHEN** 120 posts are scheduled and an agent asks for the queue
- **THEN** it gets 50 rows in under 20 kB, the total, and the offset of the next page

### Requirement: Looking ahead
Sendcast SHALL report scheduled posts that would not go out and likely mistakes, without changing anything, and show those that need no platform request on the first screen.

#### Scenario: A login that ends first
- **WHEN** an account's login ends before one of its scheduled posts and cannot renew itself
- **THEN** the check reports a problem that names the post
