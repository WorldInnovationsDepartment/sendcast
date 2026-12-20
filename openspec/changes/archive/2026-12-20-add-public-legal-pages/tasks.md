# Tasks

## 1. Public pages

- [x] 1.1 Read `SENDCAST_OPERATOR` and `SENDCAST_CONTACT`; verify test: both reach the configuration, and a contact becomes a `mailto:` or `https` link
- [x] 1.2 Serve `/about`, `/privacy` and `/terms` without a session, and the front page at `/` when signed out after setup; verify tests: each answers 200 without a cookie, the front page links sign in, privacy and terms, and a signed-in home is unchanged
- [x] 1.3 Link the privacy policy and terms in every footer; verify test: signed-out pages carry only the legal links, signed-in pages keep the instance line
- [x] 1.4 Document the settings, the Cloudflare Tunnel and Access setup and TikTok's website, terms, privacy and domain verification steps
- [ ] 1.5 Pass TikTok's app review with the pages on a real instance

## 2. Two-step sign-in

- [x] 2.1 TOTP codes, base32 keys and the QR code; verify tests: RFC 6238 and RFC 4648 values, the `otpauth://` address
- [x] 2.2 Session stages: the password makes a 10-minute session that opens only the code screen; sessions from before the migration need the second step; verify tests: pages and the API refuse a password-only session, an old session is sent to set up an authenticator
- [x] 2.3 Set-up and code screens; verify tests: the QR code stays the same on reload, a wrong code is refused, a right one opens the instance and ends other sessions, a used code does not work twice, wrong codes share the throttle
- [x] 2.4 `sendcast reset-two-factor` and `SENDCAST_TWO_FACTOR`; verify tests: reset ends every session and the next sign-in sets up again; on unless off
- [x] 2.5 A browser test that sets up an authenticator from the page's key and signs in with a code
- [ ] 2.6 Set up Google Authenticator on a real instance
