# Nostr: sign notes here and send them to your relays

The Nostr connector publishes notes and hand-written threads to the relays you choose, with links to images, videos or pages hosted elsewhere. You give Sendcast your private key once. It signs every note on this instance and sends only the signed note to the relays. The key is never sent anywhere.

## Before you start

1. Sendcast holds your Nostr private key. Anyone who gets it can post as you, and a Nostr key cannot be changed or revoked: if it leaks, you need a new identity. Use a key made for publishing if you can, and keep this instance's data and backups safe. The key is sealed with the instance's other secrets.
2. Relays decide what they accept. Some require payment, an allow-list or a login (NIP-42) before they take notes, and Sendcast does not log in to relays. A note counts as published when at least one relay accepts it.
3. Media files are not uploaded. A note carries links, so images and videos must already be online at a public address. Nostr apps show linked images and videos in place.

## Set up

1. Find your private key in your Nostr app's key or backup settings. It is a string starting with `nsec1`. You can also create a new key pair in a Nostr app just for publishing.
2. Choose the relays to publish to. Use the relays your Nostr app lists for your account, so your followers read the notes there, for example `wss://relay.damus.io` or `wss://nos.lol`.
3. In Sendcast, open **Accounts → Connect → Nostr** and enter the private key and the relay addresses, one per line. Sendcast checks that the key is valid and that at least one relay answers.

The key may be entered as `nsec1…` or as the same key in 64 hexadecimal characters. An `npub1…` is your public key and is refused. Sendcast stores the key as hex. Up to 20 relays are accepted. Addresses start with `wss://`; `ws://` is accepted for a relay on your own network.

When you connect, Sendcast asks each relay for your profile (kind 0) and takes your name and picture from the newest one it finds. Without a profile, the account is named after the start of your `npub`. If no relay can be reached, connecting fails and the error lists each relay with its reason.

**Check connection** reaches the relays again and succeeds when at least one answers.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Text | 10,000 characters per note | Sendcast's own cap. NIP-01 sets no limit; each relay may set its own (`max_content_length`, NIP-11) |
| Links | Option `links`: at most 10 web addresses, added at the end of the first note | Sendcast's own cap |
| Media files | None; link to them with `links` | Notes carry addresses, not uploads |
| Thread | Up to 25 parts, each validated on its own | Sendcast's own cap |
| Hashtags | `#words` in the text become `t` tags | NIP-24 |

Each link is added to the first note's text on a line of its own, after a blank line. A link ending in `.jpg`, `.jpeg`, `.png`, `.gif`, `.webp`, `.mp4`, `.webm` or `.mov` also gets an `imeta` tag with its media type (NIP-92), so apps know what it is before they load it.

Sendcast never splits text into parts on its own. A thread is the parts you write.

## How publishing works

Each part becomes one kind-1 event (NIP-01):

1. Sendcast builds the event: your public key, the time, the tags and the text. Its id is the SHA-256 of `[0, pubkey, created_at, kind, tags, content]` written as compact JSON.
2. It signs the id with your key (BIP-340 Schnorr signature on secp256k1), on this instance.
3. It saves the signed event in the target's progress, before sending it anywhere.
4. It opens a websocket to every relay at once and sends `["EVENT", <event>]`. Each relay answers `["OK", <id>, true|false, <message>]`. A relay gets 10 seconds to connect and answer.
5. It saves each relay's answer: the relays that accepted the note, and for the others their message or why there was no answer.

The note is published when at least one relay accepts it. A relay that answers `duplicate:` already holds the note, which counts as accepting it. A `NOTICE` a relay sends is kept with its reason.

**Threads.** Each later part replies to the earlier ones, with `e` tags marked as NIP-10 says. The second part has one `e` tag marked `root`, pointing at the first note. Later parts have the `root` tag and an `e` tag marked `reply`, pointing at the part before. Each `e` tag names a relay that accepted the note it points at, when that is a `wss://` relay on a public host whose address holds nothing more (never a private relay, or one with an access key in its address), and your public key, and each reply has a `p` tag with your public key. A part is sent only after the part before was accepted by at least one relay.

The target records the first note's id and its address on njump.me, `https://njump.me/note1…`, a gateway that reads notes from relays.

**No relay accepts.** The target fails with a temporary error that lists each relay with its answer, and Sendcast retries it later. A `rate-limited:` answer that carries a wait sets the time before the retry.

**Retries send the same note.** A retry sends the event saved in progress, with the same id and signature, never a newly signed one. Relays store an event once by its id, so a note cannot appear twice. A retry sends each note only to the relays that did not accept it before.

**A thread that stops midway.** If no relay accepts a later part, the target becomes `partial`, and the reason names the part ("part 2 of 3: …"). **Retry** first sends the published parts to the relays that did not accept them, then continues with the unpublished part.

