# MCP server

Sendcast works in Claude, Cursor and any other client that speaks the [Model Context Protocol](https://modelcontextprotocol.io). Every command of the [CLI](cli.md) is also an MCP tool, with the same name, inputs and answers. An agent can list your accounts, stage a video, validate a post and schedule it without a shell.

The MCP server is on by default. Turn it off on the settings screen, or with `sendcast set-mcp-server --enabled false`.

## Before you start

1. Create an API token: in **Settings → API tokens**, or with `sendcast token create claude` on the instance's machine.
2. Put it in `~/.config/sendcast/token` on the machine that runs the client, readable only by you:

   ```sh
   mkdir -p ~/.config/sendcast
   printf '%s\n' 'sct_…' > ~/.config/sendcast/token
   chmod 600 ~/.config/sendcast/token
   ```

   `sendcast mcp` reads the token from that file, or from `SENDCAST_API_TOKEN`, and refuses one given as an argument. Keeping it in the file keeps it out of the client's config.

There are two ways to connect. Use the **command** when the `sendcast` program is installed where the client runs. Use **HTTP** when the client can reach the instance's address and send a header.

## The command (standard input and output)

The client starts `sendcast mcp` and talks to it over standard input and output. With `SENDCAST_URL` set, it works on that instance through its API, and files you stage are uploaded from your machine. Without it, it works on the local data folder, as the CLI does.

### Claude Desktop

In **Settings → Developer → Edit Config** (`claude_desktop_config.json`):

```json
{
  "mcpServers": {
    "sendcast": {
      "command": "sendcast",
      "args": ["mcp"],
      "env": { "SENDCAST_URL": "http://127.0.0.1:8484" }
    }
  }
}
```

Claude Desktop does not read your shell's `PATH`. If it cannot start the server, use the full path from `command -v sendcast`, for example `/Users/you/.local/bin/sendcast`. Restart Claude Desktop after editing.

### Cursor

In `~/.cursor/mcp.json`, or `.cursor/mcp.json` in a project, use the same config as Claude Desktop.

### Claude Code

```sh
claude mcp add sendcast -e SENDCAST_URL=http://127.0.0.1:8484 -- sendcast mcp
```

## HTTP

The instance serves MCP at `<public address>/mcp`, for example `http://127.0.0.1:8484/mcp`, over Streamable HTTP. It answers every request with plain JSON and keeps no session. Send the API token as `Authorization: Bearer <token>`. A signed-in browser session is not accepted. A request that carries an `Origin` header is refused unless it is the instance's public address (`SENDCAST_PUBLIC_URL`).

### Claude Code

```sh
claude mcp add --transport http sendcast http://127.0.0.1:8484/mcp \
  --header "Authorization: Bearer <token>"
```

### Cursor

```json
{
  "mcpServers": {
    "sendcast": {
      "url": "http://127.0.0.1:8484/mcp",
      "headers": { "Authorization": "Bearer <token>" }
    }
  }
}
```

### An instance on another machine

For Sendcast on a VM, a Raspberry Pi or another machine behind [Tailscale Serve](install.md#reach-it-from-your-phone-and-laptop-tailscale-serve), use its tailnet address in place of `http://127.0.0.1:8484`, with either way of connecting:

```json
{
  "mcpServers": {
    "sendcast": {
      "command": "sendcast",
      "args": ["mcp"],
      "env": { "SENDCAST_URL": "https://<machine>.<tailnet>.ts.net" }
    }
  }
}
```

```sh
claude mcp add --transport http sendcast https://<machine>.<tailnet>.ts.net/mcp \
  --header "Authorization: Bearer <token>"
```

The machine running the client must be on the same tailnet. Use Serve, not Funnel: Funnel puts `/mcp` on the public internet, where only the token stands in the way.

### Sending files from your machine over HTTP

A tool call carries only text. Over HTTP, `stage-media` with a `path` reads that path on the instance's machine, not on yours, so `/Users/you/Downloads/cover.jpg` is not found there. To stage a file from the machine running the client, the agent calls `create-upload-link` and runs the command it returns:

```sh
curl -sS --fail-with-body --globoff -T '/Users/you/Downloads/cover.jpg' \
  'https://<machine>.<tailnet>.ts.net/api/v1/media/upload/link/<token>/'
```

`curl -T` streams the file, so a large video works too, and adds the file's name to the address, which becomes the media's name (`--globoff` keeps names with `[` or `{` literal). The answer is the stored media as JSON, and its `id` goes into the post. Give `alt` to `create-upload-link` to set an image's alternative text.

The link needs no API token, so nothing secret goes onto the client's machine or into the agent's transcript. It works for one upload and for 15 minutes; an unknown, used or expired link answers 404. For several files, ask for one link with `files` (up to 100) and run the command once per file; `alt` is then set on each image with `set-media-alt`. The instance's public address (`SENDCAST_PUBLIC_URL`) is what the link points at, so it must be reachable from the client's machine.

With the command (`sendcast mcp` and `SENDCAST_URL`), `stage-media --path` already uploads the local file, and no link is needed.

Claude.ai connectors ask for OAuth, which Sendcast does not offer yet. Use the command or a client that takes a header.

## What the tools do

`tools/list` gives every operation except `set-mcp-server`, so an agent cannot turn off its own connection. Each tool carries the command's one-line purpose and its input schema. Tools that change nothing, such as `list-accounts` or `validate-post`, are marked read-only, so a client can run them without asking.

A result comes back as the same JSON the CLI prints. A failed call is marked as an error and carries the CLI's `{"errors": [...]}`. Each error has a `code`, the `path` of the wrong input, a `message` and usually a `hint` naming the tool that fixes it. The posting workflow in [the agent skill](../skills/sendcast/SKILL.md) works the same way through MCP: list accounts, stage media, validate, then schedule.

The server speaks protocol versions `2025-06-18`, `2025-03-26` and `2024-11-05`. It offers tools only: no resources, prompts or notifications. Batches of messages are answered, as `2025-03-26` requires. Over the command, a `ping` is answered while a long call such as a large upload is still running.

## Turning it off

| Where | How |
|---|---|
| Settings screen | **MCP server → Turn off** |
| Command line | `sendcast set-mcp-server --enabled false` (`--enabled true` to turn it back on) |
| API | `POST /api/v1/set-mcp-server` with `{"enabled": false}` |

`sendcast status` shows `mcp_enabled` and `mcp_url`. While MCP is off, `/mcp` answers 409 with the error `mcp_disabled`, and `sendcast mcp` prints that error and exits with status 5. A `sendcast mcp` that is already running refuses every tool call with the same error, so turning MCP off does not wait for the client to restart.

The switch is a convenience, not a lock. An API token still opens the HTTP API and the CLI while MCP is off. To shut an agent out, revoke its token.

## Security

An MCP client holds an API token, and [a token grants full control](security.md): it can publish, cancel and disconnect. Give each client its own token, so you can revoke one without the others. A client can approve each tool call before it runs; keep that on for `publish-now`, `cancel-post` and `disconnect-account`.
