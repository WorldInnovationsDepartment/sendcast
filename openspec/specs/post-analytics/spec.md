# post-analytics Specification

## Purpose
Brings the performance of a person's posts on every connected platform into one place: which posts exist on each account, how their numbers grew over time, and how the account itself is doing, collected automatically where the platform allows and imported from the platform's export where it does not.

## Requirements

### Requirement: Every post on an account is tracked
For each account whose connector supports analytics, the system SHALL track the account's posts published within the tracking window (90 days before analytics started for that account, and every post after), whether or not Sendcast published them.

#### Scenario: Post made directly on the platform
- **WHEN** a person posts a video directly on YouTube on an account with analytics on
- **THEN** the video appears among that account's tracked posts after the next discovery

#### Scenario: Older post outside the window
- **WHEN** analytics starts for an account that has a post from 200 days ago
- **THEN** that post is not tracked

### Requirement: Tracked posts are linked to Sendcast targets
A tracked post whose platform identifier equals a published target's result SHALL be linked to that target and shown as published by Sendcast. A target published after its post was already tracked SHALL be linked when it is published.

#### Scenario: Post published by Sendcast
- **WHEN** a target on X is published and X's posts are discovered later
- **THEN** the tracked post carries a link to the Sendcast post and shows it was published from Sendcast

### Requirement: Numbers are kept as snapshots
Each time numbers are collected or imported for a post, the system SHALL store a snapshot with the time taken, its source (collected or imported) and the numbers, and SHALL keep earlier snapshots.

#### Scenario: Growth over time
- **WHEN** a post has snapshots taken at 1 hour, 1 day and 7 days
- **THEN** the post's view shows all three with their times

### Requirement: Common numbers have the same names on every platform
Snapshots SHALL use these names where the platform provides them: views, reach, reactions, comments, shares and saves. Numbers a platform does not provide SHALL be absent, not zero. Platform-specific numbers SHALL be kept under their own names alongside.

#### Scenario: Platform without reach
- **WHEN** an X post's numbers are shown
- **THEN** reach is shown as not available rather than 0

#### Scenario: Platform-specific number
- **WHEN** a YouTube video's numbers are collected
- **THEN** its watch time is kept next to the common numbers

### Requirement: Posts are checked on a schedule that thins out with age
The system SHALL collect a tracked post's numbers about 1 hour, 1 day, 3 days, 7 days, 30 days and 90 days after its publish time, and SHALL stop collecting after the 90-day check. A post found later than one of these points SHALL be checked at its next point.

#### Scenario: Post found 10 days after publishing
- **WHEN** a post is discovered 10 days after it was published
- **THEN** it is checked once on discovery, then at 30 and 90 days, then no more

### Requirement: Each account's new posts are discovered daily
The system SHALL look for new posts on each account with automatic analytics once a day, and right after Sendcast publishes a target to that account.

#### Scenario: Published from Sendcast
- **WHEN** Sendcast publishes a target to an Instagram account
- **THEN** the post is tracked without waiting for the daily discovery

### Requirement: Account numbers are kept per day
The system SHALL keep account-level numbers per day where the platform provides them, at least the follower count, with the source of each value.

#### Scenario: Follower history
- **WHEN** an account's analytics have been collected for 30 days
- **THEN** its follower count is available for each of those days

### Requirement: Analytics can be turned on and off per account
Each account whose connector supports automatic collection SHALL have an analytics switch. The switch SHALL default to on, unless the connector declares that collection costs money. Turning it off SHALL stop collection and keep the stored numbers.

#### Scenario: Turned off
- **WHEN** a person turns analytics off for an account
- **THEN** no further requests for its analytics are sent and its past snapshots remain visible

### Requirement: An account missing analytics permission says so
When an account was connected without the permission its connector needs for analytics, the system SHALL show "reconnect to collect analytics" for that account. It SHALL keep its publishing state unchanged and SHALL send no analytics requests for it.

#### Scenario: Instagram connected before analytics existed
- **WHEN** an Instagram account connected without the insights permission is viewed
- **THEN** it shows "reconnect to collect analytics" and still publishes normally

### Requirement: Collection never delays publishing
Analytics collection SHALL NOT take a publishing slot or delay a due target. A failure while collecting SHALL affect only that account's analytics.

#### Scenario: Collection running when a target is due
- **WHEN** a target becomes due while analytics are being collected
- **THEN** the target starts publishing within the usual 30 seconds

### Requirement: Collection failures are reported, not hidden
A collection that fails SHALL be retried at the next scheduled point. After three failures in a row, the account's analytics SHALL show the last error and when it happened. A credentials failure SHALL use the same renewal and reconnect flow as publishing.

#### Scenario: Platform down
- **WHEN** collection for an account fails three times in a row with a server error
- **THEN** the account's analytics show the last error and its time

### Requirement: Platform exports can be imported
For a connector that declares export import, the system SHALL accept the platform's export file for one account. It SHALL add its posts, snapshots and daily account numbers, and SHALL report how many posts it matched, added and skipped.

#### Scenario: Export imported
- **WHEN** a LinkedIn export is imported for a LinkedIn account
- **THEN** the result says how many posts were matched to Sendcast targets, how many were added as new tracked posts, and how many rows were skipped with the reason

### Requirement: Importing the same file twice changes nothing
The system SHALL recognise a file it has already imported for the account and SHALL report it as already imported without adding data.

#### Scenario: Same file again
- **WHEN** the same export file is imported a second time for the same account
- **THEN** no snapshots are added and the result says the file was already imported and when

### Requirement: Unreadable exports are refused with the reason
The system SHALL refuse a file that is not the expected export, say which part was missing or unreadable, and SHALL add no data from it.

#### Scenario: Wrong file
- **WHEN** a spreadsheet without the expected sheets is imported
- **THEN** the import fails, names the sheets it expected and adds nothing

### Requirement: The Performance screen shows posts across accounts
The web screens SHALL include a Performance screen. It SHALL list tracked posts with their account, publish date, a short excerpt and their latest common numbers, filterable by account, group and period and sortable by any number.

#### Scenario: Filter by group
- **WHEN** the person picks the group "Personal" and the last 30 days
- **THEN** only posts of that group's accounts published in the last 30 days are listed

### Requirement: Account totals are shown for the period
For the chosen period, the Performance screen SHALL show per account the followers at the end, the change in followers, and the sum of each common number over the posts published in the period.

#### Scenario: Period totals
- **WHEN** the last 30 days are selected
- **THEN** each account shows its follower change and total views, reactions, comments and shares over its posts from that period

### Requirement: A post's numbers can be seen over time
Opening a tracked post SHALL show every snapshot with its time and source, a link to the post on the platform, and a link to the Sendcast post when there is one.

#### Scenario: Open a post
- **WHEN** a tracked post is opened
- **THEN** its snapshots are listed oldest first with time, source and numbers

### Requirement: Analytics operations are available to agents
Listing tracked posts, showing one post with its snapshots, listing account numbers, importing an export, and collecting an account now SHALL be operations available through the CLI and the API, like every other operation.

#### Scenario: Agent lists top posts
- **WHEN** an agent runs the list operation for the last 7 days sorted by views
- **THEN** it receives JSON with each post's account, URL, publish time and latest numbers, and the Sendcast post id and target id when Sendcast published it

### Requirement: Collecting now is available on request
The system SHALL allow a person or agent to request collection for an account right away. The request SHALL be refused, with the time the next collection is allowed, if the account was collected less than 15 minutes earlier.

#### Scenario: Collected recently
- **WHEN** collection is requested for an account collected 5 minutes ago
- **THEN** the request is refused and says when the next collection is allowed