**A restart while sending.** Once a signed event is saved, Sendcast cannot know whether a relay received it. A target interrupted then becomes `needs_attention`, or `partial` when earlier parts were accepted. A retry you start is safe, because it sends the same event.

## Decisions taken from Postiz and siar

Read: Postiz `libraries/nestjs-libraries/src/integrations/social/nostr.provider.ts` at commit b4b7d80, and the Nostr part of siar `rust/src/providers/decentral.rs` at commit b77f938, both on 2026-12-06. siar keeps Nostr and Farcaster in that one file. Only behaviour was studied; no code was copied.

1. **The key is entered by the person and signed with locally.** Both projects take the private key. Postiz takes hex only. siar takes `nsec1…` or hex and stores hex, as Sendcast does.
2. **Relays are entered by the person.** Postiz publishes to a fixed list of five relays. siar takes a list and falls back to four default relays. Sendcast asks for the list and has no defaults, so notes go where the person's followers read.
3. **Every relay at once, published when one accepts.** siar sends to all relays at the same time, waits for each `OK` and fails only when none accepts. Postiz sends to its relays one after another and ignores their errors. Sendcast follows siar, and also keeps each relay's answer in progress so a retry sends only to relays that did not accept.
4. **Threads.** siar marks replies with `root` and `reply` `e` tags and a `p` tag, as NIP-10 says. Postiz uses a single `reply` tag. Sendcast follows NIP-10: a direct reply to the root carries only the `root` tag.
5. **Media as links.** Both add media addresses to the note's text, and siar adds `imeta` tags. Sendcast does not serve uploaded files publicly, so it takes links in the `links` option, as the Farcaster connector does with embeds.
6. **The note's address.** siar links to `njump.me/note1…`; Postiz links to `primal.net/e/<id>`. Sendcast follows siar, because njump.me is not tied to one app.
7. **Hashtags.** siar turns `#words` into `t` tags; Sendcast does too.
8. **Not in either reference.** Sendcast reads the profile from the relays when connecting, as Postiz does, but fails when no relay can be reached. It treats a `duplicate:` answer as accepted, and uses the wait in a `rate-limited:` answer.

## Checked against Nostr's documentation

Checked on 2026-12-06.

| Fact | Page |
|---|---|
| Event fields; the id is the SHA-256 of `[0, pubkey, created_at, kind, tags, content]` as UTF-8 JSON without extra whitespace, with `\n`, `\"`, `\\`, `\r`, `\t`, `\b`, `\f` escaped; `sig` is a Schnorr signature on secp256k1 | https://github.com/nostr-protocol/nips/blob/master/01.md |
| `["EVENT", <event>]`; `["OK", <id>, <true\|false>, <message>]` with prefixes `duplicate`, `pow`, `blocked`, `rate-limited`, `invalid`, `restricted`, `mute`, `error`; a `rate-limited` wait in milliseconds; `["NOTICE", <message>]`; `REQ`, `EOSE`, `CLOSE` | https://github.com/nostr-protocol/nips/blob/master/01.md |
| Marked `e` tags `["e", <id>, <relay>, <marker>, <pubkey>]`; a direct reply to the root has one `root` tag; `p` tags of a reply include the author replied to | https://github.com/nostr-protocol/nips/blob/master/10.md |
| `nsec`, `npub` and `note` use bech32 (not bech32m); events use hex keys only | https://github.com/nostr-protocol/nips/blob/master/19.md |
| `imeta` tags: a `url` and at least one other field, matching a URL in the content | https://github.com/nostr-protocol/nips/blob/master/92.md |
| Relay limits (`max_content_length`, `auth_required`, `payment_required`, `restricted_writes`), with no defaults | https://github.com/nostr-protocol/nips/blob/master/11.md |
| BIP-340 Schnorr signatures; test vector 0 is checked in the tests | https://github.com/bitcoin/bips/blob/master/bip-0340.mediawiki |

The documentation did not confirm these facts:

1. **A text limit.** NIP-01 sets none and NIP-11 lets each relay set its own. The 10,000 characters are Sendcast's own cap, chosen as a length most relays take.
2. **That a `duplicate:` answer with `false` means the relay has the note.** NIP-01 lists the prefix for `OK` messages without saying which value goes with it. Sendcast counts it as accepted either way, since the relay already holds the event.
3. **How long a relay may take to answer.** Not documented. Sendcast waits 10 seconds per relay.
4. **The njump.me address.** njump.me is a public gateway, not part of the protocol; the address comes from siar.
5. **The 20-relay, 10-link and 25-part caps.** Sendcast's own, to keep each publish small.
