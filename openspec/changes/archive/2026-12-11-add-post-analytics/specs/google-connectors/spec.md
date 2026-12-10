# Spec Delta

## ADDED Requirements

### Requirement: YouTube asks for the analytics permission
The YouTube connector SHALL request read-only YouTube Analytics access along with its publishing permissions. A channel connected without it SHALL keep publishing and SHALL show "reconnect to collect analytics".

#### Scenario: Channel connected before analytics
- **WHEN** a channel whose login lacks the analytics permission is viewed
- **THEN** it shows "reconnect to collect analytics", and reconnecting grants it

### Requirement: YouTube video and channel numbers are collected
The YouTube connector SHALL discover the channel's uploaded videos and collect views, reactions (likes), comments and shares, plus watch time, average view duration, average view percentage and engaged views. It SHALL collect daily subscriber count, subscribers gained and lost, and channel views.

#### Scenario: Video collected
- **WHEN** a video on a connected channel is checked
- **THEN** its snapshot holds views, reactions, comments and shares, and its watch time, average view duration, average view percentage and engaged views are kept alongside

### Requirement: YouTube collection stays within the daily quota
YouTube collection SHALL batch requests so that one collection of a channel with up to 500 tracked videos uses no more than 100 quota units, leaving the default daily quota for uploads.

#### Scenario: Large channel
- **WHEN** a channel with 500 tracked videos is collected
- **THEN** the collection uses at most 100 quota units
