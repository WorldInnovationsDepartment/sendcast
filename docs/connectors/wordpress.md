# WordPress: publish posts to your WordPress site

The WordPress connector publishes a target as a post on a site running WordPress, through the site's own REST API. You connect with the site's address, a username and an application password. The target's text is the post's body in markdown, converted to HTML. The title, status, categories, tags and excerpt are options, and one attached image becomes the post's featured image.

## Before you start

1. The site needs WordPress 5.6 or later with the REST API reachable and application passwords available. WordPress offers application passwords only on sites served over HTTPS, and some security plugins and hosts turn them or the REST API off.
2. Posts are published as the user you connect with, so that user's role decides what Sendcast can do. A Contributor can only submit posts for review (status `pending`). Categories must already exist on the site; missing tags are created.
3. This connector is for sites running WordPress itself. Sites hosted on WordPress.com were not checked.

## Set up

1. Sign in to your site's admin and open **Users → Profile**, or **Users → Edit User** for the user who will publish.
2. Under **Application Passwords**, enter a name such as `Sendcast` and choose **Add New Application Password**.
3. Copy the password WordPress shows (it is shown once). In Sendcast open **Accounts → Connect → WordPress** and enter it with the site address (for example `https://example.com`) and the username.

The application password is not your login password. WordPress shows it in groups of four characters separated by spaces; enter it with or without the spaces. You can revoke it on the same profile page at any time, and the account then shows `reconnect required`.

## What Sendcast checks when connecting

Before saving the account, Sendcast checks what you entered:

1. The address is trimmed, a trailing `/` is removed and `https://` is added to a bare host. Anything other than an `https` address is refused before any request: the application password goes with every request, so plain `http` would expose it. Plain `http` is accepted only for a site on the same machine (`localhost`, `127.0.0.1`, `::1`).
2. Sendcast reads the site's REST API index at `/wp-json/`. Sites without pretty permalinks answer at `/?rest_route=/` instead, and Sendcast remembers which one works.
3. If the index says the site offers no application passwords, the account is refused with a note on how to create one and that security plugins may turn them off.
4. Sendcast reads `/wp/v2/users/me` with the username and application password. A refusal shows WordPress's own message, how to create an application password, and that some security plugins and hosts disable application passwords or remove the `Authorization` header. A page that is not the REST API (a security plugin's block page, a maintenance page) is refused the same way.
5. A user without the right to write posts (a Subscriber) is refused.

From the command line, keep the password out of shell history by putting the fields in a file readable only by you:

```sh
cat > wp.json <<'JSON'
{"connector": "wordpress", "fields": {"site": "https://example.com", "username": "me", "app_password": "abcd efgh ijkl mnop qrst uvwx"}}
JSON
chmod 600 wp.json
sendcast connect-account --input @wp.json
rm wp.json
```

## What a post can carry

| | Limit in Sendcast | Source |
|---|---|---|
| Body | The target's text, required, markdown converted to HTML; up to 1,000,000 characters | WordPress documents no limit; the cap is Sendcast's |
| Title | Required (`title` option) | Sendcast's article rule; the post's `title` field |
| Featured image | 1 image: JPEG, PNG, GIF or WebP, up to 50 MB | Media endpoint; the 50 MB cap is Sendcast's, and the site's own upload limit, set by its host, may be lower |
| Alternative text | The image's alternative text becomes the media item's `alt_text` | Media endpoint |
| Video, documents, threads | Not taken | |

### Options

| Option | Meaning |
|---|---|
| `title` | Required |
| `status` | `publish` (default), `draft`, `pending` (waiting for review) or `private` |
| `categories` | A list of categories, each by name or by id written as digits. Each must already exist |
| `tags` | A list of tags, each by name or by id written as digits. A tag the site does not have yet is created |
| `excerpt` | A short summary for lists and feeds. WordPress makes one from the text when left out |

WordPress's own `future` status is not offered: Sendcast holds the post until its time and publishes it then. A name made only of digits is read as an id, so a category named `2024` must be given by its id.

The body is converted from markdown to HTML with headings, lists, links, emphasis, code blocks, tables, strikethrough, task lists and footnotes. Raw HTML in the markdown is passed through.

### What validation checks

1. The title is present.
2. The status is one of the four above.
3. No category or tag is an empty string.
4. When the site can be reached, each category given by name exists on it. An unknown category fails validation and the error names it.
5. At most one image, of a type and size above.

## How publishing works

Every request uses Basic auth with the username and application password.

1. **Featured image.** If the target carries an image, it is sent to `POST /wp/v2/media` as the request body, read from disk in chunks, with its type in `Content-Type` and its file name in `Content-Disposition`. The media id is saved at once. If the image has alternative text, `POST /wp/v2/media/{id}` sets `alt_text`, and that is saved too.
2. **Categories and tags.** Each name is looked up with `GET /wp/v2/categories?search=` or `GET /wp/v2/tags?search=`, matching the name or the slug without regard to case. An unknown category stops the target as invalid, before the post is created. An unknown tag is created with `POST /wp/v2/tags`, and its id is saved at once. If WordPress answers that the tag already exists (`term_exists`), Sendcast looks it up again and uses it.
3. **The post.** Sendcast first saves that the post is being created, then sends `POST /wp/v2/posts` with `title`, `content` (the HTML), `status`, and `categories`, `tags`, `excerpt` and `featured_media` when present. The post's id and `link` are saved, and the target records the link as its address.

