# instance-access Specification

## Purpose

Defines how a person starts their own Sendcast instance, how they and their agents sign in, how the instance is reached over a network, and which security limits the first version has.

## Requirements

### Requirement: A fresh setup link can be printed on demand
`sendcast setup-link` SHALL print a new one-time setup link for the local data folder while setup is not finished, which makes any earlier link stop working. Once setup is finished, it SHALL fail with an error that says so and SHALL NOT print a link.

#### Scenario: Before setup
- **WHEN** the owner runs `sendcast setup-link` on an instance whose setup is not finished
- **THEN** it prints a link built from the public address, the link opens the setup page, and the link printed at start no longer works

#### Scenario: After setup
- **WHEN** the owner runs `sendcast setup-link` after setting a password
- **THEN** it exits non-zero with an error saying setup is already done, and prints no link

#### Scenario: No instance in the data folder
- **WHEN** `sendcast setup-link` runs and the data folder holds no database, for example on a machine with a system install
- **THEN** it creates nothing, exits non-zero, and its hint names the data folder it looked in and, for a system install, `sudo journalctl -u sendcast`

### Requirement: The binary reads its own settings file
Sendcast SHALL read settings from `~/.config/sendcast/env` (or `$XDG_CONFIG_HOME/sendcast/env`) when that file exists. A variable set in the process environment SHALL take precedence over the file. The service and commands run from a shell SHALL therefore see the same settings.

#### Scenario: Public address from the file
- **WHEN** the settings file sets `SENDCAST_PUBLIC_URL` and the owner runs `sendcast setup-link` from a shell
- **THEN** the link uses that public address

#### Scenario: Environment wins
- **WHEN** a variable is set both in the file and in the process environment
- **THEN** the value from the environment is used

#### Scenario: Unreadable line
- **WHEN** a line in the settings file is not `NAME=value`, a comment or blank
- **THEN** Sendcast exits with an error naming the file and line
