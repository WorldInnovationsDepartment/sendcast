# open-network-connectors Specification

## Purpose
Lets a person publish posts, threads and media to open and decentralised networks from Sendcast: Bluesky, Mastodon, Lemmy, Nostr and Farcaster, including self-hosted servers.

## Requirements

### Requirement: Connect a Bluesky account with an app password
The Bluesky connector SHALL connect with a handle or email, an app password and an optional server address (default `https://bsky.social`), and SHALL keep the session renewed without asking for the password again.

#### Scenario: Account connected
- **WHEN** a person enters their handle and an app password
- **THEN** the account is saved with its handle and avatar

#### Scenario: Main password entered
- **WHEN** Bluesky refuses the login
- **THEN** the error says to create an app password in Bluesky's settings and links to the guide

### Requirement: Publish to Bluesky
The Bluesky connector SHALL publish posts of up to 300 graphemes with up to 4 images or 1 video, with alternative text, and hand-written threads. Links, mentions and hashtags SHALL be sent as rich-text facets so they are clickable.

#### Scenario: Post with a link and a mention
- **WHEN** a post contains a link and an `@handle` of an existing account
- **THEN** both are clickable on Bluesky

#### Scenario: Counted in graphemes
- **WHEN** a post of 300 emoji made of several code points each is validated
- **THEN** it passes, because Bluesky counts graphemes

#### Scenario: Thread
- **WHEN** a three-part thread is published
- **THEN** the parts appear as a reply chain and a stop midway makes the target `partial`

### Requirement: Connect a Mastodon account on any server
The Mastodon connector SHALL connect with a server address and an access token, and SHALL read the server's own limits (text length, media count and sizes) when connecting.

#### Scenario: Server with a longer limit
- **WHEN** an account is on a server that allows 5,000 characters
- **THEN** validation for that account uses 5,000, not 500

### Requirement: Publish to Mastodon
The Mastodon connector SHALL publish statuses with media and alternative text, hand-written threads, and options for visibility, content warning and language. It SHALL wait for video processing to finish before posting.

#### Scenario: Content warning
- **WHEN** a target sets a content warning
- **THEN** the status appears behind that warning

### Requirement: Connect and publish to Lemmy
The Lemmy connector SHALL connect with a server address, a username and a password, and SHALL publish a post with a required title, a body, an optional link and image, and a community chosen from the account's server.

#### Scenario: No title
- **WHEN** a Lemmy target has no title
- **THEN** validation fails and names the title option

#### Scenario: Choose a community
- **WHEN** the person opens the community option
- **THEN** the communities from the account's server are listed to choose from

### Requirement: Connect and publish to Nostr
The Nostr connector SHALL connect with a private key (`nsec` or hex) and a list of relays, SHALL sign each note locally, and SHALL send it to every listed relay. The private key SHALL never leave the instance.

#### Scenario: Some relays fail
- **WHEN** a note is accepted by two of four relays
- **THEN** the target is published and records which relays accepted it

#### Scenario: No relay accepts
- **WHEN** no relay accepts the note
- **THEN** the connector reports a temporary error

### Requirement: Connect and publish to Farcaster through Neynar
The Farcaster connector SHALL connect with a Neynar API key and an approved signer, and SHALL publish casts with up to 2 embeds, hand-written threads and an optional channel.

#### Scenario: Signer not approved
- **WHEN** Neynar reports that the signer is not approved
- **THEN** connecting fails and says how to approve the signer
