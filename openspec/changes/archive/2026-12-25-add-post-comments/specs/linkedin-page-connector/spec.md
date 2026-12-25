# Spec Delta

## ADDED Requirements

### Requirement: Comment under a published Page post
The LinkedIn Company Page connector SHALL post a comment of up to 1,250 characters as the Page on the Page's published post. It needs `w_organization_social_feed`, asked for under the same `SENDCAST_LINKEDIN_COMMENTS=1` setting as the member connector; validation SHALL refuse a comment on a Page whose login was not granted it.

#### Scenario: Comment as the Page
- **WHEN** a Page target's comment is posted
- **THEN** LinkedIn receives a comment on the post's URN whose actor is the Page's organization URN

#### Scenario: Page login without the permission
- **WHEN** a Page target whose login was not granted `w_organization_social_feed` carries a comment
- **THEN** validation fails with `linkedin_comment_permission`
