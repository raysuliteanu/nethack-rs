#!/usr/bin/env bash
# Prints the text of a GitHub release: the section of CHANGELOG.md for the
# version of a tag, e.g. `scripts/release-notes.sh v0.1.2`. Fails if the tag is
# not the crate's version or the changelog has no such section.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

tag="${1:?usage: release-notes.sh TAG}"
version="${tag#v}"

crate="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
if [[ "$crate" != "$version" ]]; then
    echo "error: tag $tag, but Cargo.toml has version $crate" >&2
    exit 1
fi

# Links in the changelog are relative to the repository, which a release page
# is not.
url="https://github.com/raysuliteanu/nethack-rs/blob/$tag"
notes="$(awk -v heading="## $version (" '
    /^## / { found = index($0, heading) == 1; next }
    found' CHANGELOG.md | sed "s#](docs/#]($url/docs/#g")"
if [[ -z "${notes//[[:space:]]/}" ]]; then
    echo "error: CHANGELOG.md has nothing for $version: run \`just changelog $version\`" >&2
    exit 1
fi
printf '%s\n' "$notes" | sed '1{/^$/d;}'
