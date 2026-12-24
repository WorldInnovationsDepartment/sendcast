# Spec Delta

## ADDED Requirements

### Requirement: A connector can take comments under its own posts
A connector SHALL be able to declare that it takes comments, with the comment's longest text and how it is counted, and post a comment under a post it published, saving progress before the request that makes it public. A connector without that declaration SHALL need no change and SHALL be listed as taking no comments.

#### Scenario: Connector listing
- **WHEN** an agent runs `list-connectors`
- **THEN** X, LinkedIn, LinkedIn Company Page and YouTube each show their comment rules, and Telegram shows none

#### Scenario: Stand-in platform
- **WHEN** the fake connector's comment is posted against its local stand-in
- **THEN** the stand-in receives the comment for the post's id, and the comment records the id and address it returned
