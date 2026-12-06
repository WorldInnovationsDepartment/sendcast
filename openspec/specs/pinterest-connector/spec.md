# pinterest-connector Specification

## Purpose
Lets a person publish image and video pins to a chosen board on their Pinterest account, through their own Pinterest developer app.

## Requirements

### Requirement: Connect a Pinterest account
The connector SHALL connect through a browser login with the person's own Pinterest app and SHALL renew access with the refresh token before it expires.

#### Scenario: Trial access
- **WHEN** Pinterest answers that the app only has trial access
- **THEN** the error says that trial apps can only create pins visible in Pinterest's sandbox and links to the guide's section on applying for standard access

### Requirement: Pins go to a board chosen from the account
Each Pinterest target SHALL have a board, chosen from the boards Pinterest lists for the account.

#### Scenario: Choose a board
- **WHEN** the person opens the board option
- **THEN** the account's boards are listed by name

#### Scenario: No board
- **WHEN** a Pinterest target has no board
- **THEN** validation fails and names the board option

### Requirement: Publish a pin
The connector SHALL publish a pin with one image, up to 5 images as a carousel, or one video with a cover, with a title, a description of up to 800 characters, alternative text and an optional destination link. A target without media SHALL be refused.

#### Scenario: Video pin
- **WHEN** a video target is published
- **THEN** the video is uploaded, the target is `processing` until Pinterest has processed it, and then the pin is created

#### Scenario: Text only
- **WHEN** a Pinterest target has no media
- **THEN** validation fails and says a pin needs an image or a video
