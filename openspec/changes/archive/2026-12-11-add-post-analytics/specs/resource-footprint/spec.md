# Spec Delta

## MODIFIED Requirements

### Requirement: An idle instance does almost no work
An idle instance SHALL sleep until the next scheduled target, token refresh, cleanup or analytics check is due, and SHALL NOT poll on a short fixed interval.

#### Scenario: Nothing scheduled
- **WHEN** an instance has no scheduled targets and no pending work
- **THEN** its processor use over 10 minutes is negligible

#### Scenario: Analytics on, nothing due
- **WHEN** analytics are on for several accounts and no check is due for the next hour
- **THEN** the instance sleeps until the first check is due

## ADDED Requirements

### Requirement: Analytics stay within the memory budget
Collecting analytics and importing an export file of up to 10 MB SHALL keep the instance within its published memory budget. A larger export file SHALL be refused with the limit.

#### Scenario: Import while idle
- **WHEN** a 10 MB LinkedIn export is imported on an otherwise idle instance
- **THEN** peak memory stays within the budget
