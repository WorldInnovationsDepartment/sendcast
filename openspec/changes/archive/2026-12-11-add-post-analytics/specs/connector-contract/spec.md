# Spec Delta

## ADDED Requirements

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
