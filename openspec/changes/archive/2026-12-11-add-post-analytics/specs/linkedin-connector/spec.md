# Spec Delta

## ADDED Requirements

### Requirement: The LinkedIn creator analytics export is imported
The LinkedIn connector SHALL accept LinkedIn's creator analytics export (XLSX) for a personal profile. It SHALL read its sheets by name and columns by header text, not by position, and SHALL ignore the demographics sheets.

#### Scenario: Export with all sheets
- **WHEN** an export containing DISCOVERY, ENGAGEMENT, MOST RECENT POSTS, TOP POSTS and FOLLOWERS is imported
- **THEN** per-post snapshots, daily impressions and engagements, daily new followers and the total follower count are added

#### Scenario: Demographics present
- **WHEN** the export contains AUDIENCE DEMOGRAPHICS and CONTENT DEMOGRAPHICS sheets
- **THEN** nothing from those sheets is stored

### Requirement: Export posts are matched by their LinkedIn identifier
The importer SHALL take the numeric identifier from each post address, matching the `share-`, `ugcPost-` or `activity-` part. It SHALL match it to the account's tracked posts and published targets, and SHALL add a new tracked post when nothing matches.

#### Scenario: Post published by Sendcast
- **WHEN** the export lists a post whose address contains the identifier of a target Sendcast published
- **THEN** its snapshot is attached to that target's tracked post

#### Scenario: Post made on LinkedIn
- **WHEN** the export lists a post Sendcast never published
- **THEN** a new tracked post is added with its address, publish date and type

### Requirement: Full and partial post rows are both used
A post in MOST RECENT POSTS SHALL get a snapshot with every number the sheet provides. A post that appears only in TOP POSTS SHALL get a snapshot with only the numbers that sheet gives (impressions, or engagements), and its missing numbers SHALL be absent.

#### Scenario: Post only in top posts
- **WHEN** a post appears only in the TOP POSTS impressions table
- **THEN** its snapshot holds views and no other common numbers

### Requirement: Export values are read in LinkedIn's formats
The importer SHALL read dates written as month/day/year, percentages, durations such as `12m 20s`, and empty cells as absent. A value it cannot read SHALL skip only that value and be counted in the import result.

#### Scenario: Watch time
- **WHEN** a video row has watch time `12m 20s`
- **THEN** the snapshot holds a watch time of 740 seconds
