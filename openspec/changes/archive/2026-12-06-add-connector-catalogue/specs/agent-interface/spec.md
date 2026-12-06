# Spec Delta

## ADDED Requirements

### Requirement: An agent can list an option's platform values
The API and CLI SHALL offer an operation that returns the values of an option that comes from the platform, for a given account, as value and label pairs.

#### Scenario: Reddit flair from the CLI
- **WHEN** an agent asks for the flair values of a Reddit account for a subreddit
- **THEN** the command prints the flairs as JSON with their ids and labels

#### Scenario: Option without platform values
- **WHEN** an agent asks for values of an option whose values do not come from the platform
- **THEN** the error names the option and says its allowed values are in the connector's declaration

### Requirement: An agent can finish an account choice
The API and CLI SHALL list logins waiting for an account choice, with the found accounts' names and ids but never their credentials, and SHALL save the accounts an agent picks.

#### Scenario: Agent picks a Page
- **WHEN** a person completed a Facebook login in the browser and an agent lists waiting choices and picks one Page
- **THEN** that Page is saved as an account and the waiting choice is removed

#### Scenario: No credentials in output
- **WHEN** an agent lists waiting choices
- **THEN** the output contains no token or secret

### Requirement: Connector listings carry the verification label
The connector listing printed by the CLI and returned by the API SHALL include each connector's verification label, references and app family.

#### Scenario: List connectors
- **WHEN** an agent runs the connector listing
- **THEN** every connector in the output has a verification label
