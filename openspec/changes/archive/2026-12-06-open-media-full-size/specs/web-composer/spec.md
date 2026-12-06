# Spec Delta

## ADDED Requirements

### Requirement: Open an attached file at full size
The composer SHALL make every attached file's thumbnail, in the shared media and in each target's own parts, a link that opens the whole file, uncropped, in a new browser tab, without leaving or changing the post being written. The link SHALL be named after the file for assistive technology.

#### Scenario: Look at a cover image
- **WHEN** a person has attached `cover.png` and selects its thumbnail
- **THEN** the full image opens in a new tab at its own address, and the composer keeps the post's text, media and options as they were

#### Scenario: Watch an attached video
- **WHEN** a person has attached `launch.mp4` and selects its thumbnail
- **THEN** the video opens in a new tab where the browser can play it in full, and the thumbnail itself does not start playing

#### Scenario: Thumbnail in a target's own content
- **WHEN** a target has its own content with an attached image and the person selects that image's thumbnail
- **THEN** the full image opens in a new tab

#### Scenario: Named for screen readers
- **WHEN** a screen reader reaches the thumbnail of `cover.webp`
- **THEN** it announces a link named `Open cover.webp`
