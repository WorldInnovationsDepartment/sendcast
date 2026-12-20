## ADDED Requirements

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
