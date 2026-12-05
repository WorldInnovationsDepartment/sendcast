# Skool: post to a Skool group

The Skool connector publishes a post with a title, text and images to a Skool group you belong to, in the group's default category or one you name. Skool offers no public API, so Sendcast signs in the way your browser does: with the session cookie you copy from a browser where you are signed in to Skool.

## Before you start

1. **Skool has no public API.** This connector signs in with your browser's session cookie and sends the same requests as Skool's own website. Skool can change those requests at any time without notice, and the connector stops working until it is updated.
2. **Your account is at risk.** Skool may treat this use of its website as a breach of its terms and act against the account, up to closing it. Use this connector only if you accept that risk, and preferably not with an account you cannot afford to lose.
3. **The cookie expires.** It stops working when you sign out of Skool in that browser or the session ends. Sendcast then shows the account as needing to be reconnected, and you copy a fresh cookie.

## Set up

Sendcast needs two cookie values from skool.com: `auth_token` and `client_id`. Both are secrets: anyone who has them can act as you on Skool. Sendcast stores them encrypted and never shows them again.

1. Sign in to https://www.skool.com in a desktop browser (Chrome, Edge, Firefox or Safari) with the account you will post from.
2. Open the browser's developer tools: press F12, or Cmd+Option+I on a Mac.
   1. In Safari, first turn on **Settings → Advanced → Show features for web developers**.
3. Open the cookies of skool.com:
   1. Chrome and Edge: **Application → Storage → Cookies → https://www.skool.com**.
   2. Firefox: **Storage → Cookies → https://www.skool.com**.
   3. Safari: **Storage → Cookies → www.skool.com**.
4. Find the row named `auth_token`, double-click its **Value** cell, copy the whole value and paste it into the **auth_token cookie** field in **Accounts → Connect → Skool**. The value is long; make sure you copy all of it.
5. Find the row named `client_id`, copy its **Value** the same way into the **client_id cookie** field, and choose **Connect**. Sendcast reads your Skool profile with the two values before saving the account. If either value is missing, the error names it; if Skool refuses them, copy them again.
6. Close the developer tools without signing out of Skool. Signing out ends the session, and the cookie with it.

From the command line, put the fields in a file readable only by you, so the cookie never appears in shell history:

```sh
cat > skool.json <<'JSON'
{"connector": "skool", "fields": {"auth_token": "...", "client_id": "..."}}
JSON
chmod 600 skool.json
sendcast connect-account --input @skool.json
rm skool.json
```

## Choosing the group and category

The composer lists the groups the account belongs to (`GET /users/<id>/groups`, the first 100) and, once a group is chosen, its categories (`GET /groups/<id>`, whose `metadata.labels` holds the category ids, then `GET /labels/<id>` for each name). Agents read the same lists with `sendcast list-option-values --account-id … --option group`, and `--option category --options '{"group": "<id>"}'`. A group or category the account does not have is refused at validation, with the valid values listed. When Skool cannot be reached, the value is kept as typed.

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Title | Required (`title` option) | Postiz's Skool settings require it |
| Text | Up to 5,000 characters | Postiz's Skool provider (`maxLength`); Skool publishes no limit |
| Images | Up to 10 per post; JPEG, PNG, GIF or WebP, up to 25 MB each | Sendcast's own cap; Skool publishes no limit |
| Video, documents | Not supported | Postiz uploads only files; Skool's video embeds are not used |
| Group | Required (`group` option): the group's id | Postiz sends `group_id` |
| Category | Optional (`category` option): the category's id; left out, the group's default | Postiz sends the label id as `labels` |
| Thread | One post per target | Comments are not posted |

## How publishing works

Every request carries the two cookie values in a `Cookie` header to `https://api2.skool.com`.

1. **Images.** For each image not uploaded yet:
   1. `POST /files` with the file's name, type and size and the account's user id creates a file record. Skool answers with the file's id and a storage address.
   2. The file is streamed from disk to that storage address with `PUT`, using the content type and access setting Skool gave. The cookie is not sent there.

   Progress is saved after each record and after each upload. If an upload fails, a retry creates a new record for that file (the storage address may have expired); finished files are not uploaded again.
