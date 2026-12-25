# Spec Delta

## ADDED Requirements

### Requirement: Comment under an uploaded YouTube video
The YouTube connector SHALL post a comment of up to 10,000 characters as the channel under its uploaded video, Short or longer video alike. It SHALL wait while YouTube is still processing the video. Validation SHALL refuse a comment on a video made for kids or on a private video, since YouTube takes no comments on either.

#### Scenario: Comment on a Short
- **WHEN** a YouTube target with a vertical 30-second video and a comment is published and YouTube finishes processing
- **THEN** a top-level comment is added to that video, and the comment records an address that opens it

#### Scenario: Made for kids
- **WHEN** a YouTube target marked made for kids carries a comment
- **THEN** validation fails and says YouTube turns comments off on videos made for kids

#### Scenario: Private video
- **WHEN** a YouTube target with privacy `private` carries a comment
- **THEN** validation fails with `youtube_comment_private`

#### Scenario: Comments turned off
- **WHEN** YouTube refuses the comment because comments are off on the video
- **THEN** the comment fails, the target stays published, and the reason says to turn comments on in YouTube Studio before retrying
