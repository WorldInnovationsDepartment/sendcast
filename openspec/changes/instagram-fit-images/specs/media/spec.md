# Spec Delta

## ADDED Requirements

### Requirement: A copy of an image can be prepared for a platform
The system SHALL be able to prepare a JPEG copy of a stored image for a connector that asks for it, inside the aspect ratios, size and width the platform takes, and SHALL store the copy as its own media file. The original SHALL NOT be changed. The same source and settings SHALL give the same stored file, so a retry uses the same media id.

#### Scenario: Retry after a failure
- **WHEN** a target that needed a prepared copy is retried
- **THEN** it uses the same stored file and no second copy appears

#### Scenario: Other targets
- **WHEN** a post has an Instagram target that needed a prepared copy and a target of another platform
- **THEN** the other target publishes the original file
