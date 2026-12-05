# Reddit: post to the subreddits you choose

The Reddit connector publishes a text post, a link post or an image post to a subreddit, with a required title, optional flair and the NSFW and spoiler marks. You log in with your own Reddit app. The subreddit and the flair are chosen from lists Sendcast reads from Reddit for your account.

## Before you start

1. Reddit reviews API access: since November 2025 a new app cannot use the API until Reddit approves a request under its Responsible Builder Policy. Approval is Reddit's decision, can take weeks and is not guaranteed; apps approved earlier keep working.
2. Each subreddit has its own rules: many require flair, a minimum account age or karma, or allow only some kinds of post, and moderators can remove posts. Sendcast checks required flair before publishing; other refusals fail the target with Reddit's message.
3. Sendcast suggests the subreddits your account has joined or moderates; you can type any other subreddit, and Reddit decides whether the account may post there.
4. Reddit allows about 60 requests a minute per app and limits how often a new or low-karma account may post; a post refused for posting too often waits the time Reddit names.

## Set up

1. Open https://www.reddit.com/prefs/apps and choose **create another app...**.
2. Choose the type **web app**, enter a name, and enter the redirect address Sendcast shows (`https://<your Sendcast>/connect/reddit/callback`) as the **redirect uri**, then create the app.
3. Request API access for the app through Reddit's developer support form, describing that it posts to your own account, and wait for the approval.
4. Copy the client ID (the string under the app's name) and the **secret** into Sendcast (**Accounts → Connect → Reddit**), then connect.

Sendcast asks for the scopes `identity submit read flair mysubreddits` with `duration=permanent`, so Reddit issues a refresh token. Access lasts an hour; Sendcast renews it with the refresh token and saves what Reddit returns. A refused renewal (`invalid_grant`, or the app revoked under your Reddit preferences) is a credentials error, and the account shows `reconnect required`.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| `subreddit` | Required; the subreddits the account has joined or moderates are suggested, any other may be typed (`r/` is removed) | `GET /subreddits/mine/subscriber` and `/moderator` |
| `title` | Required, at most 300 characters | `POST /api/submit` |
| `flair` | A flair id of the chosen subreddit; required where the subreddit says so | `GET /r/<sub>/api/link_flair_v2`, `GET /api/v1/<sub>/post_requirements` |
| `link` | Makes a link post to this `https://` or `http://` address | `POST /api/submit` (`kind=link`) |
| `nsfw`, `spoiler` | Marks on the post | `POST /api/submit` |
| Text | The body of a text post, in Reddit's markdown; optional body of a link or image post; up to 40,000 characters | Reddit's self-post limit (see below) |
| Image | 1 per post, at most 20 MB, JPEG, PNG or GIF; not with a link | Reddit's help pages (see below) |
| Video, galleries | Not yet | |
| Thread | No: one post per target | |

**Choosing a flair.** The flair list depends on the subreddit: in the composer and in `list-option-values` (option `flair`, with the target's other options), the values are read from the subreddit in the target's `subreddit` option. A subreddit without link flair has none to choose.

**Required flair.** When the account's access is available, validation asks Reddit whether the subreddit requires flair. If it does and the target has none, validation fails on `options.flair` and the hint lists the subreddit's flairs.

## How publishing works

1. **Image (image posts only).** `POST https://oauth.reddit.com/api/media/asset.json` with `filepath` and `mimetype` returns an upload address and form fields. Sendcast sends those fields and the file (streamed from disk) to that address, Reddit's image storage, and reads the image's address from its `<Location>` answer. The address is saved; the image is not public until a post uses it.
2. **Submit.** `POST https://oauth.reddit.com/api/submit` with `api_type=json`, `sr`, `title`, `kind` (`self`, `link` or `image`), `text`, `url`, `flair_id`, `nsfw` and `spoiler`. Just before it is sent, Sendcast saves that a post is being submitted, with the time.
3. **The answer.** A text or link post comes back with its `name` (`t3_…`) and address; Sendcast saves them and records the address. An image post comes back without an id, because Reddit creates it after answering. The target is then `processing`, and every 10 seconds Sendcast looks at the account's newest submissions (`GET /user/<name>/submitted`) for a post in that subreddit with that title, created after the submit. When found, its id and address are recorded. After 12 lookups without it, the target is recorded as published with the address of your submissions page, because Reddit accepted it; it is never submitted again.

Every request sends the User-Agent Reddit asks for, `server:sendcast:<version> (by /u/<your name>)`.

**Restarts.** A retry after the post was saved publishes nothing new; an image uploaded before a failure is not uploaded again. If the connection breaks after the submit was sent, Sendcast first looks for the post among the account's newest submissions. If it is there, it is recorded as published. If not, the error is `unknown`, the target becomes `needs_attention`, and nothing is submitted again on its own.

**Errors.** Reddit refuses a submission with `200` and a list of `[code, message, field]`; the target fails with Reddit's message and code, for example `This community only allows trusted members to post here (SUBREDDIT_NOTALLOWED)`. A flair refusal adds a hint to choose a flair. `RATELIMIT` ("Take a break for 5 minutes…") is temporary, and Sendcast waits the seconds Reddit gives in `ratelimit`. A `429` is temporary. A `401` is a credentials error. A refused submit leaves nothing on Reddit.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/reddit.provider.ts` (commit b4b7d80) and siar `rust/src/providers/reddit.rs` (commit b77f938), both read on 2026-12-06. Only behaviour was studied; no code was copied.

1. **Login.** Both use `www.reddit.com/api/v1/authorize` with `duration=permanent` and exchange the code at `/api/v1/access_token` with HTTP Basic. Neither uses PKCE, which Reddit does not document. Postiz asks for `read identity submit flair`; Sendcast adds `mysubreddits` for the subreddit list.
2. **Image upload through a lease.** Both ask `/api/media/asset(.json)` for a lease, post the lease's fields and the file to the storage address (`https:` added to an address starting with `//`), and use the returned `<Location>`. siar builds the address from the `key` field instead; Sendcast does that only when the storage gives no `<Location>`.
3. **Submit errors in a 200 answer.** Both read `json.errors` and fail with Reddit's message. Postiz treats an answer made only of `RATELIMIT` errors as "submit again later"; Sendcast makes it temporary with Reddit's wait.
4. **Image posts give no id.** Both found this. siar records a placeholder; Postiz looks up the user's newest submissions by subreddit and title, only those created after the submit, so an older post with the same title is never taken. Sendcast does the same, with 12 lookups, and never submits again once Reddit accepted the post.
5. **A lost submit is looked up, not repeated.** Postiz marks a submit as in flight before sending it and asks the listing after an interruption. Sendcast does the same.
6. **Flair.** Postiz reads `post_requirements` (`is_flair_required`) and `link_flair_v2`, and treats a failing flair request as "no flairs". Sendcast does the same, as validation and as the flair list.
7. **User-Agent.** siar sends `server:siar:0.1 (by /u/<name>)`, the format Reddit asks for. Sendcast does the same with its own name and version.
8. **One subreddit per target.** Postiz posts one post to several subreddits; in Sendcast each subreddit is its own target, so each has its own progress and result.
9. **Subreddit list.** Postiz searches all public subreddits. Sendcast suggests the subreddits the account has joined or moderates and accepts any other typed name; it does not search all of Reddit, and Reddit's answer at publishing says whether the account may post there.

## Checked against Reddit's documentation

Checked on 2026-12-06.

| Fact | Page |
|---|---|
| `GET https://www.reddit.com/api/v1/authorize` with `client_id`, `response_type=code`, `state`, `redirect_uri`, `duration` (`permanent` gives a `refresh_token`), `scope` (space-separated); `POST https://www.reddit.com/api/v1/access_token` with HTTP Basic (`client_id`, secret) and `grant_type=authorization_code&code&redirect_uri`, or `grant_type=refresh_token&refresh_token`; answer `access_token`, `expires_in`, `scope`, `refresh_token`; access lasts one hour; `invalid_grant` for a spent code | https://github.com/reddit-archive/reddit/wiki/OAuth2 |
| User-Agent `<platform>:<app ID>:<version string> (by /u/<reddit username>)`; 60 requests a minute for OAuth clients; `X-Ratelimit-Used`, `-Remaining`, `-Reset` | https://github.com/reddit-archive/reddit/wiki/API |

The documentation did not confirm:

1. **The API reference itself.** Reddit's API reference (https://www.reddit.com/dev/api) and its help-centre pages (Data API Wiki, Responsible Builder Policy) could not be fetched from this environment on 2026-12-06 (blocked or `403`). `POST /api/submit` (`sr`, `kind` `link`/`self`/`image`, `title` up to 300 characters, `text`, `url`, `flair_id`, `nsfw`, `spoiler`, `sendreplies`, `resubmit`, `api_type`), `GET /r/<sub>/api/link_flair_v2`, `GET /subreddits/mine/<where>` and the scopes `submit`, `flair` and `mysubreddits` come from both references and from mirrored copies of the API reference found by search.
2. **The approval requirement.** That new apps need Reddit's approval since 11 November 2025 comes from mirrored copies of Reddit's r/redditdev announcement and help article, not from a page fetched from reddit.com.
3. **`/api/media/asset.json` and image posts.** Undocumented in the API reference; the lease, the storage form and the missing id come from both references.
4. **`GET /api/v1/<sub>/post_requirements`.** Not in the API reference; it comes from Postiz.
5. **The 40,000-character body and the 20 MB image limit.** Reddit's limits for self-post text and images are not in the API documentation; they come from Reddit's site behaviour as reported by third-party guides. Postiz caps text at 10,000.
6. **The `ratelimit` field** (seconds to wait) in a `RATELIMIT` answer. Seen in references and client libraries, not documented.
7. **`expires_in`.** The OAuth2 page labels it "Unix Epoch Seconds" in one sample and seconds-until-expiry elsewhere; Sendcast reads it as seconds until expiry, as both references do.
