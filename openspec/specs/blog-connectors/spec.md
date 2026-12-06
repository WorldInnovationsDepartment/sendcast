# blog-connectors Specification

## Purpose
Lets a person publish articles and posts from Sendcast to blogs and newsletters: WordPress sites, DEV (and other Forem sites), Hashnode, Medium, Tumblr and Listmonk.

## Requirements

### Requirement: Article targets carry a title and markdown body
Article connectors (WordPress, DEV, Hashnode, Medium) SHALL require a title option and SHALL treat the target's text as a markdown body, converting it only where the platform does not accept markdown.

#### Scenario: No title
- **WHEN** a WordPress target has no title
- **THEN** validation fails and names the title option

#### Scenario: Markdown to a platform that wants HTML
- **WHEN** a WordPress target's body has headings and a list in markdown
- **THEN** the published post shows them as headings and a list

### Requirement: Connect and publish to WordPress
The WordPress connector SHALL connect with a site address, a username and an application password, and SHALL publish a post with a status (published or draft), categories, tags, an excerpt and an optional featured image.

#### Scenario: Application passwords disabled
- **WHEN** the site refuses the application password
- **THEN** connecting fails and says how to create an application password and that some security plugins disable them

#### Scenario: Featured image
- **WHEN** a target carries one image
- **THEN** it is uploaded to the site's media library and set as the post's featured image

### Requirement: Connect and publish to DEV
The DEV connector SHALL connect with an API key and an optional Forem site address (default `https://dev.to`), and SHALL publish an article with up to 4 tags, a canonical address, a series and a draft option.

#### Scenario: Too many tags
- **WHEN** a DEV target carries five tags
- **THEN** validation fails with the limit of four

### Requirement: Connect and publish to Hashnode
The Hashnode connector SHALL connect with a personal access token and a publication, and SHALL publish an article with tags, a subtitle, a canonical address and an optional cover image.

#### Scenario: Unknown publication
- **WHEN** the publication id does not belong to the token's user
- **THEN** connecting fails and says where to find the publication id

### Requirement: Connect and publish to Medium
The Medium connector SHALL connect with an integration token and SHALL publish a story with up to 5 tags, a canonical address, a publish status and an optional publication.

#### Scenario: Token refused
- **WHEN** Medium refuses the integration token
- **THEN** connecting fails, and the error says that Medium no longer issues new integration tokens and links to the guide

### Requirement: Connect and publish to Tumblr
The Tumblr connector SHALL connect through a browser login with the person's own Tumblr app, SHALL let the person choose the blog, and SHALL publish text, image and video posts with tags.

#### Scenario: Several blogs
- **WHEN** the person's Tumblr account has three blogs
- **THEN** they choose which blog or blogs to connect, and each becomes its own account

### Requirement: Connect and send a Listmonk campaign
The Listmonk connector SHALL connect with a Listmonk address, an API user and a token, and SHALL publish a target as a campaign with a subject to the chosen lists, either sent at once or left as a draft.

#### Scenario: Send a campaign
- **WHEN** a Listmonk target with a subject and two lists is published
- **THEN** a campaign is created and started for those lists, and the target records the campaign's address

#### Scenario: No list chosen
- **WHEN** a Listmonk target has no list
- **THEN** validation fails and names the lists option
