# web-composer Specification

## Purpose
Defines the web screens a person uses in Sendcast: the composer for writing and scheduling posts, the calendar, and the screens for accounts and groups.

## Requirements

### Requirement: Write one post for several accounts
The composer SHALL let a person pick accounts one by one or by group, write shared text, attach media, and choose to publish now, schedule for a time or save a draft.

#### Scenario: Schedule to a group
- **WHEN** a person chooses a group, writes text, picks a time and schedules
- **THEN** a post with one target per account of the group is scheduled for that time

#### Scenario: Save a draft
- **WHEN** a person saves without a time
- **THEN** the post is kept as a draft and can be reopened from the calendar or the draft list

### Requirement: Give a target its own content
For each selected account, the composer SHALL let the person switch the target to its own text and media, and switch it back to the shared content.

#### Scenario: Different text for X
- **WHEN** the person switches the X target to its own content and edits it
- **THEN** the shared text and the other targets are unchanged

#### Scenario: Back to shared
- **WHEN** the person switches a target back to the shared content
- **THEN** the person confirms that the target's own text will be dropped, and the target shows the shared text again

### Requirement: Each target shows its connector's fields
For each selected account, the composer SHALL show the options, counters and media rules its connector declares, and only those.

#### Scenario: Site target selected
- **WHEN** a site account is selected
- **THEN** title, slug, description, tags and cover fields appear for that target

#### Scenario: Thread on X
- **WHEN** the person adds a part to an X target
- **THEN** a second text box appears for that target with its own counter and media

### Requirement: Problems are shown while writing
The composer SHALL show, for each target, its counted length against its limit and its validation problems while the person writes. Scheduling SHALL be blocked while any target has an error, and the blocking errors SHALL be listed.

#### Scenario: Over the limit
- **WHEN** the text passes one target's limit
- **THEN** that target's counter and error appear within a second, and the others stay valid

#### Scenario: Schedule with an error
- **WHEN** the person tries to schedule while one target has an error
- **THEN** nothing is scheduled, and the error is shown next to its target

### Requirement: Preview each target
The composer SHALL show a plain preview of each target with the text, media and thread parts it will publish.

#### Scenario: Preview a thread
- **WHEN** an X target has three parts
- **THEN** its preview shows three posts in order with their media

### Requirement: Calendar of posts
The system SHALL show a calendar with month and list views of drafts with a planned time, scheduled posts and published posts, with each post's targets and their states. The calendar SHALL be filterable by account and by group.

#### Scenario: Open a scheduled post
- **WHEN** the person selects a scheduled post in the calendar
- **THEN** it opens in the composer for editing

#### Scenario: Failed target visible
- **WHEN** a post has a failed target
- **THEN** the calendar marks the post, and the target shows its reason and a retry action

### Requirement: Posts that need attention are listed
The system SHALL show, on the first screen, every target in the state `failed`, `needs_attention` or `partial` and every account that needs reconnecting.

#### Scenario: Account needs reconnecting
- **WHEN** an account is in the state `reconnect_required`
- **THEN** the first screen shows it with a reconnect action

### Requirement: Manage accounts and groups in the browser
The system SHALL provide screens to connect, check and disconnect accounts, to enter platform app keys, and to create, edit and delete groups.

#### Scenario: Add an account to a group
- **WHEN** the person adds a connected account to a group on the groups screen
- **THEN** the group shows the account, and the composer selects it when that group is chosen

### Requirement: The screens work without external resources
The web screens SHALL load every script, style and font from the Sendcast instance itself and SHALL be usable on a phone-width screen.

#### Scenario: No internet except the platforms
- **WHEN** the browser can reach the instance but no other website
- **THEN** every screen loads and works

#### Scenario: Phone
- **WHEN** the composer is opened on a 390-pixel-wide screen
- **THEN** a post can be written, given media and scheduled without horizontal scrolling

### Requirement: Options with platform values are offered as choices
For an option whose values come from the platform, the composer SHALL list the values fetched for the target's account and SHALL let the person type a value when the list cannot be fetched.

#### Scenario: Choose a board
- **WHEN** a person selects a Pinterest target and opens its board field
- **THEN** the field lists that account's boards by name

#### Scenario: Values unavailable
- **WHEN** the board list cannot be fetched
- **THEN** the field accepts a typed value and says the list could not be loaded

### Requirement: The connection screen shows the verification label and limits first
The connection screen SHALL show each connector's verification label and, before the setup steps, the limits and risks from its guide's "Before you start" section.

#### Scenario: Unverified connector
- **WHEN** a person opens the TikTok connection screen
- **THEN** it shows "Not yet verified in Sendcast" and the audit limit before any setup step

### Requirement: Choose accounts after a login
After a login that finds several accounts for a connector that declares a choice, the screens SHALL list the found accounts with their names and pictures and save the ones the person selects.

#### Scenario: Pages listed
- **WHEN** a Facebook login finds five Pages
- **THEN** the person sees the five Pages, selects two and saves them

### Requirement: Warnings that do not block are shown per target
The composer SHALL show a connector's warnings, such as an audit limit on a public video, next to the target they concern without preventing scheduling.

#### Scenario: Private upload warning
- **WHEN** a YouTube target is set to public
- **THEN** the composer shows the audit warning and the post can still be scheduled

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

### Requirement: Write a comment for each target
Each target card whose connector takes comments SHALL offer a comment field with its own counter, problems and warnings, and an "Insert link to …" button for every other selected account. Cards of connectors without comments SHALL show no comment field.

#### Scenario: Link the X comment to the site
- **WHEN** the person selects an X account and a site account, opens the X card's comment and presses "Insert link to" the site
- **THEN** `{link:<site account id>}` is inserted, the counter counts it as 23, and the preview shows the comment with the site's name in place of the link

#### Scenario: Comment problems
- **WHEN** the comment is longer than the platform allows
- **THEN** the card shows the problem under the comment field and scheduling is refused

### Requirement: The comment's state is shown with its target
An edited post's target card SHALL show its comment's state, its reason when it waits, failed or needs attention, a link to the posted comment, and a retry button for a failed or needs-attention comment. The calendar's list SHALL show the same state beside the target.

#### Scenario: Waiting for the site
- **WHEN** the X target is published and its comment waits for the site
- **THEN** the X card says the comment is waiting for the site account

#### Scenario: Retry from the composer
- **WHEN** the person presses "Retry comment" on a failed comment
- **THEN** the comment is scheduled again and the card shows its new state
