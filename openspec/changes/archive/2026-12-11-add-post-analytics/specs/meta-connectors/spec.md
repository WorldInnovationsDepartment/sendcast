# Spec Delta

## ADDED Requirements

### Requirement: Instagram asks for the insights permission
Both Instagram connectors SHALL request the platform's insights permission along with their publishing permissions. An account connected without it SHALL keep publishing and SHALL show "reconnect to collect analytics".

#### Scenario: Account connected before analytics
- **WHEN** an Instagram account whose login lacks the insights permission is viewed
- **THEN** it shows "reconnect to collect analytics", and reconnecting grants it

### Requirement: Instagram numbers are chosen by media type
The Instagram connectors SHALL discover the account's feed posts and reels. They SHALL collect views, reach, reactions (likes), comments, shares and saves for each. Reels SHALL also have average and total watch time collected.

#### Scenario: Reel collected
- **WHEN** a reel is checked
- **THEN** its snapshot holds the common numbers and its average and total watch time

#### Scenario: Album item
- **WHEN** an album is checked
- **THEN** numbers are collected for the album as one post, not for its items

### Requirement: Instagram account numbers are collected daily
The Instagram connectors SHALL collect the daily follower count and daily reach of the account.

#### Scenario: Daily follower count
- **WHEN** an Instagram account's analytics run on a day
- **THEN** that day's follower count is stored

### Requirement: Instagram's late and missing numbers are handled
Snapshots taken within 48 hours of publishing SHALL be marked as possibly incomplete. A number Instagram withholds because it is too small SHALL be stored as absent, not as an error.

#### Scenario: Number withheld
- **WHEN** Instagram refuses a number because the value is too small to report
- **THEN** the snapshot is stored with that number absent and the collection succeeds
