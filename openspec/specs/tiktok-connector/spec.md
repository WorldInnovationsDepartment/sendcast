# tiktok-connector Specification

## Purpose
Lets a person publish videos and photo posts to their TikTok account from Sendcast, through their own TikTok developer app, with TikTok's required creator settings.

## Requirements

### Requirement: Connect a TikTok account
The connector SHALL connect through a browser login with the person's own TikTok app and SHALL renew access with the refresh token before it expires.

#### Scenario: Account connected
- **WHEN** a person approves the login on TikTok
- **THEN** the account appears with its display name and avatar

### Requirement: The privacy choice comes from TikTok
Before publishing, the connector SHALL ask TikTok which privacy levels the account may use and SHALL require the target's privacy to be one of them. It SHALL warn that apps TikTok has not audited can only publish posts visible to the author.

#### Scenario: Unaudited app
- **WHEN** TikTok offers only the "self only" privacy level for the account
- **THEN** the privacy option lists only that level, and the composer shows the audit warning

#### Scenario: Privacy not allowed
- **WHEN** a target's privacy is "public" and TikTok does not offer it for the account
- **THEN** validation fails and lists the allowed levels

### Requirement: Publish a video or photo post
The connector SHALL publish one video, or a photo post of up to 35 images, with a caption and TikTok's options to turn off comments, duets and stitches and to mark branded or AI-generated content. A target without media SHALL be refused.

#### Scenario: Video published
- **WHEN** a video target is published
- **THEN** the video is uploaded in pieces, the target is `processing` until TikTok reports the outcome, and then it records the result

#### Scenario: Text only
- **WHEN** a TikTok target has no media
- **THEN** validation fails and says TikTok needs a video or images

### Requirement: TikTok's posting limits are reported as temporary
When TikTok refuses a post because the account reached its posting limit for the day, the connector SHALL report a temporary error with TikTok's message.

#### Scenario: Daily limit reached
- **WHEN** TikTok answers that the account has reached its limit
- **THEN** the target is retried later and the attempt records TikTok's message
