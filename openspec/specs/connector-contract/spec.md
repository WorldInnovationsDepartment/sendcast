# connector-contract Specification

## Purpose
Defines the one contract every connector follows, so that a new platform can be added in one place and the composer, validation, API and CLI pick it up without further work.

## Requirements

### Requirement: Every connector declares what it accepts
Each connector SHALL publish a declaration with: its identifier and display name, its login type and the fields that login needs, its text limits, its media rules (kinds, counts, sizes, formats), whether it supports a chain of posts, and its options with their types, allowed values and help text.

#### Scenario: List connectors
- **WHEN** the connectors are listed through the API or CLI
- **THEN** each connector's full declaration is returned in a machine-readable form

#### Scenario: Declaration is complete
- **WHEN** a connector is registered whose declaration lacks a required part
- **THEN** the program fails its tests and does not build a release

### Requirement: Validation derives from the declaration
The system SHALL validate each target against its connector's declaration and the connector's own checks before a post can be scheduled. The same validation SHALL be used by the composer, the API and the CLI.

#### Scenario: Text too long
- **WHEN** a target's text exceeds its connector's text limit
- **THEN** validation returns an error for that target with the limit and the actual length

#### Scenario: Unknown option
- **WHEN** a target carries an option its connector does not declare
- **THEN** validation returns an error that names the option and lists the valid ones

#### Scenario: Same result everywhere
- **WHEN** the same post is validated through the composer and through the API
- **THEN** both report the same problems

### Requirement: The composer derives its fields from the declaration
The composer SHALL show a connector's options, counters and media rules from its declaration alone. Adding a connector SHALL NOT require changes to the composer.

#### Scenario: Connector with extra fields
- **WHEN** a target of a connector that declares "title" and "slug" options is selected
- **THEN** the composer shows title and slug fields for that target only

### Requirement: Connectors are isolated from each other
A failure inside one connector SHALL NOT stop the scheduler or affect targets of other connectors.

#### Scenario: Connector fails unexpectedly
- **WHEN** a connector fails with an unexpected internal error while publishing
- **THEN** that target becomes `failed` with the error recorded, and other targets continue

### Requirement: Publishing reports progress and a result
A connector SHALL report progress while publishing (uploading, processing) and SHALL finish with either the identifier and address of the published item or an error classified as temporary, invalid, credentials or unknown.

#### Scenario: Classified error
- **WHEN** a platform answers with a rate-limit response
- **THEN** the connector reports a temporary error, and the scheduler retries

### Requirement: A connector can be added without changing others
Adding a connector SHALL consist of the connector itself, its registration and its tests. Existing connectors, stored posts and stored accounts SHALL keep working unchanged.

#### Scenario: New connector added
- **WHEN** a new connector is added and registered
- **THEN** it appears in the connector list, the composer and the connection flow, and all existing tests still pass

### Requirement: Connectors are testable without the real platform
Each connector SHALL be exercisable from end to end against a local stand-in for its platform, covering connection, validation, publishing, a temporary failure and a credentials failure.

#### Scenario: Offline test run
- **WHEN** the test suite runs with no network access
- **THEN** every connector's publishing path is exercised against its stand-in

### Requirement: Every connector declares whether it is verified
Each connector's declaration SHALL carry a verification label: verified, when real posts published from a Sendcast instance are recorded in its guide, or unverified, when it is built from the platform's documentation and the studied references and passes its stand-in tests.

#### Scenario: Label listed
- **WHEN** the connectors are listed through the API or CLI
- **THEN** each connector's verification label is part of its declaration

#### Scenario: New connector
- **WHEN** a connector is added without real posts recorded
- **THEN** it is labelled unverified

### Requirement: Every connector names the references it was checked against
Each connector's declaration SHALL list the reference implementations read to confirm the platform's behaviour, with the version or date read, or SHALL list none.

#### Scenario: Reference listed
- **WHEN** the Bluesky connector's declaration is read
- **THEN** it names the Postiz and siar files read for it and when they were read

### Requirement: Every connector declares the platform hosts it calls
Each connector's declaration SHALL list the platform API hosts it sends requests to. A connector whose platform runs on an address the person enters SHALL declare that it calls the entered address.

