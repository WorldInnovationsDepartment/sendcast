# agent-interface Specification

## Purpose
Defines how agents and scripts drive Sendcast: one set of operations offered as an HTTP API and as a CLI, with descriptions and errors an agent can act on without guessing.

## Requirements

### Requirement: One set of operations on both interfaces
Every operation SHALL be available with the same name, inputs and results through the HTTP API and the CLI. Anything a person can do in the web screens SHALL be possible through these operations.

#### Scenario: Same operation two ways
- **WHEN** a post is scheduled once through the API and once through the CLI with the same inputs
- **THEN** the two results have the same shape and the two posts are equivalent

#### Scenario: Coverage of the screens
- **WHEN** the list of operations is compared with the actions in the web screens
- **THEN** every action has an operation

### Requirement: Every operation is a CLI command that prints JSON
Each operation SHALL be a CLI command. A command SHALL print its result as JSON on standard output, print errors as JSON on standard error, and exit with a non-zero status on failure.

#### Scenario: Successful command
- **WHEN** an agent runs the command that lists accounts
- **THEN** the accounts are printed as JSON and the exit status is zero

#### Scenario: Failed command
- **WHEN** a command fails validation
- **THEN** the structured errors are printed as JSON on standard error and the exit status is non-zero

### Requirement: Operations describe themselves
The system SHALL publish, for each operation, its purpose, its inputs with types, defaults and allowed values, and an example. The CLI SHALL list all commands and print this information for one command on request. The HTTP API SHALL publish a machine-readable description of itself.

#### Scenario: Agent discovers the commands
- **WHEN** an agent asks the CLI for its list of commands
- **THEN** every operation is listed with a one-line purpose

#### Scenario: Help for one command
- **WHEN** help is requested for one CLI command
- **THEN** its inputs, defaults, allowed values and an example are printed

### Requirement: Errors say what, where and how to fix
Every error SHALL be returned in one structured form with a stable code, the path of the input it concerns when there is one, a plain message, and a hint for fixing it when one is known. One response SHALL carry all validation errors found, not only the first.

#### Scenario: Two problems at once
- **WHEN** a post is submitted with a time lacking an offset and text too long for one target
- **THEN** the response lists both errors, each with its code, input path, message and hint

#### Scenario: Unknown account
- **WHEN** a post names an account that does not exist
- **THEN** the error names the value and hints at the command that lists accounts

### Requirement: Validate without publishing
The system SHALL offer an operation that validates a post for all its targets and returns the problems and the per-target counts without saving or publishing anything.

#### Scenario: Dry run
- **WHEN** a post is validated
- **THEN** per-target lengths, limits and problems are returned, and no post is created

### Requirement: The CLI works against a running instance or the local data
The CLI SHALL act on a running instance when given its address and an API token, and on the local data directory otherwise. In local mode it SHALL NOT start a scheduler.

#### Scenario: Agent on the same machine as the instance
- **WHEN** the CLI is given the instance's local address and a token and asked to schedule a post
- **THEN** the post is scheduled in that instance and published by its scheduler

#### Scenario: Local mode
- **WHEN** the CLI runs without an instance address
- **THEN** it reads and writes the local data directory and publishes nothing by itself

### Requirement: Long text and media come from files
The CLI SHALL read a text input from a file when asked, and SHALL stage media from a file path or a web address and return an identifier to use in posts.

#### Scenario: Text from a file
- **WHEN** a post is scheduled with its text read from a file
- **THEN** the file's content becomes the post's text

#### Scenario: Stage and attach
- **WHEN** an agent stages a video from a file path and creates a post with the returned identifier
- **THEN** the post carries that video

### Requirement: Secrets stay out of agent context
No operation SHALL return access tokens, refresh tokens, app secrets, entered credentials or API tokens. The CLI SHALL take its API token from the environment or a protected file, not from a command argument.

#### Scenario: Account details
- **WHEN** an agent asks for the details of an account
- **THEN** the result has the account's name, state and expiry date and no token

#### Scenario: Token as an argument
- **WHEN** the API token is passed as a command argument
- **THEN** the CLI refuses it and says where the token belongs

### Requirement: An agent skill file ships with the project
The project SHALL include a skill file that teaches an agent the posting workflow with the CLI: list accounts and groups, stage media, validate, then schedule or publish. Every command shown in the file SHALL run as written.

#### Scenario: Skill file commands
- **WHEN** the commands in the skill file are run against a test instance
- **THEN** each one succeeds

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
