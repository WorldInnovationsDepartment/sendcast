# Farcaster: cast through Neynar

The Farcaster connector publishes casts and hand-written threads to your Farcaster account, in your feed or in a channel, with up to 2 links shown as embeds. It goes through Neynar's API with your own Neynar API key and a signer you approve for your account. Sendcast never holds your Farcaster account's keys.

## Before you start

1. Sendcast reaches Farcaster through Neynar, and every cast spends Neynar credits (150 credits per cast when checked). Neynar's Free plan included write access and 10 million credits a month when checked. Neynar has closed plans to new customers before (Starter and Growth), so you may need a paid plan; Scale was $249 a month. Check https://neynar.com/pricing before you start.
2. You need a Neynar signer approved by your Farcaster account. Creating one takes an app with its own Farcaster account (its FID and the mnemonic of its custody address), or Neynar's sign-in. Approving it may cost an onchain fee unless Neynar sponsors the signer, and a sponsored signer is charged to your Neynar credits.
3. Media files are not uploaded. A cast carries up to 2 links as embeds, so images and videos must already be online at a public address. Farcaster apps show a linked image or video in place.

## Set up

1. Sign in to the Neynar developer portal at https://dev.neynar.com with your Farcaster account, create an app, and copy its **API key**.
2. With that API key, create a managed signer for your Farcaster account, and note its **signer UUID**. Neynar's managed signer guide (https://docs.neynar.com/docs/integrate-managed-signers) walks through it:
   1. `POST /v2/farcaster/signer` creates the signer and returns its `signer_uuid` and public key.
   2. `POST /v2/farcaster/signer/signed_key` registers it. The request carries your app's FID, a deadline and a signature from the app's custody address. Add `"sponsor": {"sponsored_by_neynar": true}` to let Neynar pay the onchain fee from your credits.
   3. The answer has a `signer_approval_url`.
3. Open the `signer_approval_url` on the phone where the Farcaster app is signed in to your account, and approve the signer there.
4. In Sendcast, open **Accounts → Connect → Farcaster** and enter the API key and the signer UUID.

A signer belongs to the API key that created it: Neynar refuses a signer UUID made with another key.

Sendcast checks both with Neynar before it saves the account. It looks the signer up with `GET /v2/farcaster/signer` and requires the status `approved`. Then it reads your username, display name and picture with `GET /v2/farcaster/user/bulk`.

If the signer is not approved yet, connecting fails. The error says so, gives the signer's approval link when Neynar returns one, and links to this guide. Approve it in the Farcaster app and connect again. If you revoke the signer later, the next cast or check fails with a credentials error, and the account shows **reconnect**.

**Long casts.** A cast holds 320 bytes of text. Accounts with Farcaster Pro may cast up to 1,024 bytes. Turn on **Long casts** under **Accounts → Farcaster → Settings** if yours can.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | 320 bytes per cast, or 1,024 bytes with **Long casts** on | Farcaster's protocol counts bytes, not characters (320); FIP-16 long casts (1,024) |
| Embeds | Option `embeds`: at most 2 web addresses, each up to 256 bytes, on the first cast | Neynar: "A cast can have up to 2 embeds which can each be up to 256 bytes long" |
| Channel | Option `channel`: a channel id such as `dev`, for the first cast | Neynar publish cast (`channel_id`) |
| Media files | None; link to them with `embeds` | Casts embed addresses, not uploads |
| Thread | Up to 25 parts, each validated on its own | Sendcast's own cap |

Text is counted in UTF-8 bytes, as the protocol counts it. Plain Latin letters take 1 byte each, `€` takes 3, and most emoji take 4 or more. The composer counter shows bytes.

Sendcast never splits text into parts on its own. A thread is the parts you write.

## How publishing works

Each part is one `POST https://api.neynar.com/v2/farcaster/cast` with the `x-api-key` header:

1. The first cast carries `signer_uuid`, `text`, the `embeds` (as `{"url": …}`) and the `channel_id` when set.
2. Each later cast carries `parent`, the previous cast's hash, and `parent_author_fid`, your FID, so the casts form a reply chain.
3. Every cast carries an `idem` key, derived from the target and the part's number. Neynar uses it to recognise a repeated request, and it stays the same on every retry.

Before each cast, Sendcast saves which part it is sending. After it, Sendcast saves the cast's hash and address. The target records the first cast's address, `https://farcaster.xyz/<username>/<first 10 characters of the hash>`.

**A thread that stops midway.** If a cast fails after earlier casts were published, the target becomes `partial`, and the reason names the failing part ("part 2 of 3: …"). **Retry** continues from the first unpublished part, as a reply to the last published cast. Published casts are never sent again.

**A lost answer.** If the connection drops after a cast was sent, or a gateway times out, Sendcast cannot know whether the cast went out. The target becomes `needs_attention`, or `partial` when earlier casts are public, and nothing is sent on its own. A retry you start sends the same `idem` key again.

