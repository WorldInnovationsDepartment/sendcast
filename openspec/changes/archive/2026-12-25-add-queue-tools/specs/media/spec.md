## ADDED Requirements

### Requirement: Upload links for several files
An upload link SHALL accept as many files as it was made for, from 1 (the default) to 100, within its 15 minutes.

#### Scenario: Three files
- **WHEN** a link is made for three files
- **THEN** three uploads succeed and a fourth is refused
