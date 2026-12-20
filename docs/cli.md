# The command line

`sendcast` is one binary: it runs the instance (`sendcast serve`) and is also the command line for people and agents. Every operation of the HTTP API is a command with the same name and the same inputs; the commands are generated from the same list, so they never drift apart.

## Output

1. On success a command prints JSON on standard output and exits 0.
2. On failure it prints `{"errors": [...]}` on standard error and exits non-zero: 2 for wrong input, 3 for a missing or refused token, 4 for something that does not exist, 5 for a conflict, 6 for too many attempts, 1 for anything else.
3. Each error has a `code` (stable, for programs), the `path` of the wrong input, a `message` and usually a `hint` naming the command that fixes it. All problems of one input are reported together.

## Flags

1. Each input is a flag: `post_id` is `--post-id`. `sendcast help <command>` lists them with type, default, allowed values and an example.
2. A list is given by repeating the flag (`--accounts acc_1 --accounts acc_2`) or as a JSON list.
3. A structured input is JSON: `--targets '[{"account": "acc_1", "parts": [{"text": "Hi"}]}]'`. A plain id is enough for media: `--media med_123`.
4. Any value starting with `@` is read from a file: `--text @post.md`, `--targets @targets.json`.
5. `--input @post.json` gives the whole input as one JSON object.
6. Times carry a UTC offset: `--at 2027-01-10T08:00:00+02:00`.

## Local and remote mode