#### Scenario: Hosts listed
- **WHEN** the Threads connector's declaration is read
- **THEN** it lists the Threads API host

### Requirement: Russian platforms are never registered
The system SHALL NOT include a connector for VKontakte, Odnoklassniki, Dzen, Rutube, Mail.ru, Yandex or any other Russian platform. A connector whose identifier, name, declared hosts or developer portal belongs to such a platform, or to the `.ru` or `.su` domains, SHALL fail the test suite.

#### Scenario: Banned host
- **WHEN** a connector declaring the host `api.vk.com` is registered
- **THEN** the test suite fails and names the connector and the banned host

#### Scenario: Entered addresses are not filtered
- **WHEN** a person connects a Mastodon account on a server address they enter
- **THEN** the address is not checked against the banned list

### Requirement: Several connectors can share one developer app
A connector SHALL be able to declare a developer app family. Connectors of one family SHALL use one set of app keys; a connector without a family SHALL use keys of its own.

#### Scenario: Family listed
- **WHEN** the Facebook Page and Instagram through a Facebook Page declarations are read
- **THEN** both name the same app family

### Requirement: An option can take its values from the platform
A connector SHALL be able to mark an option whose allowed values come from the platform for a given account, and SHALL return those values as value and label pairs when asked.

#### Scenario: Values for an account
- **WHEN** a Pinterest account's board values are asked for
- **THEN** the account's boards are returned with their ids and names

#### Scenario: Value not among them
- **WHEN** a target's board is not one of the account's boards and the account's credentials are available
- **THEN** validation fails, names the option and lists the valid values

#### Scenario: Platform unreachable
- **WHEN** the values cannot be fetched
- **THEN** a value entered by hand is kept, and validation reports that it could not be checked

#### Scenario: Values that only suggest
- **WHEN** a connector marks an option's platform values as suggestions, because the platform accepts values beyond the account's list (a Lemmy community on another server, a subreddit the account has not joined)
- **THEN** the composer offers the values and also accepts a typed one, and validation does not refuse a value outside the list

### Requirement: A connector can ask the person to choose among found accounts
A connector SHALL be able to declare that a login which finds several accounts is followed by a choice of which accounts to save.

#### Scenario: Choice declared
- **WHEN** the Facebook Page connector's declaration is read
- **THEN** it says that the person chooses among found accounts

### Requirement: Every connector declares its analytics support
Each connector's declaration SHALL state its analytics support: automatic collection, export import, both, or none. With automatic collection, it SHALL also state the permissions collection needs and whether collection costs money. With export import, it SHALL name the export it accepts.

#### Scenario: Connector without analytics
- **WHEN** the Telegram connector's declaration is read
- **THEN** its analytics support is none and no analytics switch is shown for its accounts

#### Scenario: Paid collection declared
- **WHEN** the X connector's declaration is read
- **THEN** it declares automatic collection that costs money

### Requirement: Analytics support can be added without changing other connectors
Adding analytics to a connector SHALL consist of that connector's analytics code, its declaration and its tests. Connectors without analytics SHALL need no change.

#### Scenario: One connector gains analytics
- **WHEN** analytics are added to one connector
- **THEN** no other connector's code changes

### Requirement: Analytics are testable without the real platform
Each connector with automatic collection SHALL be exercisable against a local stand-in for its platform. The tests SHALL cover discovering posts, collecting numbers, a missing permission and a temporary failure. Each connector with export import SHALL be tested against a sample export containing no personal data.

#### Scenario: Missing permission
- **WHEN** the stand-in refuses an analytics request for a missing permission
- **THEN** the account shows "reconnect to collect analytics"

### Requirement: A connector can take comments under its own posts
A connector SHALL be able to declare that it takes comments, with the comment's longest text and how it is counted, and post a comment under a post it published, saving progress before the request that makes it public. A connector without that declaration SHALL need no change and SHALL be listed as taking no comments.

#### Scenario: Connector listing
- **WHEN** an agent runs `list-connectors`
- **THEN** X, LinkedIn, LinkedIn Company Page and YouTube each show their comment rules, and Telegram shows none

#### Scenario: Stand-in platform
- **WHEN** the fake connector's comment is posted against its local stand-in
- **THEN** the stand-in receives the comment for the post's id, and the comment records the id and address it returned
