# Hosted Vernam push gateway (our instance)

We run one thing: the public push-gateway at `https://push.vernam.chat`, which self-hosters'
MollySockets post to in Mode B (`deploy/self-host/README.md`). The live instance runs on
Cloudflare (`deploy/cloudflare/README.md`), deployed 2026-12-10, dry-run.

**Vernam does not run a hosted MollySocket (Andrew, 2026-12-11).** It would hold every user's
Signal linked-device credentials, which can delete the account, change the recovery key and
remove the registration lock; and Cloudflare, which ends TLS for Vernam's hosts, would see them
too. Each user runs MollySocket themselves (or someone they trust does). `CONSENT.md` here is the
retired consent text of the old hosted mode; no app shows it. One ran at `molly.vernam.chat` from
2026-12-10 to 2026-12-11 and was deleted.

## Stack

The live deploy is `deploy/cloudflare/` (one Worker, one push-gateway container). A VPS
alternative would run the push-gateway from `deploy/self-host/docker-compose.gateway.yml`. A
gateway-only compose file does not exist yet: `deploy/self-host/docker-compose.yml` always starts
MollySocket and mounts `caddy/molly.caddy`. I did not write or test a gateway-only variant. The
gateway needs, as in `deploy/self-host/example.env`:

```
PUSH_DOMAIN=push.vernam.chat
APNS_KEY_ID=... APNS_TEAM_ID=...    # the Vernam publisher's Apple team
APNS_TOPIC=<the published app's bundle id>   # required: the gateway will not start without it
FCM_SERVICE_ACCOUNT_FILE=/run/secrets/fcm-service-account.json   # Vernam's Firebase project
FCM_APP_ID=<the published Android package name>                 # required with FCM
PUSH_GATEWAY_RETENTION_DAYS=180     # an account idle this long must link a new device
```

No VAPID check: the public gateway takes pushes from every self-hosted MollySocket (Mode B),
each with its own key.

## Before opening it to users

1. Publish this README with the source. Build the image with
   `--build-arg VERNAM_GIT_COMMIT=$(git rev-parse HEAD)` so `GET /source` names the running
   commit (AGPL-3.0 section 13), and link `https://push.vernam.chat/source` from the apps'
   About screen.
2. Abuse limits: the gateway limits pushes and registrations per device token (APNs or FCM),
   plus a global registration backstop.
3. **Registration is unauthenticated.** Anyone can register any well-formed device token for
   the published topic. The per-device-token limits bound the alerts one device can get
   (60 a minute, like a busy chat), but a flood of registrations with random tokens can still
   use up the global registration budget and lock out new installs. The fix is App Attest /
   DeviceCheck on `POST /v1/register`, which needs the iOS app and a spec change. Not done.
4. **The app must handle MollySocket's `forbidden` status** by linking a new MollySocket
   device and registering a new gateway endpoint (`deploy/self-host/README.md`, "Operating
   notes"). Without it, a lost gateway row ends push for that account for good.

## Secrets

- **APNs `.p8` key**: can push to every install of the published app. Keep it in a secrets
  store; on the host it is a file readable only by uid 10001 (`secrets/apns.p8`, 0400). Rotate
  by making a new key in the Apple portal, deploying it, then revoking the old one.
- **FCM service-account key** (`secrets/fcm-service-account.json`, 0400, uid 10001): can send
  to every Android install of the published app. Give the service account only the Firebase
  Cloud Messaging sender role. Rotate by adding a new key in Google Cloud, deploying it, then
  deleting the old one.

## Data we hold and how long

| Data | Where | Kept until |
|---|---|---|
| Push timing (when a self-hosted MollySocket wakes a device) | gateway memory (rate limits) and `last push time` | not logged |
| `sha256(endpoint id)`, APNs device token, bundle id, environment, created, last push time | gateway DB | APNs reports the token dead, the app deletes it, or 180 days with no push |
| Client IPs | Caddy memory only | Caddy has no access log, and `caddy/Caddyfile` drops its per-request error log (which would hold the IP and the `/push/<id>` URI); the gateway sees only Caddy's address and logs none |
| Push bodies | nowhere | the gateway does not store or log them |

Backups: the Cloudflare deploy keeps an age-encrypted snapshot in R2. A lost gateway DB makes
each user's MollySocket answer `forbidden` at the next wake; the app then registers again.

## Ops notes

- **Health:** `GET https://push.vernam.chat/health` from an external monitor.
- **Logs:** gateway at `RUST_LOG=info` writes only events ("registered", "token dead",
  "apns push failed: apns 500 ...").
- **APNs errors:** a burst of 502 from the gateway is Apple-side or a bad key. `403
  InvalidProviderToken` after one retry means the key id, team id or `.p8` is wrong.
- **Restarts** lose only the in-memory rate-limit buckets.
- **Updates:** track MollySocket releases (one maintainer; small changes). Re-read its
  `post_allowed.rs` and `assert_push_response` when it updates: the gateway depends on the
  403/404/410 behaviour and on the `{"test":true}` / `{"code":4409}` bodies.
- **Incident (server compromise):** revoke the APNs key and the FCM key, and rotate them. The
  gateway holds no Signal credentials.
- **Lawful requests:** we can hand over only what the table above lists.
