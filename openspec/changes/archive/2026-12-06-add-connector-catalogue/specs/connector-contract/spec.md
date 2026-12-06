# Spec Delta

## ADDED Requirements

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
