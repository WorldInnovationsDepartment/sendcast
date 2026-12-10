# resource-footprint Specification

## Purpose
Keeps Sendcast small enough to run beside other software on a low-memory machine, by stating a memory budget and how the program is packaged, and by checking both on every release.

## Requirements

### Requirement: One program with everything inside
Sendcast SHALL be delivered as one executable file that contains the web screens, the database engine and all connectors. It SHALL need no language runtime, database server, queue or other service at run time.

#### Scenario: Bare machine
- **WHEN** the executable is copied to a machine with only the operating system and started
- **THEN** every feature works

### Requirement: Memory stays within a published budget
A running instance SHALL use no more than 40 MB of resident memory when idle with 1,000 stored posts, and no more than 96 MB while receiving and publishing a 500 MB video. The budget SHALL be published in the project's documentation.

#### Scenario: Idle
- **WHEN** an instance with 1,000 stored posts has been idle for 10 minutes
- **THEN** its resident memory is 40 MB or less

#### Scenario: Large video
- **WHEN** a 500 MB video is uploaded and published to a stand-in platform
- **THEN** the instance's peak resident memory is 96 MB or less

### Requirement: The budget is measured on every release
The project SHALL have a repeatable measurement of idle and peak memory that runs before each release. A release SHALL NOT be made when the measurement exceeds the budget.

#### Scenario: Regression
- **WHEN** a change raises idle memory above the budget
- **THEN** the measurement fails and the release is blocked

### Requirement: An idle instance does almost no work
An idle instance SHALL sleep until the next scheduled target, token refresh, cleanup or analytics check is due, and SHALL NOT poll on a short fixed interval.

#### Scenario: Nothing scheduled
- **WHEN** an instance has no scheduled targets and no pending work
- **THEN** its processor use over 10 minutes is negligible

#### Scenario: Analytics on, nothing due
- **WHEN** analytics are on for several accounts and no check is due for the next hour
- **THEN** the instance sleeps until the first check is due

### Requirement: Releases cover small machines
Each release SHALL provide ready-to-run executables for 64-bit ARM Linux and 64-bit x86 Linux, and a container image for both.

#### Scenario: Raspberry Pi
- **WHEN** the ARM Linux executable is started on a Raspberry Pi 4 with a 64-bit system
- **THEN** it runs without installing anything else

### Requirement: Analytics stay within the memory budget
Collecting analytics and importing an export file of up to 10 MB SHALL keep the instance within its published memory budget. A larger export file SHALL be refused with the limit.

#### Scenario: Import while idle
- **WHEN** a 10 MB LinkedIn export is imported on an otherwise idle instance
- **THEN** peak memory stays within the budget