**Errors.** Neynar's message is kept in the reason. A refused API key (`401` or `403`) and a signer Neynar reports as not approved, revoked or unknown are credentials errors. `429` waits for Neynar's `retry-after`, and other `5xx` answers are retried.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/farcaster.provider.ts` at commit b4b7d80, and the Farcaster part of siar `rust/src/providers/decentral.rs` at commit b77f938, both on 2026-12-05. siar has no file of its own for Farcaster; it shares `decentral.rs` with Nostr. Only behaviour was studied; no code was copied.

1. **API key and signer UUID entered by the person, signer checked at connect.** siar connects this way: it looks the signer up, refuses any status other than `approved`, then reads the user with `user/bulk`. Postiz instead creates signers with its own app's FID and mnemonic. Each Sendcast instance would need its own Farcaster app for that, so Sendcast takes a signer the person made.
2. **Embeds are addresses, at most 2.** siar sends media addresses and extra links as embeds and keeps at most 2. Postiz sends media addresses as embeds. Both need media at a public address. Sendcast does not serve uploaded files publicly, so it takes links in the `embeds` option and no media files.
3. **Threads reply with `parent` set to the previous cast's hash**, as both projects do. Sendcast also sends `parent_author_fid`, which Neynar documents.
4. **Channel by `channel_id`.** Postiz casts once per chosen channel. Sendcast casts to one channel per target; to reach several channels, add several targets.
5. **The cast's address.** siar links to `farcaster.xyz/<username>/<first 10 characters of the hash>`. Postiz still links to `warpcast.com`, which Farcaster's app has left. Sendcast follows siar.
6. **Text limit.** Postiz allows 800 characters. The protocol counts bytes (320, or 1,024 for long casts), so Sendcast counts bytes.
7. **Not in either reference.** Sendcast sends Neynar's `idem` key with every cast.

## Checked against Farcaster's documentation

Checked on 2026-12-05.

| Fact | Page |
|---|---|
| `POST /v2/farcaster/cast`: `x-api-key`; `signer_uuid` (must be approved), `text`, `embeds` (at most 2, `url` or cast id), `parent`, `parent_author_fid`, `channel_id`, `idem`; answer `cast.hash`, `cast.author`; errors carry `message` | https://docs.neynar.com/reference/publish-cast |
| `GET /v2/farcaster/signer?signer_uuid=…`: `status` one of `generated`, `pending_approval`, `approved`, `revoked`; `fid`, `signer_approval_url`; a signer is paired with the API key that made it | https://docs.neynar.com/reference/lookup-signer |
| `POST /v2/farcaster/signer/signed_key`: app FID, deadline, custody signature, `sponsor.sponsored_by_neynar`; answer has `signer_approval_url` | https://docs.neynar.com/reference/register-signed-key |
| Managed signers: create, register, approve in the Farcaster app; onchain fee unless sponsored | https://docs.neynar.com/docs/integrate-managed-signers |
| `GET /v2/farcaster/user/bulk?fids=…`: `username`, `display_name`, `pfp_url` | https://docs.neynar.com/reference/fetch-bulk-users |
| Up to 2 embeds of up to 256 bytes each; mentions are positioned in bytes | https://docs.neynar.com/farcaster/developers/guides/writing/casts |
| Plans: Free (10M credits a month, read and write APIs), Scale ($249 a month), Enterprise; Starter and Growth closed to new customers; 600 requests a minute per endpoint on Free | https://docs.neynar.com/reference/what-are-the-rate-limits-on-neynar-apis |
| A cast costs 150 credits; a signer lookup costs none | https://docs.neynar.com/reference/compute-units |
| Cast text is limited in bytes (320) | Farcaster protocol notes, https://hackmd.io/@farcasterxyz |

The documentation did not confirm these facts:

1. **The 1,024-byte limit for long casts.** It comes from FIP-16 (https://github.com/farcasterxyz/protocol/discussions/182), a protocol proposal. Neynar's publish page gives no text limit. Sendcast uses 320 bytes unless the account's **Long casts** setting is on.
2. **The error for an unapproved or revoked signer when casting.** Neynar documents only that the signer must be approved, not the status code or message. Sendcast treats a `400` or `403` whose message names the signer as a credentials error.
3. **How long Neynar remembers an `idem` key.** Not documented. Sendcast still marks a lost answer `needs_attention` rather than retrying on its own.
4. **The cast address `farcaster.xyz/<username>/<hash prefix>`.** It is what Farcaster's app uses today, taken from siar; Neynar does not document it.
5. **Whether the Free plan keeps write access.** Neynar's pricing page could not be read on the day of checking (it answered 404). The plan facts come from the rate-limit and credits pages above.
6. **Whether the developer portal can create a signer without code.** Neynar's guides show only the API calls. If the portal offers it when you sign in, use it and copy the signer UUID.
