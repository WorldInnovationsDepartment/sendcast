# git-site-connector Specification

## Purpose
Lets a person publish an article to a static website by committing a markdown file, with its images and video, to the site's GitHub repository, so the site's own build publishes it.

## Requirements

### Requirement: Connect a site repository
The connector SHALL connect a site by a GitHub repository, a branch and an access token the person enters. It SHALL check that the token can read and write the repository's contents before saving the account.

#### Scenario: Site connected
- **WHEN** a person enters a repository, a branch and a token that can write to it
- **THEN** the site appears as an account named after its address

#### Scenario: Token cannot write
- **WHEN** the token can read but not write the repository
- **THEN** the account is not saved, and the error says which permission is missing

### Requirement: Each site defines its own layout
A site account SHALL hold: the path pattern for article files, the path patterns for image and video files, the public address prefix of those media files, the header template of an article, the commit message pattern and the pattern of the article's public address.

#### Scenario: Site with its own layout
- **WHEN** a site is configured with the article path `content/blog/{slug}.md` and the image path `static/images/{slug}-{name}`
- **THEN** an article with the slug `hello` and the image `cover.webp` is committed to `content/blog/hello.md` and `static/images/hello-cover.webp`

#### Scenario: Layout check
- **WHEN** a site's layout is saved with a pattern that uses an unknown placeholder
- **THEN** the layout is rejected with the unknown placeholder named

### Requirement: An article has a title, a slug and site fields
A site target SHALL have a title and a slug, and MAY have a description, tags, a cover image with alternative text and a date. The slug SHALL default from the title and be editable. The date SHALL default to the target's publish time.

#### Scenario: Slug from title
- **WHEN** a site target is given the title "Technically My Father" and no slug
- **THEN** the slug defaults to `technically-my-father`

#### Scenario: Missing title
- **WHEN** a site target has no title
- **THEN** validation fails and names the title field

### Requirement: The article file follows the site's header template
The committed article SHALL consist of the site's header template filled with the target's fields, followed by the target's text as markdown, unchanged.

#### Scenario: Header filled
- **WHEN** an article with a title, a date, two tags and a cover image is published
- **THEN** the committed file starts with the site's header carrying those values, followed by the article text

#### Scenario: Special characters in the title
- **WHEN** the title contains a quotation mark and a colon
- **THEN** the header is still valid for the site's build

### Requirement: Images and video are committed with the article
Images and video attached to a site target SHALL be committed to the site's media paths in the same commit as the article. The composer SHALL offer to insert each attached file into the text using its public address.

#### Scenario: Article with a video
- **WHEN** an article with one image and one video is published
- **THEN** one commit adds the article file, the image file and the video file

#### Scenario: Insert a video into the text
- **WHEN** the person inserts an attached video into the article text
- **THEN** the text receives a video element that points to the video's public address on the site

### Requirement: Site media has a size limit
A site account SHALL have a size limit per media file, 25 MB by default and never above GitHub's own limit for a single file. A larger file SHALL fail validation.

#### Scenario: Video above the limit
- **WHEN** a site target has a 60 MB video and the site's limit is 25 MB
- **THEN** validation fails with the file's size and the site's limit

### Requirement: An existing article is not overwritten by accident
If a file already exists at the article's path, validation SHALL fail unless the target is marked as an update of that article.

#### Scenario: Slug already used
- **WHEN** an article is scheduled with a slug whose file already exists in the repository
- **THEN** validation fails and suggests changing the slug or marking the target as an update

#### Scenario: Update an article
- **WHEN** a target marked as an update is published
- **THEN** the existing file is replaced in one commit

### Requirement: Publishing is one commit and reports the article's address
The connector SHALL publish an article as a single commit on the configured branch. The target SHALL become `published` when the commit is accepted and SHALL record the commit and the article's public address. Sendcast SHALL NOT wait for the site's build.

#### Scenario: Commit accepted
- **WHEN** GitHub accepts the commit
- **THEN** the target is `published` and records the commit and the address the article will have

#### Scenario: Branch moved during publishing
- **WHEN** the branch receives another commit while the article is being published
- **THEN** the connector retries on top of the new commit and does not overwrite it
