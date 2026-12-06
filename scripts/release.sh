#!/bin/sh
# Cut a release from main: scripts/release.sh 0.2.0
#
# Checks that main is clean and up to date and that no OpenSpec change is still open,
# sets the version everywhere it is pinned, runs the same checks as the release gate
# where the tools are installed, commits "Release vX.Y.Z" and makes the tag. It asks
# before it pushes. Pushing the tag starts .github/workflows/release.yml, which
# publishes only when every check passes. See docs/releasing.md.
set -eu

die() { printf 'release: %s\n' "$*" >&2; exit 1; }
step() { printf '\n== %s\n' "$*"; }

[ $# -eq 1 ] || die "usage: scripts/release.sh X.Y.Z (for example 0.2.0)"
version=${1#v}
tag="v$version"
printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$' ||
  die "$version is not a version like 0.2.0 or 0.2.0-rc.1"

cd "$(dirname "$0")/.."

step "main is clean and up to date"
[ "$(git branch --show-current)" = main ] || die "switch to main first"
[ -z "$(git status --porcelain)" ] || die "commit or stash your changes first"
git fetch -q origin main --tags
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || die "main differs from origin/main; pull or push first"
if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then die "$tag already exists"; fi

step "no OpenSpec change is still open"
if command -v openspec >/dev/null 2>&1; then
  open=$(openspec list --json | python3 -c 'import json,sys; print(" ".join(c["name"] for c in json.load(sys.stdin).get("changes", [])))')
  [ -z "$open" ] || die "archive these changes first (openspec archive <name>): $open"
else
  [ -z "$(find openspec/changes -mindepth 1 -maxdepth 1 -type d ! -name archive)" ] ||
    die "archive the changes in openspec/changes first"
fi

step "set the version to $version"
current=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
if [ "$current" != "$version" ]; then
  sed -i.bak "s/^version = \"$current\"$/version = \"$version\"/" Cargo.toml && rm Cargo.toml.bak
  cargo update -q -p sendcast --offline 2>/dev/null || cargo check -q
fi
# The "download, read, then run" URLs pin the installer to a tag.
for f in README.md docs/install.md; do
  sed -i.bak "s|sendcast/v[0-9][0-9A-Za-z.-]*/install.sh|sendcast/$tag/install.sh|g" "$f" && rm "$f.bak"
done

step "checks"
cargo fmt --check
cargo clippy -q --all-targets -- -D warnings
cargo test -q
if command -v cargo-deny >/dev/null 2>&1; then cargo deny --locked check; else echo "cargo-deny not installed; the release gate runs it"; fi
if command -v gitleaks >/dev/null 2>&1; then gitleaks git --redact --no-banner .; else echo "gitleaks not installed; the release gate runs it"; fi
if command -v zizmor >/dev/null 2>&1; then zizmor --offline --min-severity low .github; else echo "zizmor not installed; the release gate runs it"; fi
if command -v shellcheck >/dev/null 2>&1; then shellcheck -s sh install.sh; else echo "shellcheck not installed; the release gate runs it"; fi

step "commit and tag"
if [ -n "$(git status --porcelain)" ]; then
  git add Cargo.toml Cargo.lock README.md docs/install.md
  git commit -q -m "Release $tag"
fi
git tag -a "$tag" -m "Sendcast $tag"
git log --oneline -1

printf '\nPush main and %s now? This starts the release workflow. [y/N] ' "$tag"
read -r answer
case "$answer" in
  y | Y | yes)
    git push origin main
    git push origin "$tag"
    echo "Pushed. Follow it: gh run watch \$(gh run list --workflow release.yml --limit 1 --json databaseId --jq '.[0].databaseId')"
    ;;
  *)
    echo "Not pushed. To push later: git push origin main && git push origin $tag"
    echo "To undo: git tag -d $tag && git reset --hard origin/main"
    ;;
esac
