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

### Requirement: X analytics are collected from the account's own posts
The X connector SHALL discover the account's own posts, excluding replies and reposts. It SHALL collect views (impressions), reactions (likes), comments (replies), shares (reposts plus quotes) and saves (bookmarks), and SHALL collect the follower count daily.

#### Scenario: Own post collected
- **WHEN** a post on a connected X account is checked
- **THEN** its snapshot holds views, reactions, comments, shares and saves

#### Scenario: Reply not tracked
- **WHEN** the account replies to another post
- **THEN** the reply is not tracked

### Requirement: X private numbers are collected while X provides them
Within 30 days of a post's publish time, the X connector SHALL also collect the post's private numbers, such as profile clicks and link clicks. After 30 days it SHALL collect only the public numbers.

#### Scenario: Post older than 30 days
- **WHEN** an X post is checked at its 90-day point
- **THEN** its snapshot holds public numbers only and the check does not fail

### Requirement: X analytics are opt-in with a cost estimate
X analytics SHALL be off for each X account until turned on. The switch SHALL show an estimate of the monthly reads and their cost at X's published rate, based on the account's posting rate.

#### Scenario: Turning on X analytics
- **WHEN** a person opens the analytics switch of an X account that posts about 30 times a month
- **THEN** they see the estimated monthly reads and cost before turning it on

### Requirement: Comment under a published X post
The X connector SHALL post a comment as a reply from the same account to the published post, to the last part of a thread so the reply reads after the whole thread, counted by X's rules and limit for that account. A link in the comment SHALL carry X's link-price note.

#### Scenario: Reply with the site link
- **WHEN** an X target's comment "More: {link:git_site}" is posted after the site published `https://site.example/a/`
- **THEN** X receives a post "More: https://site.example/a/" replying to the target's post id, and the comment records the reply's address

#### Scenario: Link price note
- **WHEN** an X target's comment contains a link
- **THEN** validation shows the link-price note at `targets[<account>].comment.text` without refusing the post
