#!/usr/bin/env bash
# Downloads a .tar.gz release archive, checks it against a pinned SHA-256 and
# extracts one file from it.
#
# Usage: install-tool.sh URL SHA256 FILE DESTINATION
set -euo pipefail

if [ "$#" -ne 4 ]; then
  echo "usage: $0 URL SHA256 FILE DESTINATION" >&2
  exit 2
fi
url=$1
sha256=$2
file=$3
destination=$4

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

curl --fail --silent --show-error --location --retry 3 --output "$work/archive.tar.gz" "$url"
if command -v sha256sum > /dev/null; then
  actual="$(sha256sum "$work/archive.tar.gz")"
else
  actual="$(shasum -a 256 "$work/archive.tar.gz")"
fi
actual="${actual%% *}"
if [ "$actual" != "$sha256" ]; then
  echo "checksum mismatch for $url: expected $sha256, got $actual" >&2
  exit 1
fi
mkdir -p "$destination"
tar --extract --gzip --no-same-owner --file "$work/archive.tar.gz" --directory "$destination" "$file"
echo "installed $destination/$file (sha256 of the archive: $sha256)"
