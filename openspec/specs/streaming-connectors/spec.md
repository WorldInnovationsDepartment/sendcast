# streaming-connectors Specification

## Purpose
Lets a person send scheduled messages and announcements to their own Twitch and Kick channel chats from Sendcast, for stream reminders and links.

## Requirements

### Requirement: Streaming connectors say they send chat messages
The Twitch and Kick connectors SHALL state in their summary, in the connection flow and in their guides that a target becomes a message in the channel's chat, not a post on a profile.

#### Scenario: Connecting Twitch
- **WHEN** a person opens the Twitch connection screen
- **THEN** it says that posts are sent as chat messages or announcements in their channel

### Requirement: Connect a Twitch channel
The Twitch connector SHALL connect through a browser login with the person's own Twitch app, asking only for the permissions to send chat messages and announcements, and SHALL renew access with the refresh token.

#### Scenario: Channel connected
- **WHEN** a person approves the login on Twitch
- **THEN** their channel is saved with its name and picture

### Requirement: Send a Twitch chat message or announcement
The Twitch connector SHALL send text of up to 500 characters as a chat message, or as an announcement with a colour when the target asks for one. Media SHALL be refused at validation.

#### Scenario: Announcement
- **WHEN** a target sets the announcement option with the colour purple
- **THEN** a purple announcement appears in the channel's chat

#### Scenario: Message too long
- **WHEN** a target's text is 600 characters
- **THEN** validation fails with the limit of 500

### Requirement: Connect and message a Kick channel
The Kick connector SHALL connect through a browser login with the person's own Kick app and SHALL send text of up to 500 characters as a chat message in the person's channel. Media SHALL be refused at validation.

#### Scenario: Message sent
- **WHEN** a Kick target is published
- **THEN** the message appears in the channel's chat and the target records the channel's address
