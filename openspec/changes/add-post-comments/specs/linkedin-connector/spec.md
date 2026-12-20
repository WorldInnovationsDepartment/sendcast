# Spec Delta

## ADDED Requirements

### Requirement: Comment under a published LinkedIn post
The LinkedIn connector SHALL post a comment of up to 1,250 characters as the member on the member's published post. LinkedIn requires `w_member_social_feed` (Community Management API product) for comments: logins SHALL ask for it only when `SENDCAST_LINKEDIN_COMMENTS=1` is set, SHALL record what LinkedIn granted, and validation SHALL refuse a comment on an account whose login was not granted it.

#### Scenario: Comment posted
- **WHEN** a LinkedIn target's comment is posted
- **THEN** LinkedIn receives a comment on the post's URN with the member as the actor, and the comment records its id and an address that opens it

#### Scenario: Permission missing
- **WHEN** a LinkedIn target whose login was not granted `w_member_social_feed` carries a comment
- **THEN** validation fails with `linkedin_comment_permission` and says to add the Community Management API product, set `SENDCAST_LINKEDIN_COMMENTS=1` and connect again

#### Scenario: Refused by LinkedIn
- **WHEN** LinkedIn refuses the comment for a missing permission
- **THEN** the comment fails and its hint names the Community Management API product