1. **Remote mode.** With `SENDCAST_URL` set, every command calls that instance's API. The token comes from `SENDCAST_API_TOKEN` or the file `~/.config/sendcast/token` (or `SENDCAST_TOKEN_FILE`), which must be readable by its owner only (`chmod 600`). A token is never accepted as an argument, so it never lands in shell history or an agent's transcript. `stage-media --path` streams the local file to the instance. For an instance on a VM or another machine behind Tailscale Serve, use its tailnet address: `export SENDCAST_URL=https://<machine>.<tailnet>.ts.net` ([install guide](install.md#reach-it-from-your-phone-and-laptop-tailscale-serve)).
2. **Local mode.** Without `SENDCAST_URL`, commands open the data directory (`SENDCAST_DATA_DIR`) directly, without starting a scheduler. After a change, a running instance on the same directory is asked to look at its schedule again.

## Commands outside the API

| Command | What it does |
|---|---|
| `sendcast serve` | Run the instance: web screens, API and scheduler |
| `sendcast tools` | List every command with its purpose |
| `sendcast help <command>` | Inputs, defaults, allowed values, an example and the output schema |
| `sendcast token create <name>` | Create an API token on the local data directory (shown once) |
| `sendcast token list` / `token revoke <id>` | List or revoke tokens |
| `sendcast backup <file>` | Write a consistent copy of the database while the instance runs |
| `sendcast setup-link` | Print a fresh one-time link to finish first-run setup, on the local data directory. The earlier link stops working. Fails if setup is done, or if there is no instance in the data directory (it creates none) |
| `sendcast reset-two-factor` | Remove the authenticator of two-step sign-in and end every session, on the local data directory. For an owner who lost the phone: the next sign-in shows a new QR code to scan. Prints whether one was set up |
| `sendcast mcp` | Serve every command as an MCP tool over standard input and output, for Claude, Cursor and other MCP clients; see [mcp.md](mcp.md) |
| `sendcast --version` | Print the version |

## Operations

### Posts

| Command | What it does |
|---|---|
| `validate-post` | Check a post for all its targets without saving or publishing anything |
| `save-draft` | Save a post as a draft, with an optional planned time |
| `schedule-post` | Schedule a post for a time; every target must be valid |
| `publish-now` | Publish a post at once; every target must be valid |
| `reschedule-post` | Move a post to a new time |
| `cancel-post` | Cancel every target of a post that has not started |
| `cancel-target` | Cancel one target that has not started |
| `retry-target` | Publish a failed, partial or needs-attention target again |
| `retry-comment` | Post a failed or needs-attention comment again, with fresh attempts |
| `dismiss-target` | Take a failed, partial or needs-attention target off the attention list |
| `get-post` | Show a post with its targets, their states and history |
| `list-posts` | List posts, newest first, optionally by time, account, group or state |
| `list-attention` | List targets that failed or need attention, and accounts to reconnect |

### Accounts

| Command | What it does |
|---|---|
| `list-accounts` | List connected accounts with their state and groups |
| `get-account` | Show one account: name, state and expiry |
| `check-account` | Ask the platform whether an account's credentials still work |
| `list-option-values` | List the values an option takes for an account, fetched from the platform |
| `disconnect-account` | Disconnect an account: delete its credentials and cancel its unpublished targets |
| `update-account-settings` | Change an account's settings, such as a site's layout |
| `list-platform-apps` | List the platforms whose developer app keys are entered |
| `set-platform-app` | Enter a platform's developer app keys |
| `connect-account` | Start connecting an account |
| `list-pending-logins` | List logins waiting for an account choice, with the accounts each found |
| `pick-accounts` | Save the chosen accounts of a waiting login and discard the others |

### Groups

| Command | What it does |
|---|---|
| `list-groups` | List groups with their accounts |
| `create-group` | Create a group of accounts |
| `rename-group` | Rename a group |
| `update-group` | Add or remove accounts of a group, or set them all |
| `delete-group` | Delete a group |

### Media

| Command | What it does |
|---|---|
| `stage-media` | Store an image or video from a file path or a web address and return its id |
| `create-upload-link` | Make a one-time address that uploads a file from your own computer and returns its media |
| `list-media` | List stored media, newest first |
| `get-media` | Show one stored file: type, size, dimensions, duration |
| `set-media-alt` | Set an image's alternative text |

### Connectors

| Command | What it does |
|---|---|
| `list-connectors` | List connectors with their full declaration: limits, media rules, options |
| `get-connector` | Show one connector's declaration and the setup steps for this instance |

### Analytics

| Command | What it does |
|---|---|
| `analytics-posts` | List tracked posts with their latest numbers, filtered by account, group and period |
| `analytics-post` | Show one tracked post with every snapshot of its numbers, oldest first |
| `analytics-accounts` | Show each account's followers, follower change and post totals for a period, with its analytics status |
| `analytics-set` | Turn analytics collection on or off for an account |
| `analytics-collect` | Collect an account's analytics now |
| `analytics-scan` | Find every post an account ever published (up to 5,000) and collect each one's numbers once. Refused for X, which charges per read |
| `analytics-import` | Import a platform's analytics export (LinkedIn's creator analytics XLSX) for an account |

```sh
sendcast analytics-posts --days 7 --sort views --limit 5
sendcast analytics-accounts --days 30
sendcast analytics-set --account $ACCOUNT --enabled true
sendcast analytics-collect --account $ACCOUNT
sendcast analytics-import --account acc_123 --path ~/Downloads/Content_2027-01-14.xlsx
```

A number the platform does not give is absent from the JSON, not 0. `analytics-collect` is refused within 15 minutes of the account's last collection, and the error gives the time the next one is allowed. In remote mode, `analytics-import` uploads the local file to the instance, as `stage-media` does; files over 10 MB are refused. X analytics stay off until `analytics-set` turns them on, because X charges for every read; its answer carries the monthly cost estimate.

### Instance

| Command | What it does |
|---|---|
| `status` | Show the instance: version, addresses, counts, storage and the next due time |
| `set-time-zone` | Change the time zone the composer shows times in |
| `set-mcp-server` | Turn the MCP server (`/mcp` and `sendcast mcp`) on or off |

### Program

| Command | What it does |
|---|---|
| `serve` | Start the instance: web screens, API and scheduler |
| `backup` | Write a consistent copy of the database: sendcast backup <file> |
| `token` | Manage API tokens on this machine: sendcast token create <name> | list | revoke <id> |
| `tools` | List every command |
| `help` | Show one command's inputs, defaults, allowed values and an example |
| `mcp` | Serve every command as an MCP tool over standard input and output |

## For agents

`skills/sendcast/SKILL.md` teaches an agent the posting workflow; a test runs every command in it against a test instance.
