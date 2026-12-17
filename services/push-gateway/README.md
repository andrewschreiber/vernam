# push-gateway

A web-push-style endpoint that lets an unchanged upstream
[MollySocket](https://github.com/mollyim/mollysocket) wake the Vernam app: the iOS app through
APNs, the Android app through FCM with Vernam's own Firebase project (never Signal's sender).
Contract: `docs/SPEC-v0.md` section 6. Deployment: `deploy/self-host/` and `deploy/hosted/`.
Named `apns-gateway` until 2026-12-09, when it was renamed to `push-gateway` (crate, binary,
image, compose service, `PUSH_GATEWAY_*` variables) to carry a second provider, FCM
(`docs/research/15-push-architecture-2026-12-09.md`). Nothing was deployed under the old name.

```
Signal server <-ws- MollySocket --POST {"urgent":true}--> /push/<id> --> push-gateway
    --HTTP/2 + ES256 JWT--> APNs --> Vernam iOS Notification Service Extension
    --OAuth2 bearer, HTTP v1--> FCM --> Vernam Android (high-priority data message)
```

The gateway stores `sha256(id) -> (provider, token, topic or app id, environment, created,
last_push)` and nothing about the Signal account. It never logs IPs, request bodies, device
tokens or ids.

## API

| Route | Body | Answers |
|---|---|---|
| `POST /v1/register` | APNs: `{"apns_token":"<hex>","topic":"<bundle id>","environment":"production"\|"sandbox"}`; FCM: `{"fcm_token":"<token>","app_id":"<package name>"}` | 201 `{"endpoint":"https://<host>/push/<id>","delete_token":"<b64url>"}`; 400 invalid, or a provider this gateway does not run; 429 (per device token, then global) |
| `POST /push/{id}` | anything ≤ 4 KiB (MollySocket sends JSON) | 201 accepted; 404 unknown id; 410 token dead (row deleted); 401 bad VAPID; 413 too big; 429 rate limited (per device token); 502 provider error |
| `DELETE /v1/register/{id}` | `Authorization: Bearer <delete_token>` or `{"delete_token":"..."}` | 204; 401 wrong token; 404 unknown |
| `GET /health` | | 200 `{"status":"ok","mode":"apns"\|"fcm"\|"apns+fcm"\|"dry-run","providers":[...]}`; 503 |
| `GET /source` | | 200 `{"name":"push-gateway","version","license":"AGPL-3.0-only","repository","commit"}` (AGPL-3.0 section 13) |

`id` and `delete_token` are 32 random bytes, base64url without padding (43 chars).

### What MollySocket sends, and what the gateway does

Read from MollySocket's source (`src/utils/post_allowed.rs`, `src/ws/signalwebsocket.rs`,
`src/utils.rs`, `src/vapid.rs`, default branch on 2026-12-06):

- Every request: `POST <endpoint>`, `content-type: application/json`, `TTL: 2592000`,
  `Content-Encoding: aes128gcm` (faked; the body is plain JSON), `Urgency: high`, a `Topic`
  header, and `Authorization: vapid t=<ES256 JWT>,k=<pubkey>` if MollySocket has a VAPID key.
  No redirects are followed.
- `{"urgent":true}` (Topic `mollysocket`): a message is waiting. The gateway sends the APNs alert.
- `{"test":true}` (Topic `test`): the ping when an app registers or changes its endpoint. A
  non-2xx answer is only logged by MollySocket. The gateway answers 201 and sends nothing, so
  registering does not put an alert on the phone.
- `{"code":4409}` (Topic `4409`): the "connected elsewhere" delivery check. 201, nothing sent.
- MollySocket treats **403, 404 and 410** as "registration removed" and stops the connection.
  It ignores every other status. So the gateway never answers 403: a bad VAPID header is 401,
  and transient APNs trouble is 429 or 502.
- MollySocket only posts to endpoints allowed by `allowed_endpoints` (scheme + host + port must
  match; the path is ignored). With the default `["*"]` it refuses hosts that resolve to private
  IPs, so a same-host or compose deployment must list the gateway origin explicitly.

