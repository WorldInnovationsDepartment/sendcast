# Proposal

## Why

Planning a week means looking at the month view, spotting a gap, and then going to the composer and typing that date again by hand. The composer can already be opened with a time filled in (`/compose?at=`), but the calendar never links there, so an empty day is a dead end. Postiz and similar schedulers let you start a post from an empty slot. Sendcast should do the same.

## What Changes

- In the month view, a day with no posts, at a time that can still be scheduled, becomes a link to the composer with that day's date and a default time already filled in.
- The default time is 09:00 on a future day. Today it is the first whole hour at least 30 minutes from now. Today is not linked when no such hour is left in it.
- A future day that already has posts keeps its post links and also gets an add link. On desktop it is a strip under the posts with a "+". On a phone, where the cell already opens the day sheet, it is a "Schedule another post" link at the end of that sheet. Its time is the same default, skipping hours that already have a post that day.
- Past days stay as they are: they are not linked to the composer.
- The link shows a "+" on hover and on keyboard focus. Its accessible name says what it does (for example, "Schedule a post on Tuesday 8 December").
- It works without scripting and at phone widths. On a phone, tapping an empty schedulable day opens the composer. The composer renders the prefilled time into its field on the server, so it is there even with scripting off.
- After saving a post with a time, the composer returns to the calendar month of that time, not always to the current month, so the new post is visible.
- Out of scope: carrying the calendar's account or group filter into the composer; week or day views; drag-and-drop.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-composer`: the calendar gains requirements for starting a post from an empty day, and for adding another post to a day that already has posts. It sits next to "Calendar of posts", which the in-flight `bootstrap-sendcast` change defines and does not change.

## Impact

- `src/web/mod.rs`: the `Day` view model gains the link to compose (or none), worked out from the instance time zone and clock.
- `templates/calendar.html`: empty schedulable days render a link instead of a plain date. Busy schedulable days get an add strip in the cell and an add link in the day sheet.
- `static/app.css`: the "+" affordance, the hover and focus states, and a whole-cell tap target at phone widths.
- `templates/compose.html` and the `ComposePage` struct: render the prefilled value of the `#when` field on the server.
- `static/composer.js`: after a save, redirect to `/calendar?month=YYYY-MM` for the saved time.
- `src/web/tests.rs`: tests of the calendar and compose markup against a fixed clock.
- No API or store change.
