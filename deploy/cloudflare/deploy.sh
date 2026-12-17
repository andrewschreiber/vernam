#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# Build and deploy Vernam hosted push to Cloudflare (README.md).
#   ./deploy.sh            build the gateway base for HEAD, then wrangler deploy
#   ./deploy.sh --dry-run  build and bundle, upload nothing
# Needs CLOUDFLARE_API_TOKEN and CLOUDFLARE_ACCOUNT_ID in the environment, and Docker.
set -eu
cd "$(dirname "$0")"
ROOT=$(git rev-parse --show-toplevel)

# GET /source must name a commit that holds the code that runs: refuse a dirty gateway tree.
dirty=$(git -C "$ROOT" status --porcelain -- services/push-gateway Cargo.toml Cargo.lock)
if [ -n "$dirty" ]; then
  echo "deploy: uncommitted changes under services/push-gateway or Cargo.*; commit them first:" >&2
  echo "$dirty" >&2
  exit 1
fi
SHA=$(git -C "$ROOT" rev-parse HEAD)
BASE="vernam-push-gateway-base:$(echo "$SHA" | cut -c1-12)"

if ! docker image inspect "$BASE" >/dev/null 2>&1; then
  echo "deploy: building $BASE (linux/amd64)"
  docker build --platform linux/amd64 -f "$ROOT/services/push-gateway/Dockerfile" \
    --build-arg VERNAM_GIT_COMMIT="$SHA" -t "$BASE" "$ROOT"
fi

sed "s|@GATEWAY_BASE@|$BASE|" wrangler.jsonc > wrangler.generated.jsonc
export WRANGLER_SEND_METRICS=false
exec npx wrangler deploy --config wrangler.generated.jsonc "$@"
