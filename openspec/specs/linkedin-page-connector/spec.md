# linkedin-page-connector Specification

## Purpose
Lets a person publish text, images, video and document carousels to the LinkedIn Company Pages they administer, through a LinkedIn app approved for the Community Management API.

## Requirements

### Requirement: Connect LinkedIn Company Pages
The connector SHALL connect through a browser login with the person's own LinkedIn app, list the Pages the person administers, and save the Pages they choose. Its app keys SHALL be separate from the LinkedIn profile connector's.

#### Scenario: Choose a Page
- **WHEN** the login finds three Pages the person administers and they choose one
- **THEN** one account is saved, named after the Page

#### Scenario: App not approved
- **WHEN** LinkedIn refuses the organisation permissions because the app lacks the Community Management API
- **THEN** connecting fails and says that the app needs that product approved, linking to the guide

### Requirement: Publish to a LinkedIn Company Page
The connector SHALL publish as the Page: text up to 3,000 characters, up to 20 images, one video, or one PDF document shown as a carousel with its title, with visibility fixed to public.

#### Scenario: Document carousel
- **WHEN** a target with one PDF and a document title is published
- **THEN** the Page post shows the PDF as a carousel with that title

#### Scenario: Document with images
- **WHEN** a target carries a PDF and an image
- **THEN** validation fails and says a post carries either one document, images or one video

### Requirement: Publishing follows the profile connector's upload and recovery rules
The connector SHALL upload images, video and documents and SHALL recover after a restart the same way the LinkedIn profile connector does, so that nothing is posted twice.

#### Scenario: Restart after the post request
- **WHEN** the service restarts after the post request was sent and before its answer was saved
- **THEN** the target is `needs_attention` and is not posted again on its own

### Requirement: Comment under a published Page post
The LinkedIn Company Page connector SHALL post a comment of up to 1,250 characters as the Page on the Page's published post. It needs `w_organization_social_feed`, asked for under the same `SENDCAST_LINKEDIN_COMMENTS=1` setting as the member connector; validation SHALL refuse a comment on a Page whose login was not granted it.

#### Scenario: Comment as the Page
- **WHEN** a Page target's comment is posted
- **THEN** LinkedIn receives a comment on the post's URN whose actor is the Page's organization URN

#### Scenario: Page login without the permission
- **WHEN** a Page target whose login was not granted `w_organization_social_feed` carries a comment
- **THEN** validation fails with `linkedin_comment_permission`
