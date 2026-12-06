# account-groups Specification

## Purpose
Lets a person organise connected accounts into named groups, such as "Personal" or "Music", and address a whole group when writing a post.

## Requirements

### Requirement: Accounts can be organised into named groups
The system SHALL allow groups to be created, renamed and deleted. A group SHALL have a unique name and hold any number of accounts. An account MAY belong to several groups or to none.

#### Scenario: Create a group
- **WHEN** a group "Music" is created with a LinkedIn account and an X account
- **THEN** the group is listed with both accounts

#### Scenario: Duplicate name
- **WHEN** a second group named "Music" is created
- **THEN** the request is rejected with an error that names the existing group

#### Scenario: Account in two groups
- **WHEN** one account is added to "Personal" and to "Launches"
- **THEN** it is listed in both groups

### Requirement: A group selects its accounts when a post is written
Choosing a group in the composer SHALL select the group's accounts as the post's targets. The person SHALL be able to add or remove individual accounts afterwards.

#### Scenario: Choose a group
- **WHEN** the group "Personal" is chosen in the composer
- **THEN** its accounts are selected as targets, and no other account is selected

#### Scenario: Adjust after choosing
- **WHEN** one account is deselected after a group was chosen
- **THEN** the post has targets for the remaining accounts only

### Requirement: A group can be named as the targets of a post
The API and CLI SHALL accept a group in place of a list of accounts. The group SHALL be expanded to its accounts at the moment the post is created; later changes to the group SHALL NOT change existing posts.

#### Scenario: Post to a group
- **WHEN** a post is created with the group "Personal" as its targets
- **THEN** the post has one target for each account in the group at that moment

#### Scenario: Group changed later
- **WHEN** an account is added to a group after a post was created for that group
- **THEN** the existing post has no target for the new account

#### Scenario: Empty group
- **WHEN** a post is created for a group with no accounts
- **THEN** the request is rejected with an error that names the empty group

### Requirement: Deleting a group keeps its accounts and posts
Deleting a group SHALL NOT disconnect its accounts or change any post.

#### Scenario: Delete a group
- **WHEN** a group with scheduled posts is deleted
- **THEN** its accounts stay connected and the scheduled posts stay unchanged

### Requirement: The calendar can be filtered by group
The calendar SHALL be filterable by group, showing only posts that have a target in that group.

#### Scenario: Filter by group
- **WHEN** the calendar is filtered by the group "Music"
- **THEN** only posts with at least one target in "Music" are shown
