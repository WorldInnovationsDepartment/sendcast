# google-connectors Specification

## Purpose
Lets a person upload videos to their YouTube channels and publish posts to their Google Business Profile locations, through one Google Cloud project of their own.

## Requirements

### Requirement: One Google project serves both Google connectors
The YouTube and Google Business Profile connectors SHALL use the OAuth keys of one Google Cloud project, entered once, and each SHALL ask only for its own permissions at login.

#### Scenario: Second Google connector
- **WHEN** the Google keys were entered while connecting YouTube, and the person then connects Google Business Profile
- **THEN** Sendcast does not ask for keys again and shows the redirect address to add to the same project

### Requirement: Google access stays renewed
The Google connectors SHALL ask for offline access and SHALL renew access with the refresh token before it expires. A refused refresh SHALL mark the account as needing reconnection.

#### Scenario: Project in testing mode
- **WHEN** the refresh token is refused seven days after connecting
- **THEN** the account shows that it needs reconnecting, and the message says that projects left in testing mode lose access after seven days

### Requirement: Connect YouTube channels
The YouTube connector SHALL connect through a browser login and SHALL save the channels the person chooses when the login covers several.

#### Scenario: One channel
- **WHEN** the login covers one channel
- **THEN** that channel is saved without a choice screen

### Requirement: Upload a video to YouTube
The YouTube connector SHALL publish one video per target with a required title, a description of up to 5,000 characters, tags, privacy, a category, the made-for-kids setting and an optional thumbnail and playlist. The upload SHALL be resumable and SHALL continue after a restart.

#### Scenario: No video
- **WHEN** a YouTube target has no video
- **THEN** validation fails and says YouTube needs one video

#### Scenario: Restart mid-upload
- **WHEN** the service restarts after half the video was sent
- **THEN** the upload continues from the last byte YouTube confirmed

### Requirement: YouTube's audit limit is stated where it applies
The YouTube connector SHALL warn on every target whose privacy is public or unlisted that uploads from a project that has not passed Google's audit stay private.

#### Scenario: Public video from an unaudited project
- **WHEN** a person sets privacy to public
- **THEN** the composer shows the warning and the post can still be scheduled

### Requirement: Connect Google Business Profile locations
The Google Business Profile connector SHALL connect through a browser login, list the locations the person manages, and save the ones they choose.

#### Scenario: API access not granted
- **WHEN** Google refuses the request because the project has no Business Profile API access
- **THEN** connecting fails and says to request API access, linking to the guide

### Requirement: Publish to Google Business Profile
The Google Business Profile connector SHALL publish a local post with text of up to 1,500 characters, an optional image and an optional call-to-action button with its address.

#### Scenario: Call to action without an address
- **WHEN** a target sets a "Learn more" button without an address
- **THEN** validation fails and names the button address option
