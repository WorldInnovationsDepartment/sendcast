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

### Requirement: An instance starts with one command and no other services
A new instance SHALL start from the single program with one command. It SHALL create its data directory, database and secret key on first start and SHALL need no other service to run.

#### Scenario: First start
- **WHEN** the program is started for the first time with an empty data directory
- **THEN** it creates what it needs, starts serving, and prints the address to open and a one-time setup link

#### Scenario: Second start
- **WHEN** the program is started again with the same data directory
- **THEN** it serves the existing data and prints no setup link

### Requirement: First-run setup creates the owner
The first-run setup SHALL be reachable only through the one-time setup link. It SHALL have the person set a password and a time zone, and the link SHALL stop working once setup is complete.

#### Scenario: Setup completed
- **WHEN** the person opens the setup link and sets a password
- **THEN** they are signed in, and the setup link no longer works

#### Scenario: Setup without the link
- **WHEN** the setup page is opened without the one-time link
- **THEN** it is refused

### Requirement: One owner signs in with a password
The web screens SHALL require the owner's password. The password SHALL be stored only as a slow one-way hash. Repeated failed sign-ins SHALL be slowed down.

#### Scenario: Wrong password many times
- **WHEN** ten wrong passwords are entered in a row
- **THEN** further attempts are delayed, and the delay grows with each failure

#### Scenario: Sign out
- **WHEN** the owner signs out
- **THEN** the browser can no longer open any screen or media without signing in again

### Requirement: Agents and the CLI use API tokens
The owner SHALL be able to create, name, list and revoke API tokens. A token SHALL be shown once at creation and stored only as a hash. Every API request SHALL require a valid token or a signed-in session.

#### Scenario: Token revoked
- **WHEN** a token is revoked
- **THEN** the next request using it is refused

#### Scenario: Request without a token
- **WHEN** the API is called with no token and no session
- **THEN** the call is refused with an error that says how to authenticate

### Requirement: The instance listens on the local machine by default
By default the instance SHALL accept connections from the same machine only. Listening on other network addresses SHALL require an explicit setting, and the instance SHALL print a warning at start when it does so without a secure public address configured.

#### Scenario: Default start
- **WHEN** the instance starts with default settings
- **THEN** it cannot be reached from another machine

#### Scenario: Exposed without a secure address
- **WHEN** the instance is set to listen on all addresses and no `https` public address is configured
- **THEN** it starts and prints a warning that names the risk and the recommended setups

### Requirement: The public address drives sign-in links and redirect addresses
The instance SHALL have one configured public address, used for the redirect addresses shown in the connection flow and for cookies. When that address uses `https`, session cookies SHALL be sent over `https` only.

#### Scenario: Private network address
- **WHEN** the public address is set to an `https` address on the owner's private network
- **THEN** the connection flow shows redirect addresses under that address, and logins with platforms complete in the owner's browser

### Requirement: Browser requests are protected against forgery
State-changing requests from the web screens SHALL be accepted only from the instance's own pages, and session cookies SHALL NOT be readable by scripts or sent with requests from other sites.

#### Scenario: Request forged by another site
- **WHEN** another website makes the owner's browser send a state-changing request to the instance
- **THEN** the request is refused

### Requirement: Security limits are documented and shown
The project SHALL document the security limits of this version, and the instance SHALL link to that document from its settings screen. The documented limits SHALL include at least: one owner and no separate users; no second sign-in factor; no built-in `https`; the secret key stored on the same machine as the database; API tokens that grant full control; and no review of the code by an outside party.

#### Scenario: Limits visible
- **WHEN** the owner opens the settings screen
- **THEN** a link to the security limits is shown, together with the current listening address and whether the public address uses `https`

### Requirement: Data can be backed up and moved
The system SHALL provide a command that writes a consistent copy of the database and SHALL document which files make up an instance, so that it can be backed up and moved to another machine.

#### Scenario: Backup while running
- **WHEN** the backup command runs while the instance is serving
- **THEN** it writes a copy of the database that opens without errors

#### Scenario: Move to another machine
- **WHEN** the data directory with its secret key is copied to another machine and the program is started there
- **THEN** the accounts, groups and posts are present and the accounts still work

### Requirement: The instance serves a public front page, privacy policy and terms of service
The instance SHALL serve, without a session, a front page at `/about` that says what Sendcast is and what it does with connected accounts, a privacy policy at `/privacy` and terms of service at `/terms`. The front page SHALL link to sign in, the privacy policy and the terms without a menu. A visitor who is not signed in SHALL see the front page at `/` once setup is done. Every page SHALL link the privacy policy and the terms in its footer. The pages SHALL name the operator and contact from `SENDCAST_OPERATOR` and `SENDCAST_CONTACT` when set, and SHALL show nothing read from the database.

#### Scenario: A platform reviewer opens the website
- **WHEN** someone without a session opens `/about`
- **THEN** the page answers 200 and links the privacy policy, the terms and the sign-in page

#### Scenario: Signed out at the root
- **WHEN** a visitor without a valid session opens `/` after setup
- **THEN** the front page is shown instead of a redirect to sign in

#### Scenario: Before setup
- **WHEN** someone opens `/privacy` before setup
- **THEN** the privacy policy is shown, while `/` still asks to finish setup

#### Scenario: Operator named
- **WHEN** `SENDCAST_OPERATOR` and `SENDCAST_CONTACT` are set
- **THEN** the privacy policy and terms name the operator and link the contact

### Requirement: The owner signs in with a password and an authenticator code
Signing in in the browser SHALL need, after the password, a 6-digit code from an authenticator app (TOTP, RFC 6238: HMAC-SHA1, 30-second steps), unless `SENDCAST_TWO_FACTOR` is `off`. A session made by the password alone SHALL open only the code screen and SHALL end after 10 minutes. While no authenticator is set up, every session, including those made before this requirement, SHALL be sent to a screen with a QR code and its key, and SHALL open the instance only after a code from that key is confirmed; confirming it SHALL end every other session. A code SHALL be accepted at most once, within one step of now, and wrong codes SHALL share the sign-in slow-down. `sendcast reset-two-factor`, run on the machine, SHALL remove the authenticator and end every session. API tokens SHALL be unaffected.

#### Scenario: Sign-in with a code
- **WHEN** the owner enters the right password and then the code the authenticator app shows
- **THEN** the instance opens; the password alone opens no page and no API call

#### Scenario: An instance upgraded from a version without two-step sign-in
- **WHEN** a session from before the upgrade opens any page
- **THEN** it is sent to set up an authenticator, and the page opens only after a code is confirmed

#### Scenario: A code used twice
- **WHEN** a code that already signed in is entered again
- **THEN** it is refused

#### Scenario: Lost phone
- **WHEN** the owner runs `sendcast reset-two-factor` on the machine
- **THEN** every session ends and the next sign-in shows a new QR code
