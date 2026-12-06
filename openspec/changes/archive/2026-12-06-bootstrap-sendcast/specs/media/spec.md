# Spec Delta

## Purpose

Defines how images and video enter Sendcast, how they are stored and checked, and how they are sent to platforms without holding whole files in memory.

## ADDED Requirements

### Requirement: Media is uploaded once and reused
The system SHALL accept an image or video from the composer, from a path on the instance or from a web address, store it once, and let any number of posts and targets use it.

#### Scenario: Upload in the composer
- **WHEN** a person drops a video into the composer
- **THEN** it is stored and appears in the post with its name, type, size and duration

#### Scenario: Same file for two targets
- **WHEN** one stored image is attached to two targets
- **THEN** both targets publish it and it is stored once

### Requirement: The real file type is detected
The system SHALL detect a file's type from its content, not from its name, and SHALL record its size, its dimensions when it is an image or video, and its duration when it is a video.

#### Scenario: Wrong extension
- **WHEN** a JPEG file named `photo.png` is uploaded
- **THEN** it is stored as a JPEG

#### Scenario: Unsupported file
- **WHEN** a file that is neither an image nor a video is uploaded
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
