# Spec Delta

## ADDED Requirements

### Requirement: Start a post from an empty calendar day
In the month view, each day that has no posts and still has a time that can be scheduled SHALL link to the composer, with that day's date and a default time filled in. Days in the past and days that already have posts SHALL NOT link to the composer. The instance's time zone decides what "today" and "past" mean.

#### Scenario: Empty future day
- **WHEN** the person opens the month view and chooses a future day that has no posts
- **THEN** the composer opens with that day's date and the time 09:00 filled in, and nothing is saved until the person acts in the composer

#### Scenario: Empty day in an adjacent month
- **WHEN** the month grid shows a future day from the next month that has no posts
- **THEN** choosing it opens the composer with that day's date and 09:00

#### Scenario: Today, with time left
- **WHEN** it is 14:20 in the instance's time zone and the person chooses today, which has no posts
- **THEN** the composer opens with today's date and the time 15:00

#### Scenario: Today, close to the hour
- **WHEN** it is 14:40 in the instance's time zone and the person chooses today, which has no posts
- **THEN** the composer opens with today's date and the time 16:00, leaving at least 30 minutes

#### Scenario: Today, with no whole hour left
- **WHEN** it is 22:40 in the instance's time zone and today has no posts
- **THEN** today shows no link to the composer

#### Scenario: Past day
- **WHEN** the month view shows a day before today that has no posts
- **THEN** that day shows no link to the composer

#### Scenario: Filtered view
- **WHEN** the month view is filtered to one account and a future day has posts only for other accounts
- **THEN** that day links to the composer, because the filtered view shows it empty

### Requirement: Add another post to a day that has posts
In the month view, each day that already has posts and still has a free schedulable hour SHALL offer a link to start another post on that day, without changing how its existing posts open. The time filled in SHALL be the default time for that day, skipping each whole hour in which a post on that day already starts. Past days SHALL NOT offer it. The link SHALL be named "Schedule another post on" followed by the full date, and its pointer target SHALL be at least 44 pixels tall.

#### Scenario: Busy future day on desktop
- **WHEN** a future day has a post at 09:00 and the person chooses that day's add link
- **THEN** the composer opens with that day's date and the time 10:00

#### Scenario: Existing posts still open
- **WHEN** a future day has posts and the add link, and the person chooses one of the posts
- **THEN** that post opens in the composer for editing, as before

#### Scenario: Busy today
- **WHEN** it is 14:20, today has a post at 15:00 and the person chooses today's add link
- **THEN** the composer opens with today's date and the time 16:00

#### Scenario: No free hour left today
- **WHEN** it is 21:20 and today has posts at 22:00 and 23:00
- **THEN** today offers no add link, and its posts open as before

#### Scenario: Day whose only post is cancelled
- **WHEN** a future day's only post has been cancelled
- **THEN** the day still shows that post and offers the add link with the default time

#### Scenario: Busy past day
- **WHEN** a day before today has posts
- **THEN** it offers its posts as before and no add link

#### Scenario: Busy day on a phone
- **WHEN** the month view is 390 pixels wide and the person taps a future day that has posts
- **THEN** the day sheet lists its posts and ends with a "Schedule another post" link that opens the composer with that day and the default free time

### Requirement: Return to the scheduled month
After the composer saves a post that has a time, it SHALL return to the calendar month that contains that time, in the instance's time zone.

#### Scenario: Schedule next month
- **WHEN** the person opens an empty day in next month from the calendar and schedules the post
- **THEN** the calendar opens on next month and shows the post on that day

### Requirement: The empty-day link is announced and visible
The link from an empty day SHALL have an accessible name that names the action and the full date. It SHALL show a "+" mark on pointer hover and on keyboard focus, with the focus indicator around the whole day cell. On devices without hover, the "+" SHALL stay visible so schedulable days differ from past ones. The link SHALL work without scripting and at phone widths.

#### Scenario: Screen reader
- **WHEN** assistive technology reaches the link for Tuesday 8 December
- **THEN** it reads "Schedule a post on Tuesday 8 December"

#### Scenario: Screen reader on a busy day
- **WHEN** assistive technology reaches the add link of Tuesday 8 December, which has posts
- **THEN** it reads "Schedule another post on Tuesday 8 December", after that day's posts

#### Scenario: Keyboard
- **WHEN** the person tabs to an empty future day
- **THEN** the "+" mark and the focus indicator appear, and pressing Enter opens the composer with that day filled in

#### Scenario: Phone
- **WHEN** the month view is 390 pixels wide on a touch device
- **THEN** each empty schedulable day shows its "+", past days do not, tapping anywhere in a schedulable day opens the composer with that day filled in, and there is no horizontal scrolling

#### Scenario: Scripting off
- **WHEN** scripting is disabled and the person chooses an empty future day
- **THEN** the composer page is served with that day's date and time already in its time field
