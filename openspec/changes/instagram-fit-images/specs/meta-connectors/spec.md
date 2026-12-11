# Spec Delta

## ADDED Requirements

### Requirement: Instagram images can be fitted to what Instagram takes
The Instagram connectors SHALL refuse an image that is not a JPEG, has an aspect ratio outside 4:5 to 1.91:1 or is over 8 MB, with a message that names the problem and the option `fit_images`, unless the target sets `fit_images` to `pad` or `crop`. With `pad` or `crop`, they SHALL publish a JPEG copy of such an image inside the accepted ratio and SHALL leave the original file and an image Instagram already takes unchanged.

#### Scenario: 3:4 image without the option
- **WHEN** a 3504×4672 JPEG is attached to an Instagram target without `fit_images`
- **THEN** validation fails with `aspect_ratio`, the image name and size, and a hint naming `fit_images`

#### Scenario: 3:4 image padded
- **WHEN** a 900×1200 PNG is published to an Instagram target with `fit_images` set to `pad`
- **THEN** Instagram receives a link to a JPEG of 960×1200 that shows the whole image on bands of the background colour, and the PNG is unchanged

#### Scenario: 3:4 image cropped
- **WHEN** a 3000×4000 image is published with `fit_images` set to `crop`
- **THEN** Instagram receives a JPEG of the middle 3000×3750 part, scaled to at most 1440 px wide

#### Scenario: Image Instagram already takes
- **WHEN** a 1080×1350 JPEG under 8 MB is published with `fit_images` set
- **THEN** Instagram receives a link to that same file and no copy is made

#### Scenario: Image that cannot be decoded
- **WHEN** a file that is detected as an image but cannot be decoded is published with `fit_images` set
- **THEN** the target fails and says which file could not be prepared and why

#### Scenario: Bad option value
- **WHEN** `fit_images` is `stretch` or `fit_background` is `teal`
- **THEN** validation fails with `bad_option` naming the option

### Requirement: 3:4 images can be allowed for Instagram
The Instagram connectors SHALL follow Meta's documented range of 4:5 to 1.91:1 unless the target sets `allow_3_4`. With `allow_3_4`, an image from 3:4 to 1.91:1 SHALL be sent as it is, and fitting SHALL pad or crop to 3:4 instead of 4:5.

#### Scenario: 3:4 allowed
- **WHEN** a 3504×4672 JPEG is published with `allow_3_4` set
- **THEN** Instagram receives a link to that same file

#### Scenario: Taller than 3:4
- **WHEN** a 1080×1620 JPEG is validated with `allow_3_4` set and no `fit_images`
- **THEN** validation fails and says Instagram takes images from 3:4 to 1.91:1
