# Design

## Context

- The calendar handler (`src/web/mod.rs`, `calendar`) builds a `Day` view model for each cell of the month grid, using `app.time_zone()` and `app.now()`. The clock can be swapped for `ManualClock` in tests.
- The composer handler already takes `?at=YYYY-MM-DDTHH:MM` and passes it to `composer.js` as `boot.when`. That fills in the `datetime-local` field, and the composer converts it to a time with an offset (`withOffset`). Nothing is saved until the person acts.
- `templates/calendar.html` shows a plain `<span class="date">` for a day with no posts, and an `<a class="date">` to the day sheet for a day with posts. At phone widths, `.month .date::after { inset: 0 }` stretches that anchor over the whole cell.
- How Postiz does it: `CalendarColumn` renders a clickable add area with a hover "+" whenever `!isBeforeNow`, and month cells use a random hour. We copy the hover "+" and the rule against past days, but not the random hour.

## Goals / Non-Goals

**Goals:**
- Compute the link on the server, so it works without scripting and stays the same in every browser.
- Make the schedulability rule a pure function that tests can call with a fixed clock and time zone.

**Non-Goals:**
- Changing the API or the store. The only composer changes are the server-rendered `#when` value and the post-save redirect.
- Any client-side JavaScript for the calendar.

## Decisions

1. **Server-side href, not JS.** `Day` gains `compose_at: Option<String>`, a ready-made `YYYY-MM-DDTHH:MM` value. The template renders `<a class="date add" href="/compose?at=…">` when it is set. Alternative considered: a click handler in `app.js` that reads `data-date`. Rejected because the screens must work with scripting off (the visual-identity spec), and a plain link is accessible and testable from HTML.
2. **Default time: 09:00 on a future day; today, the first whole hour at least 30 minutes ahead.** A fixed morning time is predictable, while Postiz's random hour surprises people and makes tests flaky. Today's prefill must stay in the future while the person writes: the server rejects a schedule time more than 60 seconds in the past (`src/core/posts.rs`, `time_in_past`). A bare "next whole hour" gives two minutes of lead at 14:58, so we require 30 minutes. Alternative considered: always 09:00 and let the composer complain. Rejected because it leads straight to an error. We use whole hours only, so the last slot of the day is 23:00, reachable until 22:30.
3. **A pure helper `default_compose_at(day, now: DateTime<Tz>, taken: &[u32]) -> Option<NaiveDateTime>`**, where `taken` holds the local hours in which that day's shown posts start (in `src/web/mod.rs`, next to the calendar):
   - If `day < today`, return `None`.
   - If `day > today`, return `day 09:00`. If 09:00 does not exist because of a clock change, try the next hours of that day.
   - If `day == today`, take the wall time `now_local + 30 min`, round it up to the next whole hour (an exact hour stays as it is), and step forward one hour while the local time does not exist (DST gap). The 30 minutes are also checked in elapsed time, comparing the resolved instant with `now`, so on a spring-forward day 02:59 gives 05:00 rather than 04:00, which would be one real minute away. Return `None` once the date changes. The ambiguous fall-back hour resolves with `.earliest()`, and the composer's own `withOffset` handles it the same way.
   - Hours in `taken` are skipped as well, moving forward one hour at a time, and the helper returns `None` once the date changes. An empty day passes an empty `taken`, so both kinds of day share one rule.
   - The template gets `t.format("%Y-%m-%dT%H:%M")`. Wall-clock arithmetic happens in `NaiveDateTime`, and existence is checked with `tz.from_local_datetime(..).earliest()`.
   - Every day gets a value or `None`, so the template decides the form from whether `posts` is empty. `taken` comes from the filtered post list, so the slots follow what the person sees. A post whose every target is cancelled does not take its hour, because it will not go out.
