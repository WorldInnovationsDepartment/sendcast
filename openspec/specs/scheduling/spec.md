# scheduling Specification

## Purpose
Defines how Sendcast publishes targets at their scheduled time, exactly once, and how it behaves when a platform fails or the instance restarts.

## Requirements

### Requirement: Scheduled targets are published at their time
The system SHALL start publishing each scheduled target within 30 seconds after its scheduled time while the instance is running.

#### Scenario: Due target
- **WHEN** the scheduled time of a target passes while the instance is running
- **THEN** publishing of that target starts within 30 seconds

### Requirement: Publish now
The system SHALL allow a draft or scheduled post to be published immediately on request.

#### Scenario: Publish a draft now
- **WHEN** a valid draft is published on request
- **THEN** all its targets start publishing without waiting for a scheduled time

### Requirement: A target is never published twice
The system SHALL ensure that each target is taken for publishing by one worker only, including when two Sendcast processes share one data directory.

#### Scenario: Two processes, one data directory
- **WHEN** two Sendcast processes with schedulers share a data directory and a target becomes due
- **THEN** exactly one of them publishes the target

### Requirement: Temporary failures are retried
The system SHALL retry a target after a rate-limit response, a server error or a network error, waiting longer after each attempt, up to 5 attempts. A request the platform rejects as invalid SHALL fail at once without a retry.

#### Scenario: Server error, then success
- **WHEN** a platform answers with a server error on the first attempt and accepts the second
- **THEN** the target becomes `published`, and its history shows both attempts

#### Scenario: Retries used up
- **WHEN** a platform answers with a server error on 5 attempts in a row
- **THEN** the target becomes `failed` with the last error as the reason

#### Scenario: Invalid request
- **WHEN** a platform rejects a request as invalid
- **THEN** the target becomes `failed` at once with the platform's message

### Requirement: Expired credentials trigger one refresh
When a platform rejects a request because the credentials are no longer valid, the system SHALL refresh the credentials once and repeat the request once. If that fails, the target SHALL become `needs_attention` and the account SHALL be marked as needing reconnection.

#### Scenario: Refresh succeeds
- **WHEN** a platform rejects the credentials and the refresh succeeds
- **THEN** the request is repeated once and the target continues

#### Scenario: Refresh fails
- **WHEN** a platform rejects the credentials and the refresh fails
- **THEN** the target becomes `needs_attention` and the account is marked as needing reconnection

### Requirement: Asynchronous processing is tracked
When a platform accepts media and processes it after the upload, the target SHALL be in the state `processing` until the platform reports the result. If no result arrives within the connector's declared time limit, the target SHALL become `needs_attention`.

#### Scenario: Video processed
- **WHEN** a platform reports that an uploaded video is ready
- **THEN** the target continues and becomes `published`

#### Scenario: Processing times out
- **WHEN** a platform has reported no result within the connector's time limit
- **THEN** the target becomes `needs_attention` with a note to check the platform

### Requirement: Posts missed while the instance was down
On start, the system SHALL publish scheduled targets whose time passed no more than a configurable grace period ago, 12 hours by default. Older targets SHALL become `needs_attention` with the reason "missed" and SHALL NOT be published automatically.

#### Scenario: Short downtime
- **WHEN** the instance starts 2 hours after a target's scheduled time
- **THEN** the target is published

#### Scenario: Long downtime
- **WHEN** the instance starts 3 days after a target's scheduled time
- **THEN** the target becomes `needs_attention` with the reason "missed" and is not published

### Requirement: Interrupted publishing is not repeated blindly
A target that was `publishing` when the process stopped SHALL NOT be published again automatically unless its connector can confirm that nothing was published. Otherwise it SHALL become `needs_attention` with a note to check the platform.

#### Scenario: Stopped during upload
- **WHEN** the process stops while a target is uploading and its connector cannot confirm the result
- **THEN** after restart the target is `needs_attention` and is not published again

### Requirement: Failed targets can be retried on request
The system SHALL allow a `failed` or `needs_attention` target to be retried on request.

#### Scenario: Manual retry
- **WHEN** a failed target is retried on request
- **THEN** it is published again from the start with a fresh set of attempts
