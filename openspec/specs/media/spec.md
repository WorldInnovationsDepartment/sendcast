# media Specification

## Purpose
Defines how images and video enter Sendcast, how they are stored and checked, and how they are sent to platforms without holding whole files in memory.

## Requirements

### Requirement: Media is uploaded once and reused
The system SHALL accept an image or video from the composer, from a path on the instance or from a web address, store it once, and let any number of posts and targets use it.

#### Scenario: Upload in the composer
- **WHEN** a person drops a video into the composer
- **THEN** it is stored and appears in the post with its name, type, size and duration

#### Scenario: Same file for two targets
- **WHEN** one stored image is attached to two targets
- **THEN** both targets publish it and it is stored once

### Requirement: The real file type is detected
The system SHALL detect a file's type from its content, not from its name, and SHALL record its size, its dimensions when it is an image or video, and its duration when it is a video. PDF documents SHALL be recognised as a third media kind, with their size recorded.

#### Scenario: Wrong extension
- **WHEN** a JPEG file named `photo.png` is uploaded
- **THEN** it is stored as a JPEG

#### Scenario: PDF document
- **WHEN** a PDF file named `deck.bin` is uploaded
- **THEN** it is stored as a document

#### Scenario: Unsupported file
- **WHEN** a file that is neither an image, a video nor a PDF document is uploaded
- **THEN** the upload is rejected with the list of supported types

### Requirement: Media is validated against each target
The system SHALL check each target's media against its connector's declared rules (kinds, counts, sizes, formats, durations) before the post can be scheduled.

#### Scenario: Video too long for one target
- **WHEN** a video exceeds the duration one target's connector allows
- **THEN** validation fails for that target only, with the limit and the actual duration

### Requirement: Media is streamed, never loaded whole
The system SHALL receive, store and send media in bounded pieces. Memory used by an upload or a publish SHALL NOT grow with the size of the file.

#### Scenario: Large video
- **WHEN** a 500 MB video is uploaded and then published
- **THEN** the instance's memory stays within the published memory budget throughout

### Requirement: Images carry alternative text
The system SHALL let alternative text be set for each image and SHALL pass it to connectors that support it.

#### Scenario: Alternative text set
- **WHEN** an image with alternative text is published to a platform that supports it
- **THEN** the published image carries that text

### Requirement: Media is served to the signed-in person only
Stored media SHALL be viewable in the composer and calendar by the signed-in person and SHALL NOT be reachable without signing in.

#### Scenario: Not signed in
- **WHEN** a media address is opened without signing in
- **THEN** the file is not returned

### Requirement: Stored media is cleaned up
The system SHALL delete a stored file a configurable number of days after the last target using it was published or cancelled, 30 days by default, and SHALL delete files never attached to a post after 7 days. Files used by a draft or a scheduled post SHALL NOT be deleted.

#### Scenario: After publishing
- **WHEN** 30 days have passed since the last target using a file was published
- **THEN** the file is deleted and the post keeps its record of the file's name and type

#### Scenario: Still scheduled
- **WHEN** a file is used by a scheduled post
- **THEN** it is not deleted, whatever its age

### Requirement: Storage use is visible
The system SHALL report how much disk space stored media uses and SHALL refuse a new upload, with a clear error, when the configured storage limit would be exceeded.

#### Scenario: Storage full
- **WHEN** an upload would exceed the storage limit
- **THEN** the upload is rejected with the limit, the current use and how to free space

### Requirement: Documents are validated against each target
The system SHALL check each document against its target's connector rules for document count, size and whether documents can be combined with other media, and a connector that accepts no documents SHALL refuse them.

#### Scenario: Connector without documents
- **WHEN** a PDF is attached to an X target
- **THEN** validation fails for that target and says X accepts images and video only

#### Scenario: Document too large
- **WHEN** a PDF larger than its connector's document limit is attached
- **THEN** validation fails with the limit and the actual size

### Requirement: Platforms that fetch media get signed public links
For connectors whose platform fetches media from an address instead of taking an upload, the system SHALL give the connector a link to each file under the instance's public address that works without signing in, names one file, and stops working after two days. A target with such media SHALL be refused at validation when the public address is not https.

#### Scenario: Link fetched by the platform
- **WHEN** Instagram fetches an image through the link Sendcast gave it
- **THEN** the file is served without signing in

#### Scenario: Link changed or expired
- **WHEN** a link is changed to name another file, or is used after it expires
- **THEN** nothing is served

#### Scenario: No https address
- **WHEN** an image is attached to an Instagram target and the public address is `http://127.0.0.1:8484`
- **THEN** validation fails for that target and says the public address must be an https address the platform can reach
