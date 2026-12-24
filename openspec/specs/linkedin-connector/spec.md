# linkedin-connector Specification

## Purpose
Lets a person publish text, image and video posts to their LinkedIn personal profile from Sendcast, using their own LinkedIn developer app.

## Requirements

### Requirement: Connect a LinkedIn personal profile
The connector SHALL connect a LinkedIn personal profile through a browser login with the person's own LinkedIn developer app, requesting only the permissions needed to identify the member and post on their behalf.

#### Scenario: Profile connected
- **WHEN** a person approves the login on LinkedIn
- **THEN** their profile appears as an account with their name and picture

#### Scenario: App lacks the posting product
- **WHEN** LinkedIn rejects the login because the app lacks the posting permission
- **THEN** the person is told which LinkedIn product to add to their app

### Requirement: Publish a text post
The connector SHALL publish a text post of up to 3,000 characters to the connected profile and SHALL return the address of the published post.

#### Scenario: Text post
- **WHEN** a target with 500 characters of text is published
- **THEN** the post appears on the profile, and the target records its address

#### Scenario: Text too long
- **WHEN** a target has 3,200 characters of text
- **THEN** validation fails with the limit and the actual length

### Requirement: Publish images
The connector SHALL publish a post with one image or with several images, up to the count LinkedIn allows, including the alternative text of each image.

#### Scenario: Single image
- **WHEN** a target with text and one image is published
- **THEN** the post appears with the image and its alternative text

#### Scenario: Several images
- **WHEN** a target with text and four images is published
- **THEN** the post appears with all four images in the given order

### Requirement: Publish video
The connector SHALL publish a post with one video. It SHALL upload the video in parts, wait for LinkedIn to finish processing it, and only then create the post.

#### Scenario: Video post
- **WHEN** a target with text and one video is published
- **THEN** the target is `publishing` during the upload, `processing` while LinkedIn processes it, and `published` once the post exists

#### Scenario: Video rejected by LinkedIn
- **WHEN** LinkedIn reports that it could not process the video
- **THEN** the target becomes `failed` with LinkedIn's reason

### Requirement: Mixed media is rejected before publishing
The connector SHALL reject, at validation, a target that combines a video with images or carries more than one video.

#### Scenario: Video and image together
- **WHEN** a target has one video and one image
- **THEN** validation fails and says a LinkedIn post takes either images or one video

### Requirement: LinkedIn credentials are kept fresh or flagged
When LinkedIn issues a refresh token, the connector SHALL use it to renew access. When it does not, the account SHALL be flagged as `reconnect_soon` before the access expires.

#### Scenario: No refresh token issued
- **WHEN** a connected profile has no refresh token and its access expires in 5 days
- **THEN** the account is shown as `reconnect_soon` with the expiry date

### Requirement: Publish a document carousel
The connector SHALL publish a post with one PDF document, shown by LinkedIn as a carousel, with a document title option. A document SHALL NOT be combined with images or video in one post.

#### Scenario: Document post
- **WHEN** a target with text, one PDF and a document title is published
- **THEN** the post appears on the profile with the PDF as a carousel under that title

#### Scenario: Document with a video
- **WHEN** a target carries a PDF and a video
- **THEN** validation fails and says a post carries either one document, images or one video

### Requirement: The LinkedIn creator analytics export is imported
The LinkedIn connector SHALL accept LinkedIn's creator analytics export (XLSX) for a personal profile. It SHALL read its sheets by name and columns by header text, not by position, and SHALL ignore the demographics sheets.

#### Scenario: Export with all sheets
- **WHEN** an export containing DISCOVERY, ENGAGEMENT, MOST RECENT POSTS, TOP POSTS and FOLLOWERS is imported
- **THEN** per-post snapshots, daily impressions and engagements, daily new followers and the total follower count are added

#### Scenario: Demographics present
- **WHEN** the export contains AUDIENCE DEMOGRAPHICS and CONTENT DEMOGRAPHICS sheets
- **THEN** nothing from those sheets is stored

### Requirement: Export posts are matched by their LinkedIn identifier
The importer SHALL take the numeric identifier from each post address, matching the `share-`, `ugcPost-` or `activity-` part. It SHALL match it to the account's tracked posts and published targets, and SHALL add a new tracked post when nothing matches.

#### Scenario: Post published by Sendcast
- **WHEN** the export lists a post whose address contains the identifier of a target Sendcast published
- **THEN** its snapshot is attached to that target's tracked post

#### Scenario: Post made on LinkedIn
- **WHEN** the export lists a post Sendcast never published
- **THEN** a new tracked post is added with its address, publish date and type

### Requirement: Full and partial post rows are both used
A post in MOST RECENT POSTS SHALL get a snapshot with every number the sheet provides. A post that appears only in TOP POSTS SHALL get a snapshot with only the numbers that sheet gives (impressions, or engagements), and its missing numbers SHALL be absent.

#### Scenario: Post only in top posts
- **WHEN** a post appears only in the TOP POSTS impressions table
- **THEN** its snapshot holds views and no other common numbers

### Requirement: Export values are read in LinkedIn's formats
The importer SHALL read dates written as month/day/year, percentages, durations such as `12m 20s`, and empty cells as absent. A value it cannot read SHALL skip only that value and be counted in the import result.

#### Scenario: Watch time
- **WHEN** a video row has watch time `12m 20s`
- **THEN** the snapshot holds a watch time of 740 seconds

### Requirement: Comment under a published LinkedIn post
The LinkedIn connector SHALL post a comment of up to 1,250 characters as the member on the member's published post. LinkedIn requires `w_member_social_feed` (Community Management API product) for comments: logins SHALL ask for it only when `SENDCAST_LINKEDIN_COMMENTS=1` is set, SHALL record what LinkedIn granted, and validation SHALL refuse a comment on an account whose login was not granted it.

#### Scenario: Comment posted
- **WHEN** a LinkedIn target's comment is posted
- **THEN** LinkedIn receives a comment on the post's URN with the member as the actor, and the comment records its id and an address that opens it

#### Scenario: Permission missing
- **WHEN** a LinkedIn target whose login was not granted `w_member_social_feed` carries a comment
- **THEN** validation fails with `linkedin_comment_permission` and says to add the Community Management API product, set `SENDCAST_LINKEDIN_COMMENTS=1` and connect again

#### Scenario: Refused by LinkedIn
- **WHEN** LinkedIn refuses the comment for a missing permission
- **THEN** the comment fails and its hint names the Community Management API product
