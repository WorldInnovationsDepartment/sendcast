# Proposal

## Why

TikTok will not approve a Login Kit and Content Posting API app without a public website that shows active privacy policy and terms of service links, all on a verified domain; a sign-in page does not count. Sendcast's only public page today is the sign-in form, so an owner who wants to post to TikTok has to build and host those pages somewhere else. Other platforms with an app review (Meta, Google) ask for the same.

A public address also puts the sign-in page on the internet, where a password alone is a weak lock. A second step with an authenticator app protects the instance even without a proxy in front of it.

## What Changes

- Three public pages served by the instance, with no session: `/about` (what Sendcast is, what it does with connected accounts, and links to sign in, the privacy policy and the terms), `/privacy` and `/terms`. `/` shows the front page to a visitor who is not signed in, instead of redirecting to the sign-in form; before setup it still asks for setup.
- Every page links the privacy policy and the terms in its footer: signed-out pages show only those links; signed-in pages add them after the instance line.
- Two optional settings, `SENDCAST_OPERATOR` and `SENDCAST_CONTACT`, name who runs the instance and how to reach them on those pages.
- Two-step sign-in, on by default: after the password, the web sign-in asks for a 6-digit code from an authenticator app (TOTP, RFC 6238, as Google Authenticator makes). The password alone makes a session that opens only the code screen for 10 minutes. An owner without an authenticator, including every session from before this version, must scan a QR code and confirm a code before anything else opens; setting it up ends every other session. `sendcast reset-two-factor` on the machine removes the authenticator for a lost phone. `SENDCAST_TWO_FACTOR=off` turns it off. API tokens, the CLI and MCP clients are not affected.
- Docs: a Cloudflare Tunnel setup that gives a Raspberry Pi a public `https` subdomain with Cloudflare Access in front of everything except the public pages, and TikTok's setup steps for the website, terms, privacy and domain verification.

## Capabilities

### Modified Capabilities
- `instance-access`: the instance serves a public front page, privacy policy and terms of service, and the owner signs in with a password and a code from an authenticator app.

## Impact

- Code: `src/config.rs`, `src/web/mod.rs`, templates `welcome.html`, `privacy.html`, `terms.html`, `contact.html`, `base.html`, `static/app.css`, tests in `src/web/tests.rs`.
- Docs: `docs/configuration.md`, `docs/install.md`, `docs/security.md`, `docs/connectors/tiktok.md`.
- Two-step sign-in: `src/core/two_factor.rs`, `src/core/auth.rs` (session stages), migration `0005_two_factor.sql` (`sessions.second_factor`), `templates/two_factor.html`, `sendcast reset-two-factor`, `docs/security.md`, `docs/cli.md`.
- One new dependency, `qrcodegen` (MIT, no dependencies of its own), to draw the QR code; `sha1` was already in the build. The public pages read nothing from the database.
