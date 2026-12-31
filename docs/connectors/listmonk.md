# Listmonk: send a post as an email campaign

The Listmonk connector turns a target into a campaign on your own Listmonk instance: the target's text is the email's markdown body, and the subject and lists are options. The campaign is started at once, or left as a draft for you to check and send from Listmonk.

## Before you start

1. You need your own Listmonk instance with API users (Admin → Users), and an API user whose role may read lists and manage campaigns.
2. With status `send`, the campaign goes out to every subscriber of the chosen lists as soon as it is published; use `draft` to check it in Listmonk first.
3. Attachments are not sent. Images in the email must already be online, written as markdown images with their address.

## Set up

1. In Listmonk open **Admin → Users → New**, choose the type **API**, and give it a role that may read lists (`lists:get_all`) and manage campaigns (`campaigns:manage`, `campaigns:send`). Copy the token it shows.
2. In Sendcast open **Accounts → Connect → Listmonk** and enter the Listmonk address, the API user's name and the token.
3. Each target chooses its lists in the composer, from your instance's lists. Agents read the same list with `sendcast list-option-values --account-id … --option lists`.

Before saving the account, Sendcast reads the instance's lists with the API user and token (`GET /api/lists`). A refused token fails the connection with Listmonk's message. An address pasted with `/admin` at the end is accepted. The address must be `https`; plain `http` is accepted only for this machine and a private network (a private IP address, a `.local` name, or a name without a dot such as a container's), because the token goes with every request. The token is stored sealed with the account, never in its settings.

## What a post can carry

| Part | Rule | Source |
|---|---|---|
| Text | The email's body in markdown, sent with `content_type: markdown`; Listmonk renders it into the campaign's template. Required. Up to 1,000,000 characters (Listmonk documents no limit) | Listmonk campaigns API |
| `subject` | Required | `subject` is required |
| `lists` | Required: one or more of the instance's lists, by id, such as `[3, 7]` | `lists` is required |
| `status` | `send` (default) starts the campaign at once; `draft` leaves it in Listmonk | `PUT /api/campaigns/{id}/status` |
| `name` | The campaign's name in Listmonk; the subject when left out | `name` is required by Listmonk, so Sendcast fills it |

The composer lists the instance's lists by name, with their ids and subscriber counts (`GET /api/lists?per_page=all&minimal=true`). When the account's token is available, validation refuses an id the instance does not have and names the valid lists. Ids may be given as numbers or as text.

The campaign uses the instance's default sender address and template. No media, documents or threads.

## How publishing works

1. **Campaign.** Sendcast saves that it is creating the campaign, then sends `POST /api/campaigns` with `name`, `subject`, `lists`, `type: regular`, `content_type: markdown` and the body. Listmonk creates it as a draft; Sendcast saves its id.
2. **Start**, with status `send`. Sendcast saves that it is starting the campaign, sends `PUT /api/campaigns/{id}/status` with `status: running`, and saves that it started.
3. The target records the campaign's address in Listmonk's admin, `<address>/admin/campaigns/<id>`.
4. **Restarts.** A retry skips every finished step: it never creates a second campaign once the first is saved, and continues with the start if only that failed (the error says the draft exists). If an answer was lost, the campaign may exist or may be going out: the target goes to `needs_attention`, so check Listmonk's campaigns before publishing again.

Errors keep Listmonk's own `message`. Listmonk refuses a token or a missing permission with 403 (sometimes 401); both are credentials errors and name the API user's role. Other 4xx fail the target; 429 and 5xx are retried.

## Decisions taken from Postiz and siar

Read for behaviour only; no code was copied.

Files read:

1. Postiz `libraries/nestjs-libraries/src/integrations/social/listmonk.provider.ts` and `libraries/nestjs-libraries/src/dtos/posts/providers-settings/listmonk.dto.ts` (commit b4b7d80, read 2026-12-05).
2. siar has no Listmonk provider: `rust/src` at commit b77f938 was searched on 2026-12-05 and has none, so only Postiz was read.

What Postiz settled:

1. **Campaign then start.** Postiz creates the campaign with `POST /api/campaigns` (`type: regular`, `lists`, `subject`, a name made from the subject) and starts it with `PUT /api/campaigns/{id}/status` and `running`. Sendcast does the same, saves progress between the two, and also offers leaving it as a draft.
2. **The campaign's address.** Postiz records `<address>/api/campaigns/{id}/preview`, an API address that needs a login. Sendcast records the admin page of the campaign instead, which a person can open.

Where Postiz differs from Listmonk's documentation or from what Sendcast does:

1. **Login.** Postiz logs in with Basic authentication and reads `/api/settings`, which needs the settings permission. The documentation's `Authorization: token api_user:token` header works the same; Sendcast uses it and reads `/api/lists`, which the API user needs anyway.
2. **Body.** Postiz converts to HTML and wraps it in its own styles and preview text. Listmonk accepts markdown (`content_type: markdown`), so Sendcast sends the markdown and leaves the look to the instance's template.
3. **One list.** Postiz sends to one list; the documentation takes a list of ids, so Sendcast takes several.

## Checked against Listmonk's documentation

Checked on 2026-12-05.

| Fact | Page |
|---|---|
| API users and tokens are created under Admin → Users; requests use Basic authentication or `Authorization: token api_user:token`; failures return `{"message": ...}`; 403 means the session or credentials are invalid | https://listmonk.app/docs/apis/apis/ |
| `GET /api/lists` with `page`, `per_page` (`all` for every list) and `minimal`; answers `data.results` with `id`, `name`, `type`, `optin` | https://listmonk.app/docs/apis/lists/ |
| `POST /api/campaigns`: `name`, `subject`, `lists`, `type`, `content_type` (`richtext`, `html`, `markdown`, `plain`, `visual`) and `body` are required; the answer has `id`, `uuid` and `status: draft` | https://listmonk.app/docs/apis/campaigns/ |
| `PUT /api/campaigns/{id}/status` with `scheduled`, `running`, `paused` or `cancelled`; only `draft` and `paused` campaigns can move to `running` | https://listmonk.app/docs/apis/campaigns/ |

Not confirmed by the documentation, and where the declared value came from:

1. **The permission names** (`lists:get_all`, `campaigns:manage`, `campaigns:send`) come from Listmonk's role editor; the API page names only `lists:get_all` and `lists:manage_all`.
2. **The answer shape with `minimal=true`.** Not shown; the connector reads both `data.results` and a bare `data` array.
3. **The admin address of a campaign** (`/admin/campaigns/<id>`) is where Listmonk's admin opens a campaign; the API documentation does not describe admin addresses.
4. **A body limit.** None is documented; 1,000,000 characters is a guard, not a Listmonk limit.
5. **Whether a 401 is ever returned.** The documentation lists 403; the connector treats both as credentials errors.
