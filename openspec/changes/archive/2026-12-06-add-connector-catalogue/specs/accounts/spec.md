# Spec Delta

## ADDED Requirements

### Requirement: App keys are entered once per shared developer app
For connectors that share a developer app, the system SHALL store one set of app keys for the family, SHALL use it for every connector of the family, and SHALL name every affected connector before keys are changed.

#### Scenario: Keys reused
- **WHEN** the Meta app keys are saved while connecting Facebook and a Threads connection is started later
- **THEN** the Threads login starts without asking for app keys

#### Scenario: Keys changed
- **WHEN** a person replaces the Meta app's secret
- **THEN** the form lists Facebook Page, both Instagram connectors and Threads as affected before saving

#### Scenario: Existing keys kept
- **WHEN** an instance with LinkedIn and X app keys saved before this change is upgraded
- **THEN** those keys keep working without being entered again

### Requirement: The person chooses which found accounts to save
When a connector declares a choice and a login finds more than one account, the system SHALL hold the found accounts, encrypted, for at most 15 minutes and SHALL save only the accounts the person chooses.

#### Scenario: Choose two of five
- **WHEN** a login finds five Pages and the person chooses two
- **THEN** two accounts are saved and the other three are discarded with their credentials

#### Scenario: Choice not made in time
- **WHEN** the person does not choose within 15 minutes
- **THEN** the found accounts and their credentials are deleted and the person must log in again

#### Scenario: Only one account found
- **WHEN** a login finds exactly one account
- **THEN** it is saved without a choice

### Requirement: Accounts of unverified connectors say so
The system SHALL show an account's connector verification label in its account details, so the person knows the connector has not yet been confirmed with real posts.

#### Scenario: Unverified connector account
- **WHEN** a person opens a connected Bluesky account
- **THEN** it shows that the Bluesky connector is not yet verified in Sendcast and links to the guide
