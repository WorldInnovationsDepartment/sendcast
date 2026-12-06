# Spec Delta

## ADDED Requirements

### Requirement: Publish a document carousel
The connector SHALL publish a post with one PDF document, shown by LinkedIn as a carousel, with a document title option. A document SHALL NOT be combined with images or video in one post.

#### Scenario: Document post
- **WHEN** a target with text, one PDF and a document title is published
- **THEN** the post appears on the profile with the PDF as a carousel under that title

#### Scenario: Document with a video
- **WHEN** a target carries a PDF and a video
- **THEN** validation fails and says a post carries either one document, images or one video