4. **Server-rendered prefill.** `ComposePage` gains `when: String` and `compose.html` renders `value="{{ when }}"` on `#when`. `composer.js` still sets it from `boot.when`, which is the same value. The page now works with scripting off, though saving still needs scripting, as before. `?at=` is checked to parse as `%Y-%m-%dT%H:%M` before it is echoed (askama escapes it anyway).
5. **Return to the month.** In `composer.js`, after a save that has a time, redirect to `/calendar?month=` followed by the first 7 characters of `when.value`. That value is the local wall time in the instance zone, because the composer shows the instance zone. Without a time it falls back to `/calendar`.
6. **Markup and affordance.** The anchor keeps the `date` class, so the existing font and phone styles apply. A new `add` class adds a `::before` "+" that appears on `:hover` and `:focus-visible` (opacity only, with no transition under reduced motion; the visual-identity rule allows motion only for position and opacity). The "+" sits centered in the cell, clear of the today grain at the top-right. `aria-label="Schedule a post on {{ day.long }}"`. At phone widths, the existing `.month .date::after { inset: 0 }` already turns the whole cell into the tap target. On desktop, the same `::after` rule is added for `.date.add`, so the whole empty cell is clickable, as in Postiz.
   - Focus: the anchor's own outline would ring a single digit. Instead, `.day:has(.date.add:focus-visible)` draws the focus outline on the cell, and the anchor's outline is removed. `:has` is already used in the stylesheet.
   - The today grain (`.day.today::after`) gets `pointer-events: none`, so it doesn't leave a dead spot.
   - `@media (hover: none)`: the "+" is always visible, so schedulable days differ from past ones on touch devices.
7. **The add link on a day with posts** (reviewed against Hallmark's app-screen rules: a 44px hit target, no hover-only affordance, the accent kept for state):
   - Desktop: the whole cell can't be the target, because the post links have to keep working. A separate `<a class="add-more">` comes after the posts in the cell. `.month .day` becomes a flex column, so the strip grows to fill the space left in the cell, with `min-height: 44px`. The strip shows a "+" in ink, at opacity 0 until the cell is hovered or the link is focused, and always under `@media (hover: none)`. The focus ring is the link's own, around the strip. The accessible name is "Schedule another post on {{ day.long }}". Postiz's add area also sits under the posts.
   - Phone: the cell is about 50px wide and the date's `::after` already covers it to open the day sheet, so there is no room for a second target. `.add-more` is hidden at phone widths. Instead, the day's `.sheet` ends with a text link, "Schedule another post", to the same href. The sheets show only at phone widths, so desktop never sees both.
   - Alternative considered: a small "+" next to the date number in the top row. Rejected because it would be about 16px, under the 44px target, and on today it would sit next to the orange grain.
8. **The "+" uses ink, not Signal orange,** even in adjacent-month cells, whose date is muted. The visual-identity spec saves orange for the primary action, today, and fresh targets.

## Risks / Trade-offs

- [The page is stale after midnight or an hour change, so a link offers a time that is now past] → The composer already validates times and asks for a later one. This is acceptable.
- [The filtered view shows a day as empty when unfiltered it has posts] → This is intended: the person is planning for that filter. The proposal records it as out of scope to carry the filter over.
- [A whole-cell link on desktop catches clicks meant for whitespace] → It is only on empty days, which have nothing else to click.
- [A day whose only post is cancelled still counts as "has posts"] → It still gets the add link, through the busy-day form, so nothing is blocked.
- [Turning the cell into a flex column could change how post rows lay out] → Post rows are already block-level grids, and the strip is the only item that grows. Check at desktop that cell heights and row spacing are unchanged on a day with three posts.
- [On a day packed with posts, the strip is pushed below the cell's minimum height] → The cell grows, as it already does for many posts. The strip keeps its 44px.
- [Up to about 40 new tab stops in the grid before the drafts section] → Accepted. Each stop is a real action. A skip link can follow if it proves annoying.

## Migration Plan

None. This only adds to the markup, and rollback means reverting the commit.
