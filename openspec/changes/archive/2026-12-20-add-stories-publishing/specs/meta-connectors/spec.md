# Spec Delta

## MODIFIED Requirements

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
