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
