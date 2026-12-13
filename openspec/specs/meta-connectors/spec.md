# meta-connectors Specification

## Purpose
Lets a person publish to the Facebook Pages they manage, to Instagram professional accounts (through a Facebook Page or with Instagram Login) and to Threads, all through one Meta developer app of their own.

## Requirements

### Requirement: One Meta app serves every Meta connector
The Facebook Page and Instagram through a Facebook Page connectors SHALL use the app keys of one Meta app, entered once. The Instagram with Instagram Login and Threads connectors SHALL use their own keys, because Meta issues them a separate app id and secret, as recorded in their guides.

#### Scenario: Second connector of the family
- **WHEN** the Meta app keys were entered while connecting a Facebook Page, and the person then connects Instagram through a Facebook Page
- **THEN** Sendcast does not ask for app keys again and shows that connector's redirect address to add to the same app

### Requirement: Connect Facebook Pages
The Facebook Page connector SHALL connect through a browser login, list the Pages the person manages, and save the Pages they choose, each with its own long-lived Page access.

#### Scenario: Choose two of five Pages
- **WHEN** the login finds five Pages and the person chooses two
- **THEN** exactly two accounts are saved, each named after its Page

#### Scenario: No Pages
- **WHEN** the person manages no Page
- **THEN** connecting fails and says that a Facebook Page is required

### Requirement: Publish to a Facebook Page
The Facebook Page connector SHALL publish text posts, posts with up to 10 images, a video posted as a feed video or a reel, and a link post, with an optional first comment. With the option `post_as: story` it SHALL publish one photo or one vertical video of 3 to 60 seconds as a story, with no text, link or first comment; a story target that does not carry exactly one photo or video SHALL be refused at validation.

#### Scenario: Several images
- **WHEN** a target with three images is published
- **THEN** one Page post with the three images appears, and the target records its address

#### Scenario: Video as a reel
- **WHEN** a target with a vertical video sets the video option to reel
- **THEN** the video is published as a Page reel after Meta finishes processing it

#### Scenario: Photo as a story
- **WHEN** a target with one photo sets `post_as` to `story`
- **THEN** the photo is uploaded unpublished and published as a Page story, and a retry does not publish it again

#### Scenario: Story with text
- **WHEN** a Facebook Page story target carries text or more than one file
- **THEN** validation fails and says a story takes exactly one photo or video and no text

### Requirement: Connect Instagram professional accounts
The Instagram connectors SHALL connect only Instagram business or creator accounts: through the Facebook Page linked to the account, or with Instagram Login. A personal Instagram account SHALL be refused with an explanation.

#### Scenario: Personal account
- **WHEN** the login returns no professional Instagram account
- **THEN** connecting fails and says to switch the account to a professional one and, for the Facebook path, to link it to a Page

### Requirement: Publish to Instagram
The Instagram connectors SHALL publish a feed post with one image or video, a carousel of up to 10 images and videos, or a reel, with a caption of up to 2,200 characters and an optional first comment. With the option `post_as: story` they SHALL publish one image or one video of 3 to 60 seconds as a story, with no caption or first comment. A target without media SHALL be refused at validation.

#### Scenario: Text only
- **WHEN** an Instagram target has no media
- **THEN** validation fails and says Instagram needs at least one image or video

#### Scenario: Story
- **WHEN** a target with one image or video and no caption sets `post_as` to `story`
- **THEN** a `STORIES` container is created, waited for, and published, and no first comment is added

#### Scenario: Carousel
- **WHEN** a target with four images and one video is published
- **THEN** one carousel post appears after every item has finished processing

#### Scenario: Processing fails
- **WHEN** Meta reports that a media container failed to process
- **THEN** the target fails with Meta's reason and no post is created

### Requirement: Connect and publish to Threads
The Threads connector SHALL connect through a browser login and SHALL publish posts of up to 500 characters with images, video or a carousel, hand-written threads as reply chains, and an option for who can reply.

#### Scenario: Thread
- **WHEN** a three-part Threads thread is published
- **THEN** three posts appear as a reply chain and a stop midway makes the target `partial`

### Requirement: Meta access is renewed
The Meta connectors SHALL exchange short-lived access for long-lived access when connecting and SHALL renew it before it expires where the platform allows; otherwise the account SHALL show "reconnect soon" a week before it expires.

#### Scenario: Threads access renewed
- **WHEN** a Threads account's access is 50 days old
- **THEN** it is renewed without the person doing anything

### Requirement: Instagram asks for the insights permission
Both Instagram connectors SHALL request the platform's insights permission along with their publishing permissions. An account connected without it SHALL keep publishing and SHALL show "reconnect to collect analytics".

#### Scenario: Account connected before analytics
- **WHEN** an Instagram account whose login lacks the insights permission is viewed
- **THEN** it shows "reconnect to collect analytics", and reconnecting grants it

### Requirement: Instagram numbers are chosen by media type
The Instagram connectors SHALL discover the account's feed posts and reels. They SHALL collect views, reach, reactions (likes), comments, shares and saves for each. Reels SHALL also have average and total watch time collected.

#### Scenario: Reel collected
- **WHEN** a reel is checked
- **THEN** its snapshot holds the common numbers and its average and total watch time

#### Scenario: Album item
- **WHEN** an album is checked
- **THEN** numbers are collected for the album as one post, not for its items

### Requirement: Instagram account numbers are collected daily
The Instagram connectors SHALL collect the daily follower count and daily reach of the account.

#### Scenario: Daily follower count
- **WHEN** an Instagram account's analytics run on a day
- **THEN** that day's follower count is stored

### Requirement: Instagram's late and missing numbers are handled
Snapshots taken within 48 hours of publishing SHALL be marked as possibly incomplete. A number Instagram withholds because it is too small SHALL be stored as absent, not as an error.

#### Scenario: Number withheld
- **WHEN** Instagram refuses a number because the value is too small to report
- **THEN** the snapshot is stored with that number absent and the collection succeeds

### Requirement: Instagram video is fetched by Meta from a signed link
Both Instagram connectors SHALL create video containers with `video_url`, a signed link to the instance's public address, and SHALL wait for the container to finish processing before publishing. A container made earlier for a resumable upload SHALL still receive its upload.

#### Scenario: Long reel through a Facebook Page
- **WHEN** a reel is published through a Facebook Page
- **THEN** one container is made with `video_url`, nothing is uploaded to rupload.facebook.com, the target is `processing` until Meta reports `FINISHED`, and the reel is then published

#### Scenario: Container left by an earlier version
- **WHEN** a target whose saved progress holds a resumable container with no upload is retried
- **THEN** the container is not made again and its file is uploaded
