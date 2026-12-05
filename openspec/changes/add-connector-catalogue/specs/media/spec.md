# Spec Delta

## MODIFIED Requirements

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

## ADDED Requirements

### Requirement: Documents are validated against each target
The system SHALL check each document against its target's connector rules for document count, size and whether documents can be combined with other media, and a connector that accepts no documents SHALL refuse them.

#### Scenario: Connector without documents
- **WHEN** a PDF is attached to an X target
- **THEN** validation fails for that target and says X accepts images and video only

#### Scenario: Document too large
- **WHEN** a PDF larger than its connector's document limit is attached
- **THEN** validation fails with the limit and the actual size
