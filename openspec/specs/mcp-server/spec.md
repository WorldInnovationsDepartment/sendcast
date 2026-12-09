# mcp-server Specification

## Purpose
Lets MCP clients such as Claude and Cursor drive Sendcast: the same operations as the API and CLI, offered as MCP tools over standard input and output and over HTTP, behind a setting that is on by default.

## Requirements

### Requirement: Every operation is an MCP tool
The MCP server SHALL list every operation as a tool with the operation's name, its purpose and notes as the description, and its input schema. The only exception SHALL be the operation that turns the MCP server on or off. A tool whose operation changes nothing SHALL be marked read-only.

#### Scenario: Tool list matches the operations
- **WHEN** an MCP client lists the tools
- **THEN** every operation except `set-mcp-server` is listed with the same name and input schema as in the API description

#### Scenario: Read-only marking
- **WHEN** an MCP client lists the tools
- **THEN** `list-accounts` is marked read-only and `schedule-post` is not

### Requirement: A tool call gives the operation's result or its structured errors
Calling a tool SHALL run the operation with the given arguments and return its result as JSON text. When the operation fails, the call SHALL return a tool error whose text is the same `{"errors": [...]}` JSON, with code, path, message and hint, that the API and CLI return.

#### Scenario: Successful call
- **WHEN** an MCP client calls `list-accounts`
- **THEN** the result text is the same JSON that `sendcast list-accounts` prints

#### Scenario: Failed call
- **WHEN** an MCP client calls `validate-post` naming an account that does not exist
- **THEN** the result is marked as an error and its text holds the `unknown_account` error with its hint

#### Scenario: Unknown tool
- **WHEN** an MCP client calls a tool that does not exist
- **THEN** it gets a protocol error naming the tool

### Requirement: The MCP server runs as a command over standard input and output
`sendcast mcp` SHALL serve MCP over standard input and output. Like other commands, it SHALL work on the instance named by `SENDCAST_URL` with the API token from the environment or the protected token file, and on the local data folder otherwise. It SHALL write nothing but protocol messages to standard output.

#### Scenario: Client starts the command
- **WHEN** an MCP client starts `sendcast mcp` and sends an initialize request followed by a tool list request
- **THEN** it gets a valid initialize answer naming Sendcast and its version, then the tool list

#### Scenario: Against a running instance
- **WHEN** `sendcast mcp` runs with `SENDCAST_URL` and a token set and a client stages a local file and schedules a post with it
- **THEN** the file is sent to the instance and the post is scheduled there

#### Scenario: Token as an argument
- **WHEN** `sendcast mcp` is started with a `--token` argument
- **THEN** it refuses and says where the token belongs

### Requirement: The instance serves MCP over HTTP
The instance SHALL accept MCP messages at `POST /mcp` and answer each request with a JSON body. Every request SHALL need a valid API token; a signed-in browser session SHALL NOT be enough. A request whose `Origin` is not the instance's own SHALL be refused.

#### Scenario: Call with a token
- **WHEN** a client sends a tool list request to `/mcp` with a valid API token
- **THEN** it gets the tool list as JSON

#### Scenario: No token
- **WHEN** a client sends a request to `/mcp` without a token
- **THEN** it is refused with status 401 and an error that says how to get a token

#### Scenario: Request from another site
- **WHEN** a request to `/mcp` carries a valid token and an `Origin` of another site
- **THEN** it is refused

#### Scenario: Notification
- **WHEN** a client sends a notification such as `notifications/initialized`
- **THEN** the instance answers with status 202 and no body

### Requirement: The MCP server is on by default and can be turned off
The MCP server SHALL be on for a new instance. The owner SHALL be able to turn it off and on again on the settings screen and with the `set-mcp-server` operation, and `status` SHALL show whether it is on. When it is off, `/mcp` and `sendcast mcp` SHALL refuse with an `mcp_disabled` error whose hint says how to turn it on.

#### Scenario: New instance
- **WHEN** a new instance is started and a client calls `/mcp` with a valid token
- **THEN** the call works and `status` shows the MCP server as on

#### Scenario: Turned off
- **WHEN** the owner turns the MCP server off and a client then calls `/mcp`
- **THEN** the call is refused with `mcp_disabled`, and `sendcast mcp` exits with the same error

#### Scenario: Turned on again
- **WHEN** the owner turns the MCP server back on
- **THEN** `/mcp` and `sendcast mcp` work again

### Requirement: The settings screen shows how to connect a client
The settings screen SHALL have an MCP server section that shows whether the server is on, offers the switch, and shows ready-to-copy client configs for the standard-input command and for the HTTP address of this instance.

#### Scenario: Section on the settings screen
- **WHEN** the owner opens the settings screen
- **THEN** the MCP section shows the switch, a config with `"command": "sendcast"` and `"args": ["mcp"]`, and the address `<public address>/mcp`

### Requirement: The server follows the MCP handshake
The server SHALL answer `initialize` with its name, version and tools capability, and SHALL agree on protocol version `2025-06-18`, `2025-03-26` or `2024-11-05`, using the client's version when it is one of these and `2025-06-18` otherwise. It SHALL answer `ping` and SHALL answer an unknown method with a method-not-found error.

#### Scenario: Older client
- **WHEN** a client initializes with protocol version `2024-11-05`
- **THEN** the server answers with protocol version `2024-11-05`

#### Scenario: Unknown method
- **WHEN** a client sends `resources/list`
- **THEN** it gets a method-not-found error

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
