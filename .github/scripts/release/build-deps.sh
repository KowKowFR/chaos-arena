#!/usr/bin/env bash
# Builds the dependency layer of the Rust images (the `deps` stage of the
# Dockerfile) through the GitHub Actions cache, scope `image-deps`, which the
# `images` job of ci.yml shares. Run once before the image builds, so that a
# change to Cargo.lock compiles the dependencies once and not once per image.
# Only runs on main write the cache: a cache written elsewhere is invisible to
# main.
set -euo pipefail

cache_to=()
if [ "${GITHUB_REF:-}" = refs/heads/main ]; then
  cache_to=(--cache-to "type=gha,scope=image-deps,mode=max,ignore-error=true")
fi

docker buildx build \
  --target deps \
  --cache-from type=gha,scope=image-deps \
  "${cache_to[@]}" \
  .
