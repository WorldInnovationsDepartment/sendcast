# x-connector Specification

## Purpose
Lets a person publish posts, hand-written threads, images and video to their X account from Sendcast, using their own X developer app.

## Requirements

### Requirement: Connect an X account
The connector SHALL connect an X account through a browser login with the person's own X developer app, requesting the permissions to read the account, post, upload media and stay connected.

#### Scenario: Account connected
- **WHEN** a person approves the login on X
- **THEN** their account appears with its handle and picture

#### Scenario: App cannot post
- **WHEN** X rejects a request because the app's access level does not allow posting
- **THEN** the error says the app's access level is the cause and links to the setup guide

### Requirement: Publish a post within X's length rules
The connector SHALL publish a text post and SHALL count its length the way X does, including the fixed length X gives to links. The limit SHALL be 280 unless the account is marked as allowed long posts.

#### Scenario: Post with a link
- **WHEN** a post contains a long link and its counted length is within 280
- **THEN** validation passes even though the raw text is longer than 280 characters

#### Scenario: Too long
- **WHEN** a post's counted length is 300 on an account without long posts
- **THEN** validation fails with the limit and the counted length

### Requirement: Publish a hand-written thread
The connector SHALL publish a thread from parts the person wrote, each part as a reply to the previous one. Each part SHALL be validated separately and MAY carry its own media. Sendcast SHALL NOT split text into parts on its own.

#### Scenario: Three-part thread
- **WHEN** a target with three parts is published
- **THEN** three posts appear as one reply chain in the written order, and the target records the address of the first

#### Scenario: One part too long
- **WHEN** the second of three parts exceeds the limit
- **THEN** validation fails and names the second part

### Requirement: A thread that stops midway is reported as partial
If a part of a thread fails after earlier parts were published, the target SHALL become `partial`, SHALL record which parts were published with their addresses, and SHALL NOT publish the earlier parts again on retry.

#### Scenario: Third part fails
- **WHEN** the third of five parts fails after all retries
- **THEN** the target is `partial`, and it lists the two published parts and the failing part

#### Scenario: Retry a partial thread
- **WHEN** a partial thread is retried on request
- **THEN** publishing continues from the first unpublished part as a reply to the last published one

### Requirement: Publish images and video
The connector SHALL publish a post or thread part with up to 4 images or 1 video, with alternative text for images. Video SHALL be uploaded in pieces, and the post SHALL be created only after X has finished processing it.

#### Scenario: Four images
- **WHEN** a target with four images is published
- **THEN** the post appears with all four images and their alternative text

#### Scenario: Video
- **WHEN** a target with one video is published
- **THEN** the target is `processing` until X reports the video ready, then `published`

#### Scenario: Five images
- **WHEN** a target has five images
- **THEN** validation fails with the limit of four

### Requirement: X credentials are renewed and replaced
The connector SHALL renew access with the refresh token and SHALL store the new refresh token X returns each time.

#### Scenario: Token renewed twice
- **WHEN** access is renewed twice in a row
- **THEN** the second renewal uses the refresh token returned by the first
