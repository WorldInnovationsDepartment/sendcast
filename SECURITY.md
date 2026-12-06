# Security policy

## Reporting a vulnerability

Please report it privately: open the repository's **Security** tab and choose **Report a vulnerability**. Do not open a public issue.

Include the Sendcast version (`sendcast --version`), what an attacker can do, and the steps to reproduce it. Remove access tokens, passwords and setup links from logs before you send them.

Sendcast is maintained by a small team. We confirm reports when we read them, fix confirmed issues in the next release, and publish a GitHub security advisory that credits you unless you ask us not to.

## Supported versions

Only the latest release gets security fixes.

## Before you report

[docs/security.md](docs/security.md) lists the known limits of this version: one owner and no separate users, no second sign-in factor, no built-in `https`, and API tokens that grant full control. Those are documented trade-offs, not vulnerabilities. A way around one of the protections listed there is a vulnerability, and we want to hear about it.

## How releases are checked

A release is published only when these checks pass on the tagged commit (`.github/workflows/release.yml`):

1. **Dependencies:** `cargo deny` checks every crate against the RustSec advisory database, checks that its licence can be combined with AGPL-3.0-only, and checks that it comes from crates.io (`deny.toml`).
2. **Secrets:** `gitleaks` scans the whole git history for committed credentials.
3. **Workflows:** `zizmor` checks the GitHub Actions workflows for unpinned actions, broad permissions and injection.
4. **Installer:** `shellcheck` checks `install.sh`, and CI installs it on a real systemd machine in both modes.
5. **Tests and memory budget:** the full test suite, the browser tests and the memory budget.

CodeQL, `npm audit` and Dependabot also run on every pull request and weekly.

## Verifying a download

Every release binary and the container image carry a signed build provenance attestation. It records which workflow, commit and tag built the file. With the GitHub CLI:

```sh
gh attestation verify sendcast-aarch64-linux --repo WorldInnovationsDepartment/sendcast
gh attestation verify oci://ghcr.io/worldinnovationsdepartment/sendcast:v0.1.0 --repo WorldInnovationsDepartment/sendcast
```

Each binary also has a `.sha256` file next to it, which `install.sh` checks before it installs anything.
