# Tasks

## 1. Public pages

- [x] 1.1 Read `SENDCAST_OPERATOR` and `SENDCAST_CONTACT`; verify test: both reach the configuration, and a contact becomes a `mailto:` or `https` link
- [x] 1.2 Serve `/about`, `/privacy` and `/terms` without a session, and the front page at `/` when signed out after setup; verify tests: each answers 200 without a cookie, the front page links sign in, privacy and terms, and a signed-in home is unchanged
- [x] 1.3 Link the privacy policy and terms in every footer; verify test: signed-out pages carry only the legal links, signed-in pages keep the instance line
- [x] 1.4 Document the settings, the Cloudflare Tunnel and Access setup and TikTok's website, terms, privacy and domain verification steps
- [ ] 1.5 Pass TikTok's app review with the pages on a real instance
