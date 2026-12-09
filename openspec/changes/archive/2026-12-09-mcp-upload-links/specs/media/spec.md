# Spec Delta

## ADDED Requirements

### Requirement: Media can be uploaded through a one-time link
The system SHALL offer an operation, `create-upload-link`, that returns an upload address under the instance's public address, the time it stops working, and a ready command that sends a local file to it. Sending a file's bytes to that address SHALL store the file as media, the same way as any other upload, and return the stored media.

#### Scenario: File sent to the link
- **WHEN** a caller makes an upload link and sends a video to it with the returned command
- **THEN** the video is stored and the answer is its media record with its id, type, size and duration

#### Scenario: Alternative text given with the link
- **WHEN** an upload link is made with alternative text and an image is sent to it
- **THEN** the stored image carries that text

#### Scenario: File name given with the upload
- **WHEN** a file is sent to an upload link with `?name=cover.jpg`
- **THEN** the stored media is named `cover.jpg`

### Requirement: An upload link signs in one upload only
An upload link SHALL sign in its request without an API token or a session. It SHALL work for one upload and SHALL stop working 15 minutes after it was made. A link that is unknown, already used or expired SHALL be refused without saying which.

#### Scenario: No token needed
- **WHEN** a file is sent to a fresh upload link without an `Authorization` header
- **THEN** it is stored

#### Scenario: Link used twice
- **WHEN** a second file is sent to a link that was already used
- **THEN** it is refused with status 404 and nothing is stored

#### Scenario: Link expired
- **WHEN** a file is sent to a link 16 minutes after it was made
- **THEN** it is refused with status 404 and nothing is stored

#### Scenario: Upload that fails
- **WHEN** a file sent to a link is rejected, for example because its type is not supported
- **THEN** the answer carries the same error as any upload, and the link is spent

### Requirement: Upload links are made only by a signed-in caller
Making an upload link SHALL need an API token or a signed-in session, like every other operation.

#### Scenario: No token
- **WHEN** `create-upload-link` is called through the API without a token
- **THEN** it is refused with status 401
