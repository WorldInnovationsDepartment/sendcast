# Proposal

## Why

TikTok will not approve a Login Kit and Content Posting API app without a public website that shows active privacy policy and terms of service links, all on a verified domain; a sign-in page does not count. Sendcast's only public page today is the sign-in form, so an owner who wants to post to TikTok has to build and host those pages somewhere else. Other platforms with an app review (Meta, Google) ask for the same.

## What Changes

- Three public pages served by the instance, with no session: `/about` (what Sendcast is, what it does with connected accounts, and links to sign in, the privacy policy and the terms), `/privacy` and `/terms`. `/` shows the front page to a visitor who is not signed in, instead of redirecting to the sign-in form; before setup it still asks for setup.
- Every page links the privacy policy and the terms in its footer: signed-out pages show only those links; signed-in pages add them after the instance line.
- Two optional settings, `SENDCAST_OPERATOR` and `SENDCAST_CONTACT`, name who runs the instance and how to reach them on those pages.
- Docs: a Cloudflare Tunnel setup that gives a Raspberry Pi a public `https` subdomain with Cloudflare Access in front of everything except the public pages, and TikTok's setup steps for the website, terms, privacy and domain verification.

## Capabilities

### Modified Capabilities
- `instance-access`: the instance serves a public front page, privacy policy and terms of service.

## Impact

- Code: `src/config.rs`, `src/web/mod.rs`, templates `welcome.html`, `privacy.html`, `terms.html`, `contact.html`, `base.html`, `static/app.css`, tests in `src/web/tests.rs`.
- Docs: `docs/configuration.md`, `docs/install.md`, `docs/security.md`, `docs/connectors/tiktok.md`.
- No new dependency. The public pages read nothing from the database.
