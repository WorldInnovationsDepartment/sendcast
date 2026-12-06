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
The Facebook Page connector SHALL publish text posts, posts with up to 10 images, a video posted as a feed video or a reel, and a link post, with an optional first comment.

#### Scenario: Several images
- **WHEN** a target with three images is published
- **THEN** one Page post with the three images appears, and the target records its address

#### Scenario: Video as a reel
- **WHEN** a target with a vertical video sets the video option to reel
- **THEN** the video is published as a Page reel after Meta finishes processing it

### Requirement: Connect Instagram professional accounts
The Instagram connectors SHALL connect only Instagram business or creator accounts: through the Facebook Page linked to the account, or with Instagram Login. A personal Instagram account SHALL be refused with an explanation.

#### Scenario: Personal account
- **WHEN** the login returns no professional Instagram account
- **THEN** connecting fails and says to switch the account to a professional one and, for the Facebook path, to link it to a Page

### Requirement: Publish to Instagram
The Instagram connectors SHALL publish a feed post with one image or video, a carousel of up to 10 images and videos, or a reel, with a caption of up to 2,200 characters and an optional first comment. A target without media SHALL be refused at validation.

#### Scenario: Text only
- **WHEN** an Instagram target has no media
- **THEN** validation fails and says Instagram needs at least one image or video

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