2. **Post.** `POST /posts?follow=true` with `post_type: "generic"`, the `group_id`, and a `metadata` object holding the `title`, the text as `content`, the file ids joined by commas as `attachments`, and the category as `labels` when one is set. Progress marks the post as being sent before the request and records its id and address after. The address is `https://www.skool.com/<group>/<post name>`.

**Errors.**

1. Skool answers `401` or `403` without naming a posting rule: the cookie is no longer accepted. The target fails with a credentials error and the account shows that it needs reconnecting.
2. Skool refuses because members cannot post in the category ("must be admin or level …") or the category does not take the post ("cannot post to this label"): the target fails as invalid and says so, with Skool's own words.
3. A rate limit or server error is retried later.

**A restart while the post request was in flight.** Sendcast cannot know whether the post went out. The target becomes `needs_attention` and nothing is posted twice. Uploads alone are not public, so a restart during an upload simply continues.

## Decisions taken from Postiz and siar

Skool has no public documentation, so Postiz's Skool provider is the main source for the endpoints, the cookie names and the request shapes. Files read, at Postiz commit b4b7d80 (2026-12-04), on 2026-12-05:

1. `libraries/nestjs-libraries/src/integrations/social/skool.provider.ts`
2. `libraries/nestjs-libraries/src/dtos/posts/providers-settings/skool.dto.ts`
3. `apps/extension/src/providers/list/skool.provider.ts`
4. `apps/frontend/src/components/new-launch/providers/skool/skool.provider.tsx`

siar (commit b77f938, 2026-11-23) has no Skool provider in `rust/src/providers/`.

What they settled:

1. **The cookie.** Postiz's browser extension collects the `auth_token` and `client_id` cookies of `.skool.com` and refuses a connection when either is missing. Sendcast asks for the same two values, typed in by hand (a browser extension is out of scope), and names the missing one.
2. **The connection check.** `GET https://api2.skool.com/self` with the cookie returns the user's `id`, `first_name`, `last_name`, `name` and `metadata.picture_profile`.
3. **Uploads.** `POST /files` (with `owner_id` set to the user's id), then a `PUT` of the bytes to the returned `write_url` with its `content_type` and `x-amz-acl`. Postiz also checks the `PUT`'s answer, because a failed upload would otherwise post an empty attachment; Sendcast does the same.
4. **The post body.** `post_type: "generic"`, `group_id`, and `metadata` with `title`, `content`, `attachments`, `labels`, `action: 0` and `video_ids: ""`, sent to `POST /posts?follow=true`.
5. **Posting rules.** Postiz recognises "must be admin or level" and "cannot post to this label" in Skool's answers. Sendcast reports both as invalid.
6. **Groups and categories.** Postiz lists groups with `GET /users/<id>/groups` and categories from the group's `metadata.labels`. Sendcast reads the same addresses to list them (100 groups instead of 30), and refuses values not among them.

Differences from Postiz:

1. **Text limit.** Postiz's composer allows 50,000 characters but its provider declares 5,000; Sendcast uses 5,000.
2. **Post address.** Postiz builds it from the group id; Sendcast uses the group's slug when Skool returns one with the post, otherwise the id.
3. **Comments.** Postiz posts further parts as comments; Sendcast publishes one post per target.

Only behaviour was studied; no code was copied.

## Checked against Skool's documentation

Checked on 2026-12-05.

Skool publishes no API documentation, so there is nothing official to check against. Everything the connector relies on comes from Postiz's provider (listed above) and describes requests Skool's own website makes. It may change without notice.

Facts not confirmed by any documentation:

1. Every endpoint, header, field name and answer shape above.
2. The status codes Skool uses for an expired cookie. Sendcast treats `401` and `403` as a cookie Skool no longer accepts unless the answer names a posting rule.
3. The text limit (5,000, from Postiz), the image count (10) and size (25 MB), and the image types, which are Sendcast's own caps.
4. Whether Skool returns the group's slug with a new post; the address falls back to the group id.
5. How Skool reacts to automated use of an account. Skool's terms of service, linked at the foot of https://www.skool.com, govern this; read them before connecting.
