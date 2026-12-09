# Spec Delta

## ADDED Requirements

### Requirement: An MCP client on another machine can send local files
An MCP client that reaches the instance over HTTP SHALL be able to stage a file from its own machine by calling `create-upload-link` and sending the file with the returned command, with no API token on that machine. The server's instructions SHALL name `create-upload-link` for local files, and a `stage-media` call whose path the instance cannot read SHALL fail with a hint that names it.

#### Scenario: Local file through the HTTP MCP server
- **WHEN** a client calls `create-upload-link` over `/mcp`, runs the returned command on its own machine and schedules a post with the media id from the answer
- **THEN** the post is scheduled with that file

#### Scenario: Path that is only on the client's machine
- **WHEN** a client calls `stage-media` with a path that does not exist on the instance's machine
- **THEN** the call fails with `file_unreadable`, and its hint says the path is read on the instance's machine and names `create-upload-link`

#### Scenario: Instructions
- **WHEN** a client initializes
- **THEN** the instructions mention `create-upload-link` for files on the client's machine
