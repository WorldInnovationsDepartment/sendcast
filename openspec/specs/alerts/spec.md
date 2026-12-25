# alerts Specification

## Purpose
TBD - created by archiving change add-queue-tools. Update Purpose after archive.

## Requirements

### Requirement: Alerts to an address
Sendcast SHALL send a message to an address set by the owner when a post fails, an account must be reconnected, a comment is not posted, or a post due within a day cannot go out. Alerts SHALL be off until an address is set.

#### Scenario: Sent once
- **WHEN** a problem lasts
- **THEN** it is sent once, and again only after it went away and came back

#### Scenario: The address stays secret
- **WHEN** the alert settings or a delivery error are shown
- **THEN** only the address's host appears
