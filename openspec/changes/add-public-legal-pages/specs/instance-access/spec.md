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
