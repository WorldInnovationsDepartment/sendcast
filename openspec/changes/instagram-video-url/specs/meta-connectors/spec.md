# Spec Delta

## ADDED Requirements

### Requirement: Instagram video is fetched by Meta from a signed link
Both Instagram connectors SHALL create video containers with `video_url`, a signed link to the instance's public address, and SHALL wait for the container to finish processing before publishing. A container made earlier for a resumable upload SHALL still receive its upload.

#### Scenario: Long reel through a Facebook Page
- **WHEN** a reel is published through a Facebook Page
- **THEN** one container is made with `video_url`, nothing is uploaded to rupload.facebook.com, the target is `processing` until Meta reports `FINISHED`, and the reel is then published

#### Scenario: Container left by an earlier version
- **WHEN** a target whose saved progress holds a resumable container with no upload is retried
- **THEN** the container is not made again and its file is uploaded
