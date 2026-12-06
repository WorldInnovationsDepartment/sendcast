# Spec Delta

## Purpose

Defines the one contract every connector follows, so that a new platform can be added in one place and the composer, validation, API and CLI pick it up without further work.

## ADDED Requirements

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
