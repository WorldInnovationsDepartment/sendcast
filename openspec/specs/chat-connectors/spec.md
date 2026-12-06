# chat-connectors Specification

## Purpose
Lets a person publish posts with text, images, video and documents to a Telegram chat or channel, a Discord channel and a Slack channel from Sendcast.

## Requirements

### Requirement: Connect a Telegram chat with a bot
The Telegram connector SHALL connect with a bot token and a chat (a `@channel` name or a numeric id), and SHALL confirm before saving that the bot can post to that chat.

#### Scenario: Bot is an admin of the channel
- **WHEN** a person enters a valid bot token and a channel where the bot is an admin
- **THEN** the account is saved with the chat's title

#### Scenario: Bot cannot post
- **WHEN** the bot is not a member or lacks the right to post in the chat
- **THEN** connecting fails, saves nothing, and says to add the bot to the chat as an admin

### Requirement: Publish to Telegram
The Telegram connector SHALL publish text up to 4,096 characters alone, or a caption with up to 10 images, videos or documents sent as one album. A caption longer than Telegram allows for media SHALL be refused at validation.

#### Scenario: Album
- **WHEN** a target with text and three images is published
- **THEN** one album with the three images appears in the chat and the target records the message's address when the chat is public

#### Scenario: Caption too long for media
- **WHEN** a target with an image has text longer than Telegram's caption limit
- **THEN** validation fails with the caption limit and the actual length

### Requirement: Connect a Discord channel with a webhook
The Discord connector SHALL connect with a channel webhook address and SHALL confirm the webhook exists before saving. The webhook address SHALL be stored as a secret.

#### Scenario: Valid webhook
- **WHEN** a person enters a working webhook address
- **THEN** the account is saved with the webhook's channel and name

#### Scenario: Deleted webhook
- **WHEN** publishing gets a "not found" answer for the webhook
- **THEN** the target fails with a credentials error and the account shows that it needs a new webhook

### Requirement: Publish to Discord
The Discord connector SHALL publish text up to 2,000 characters with up to 10 attachments, and SHALL offer options for the displayed name and for a forum thread title.

#### Scenario: Forum channel
- **WHEN** a target to a forum channel's webhook carries a thread title
- **THEN** a new forum thread with that title is created with the post as its first message

### Requirement: Connect a Slack channel with a bot
The Slack connector SHALL connect with a bot token and a channel id, and SHALL confirm before saving that the bot is in the channel and may post there.

#### Scenario: Bot not in channel
- **WHEN** the bot has not been invited to the channel
- **THEN** connecting fails and says to invite the bot to the channel

### Requirement: Publish to Slack
The Slack connector SHALL publish a message with up to 10 files, uploading each file through Slack's external upload flow and sharing them with the message in the channel.

#### Scenario: Message with a file
- **WHEN** a target with text and a video is published
- **THEN** one message with the video appears in the channel and the target records its permalink

#### Scenario: Rate limited
- **WHEN** Slack answers with a rate-limit response and a retry time
- **THEN** the connector reports a temporary error with that wait