### APNs request

`POST https://api.push.apple.com/3/device/<token>` (sandbox: `api.sandbox.push.apple.com`) over
HTTP/2 with:

```
authorization: bearer <ES256 JWT {alg, kid=key id} . {iss=team id, iat}>
apns-topic: <registered topic>
apns-push-type: alert
apns-priority: 10
apns-expiration: <now + apns_expiration_secs (3600)>
apns-collapse-id: incoming-message
{"aps":{"alert":{"loc-key":"NEW_MESSAGE"},"mutable-content":1}}
```

The JWT is signed with the `.p8` key and reused for 40 minutes, timed by the monotonic clock
(Apple accepts 60 and rejects refreshes more often than every 20). On `403
ExpiredProviderToken` or `InvalidProviderToken` the gateway retries once with a new token, but
only if that token is at least 20 minutes old (or a newer one already exists). A younger
token was rejected for a reason a new signature does not fix (clock skew, wrong key), and a
burst of concurrent rejections signs at most one new token. On 500, 503, a timeout or a
connect error the gateway waits 250 ms and retries once: MollySocket never resends a push.
Response mapping:

| APNs | Gateway |
|---|---|
| 200 | 201, `last_push` updated |
| 410 (`Unregistered`, `ExpiredToken`), 400 `BadDeviceToken`, 400 `DeviceTokenNotForTopic` | row deleted, 410 |
| 429 | 429 |
| 403 provider token (after the rule above), 500/503/timeout/connect after one retry, anything else | 502 |

### FCM request

The service-account key signs an RS256 JWT (`iss` = its `client_email`, `scope` =
`https://www.googleapis.com/auth/firebase.messaging`, `aud` = its `token_uri`, `exp` = `iat` +
1 h, header `kid` = `private_key_id`), exchanged at the token endpoint for an access token
(`grant_type=urn:ietf:params:oauth:grant-type:jwt-bearer`). The access token is cached until
5 minutes before `expires_in`; one request at a time refreshes it. Then:

```
POST https://fcm.googleapis.com/v1/projects/<project>/messages:send
authorization: Bearer <access token>
{"message":{"token":"<fcm token>","android":{"priority":"HIGH","ttl":"3600s",
  "collapse_key":"incoming-message","restricted_package_name":"<app id>"},"data":{"w":"1"}}}
```

No notification block, sender, account id or count. `restricted_package_name` pins the token to
the registered package. The app must post a notification for (nearly) every wake: FCM lowers the
priority of an app whose high-priority messages show nothing.

| FCM | Gateway |
|---|---|
| 200 | 201, `last_push` updated |
| `UNREGISTERED` (404); `INVALID_ARGUMENT` (400) with a `BadRequest` field violation on `message.token` (or a message naming the registration token) | row deleted, 410 |
| 429 or `QUOTA_EXCEEDED` | 429 |
| 401 without `THIRD_PARTY_AUTH_ERROR` | one retry with a new access token if the rejected one is at least 60 s old; else 502 |
| 500, 503, `INTERNAL`, `UNAVAILABLE`, timeout, connect error | one retry 250 ms later, then 502 |
| `SENDER_ID_MISMATCH`, a bare 404, any other `INVALID_ARGUMENT`, anything else | 502, row kept |

Only a verdict about the token deletes a row. A wrong project id or sender would hit every row
alike, and deleting them all would end push for every Android user until each one relinks.

## Configuration

Defaults, then a TOML file (`--config <file>` or `PUSH_GATEWAY_CONFIG`), then environment
variables `PUSH_GATEWAY_<KEY>` (lists as JSON arrays, e.g. `PUSH_GATEWAY_ALLOWED_TOPICS=["a.b"]`).