A retry or a restart skips every step the saved progress shows as done: the image is not uploaded twice, and a created tag is not created again. If the site refuses the post (a 4xx or 5xx answer), no post exists, so the "being created" mark is cleared and a retry may send it again. If the answer to the post is lost after the request was sent, the outcome is unknown: the target needs attention and is not retried on its own, so the post is never created twice. The same applies to a lost answer from an upload or a tag creation.

Errors carry WordPress's own message and code, such as `Sorry, you are not allowed to publish posts as this user. (rest_cannot_publish)`. For that code the hint suggests the `pending` status or a higher role. A 401 is a credentials error and the account needs reconnecting; 429 and 5xx are temporary and honour `Retry-After`.

## Decisions taken from Postiz and siar

Read for behaviour only; no code was copied. Files read on 2026-12-05:

1. Postiz `libraries/nestjs-libraries/src/integrations/social/wordpress.provider.ts` and `libraries/nestjs-libraries/src/dtos/posts/providers-settings/wordpress.dto.ts` (commit b4b7d80).
2. siar `rust/src/providers/blogs.rs` and `rust/src/meta/platforms.json` (commit b77f938).

What they settled:

1. **Login check.** Both check the credentials with `GET /wp-json/wp/v2/users/me` and Basic auth. Postiz trims spaces and trailing slashes from the address because people paste it that way, and explains 401 and 403 as "a security plugin or server setting may be blocking the REST API or stripping the Authorization header, or the password is wrong". Postiz also handles a 200 answer that is an HTML page from a security plugin. Sendcast does all three.
2. **Featured image order.** Both upload the image first with the file as the raw body, `Content-Type` and `Content-Disposition: attachment; filename="..."`, then create the post with `featured_media`. siar streams the file from disk, as Sendcast does.
3. **Statuses.** Postiz allows `publish`, `draft`, `pending` and `private`, defaulting to `publish`. Sendcast takes the same four.
4. **Categories and tags.** Both send ids only; Postiz lists the site's categories and tags (`per_page=100`) for the person to pick. Sendcast also accepts names, resolves them to ids, and creates missing tags. Neither reference creates terms; this is Sendcast's own choice, limited to tags so a mistyped category does not create a new one.
5. **Body format.** Postiz edits posts as HTML and siar says "Content is HTML". Sendcast converts the markdown body to HTML.
6. **Error code.** Postiz singles out `rest_cannot_create` (the user may not create posts). Sendcast shows every WordPress code with its message.
7. **Post types.** Postiz lets people publish to any post type; Sendcast publishes posts only.

## Checked against WordPress's documentation

Checked on 2026-12-05.

| Fact | Page |
|---|---|
| Create a post: `title`, `content`, `excerpt`, `status` (`publish`, `future`, `draft`, `pending`, `private`), `categories`, `tags`, `featured_media`; the answer has `id` and `link` | https://developer.wordpress.org/rest-api/reference/posts/ |
| Create a media item at `POST /wp/v2/media`; `alt_text` is a field of the media item; the answer has `id` and `source_url` | https://developer.wordpress.org/rest-api/reference/media/ |
| List and create tags: `search`, `slug`, `per_page`; `name` is required to create one | https://developer.wordpress.org/rest-api/reference/tags/ |
| List categories: `search`, `slug`, `per_page`; `name` is required to create one | https://developer.wordpress.org/rest-api/reference/categories/ |
| `per_page` is capped at 100 | https://developer.wordpress.org/rest-api/using-the-rest-api/pagination/ |
| Application passwords ship with WordPress 5.6, are sent with Basic auth over HTTPS, and are generated on the Edit User page | https://developer.wordpress.org/rest-api/using-the-rest-api/authentication/ |
| Application passwords are available by default on sites served over HTTPS; the index's `authentication` key is empty when they are unavailable or disabled; they can be turned off with the `wp_is_application_passwords_available` filter | https://make.wordpress.org/core/2020/11/05/application-passwords-integration-guide/ |
| Sites without pretty permalinks take the route in the `rest_route` parameter, as in `/?rest_route=/wp/v2/posts/123` | https://developer.wordpress.org/rest-api/extending-the-rest-api/routes-and-endpoints/ |

Not confirmed by the documentation, and where the value came from:

1. **How the file is sent to the media endpoint.** The reference page names the endpoint but not the body format. The raw body with `Content-Type` and `Content-Disposition` comes from both references, which do this in production.
2. **The `term_exists` error** when a tag already exists. Not on the tags page; Sendcast handles it by looking the tag up again, so it does not depend on the error's exact shape.
3. **Who may create tags and categories.** The pages state no permissions. That Contributors and Authors may create tags but not categories is WordPress's role behaviour as commonly described, not checked on these pages; Sendcast does not create categories in any case.
4. **Error codes `incorrect_password` and `rest_cannot_publish`.** Not on the pages read; Sendcast shows whatever code and message WordPress sends.
5. **The `_fields` parameter on the index**, used to avoid reading every route. Documented on the global parameters page, not re-checked on 2026-12-05.
6. **Size limits.** WordPress documents none for post content or uploads through the API; the site's PHP and host settings decide. The 1,000,000-character and 50 MB caps are Sendcast's.
7. **The location "Users → Profile"** for application passwords. The documentation says the Edit User page; the profile page is the same screen for the signed-in user.

No reference contradicted the documentation.
