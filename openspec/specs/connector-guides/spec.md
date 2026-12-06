# connector-guides Specification

## Purpose
Gives every person a written path from "I want to post to this platform" to a connected account: an index to choose a platform, one guide per connector, and shared pages for platforms that use one developer app, all kept complete by the build.

## Requirements

### Requirement: A connectors index lists every platform
The documentation SHALL have one connectors index with a row per built-in connector giving its name, login type, what the person needs before starting, an estimate of setup time, any platform review that limits it, its verification label and a link to its guide.

#### Scenario: Choose a platform
- **WHEN** a person opens the connectors index
- **THEN** they can see for every connector what it needs and whether it is verified, without opening the guides

#### Scenario: Index matches the connectors
- **WHEN** a connector is registered without a row in the index, or its row shows a different verification label than its declaration
- **THEN** the test suite fails and names the connector

### Requirement: Every connector has a guide with fixed sections
Each built-in connector SHALL have a guide with these sections in order: Before you start, Set up, What a post can carry, How publishing works, Decisions taken from Postiz and siar, Checked against the platform's documentation, and First real posts when the connector is verified.

#### Scenario: Guide missing a section
- **WHEN** a connector's guide lacks "Before you start"
- **THEN** the test suite fails and names the connector and the missing section

#### Scenario: Guide file missing
- **WHEN** a connector's declaration points to a guide file that does not exist
- **THEN** the test suite fails and names the connector

### Requirement: Guides open with what can stop or limit the person
The "Before you start" section SHALL state, before any setup step, every platform review, account type, paid plan, risk to the account and behaviour that differs from an ordinary post. When there is none, the section SHALL say so.

#### Scenario: Review-gated platform
- **WHEN** a person reads the YouTube guide
- **THEN** the first section says that uploads stay private until Google audits their project

#### Scenario: Unofficial access
- **WHEN** a person reads the Skool guide
- **THEN** the first section says that Skool has no public API, that the connector uses their browser session cookie, and that Skool may act against the account

### Requirement: The guide's setup steps match the connection flow
The guide's "Set up" steps SHALL be the same steps the connection flow shows for that connector, with the instance's redirect address shown in the same place.

#### Scenario: Steps out of step
- **WHEN** a connector declares five setup steps and its guide lists four
- **THEN** the test suite fails and names the connector

### Requirement: Platforms that share a developer app share a setup page
Connectors that use one developer app SHALL link to one setup page that creates the app once and lists every redirect address and permission the family needs. Each connector's guide SHALL keep only the steps specific to it.

#### Scenario: Meta app
- **WHEN** a person follows the Meta setup page
- **THEN** the one app they create can connect a Facebook Page, Instagram and Threads without another app

### Requirement: Guides record what the references settled
Each guide SHALL record which details were confirmed by reading Postiz and siar, which version of each was read, and that no code was copied from either.

#### Scenario: Reference recorded
- **WHEN** a person reads the Bluesky guide
- **THEN** it names the Postiz and siar files that were read and the details they settled

### Requirement: Facts are tied to the platform's documentation
Each guide SHALL list the platform facts the connector relies on (endpoints, limits, permissions) with a link to the documentation page and the date it was checked, and SHALL list facts the documentation did not confirm.

#### Scenario: Limit not in the documentation
- **WHEN** a platform's documentation does not state a text limit
- **THEN** the guide says so and names where the declared limit came from

### Requirement: A verified connector records its real posts
A connector labelled verified SHALL have a "First real posts" section with at least one published post and the Sendcast version used. A connector labelled unverified SHALL NOT have that section.

#### Scenario: Label without evidence
- **WHEN** a connector is labelled verified and its guide has no published post recorded
- **THEN** the test suite fails and names the connector

### Requirement: The index names platforms that are never supported
The connectors index SHALL have a "Never supported" section naming VKontakte, Odnoklassniki, Dzen, Rutube, Mail.ru, Yandex services and every other Russian platform, stating that this is project policy and that changes adding them are not accepted.

#### Scenario: Looking for VKontakte
- **WHEN** a person searches the connectors index for VKontakte
- **THEN** they find it under "Never supported" with the policy stated
