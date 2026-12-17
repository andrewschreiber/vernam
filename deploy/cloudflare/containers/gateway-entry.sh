#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# The push-gateway reads its provider keys from files. A Cloudflare Container gets secrets only
# as environment variables, so write them to a private tmp folder first, then hand over to
# persist.sh. Unset variable = that provider stays off.
#   APNS_P8                  the .p8 key (PEM text)    -> PUSH_GATEWAY_APNS_KEY_FILE
#   FCM_SERVICE_ACCOUNT_JSON the service-account JSON  -> PUSH_GATEWAY_FCM_SERVICE_ACCOUNT_FILE
set -eu
umask 077
KEYS=$(mktemp -d)
if [ -n "${APNS_P8:-}" ]; then
  printf '%s\n' "$APNS_P8" > "$KEYS/apns.p8"
  export PUSH_GATEWAY_APNS_KEY_FILE="$KEYS/apns.p8"
fi
if [ -n "${FCM_SERVICE_ACCOUNT_JSON:-}" ]; then
  printf '%s\n' "$FCM_SERVICE_ACCOUNT_JSON" > "$KEYS/fcm.json"
  export PUSH_GATEWAY_FCM_SERVICE_ACCOUNT_FILE="$KEYS/fcm.json"
fi
unset APNS_P8 FCM_SERVICE_ACCOUNT_JSON
exec /usr/local/bin/persist.sh "$PUSH_GATEWAY_DB" -- /usr/local/bin/push-gateway
