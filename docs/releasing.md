# Releasing

Every release is cut from `main`. A `v*` tag on a commit of `main` starts `.github/workflows/release.yml`, which builds the binaries and the image, runs every check, and publishes only when all of them pass.

## Versions

Versions follow [semantic versioning](https://semver.org): `0.2.0` for new features, `0.1.1` for fixes only. Until 1.0, a breaking change also bumps the middle number. A version with a suffix, such as `0.2.0-rc.1`, is published as a pre-release and does not move the `latest` image or the installer's default.

## Before a release

1. Everything that belongs in the release is merged into `main`, and the latest `ci`, `security` and `codeql` runs on `main` are green.
2. Every OpenSpec change of the release is archived and its specs are synced: `openspec archive <change>`. `openspec list` shows no open change. The release script refuses to run otherwise.
3. New measurements, if any, are in `docs/footprint.md`.

## Cut the release

```sh
git switch main && git pull
scripts/release.sh 0.2.0
```

The script:

1. Checks that `main` is clean and matches `origin/main`, that the tag does not exist yet, and that no OpenSpec change is open.
2. Sets the version in `Cargo.toml` and `Cargo.lock`, and in the installer URLs pinned to the tag in `README.md` and `docs/install.md`.
3. Runs `cargo fmt`, `clippy` and the tests, then `cargo deny`, `gitleaks`, `zizmor` and `shellcheck` when they are installed (`brew install cargo-deny gitleaks zizmor shellcheck`).
4. Commits `Release v0.2.0`, makes the tag, and asks before it pushes `main` and the tag.

## What the release workflow does

| Job | What it checks or makes | A failure means |
|---|---|---|
| `tag` | The tag is on `main` and matches the version in `Cargo.toml` | Tag the right commit, or fix the version |
| `security` | `cargo deny` (advisories, licences, sources), `gitleaks` (history), `zizmor` (workflows), `shellcheck` (installer) | See [Fixing a failed check](#fixing-a-failed-check) |
| `tests` | `cargo fmt`, `clippy`, `cargo test`, the browser tests, the installer on a real systemd machine | A bug to fix on `main` |
| `memory` | The memory budget: 40 MB idle with 1,000 posts, 96 MB while publishing a 500 MB video | A memory regression |
| `linux`, `macos` | Static binaries for x86_64 and aarch64 Linux and Apple silicon macOS, each with a `.sha256` | A build problem |
| `publish` | Signed build provenance for every binary and the image, the image on `ghcr.io` (`vX.Y.Z`, and `latest` for a stable version), then the GitHub release with generated notes | Rerun the failed job once; see below if it fails again |

`publish` runs only after every other job has passed, and it creates the release page last. A failed release therefore leaves no release page and no `latest` image behind.

## After the release

1. The release page lists six binary files (three binaries, three checksums) and has notes.
2. The installer gets the new version: `curl -fsSL https://raw.githubusercontent.com/WorldInnovationsDepartment/sendcast/main/install.sh | sh -s -- --dry-run` names it in its plan.
3. The download verifies: `gh attestation verify sendcast-aarch64-linux --repo WorldInnovationsDepartment/sendcast`.
4. The image runs: `docker run --rm ghcr.io/worldinnovationsdepartment/sendcast:vX.Y.Z --version`.

## Fixing a failed check

The tag stays where it is while you fix the problem, and the fix goes to `main` the usual way. Then move the tag to the fixed commit and push it again. This is safe only because nothing was published:

```sh
git tag -d v0.2.0 && git push origin :refs/tags/v0.2.0
scripts/release.sh 0.2.0
```

1. **`cargo deny`, vulnerability:** update the crate (`cargo update -p <crate>`, or raise its version in `Cargo.toml`). If no fixed version exists and the advisory does not affect Sendcast, add it to `ignore` in `deny.toml` with the reason, and say so in the release notes.
2. **`cargo deny`, licence:** a new dependency uses a licence that is not in `deny.toml`. Allow it only if it can be combined with AGPL-3.0-only.
3. **`gitleaks`:** a credential was committed. Revoke it at its provider first; deleting it from git does not make it secret again.
4. **`zizmor`:** follow the finding's link. Pin new actions to a full commit SHA with the version in a comment, as the existing ones are.

If a release was published and turns out to be broken, do not move its tag. Release a fixed version with the next patch number.

## Weekly and on every pull request

1. `security.yml` also runs the Node audits (browser tests, launch video), which do not block a release.
2. `codeql.yml` scans the Rust code; findings appear under **Security → Code scanning**.
3. Dependabot opens grouped pull requests for Cargo, Actions, Docker and npm once a week, each version at least a week old.
