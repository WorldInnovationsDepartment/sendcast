# Spec Delta

## ADDED Requirements

### Requirement: Comment under a published X post
The X connector SHALL post a comment as a reply from the same account to the published post, to the last part of a thread so the reply reads after the whole thread, counted by X's rules and limit for that account. A link in the comment SHALL carry X's link-price note.

#### Scenario: Reply with the site link
- **WHEN** an X target's comment "More: {link:git_site}" is posted after the site published `https://site.example/a/`
- **THEN** X receives a post "More: https://site.example/a/" replying to the target's post id, and the comment records the reply's address

#### Scenario: Link price note
- **WHEN** an X target's comment contains a link
- **THEN** validation shows the link-price note at `targets[<account>].comment.text` without refusing the post
