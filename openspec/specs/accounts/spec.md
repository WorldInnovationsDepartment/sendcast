# accounts Specification

## Purpose
Defines how a person connects their social and site accounts to Sendcast, how the credentials are kept, and how the person is guided through each platform's setup.

## Requirements

### Requirement: Accounts are connected through their connector's login type
The system SHALL connect an account through the login type its connector declares: a browser login with the platform (OAuth) or credentials the person enters. One login SHALL store every account it grants access to.

#### Scenario: Browser login
- **WHEN** a person starts a connection for an OAuth connector and approves it on the platform
- **THEN** the account appears in the account list with its name and picture

#### Scenario: Entered credentials
- **WHEN** a person enters credentials for a connector that takes them
- **THEN** the credentials are checked against the platform before the account is saved

#### Scenario: Wrong credentials
- **WHEN** the entered credentials are rejected by the platform
- **THEN** the account is not saved, and the error says which field is wrong

### Requirement: Platform app keys are entered in Sendcast
The system SHALL let the person enter the developer app keys of each OAuth platform in Sendcast itself, without editing files or restarting, and SHALL check them when a connection is started.

#### Scenario: Keys entered
- **WHEN** a person saves the app keys of a platform
- **THEN** connections to that platform can be started without a restart

#### Scenario: Keys missing
- **WHEN** a connection is started for a platform that has no app keys
- **THEN** the person is shown the setup steps for that platform and no login is attempted

### Requirement: The connection flow guides the person
For each connector, the system SHALL show the steps to prepare the platform side, including the exact redirect address to register and the permissions to request. When a connection fails, the system SHALL show the platform's reason and the step to fix.

#### Scenario: Redirect address shown
- **WHEN** a person opens the setup for an OAuth connector
- **THEN** the exact redirect address for this instance is shown, ready to copy

#### Scenario: Redirect address mismatch
- **WHEN** the platform rejects a login because the redirect address is not registered
- **THEN** the person sees which address to register and where

### Requirement: Credentials are encrypted at rest
The system SHALL encrypt access tokens, refresh tokens, app secrets and entered credentials before storing them. The system SHALL NOT return them through any interface or write them to logs.

#### Scenario: Database inspected
- **WHEN** the database file is read without the instance's secret key
- **THEN** no token, app secret or entered credential can be read

#### Scenario: Account listed
- **WHEN** accounts are listed through the API or CLI
- **THEN** no token or secret appears in the result

### Requirement: Tokens are refreshed before they expire
For accounts with a refresh token, the system SHALL refresh the access token before it expires and SHALL save a replaced refresh token. For accounts without one, the system SHALL warn the person before the token expires.

#### Scenario: Refresh before expiry
- **WHEN** an access token with a refresh token is close to its expiry
- **THEN** it is refreshed without any action by the person

#### Scenario: No refresh token
- **WHEN** an account's token expires in less than 7 days and it has no refresh token
- **THEN** the account is shown as "reconnect soon" with the expiry date

### Requirement: Accounts report their health
Each account SHALL report one of these states: `ok`, `reconnect_soon` or `reconnect_required`. The system SHALL allow an account to be checked against its platform on request.

#### Scenario: Check account
- **WHEN** an account check is requested
- **THEN** the system calls the platform and reports whether the credentials still work

### Requirement: Accounts can be disconnected
The system SHALL allow an account to be disconnected. Disconnecting SHALL delete its stored credentials, cancel its unstarted targets and keep the history of its published targets.

#### Scenario: Disconnect with scheduled posts
- **WHEN** an account with scheduled targets is disconnected
- **THEN** the person is told how many targets will be cancelled and confirms before anything is removed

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
