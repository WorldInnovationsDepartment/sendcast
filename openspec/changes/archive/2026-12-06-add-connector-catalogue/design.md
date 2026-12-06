# Design

## Context

See `proposal.md` for the motivation and the list of connectors.

What exists, from the `bootstrap-sendcast` change:

- A connector is one type implementing `Connector` in `src/connectors/`, listed once in `BUILTIN`. Its `Descriptor` drives validation, the composer's fields, `list-connectors` and the CLI help. The rules in `docs/connectors/authoring.md` hold for every connector added here: save progress after every step that changes the platform, and classify every error as temporary, invalid, credentials or unknown.
- Two login kinds: `Oauth` (browser login with the person's own developer app, keys stored in `platform_apps` keyed by connector id) and `Credentials` (fields checked against the platform before saving).
- `complete_login` already returns a list of accounts, and `save_new` saves every one of them.
- Options are one serde type per connector, turned into a fixed JSON Schema.
- Media kinds are `image` and `video`.
- Each connector has a guide in `docs/connectors/<id>.md` and `setup_steps` shown in the connection flow.

Constraints:

- **Written from scratch.** Each connector is written from the platform's own documentation. Postiz (production) and siar are read to confirm what works: endpoints, upload order, limits, error bodies, odd cases. No code is copied. Each guide records the decisions taken from them, as the LinkedIn and X guides do.
- **No live testing in this change.** Every connector is exercised end to end against a local stand-in, as the contract already requires, and ships `unverified`.
- **The memory budget in `resource-footprint` does not change.**

## Goals / Non-Goals

**Goals:**

- Add every connector in the proposal with the existing contract wherever it fits, and the smallest additions where it does not.
- Make a connector without a complete guide impossible to merge.
- Make it impossible to register a Russian platform without failing the build.
- Ship the connectors that need no contract change first, so people have working connectors before the contract work ends.

**Non-Goals:**

- Live verification of any new connector.
- Analytics, comments, direct messages, stories, reels-only features, deleting published posts: the same exclusions as the first change.
- A browser extension for collecting cookies (Skool): the person copies the cookie by hand.
- Runtime loading of connectors.
- Hosting shared developer apps for users. Each person still brings their own apps and keys.

## Decisions

### 1. Verification label and studied reference in every declaration

```
Descriptor {
  ...
  verification: Verified { date, guide_section } | Unverified,
  references:   ["Postiz <provider file> (read at <version>)", "siar <file> (read at <date>)"],
  hosts:        ["graph.facebook.com", "rupload.facebook.com"],   // API hosts it talks to
}
```

- `verification` is part of the declaration, so the connection screen, `list-connectors` and the docs index all read the same value. The badge text is "Verified" or "Not yet verified in Sendcast".
- `Verified` is only valid when the guide has a "First real posts" section with at least one published row. The guide test (decision 7) checks this. LinkedIn and X are `Verified` on the strength of their recorded posts; git-site stays `Unverified` until task 12.6 of the first change is done.
- `hosts` lists the platform API hosts the connector calls. The ban test checks it (decision 8), and `docs/security.md` can list outbound hosts from it.
- Alternative considered: a three-level label (verified, proven in a reference project, documentation only). Every connector in this change has a production reference in Postiz, so the middle level would describe all of them and tell the reader nothing. The references list carries that information instead.

### 2. Shared developer apps (`app_family`)

```
 platform_apps.connector  -->  holds the family id

  family "meta"    : facebook_page, instagram_facebook   (Instagram Login and Threads have keys of their own)
  family "google"  : youtube, google_business
  family = own id  : every other connector (linkedin, x, linkedin_page, ...)
```

- `Descriptor.app_family: Option<String>`. When it is absent, the family is the connector id. `accounts::app_keys` and the app-keys form look up the family, not the connector.
- Existing rows (`linkedin`, `x`) are already keyed by their own id, so nothing is migrated.
- The redirect address stays per connector (`/connect/<id>/callback`). The Meta and Google setup pages list every redirect address of the family, so one app setup covers all of its connectors.
- LinkedIn Company Page gets its own family. LinkedIn requires the Community Management API to be the only product on its app, so it cannot share the profile connector's app. Its first task confirms this against LinkedIn's current docs.
- Instagram with Instagram Login uses a separate Instagram app id and secret from the Meta app dashboard, unlike Instagram through a Facebook Page, and Threads has its own Threads app id and secret. Meta's documentation confirmed both (task 7.1), so the `meta` family holds only the two Facebook Login connectors.
- Alternative considered: copy the keys into each connector's row. Rotating a secret would then mean finding every copy.

### 3. Options whose values come from the platform

```
 options type field                          connector
   #[schemars(extend("x-choices" = "boards"))]   fn choices(cx, "boards") -> Vec<Choice{value,label}>
   board: String

 composer / CLI ---- list-option-choices --account A --option board ----> connector.choices
 validation:  value must be in choices  (only when the account's secret is available)
```

- A new trait method `async fn choices(&self, cx: &ValidateCx, source: &str) -> Result<Vec<Choice>, ConnectorError>`, default empty.
- An option marks its source with an `x-choices` keyword in its schema. The composer shows such an option as a list filled from the platform; a free value is still accepted when the list cannot be fetched, and validation reports it then.
- An option whose platform accepts values beyond the account's list also carries `x-choices-open`: the composer shows the values as suggestions beside a free input, and validation does not check against the list. Used for Lemmy and Moltbook communities, Hashnode tags and Reddit subreddits.
- Values are fetched when asked for and not stored. These lists change rarely, but stale stored lists would cause confusing failures; the cost is one request when the composer opens a target.
- Used by: Pinterest (board), Reddit (subreddit, flair), YouTube (playlist), Hashnode (tags), Lemmy (community), Skool (group, category), Whop (forum), MeWe (group), Listmonk (lists), Moltbook (community), TikTok (privacy levels allowed for the account), Facebook and LinkedIn Page (none: the account is the page).
- Alternative considered: Postiz-style free-form "custom fields" per provider. That bypasses the declaration and the shared validation.

### 4. Choosing accounts after a login

```
 callback --> complete_login --> [1 account] --> save --> done
                             \-> [n accounts, choose_accounts] --> pending_logins (sealed, 15 min)
                                     |
                      web: /connect/<id>/choose/<token>     CLI: pick-accounts --pending <token> --accounts a,b
                                     |
                                     v
                                  save chosen
```

- `Descriptor.choose_accounts: bool`. When it is set and the login found more than one account, the found accounts are sealed with the vault into a new `pending_logins` table with the same lifetime as a login state (`STATE_TTL_SECS`), and the person picks which to save.
- The CLI lists pending choices (`list-pending-logins`) and saves a choice (`pick-accounts`). An agent can finish a login a person started in the browser.
- Used by: Facebook Page, Instagram through a Facebook Page, LinkedIn Company Page, Google Business Profile, YouTube (several channels), Tumblr (several blogs).
- Alternative considered: save every account found, then let the person disconnect what they do not want. A Facebook login can return dozens of pages, each of which would become a connected account with stored tokens.

### 5. PDF documents as a media kind

- `MediaKind::Document`, recognised by the `%PDF-` signature, not by the file name.
- `MediaRules` gains document count, size and whether documents can be combined with other kinds. Most connectors declare zero documents, so existing validation rejects them with the usual message.
- Used by LinkedIn Company Page, and added to the existing LinkedIn profile connector, for document carousels (`document_title` option).

### 6. Connector modules and shared clients

```
 src/connectors/
   telegram.rs  discord.rs  slack.rs  bluesky.rs  mastodon.rs  lemmy.rs ...
   meta/   mod.rs (Graph client, container polling)  facebook_page.rs  instagram.rs  threads.rs
   google/ mod.rs (token refresh, resumable upload)   youtube.rs  google_business.rs
   nostr/  mod.rs (event signing)  relays.rs
```

- One module per connector, with its tests in `<id>/tests.rs` against a local stand-in, as LinkedIn and X do.
- The Meta and Google families get a shared client module because their connectors use the same token handling and the same media containers or resumable uploads. Nothing else is shared between connectors beyond what `connectors/errors.rs` already gives.
- Credentials connectors with an instance address (Mastodon, Lemmy, WordPress, Listmonk, Bluesky PDS, DEV/Forem) take the address as a login field and check it with a request before saving.
- Text-only connectors (Twitch, Kick, Telegram text, Discord text) declare `MediaRules::none()` or their real media rules. Twitch and Kick say in their summary that they send a chat message.

### 7. Guides as part of the build

```
 docs/connectors/
   README.md        index table, generated rows checked by test; "Never supported" section
   meta.md          one Meta app -> four connectors
   google.md        one Google project -> two connectors
   <id>.md          one per connector
```

Each connector guide has these sections, in this order:

1. **Before you start**: platform review, account type needed, risks, limits. Empty only if there are none, and then it says so.
2. **Set up**: the same steps as the declaration's `setup_steps`.
3. **What a post can carry**: text, media and option limits, with their source.
4. **How publishing works**: the requests in order, what is saved after each, how a restart is handled.
5. **Decisions taken from Postiz and siar**: what the references settled, and that no code was copied.
6. **Checked against the platform's documentation**: facts with links and the date checked.
7. **First real posts**: present only when the connector is `Verified`.

- A test in `src/connectors/mod.rs` reads each built-in connector's guide and fails if the file is missing, a required section is missing, the `Set up` list does not have as many steps as `setup_steps`, or the label and the "First real posts" section disagree.
- The same test checks that every built-in connector has a row in the index, with the same verification label as its declaration.
- The index rows are written by hand, not generated at build time. A generated page would need a build step for documentation, and the test already catches drift.

### 8. No Russian platforms, enforced

- `src/connectors/banned.rs` holds a list of banned platform names and host suffixes: VKontakte (`vk.com`, `vk.ru`, `vkontakte.ru`, `userapi.com`), Odnoklassniki (`ok.ru`), Dzen (`dzen.ru`), Rutube (`rutube.ru`), Mail.ru (`mail.ru`, `my.mail.ru`), Yandex (`yandex.ru`, `yandex.com`, `ya.ru`), and the `.ru` and `.su` top-level domains.
- A test fails if any registered connector's id, name, `hosts`, `developer_portal` or instance-address default matches the list.
- The connectors index has a "Never supported" section naming these platforms, stating that this is project policy and that changes adding them will not be accepted.
- This does not filter instance addresses people enter at run time (a Mastodon or Lemmy server). The policy is about which platforms Sendcast ships connectors for.

### 9. Order of work

```
 W0 foundation    label + references + hosts, guide test, ban test, index skeleton
   |
   +--> W1 credentials connectors (no contract change)
   |      Telegram Discord Slack Bluesky Mastodon Lemmy WordPress DEV Hashnode
   |      Medium Listmonk Farcaster Moltbook Skool
   |
   +--> W2 contract: app families, choices, account choice, documents
   |      |
   |      +--> W3 OAuth connectors
   |             Meta: Facebook Page, Instagram x2, Threads   Google: YouTube, GBP
   |             LinkedIn Page, Reddit, Pinterest, TikTok, Tumblr, Dribbble, Whop,
   |             MeWe, Twitch, Kick
   |
   +--> W4 Nostr (new dependencies, then the memory measurement)
```

- W1 does not wait for W2. Connectors in W1 that later want choices (Lemmy community, Hashnode tags, Skool group and category, Listmonk lists, Moltbook community) ship with a free-text option first and gain the list in W2. Telegram, Discord and Slack ship without documents and gain them with the document kind in W2.
- MeWe uses MeWe's browser login with the app id and API key MeWe issues (stored as the app keys), so it belongs with the OAuth connectors. Tumblr needs the account choice for people with several blogs.
- Each connector's first task: read its official documentation and the Postiz and siar code for it, write the guide's sections 5 and 6, then write the connector and its stand-in tests.
- The memory measurement runs after each wave.

### 10. Signed public links for media the platform fetches

```
 connector --- cx.links.url(file) ---> https://<public address>/public/media/<expires>/<signature>/<id>.<ext>
 platform  --- GET, no sign-in ------> served while signature and expiry hold (HMAC-SHA256 of id and expiry)
```

- Instagram, Threads, TikTok photo posts and Google Business Profile take media only as a public https address. `MediaRules.public_links` lists the kinds a connector hands over this way; `PublishCx.links` makes the links.
- The signing key is derived from the instance's secret key, so it needs no file of its own. A link names one file and lasts two days, long enough for platforms that fetch while processing (TikTok) and for retries.
- Links exist only when `SENDCAST_PUBLIC_URL` is https; otherwise validation refuses such media on those targets, before anything is sent.
- Alternative considered: an address the person hosts for each account. It moves the hard part to the person and leaves the media folder open without expiry.

## Risks / Trade-offs

- [Unverified connectors may fail on first real use] → The label tells people before they connect; errors carry the platform's own message; each guide names the reference that worked in production so a fix has a known-good comparison.
- [Thirty connectors are thirty APIs that change] → Each guide records the API version and the date its facts were checked. Platforms with version headers (LinkedIn, Meta Graph) pin them in one constant per family.
- [Skool: an unofficial path that may break or get an account flagged] → "Before you start" says so plainly. The connector reports an expired or refused cookie as a credentials error, so the account shows "reconnect".
- [MeWe and Medium: people may not be able to get keys at all] → The guide says this first. The connector is still useful to those who hold keys.
- [Review-gated platforms look broken when they work as designed (private YouTube uploads, self-only TikTok posts)] → The guide states the gate first; the connector's warnings mention it on each target where it applies.
- [Binary size and memory grow] → Connectors are plain code without new runtime services. The Nostr dependencies are the only new crates and are measured on their own wave.
- [Shared app keys: changing the Meta app's secret affects four connectors at once] → The app-keys form names every connector in the family before saving.
- [A reference can be wrong: Postiz's Dribbble provider renews its token against Pinterest's sandbox address] → The references confirm behaviour; the platform's documentation is the authority. Where a reference contradicts the documentation, the guide records it and follows the documentation.
- [Ban list by host suffix can miss a platform on a non-Russian domain] → The list also matches names, and review of new connectors checks the policy; the test is a guard, not the only check.

## Migration Plan

- Migration `0002`: create `pending_logins` (token, connector, sealed accounts, expiry) and allow `document` as a media kind. No existing row changes.
- `platform_apps` keeps its shape; family ids are new values in the same column, and existing rows already use their connector id.
- Rollback: an older binary ignores `pending_logins` and refuses posts with documents at validation. Accounts of connectors it does not know show as unknown connectors; they are not deleted.
- The `bootstrap-sendcast` change is archived first, so the delta specs here apply to real specs.

## Open Questions

- None open. Instagram Login and Threads were found to need their own app keys (decision 2).