| Key | Default | Meaning |
|---|---|---|
| `listen` | `0.0.0.0:8080` | plain HTTP; put TLS in front (Caddy) |
| `public_url` | `http://localhost:8080` | origin used in endpoint URLs and as the VAPID audience |
| `db` | `./push-gateway.sqlite` | SQLite path (`:memory:` for tests) |
| `dry_run` | `false` | also `--dry-run`: accept pushes for both providers, contact neither, no key needed |
| `apns_key_file`, `apns_key_id`, `apns_team_id` | | the `.p8` token-auth key. APNs is on when a key id or team id is set (then all three are required). At least one provider is required unless dry-run |
| `apns_production_url`, `apns_sandbox_url` | Apple's hosts | override only for a mock |
| `apns_expiration_secs` | `3600` | how long APNs keeps an undelivered wake-up |
| `allowed_topics` | `[]` | bundle ids a registration may name; required when APNs is on (the gateway refuses to start) |
| `fcm_service_account_file` | | Google service-account key (JSON) with FCM send rights; FCM is on when set |
| `fcm_project_id` | the key file's `project_id` | the Firebase project |
| `fcm_url`, `fcm_token_url` | Google's hosts (the key file's `token_uri`) | override only for a mock |
| `fcm_ttl_secs` | `3600` | `android.ttl` of each wake |
| `allowed_app_ids` | `[]` | Android package names a registration may name; required when FCM is on |
| `source_url` | the workspace `repository` | what `GET /source` names |
| `source_commit` | build-time `VERNAM_GIT_COMMIT` | the commit `GET /source` names; empty = `null` |
| `vapid_keys` | `[]` (off) | MollySocket VAPID public keys allowed to push |
| `push_burst`, `push_per_minute` | `30`, `60` | push bucket per provider + device token + topic, shared by all its endpoints |
| `register_token_burst`, `register_token_per_minute` | `5`, `1` | registration bucket per device token + topic |
| `register_burst`, `register_per_minute` | `600`, `600` | global registration bucket (database-growth backstop) |
| `retention_days` | `0` (off) | delete rows with no push for this many days (hourly sweep) |

Logging: `RUST_LOG` (default `info`).

## Build, test, run

```sh
export PATH=$HOME/.cargo/bin:$PATH
cargo test -p push-gateway
cargo run -p push-gateway -- --dry-run
docker build -f services/push-gateway/Dockerfile \
  --build-arg VERNAM_GIT_COMMIT=$(git rev-parse HEAD) -t vernam/push-gateway .   # from the repo root
```

Tests: two unit tests (VAPID check against MollySocket's own test key pair; JWT cache,
refresh window and the rejection-storm rule) and four end-to-end tests against a mock APNs
server over real HTTP (register -> push -> exact headers, payload and a JWT that verifies
with the `.p8` key; MollySocket's ping and 4409 check send nothing; dead token -> 410 and row
deleted; unknown id -> 404; oversize -> 413; a young rejected provider token is not re-signed;
503 -> one retry; delete needs the token; a blank topic list refuses to start; invalid
registrations spend no tokens; registration and push limits are per device token).

FCM (`tests/fcm.rs`, a mock token endpoint and a mock FCM server over real HTTP; unit tests in
`src/fcm.rs`): register -> push gives the exact HTTP v1 body and `Bearer <access token>`; the
token request is a JWT-bearer grant whose RS256 signature verifies with the key; the access
token is cached and a short-lived one is refreshed; `UNREGISTERED` and a bad-token
`INVALID_ARGUMENT` give 410 and delete the row; `SENDER_ID_MISMATCH` gives 502 and keeps it;
503 is retried once; a young rejected access token is not refetched; FCM registrations need
an allowed `app_id`; an APNs registration on an FCM-only gateway is refused; `/source` and
`/health`; an FCM gateway with no `allowed_app_ids` refuses to start. The store migrates a
database made before FCM (`src/store.rs`). The key in `tests/fixtures/` is a throwaway made
for the tests.

Not tested here: TLS and HTTP/2 negotiation with Apple's real servers (the mock is HTTP/1.1),
Google's real token endpoint and FCM (no Firebase project exists yet), and a real MollySocket
process.

## Spec notes

Choices made where SPEC-v0 section 6 is silent or loose:

1. **Not every body pushes.** SPEC says any body ≤ 4 KiB returns 201. MollySocket also posts
   `{"test":true}` on registration and `{"code":4409}` as a delivery check. Both get 201 (or
   404/410 if the row is gone) but no APNs alert, so the phone does not show "New message" for a
   ping. Any other body, including non-JSON, pushes.
2. **Stored keys are hashes.** The `id` column holds `sha256(id)`, and a `delete_hash` column
   holds `sha256(delete_token)`. A leaked database cannot push to or delete registrations.
   `PRAGMA secure_delete=ON` overwrites deleted rows.
3. **`DeviceTokenNotForTopic` also counts as dead** (besides 410, `BadDeviceToken`,
   `Unregistered`): that token can never work for that topic.
4. **`apns-collapse-id: incoming-message`** and **`apns-expiration` = now + 1 h** (SPEC names
   neither). Collapse keeps a burst to one fallback alert; 1 h avoids a stale wake-up days later.
5. **JWT reuse 40 min** (SPEC: ≤ 50 min). Apple rejects refreshes more often than every 20 min.
6. **`environment` is `production` or `sandbox`** (Apple's two hosts). TestFlight and App Store
   builds use `production`; Xcode debug builds use `sandbox`.
7. **Delete token transport**: `Authorization: Bearer <token>` or a JSON body
   `{"delete_token": ...}`. A wrong token is 401.
8. **Optional VAPID check** (`vapid_keys`). Off by default: the 256-bit id is the credential.
   When on, a bad or missing header is 401 (never 403, which MollySocket reads as "removed").
   The check runs after the lookup, so a gone row is 404 even to a mis-keyed MollySocket, and
   a refusal is logged (once a minute at most): MollySocket ignores 401.
9. **Rate limits answer 429.** Pushes: one bucket per APNs device token + topic (burst 30,
   60/min, MollySocket's own maximum of one push per second), so registering many endpoints
   for one token does not multiply the alerts. Registration: validated first (invalid requests
   spend nothing), then a bucket per device token (burst 5, 1/min), then a global backstop
   (600/min). There are no IPs to key on. Registration is unauthenticated, so a flood of
   random tokens can still drain the global bucket; App Attest / DeviceCheck would fix that and
   needs the iOS app and a spec change (open).
10. **The same 4 KiB cap covers every route**; Caddy caps bodies at 8 KB before that.
11. **Re-registering the same APNs token makes a new id**; the old one stays until APNs says the
    token is dead, the app deletes it, or `retention_days` passes. Collapse-id hides duplicates.
    Old rows are not replaced on purpose: deleting one before MollySocket has the new endpoint
    would answer 404, and MollySocket would drop the account.
12. **`retention_days`** (default off) was added for the hosted instance's retention promise.
    A 404 or 410 is final for MollySocket: it marks the account `forbidden`, and the same
    linked-device credentials registering again get status `forbidden` with no change. The
    app never sees the 404. It must treat `forbidden` as "link a new MollySocket device, get a
    new endpoint" (open item for the iOS app; `deploy/self-host/README.md`).
13. **Blank list entries are ignored** (`[""]`), so compose files can interpolate unset
    variables. A topic list that ends up empty refuses to start outside dry-run: an APNs key is
    scoped to the team, so "any topic" would push to every app of the team.
14. **One retry for transient APNs failures** (500, 503, timeout, connect), 250 ms apart.
    SPEC says nothing; MollySocket never resends, so without it each such failure loses a
    wake-up. A duplicate alert is collapsed by `apns-collapse-id`.
15. **FCM is a second provider in the same gateway** (research 15, option A1): Vernam's own
    Firebase project, never Signal's sender. A registration names one provider; the push
    route, the status rules for MollySocket, the hashing and the rate limits are the same for
    both. Only `UNREGISTERED` and an `INVALID_ARGUMENT` on `message.token` delete a row (see
    "FCM request"). `android.restricted_package_name` = the registered `app_id`.
16. **`GET /source`** answers the repository URL and the build's commit, for AGPL-3.0
    section 13. Caddy passes it through.
