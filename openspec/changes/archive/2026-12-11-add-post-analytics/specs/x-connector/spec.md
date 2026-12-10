# Spec Delta

## ADDED Requirements

### Requirement: X analytics are collected from the account's own posts
The X connector SHALL discover the account's own posts, excluding replies and reposts. It SHALL collect views (impressions), reactions (likes), comments (replies), shares (reposts plus quotes) and saves (bookmarks), and SHALL collect the follower count daily.

#### Scenario: Own post collected
- **WHEN** a post on a connected X account is checked
- **THEN** its snapshot holds views, reactions, comments, shares and saves

#### Scenario: Reply not tracked
- **WHEN** the account replies to another post
- **THEN** the reply is not tracked

### Requirement: X private numbers are collected while X provides them
Within 30 days of a post's publish time, the X connector SHALL also collect the post's private numbers, such as profile clicks and link clicks. After 30 days it SHALL collect only the public numbers.

#### Scenario: Post older than 30 days
- **WHEN** an X post is checked at its 90-day point
- **THEN** its snapshot holds public numbers only and the check does not fail

### Requirement: X analytics are opt-in with a cost estimate
X analytics SHALL be off for each X account until turned on. The switch SHALL show an estimate of the monthly reads and their cost at X's published rate, based on the account's posting rate.

#### Scenario: Turning on X analytics
- **WHEN** a person opens the analytics switch of an X account that posts about 30 times a month
- **THEN** they see the estimated monthly reads and cost before turning it on
