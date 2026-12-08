#!/usr/bin/env bash
# Builds one release image into the local Docker engine. The release workflow
# scans it there and pushes it only if the scan passes.
#
# This file is an input of every release image (see plan.py): a change to the
# build command rebuilds them all at the next release.
#
# Environment: IMAGE, TAG, DOCKERFILE, CONTEXT, CACHE_SCOPE, SOURCE and
# BUILD_ARGS (one NAME=value per line).
set -euo pipefail

: "${IMAGE:?}" "${TAG:?}" "${DOCKERFILE:?}" "${CONTEXT:?}" "${CACHE_SCOPE:?}" "${SOURCE:?}"

build_args=()
while IFS= read -r arg; do
  if [ -n "$arg" ]; then
    build_args+=(--build-arg "$arg")
  fi
done <<< "${BUILD_ARGS:-}"

# REVISION and SOURCE fill the OCI labels; only the last stage reads them, so
# the cached dependency layer is the same for every image and every commit.
docker buildx build \
  --file "$DOCKERFILE" \
  "${build_args[@]}" \
  --build-arg "REVISION=$TAG" \
  --build-arg "SOURCE=$SOURCE" \
  --cache-from "type=gha,scope=$CACHE_SCOPE" \
  --provenance=false \
  --load \
  --tag "$IMAGE:$TAG" \
  "$CONTEXT"
