# Hosted Vernam push gateway on Cloudflare (Workers + Containers)

The hosted push gateway of `deploy/hosted/`, run on Cloudflare instead of a VPS. **Deployed
2026-12-10, dry-run.** The gateway takes registrations and wakes but contacts neither Apple nor
Google until the keys exist ("Adding APNs and FCM"). The apps' hosted flags are still off.

| Host | What | Container |
|---|---|---|
| `https://push.vernam.chat` | `services/push-gateway` at the deployed commit (`GET /source`) | `vernam-push-gateway`, `lite` |

## No hosted MollySocket (2026-12-11)

A hosted MollySocket ran at `molly.vernam.chat` from 2026-12-10 to 2026-12-11. Andrew removed it
on 2026-12-11. Vernam does not offer a hosted MollySocket. The reasons:

- It would hold every user's Signal linked-device credentials. A linked device can delete the
  account, change the recovery key and remove the registration lock.
- Cloudflare ends TLS at its edge, so Cloudflare would see those credentials too.

The push gateway stays. A user may still run a MollySocket on their own server and point the app
at it. That MollySocket can send its wakes to `push.vernam.chat`, or to any UnifiedPush
distributor. The removal took out the `vernam-mollysocket` container application, the
`molly.vernam.chat` custom domain, the `MollySocket` Durable Object class (migration `v2`), the
`MollySocket/` objects in R2 and the `MOLLY_VAPID_PRIVKEY` Worker secret.

## Why Cloudflare Containers

Research 15 (section 3.2) turned Cloudflare down for the hosted stack because the disk is
ephemeral, and a restart loses the database. This deploy closes that gap with
`containers/persist.sh` ("Persistence"). Research 15 was about a hosted MollySocket, which
Vernam no longer offers. The gateway alone needs no Signal socket.

Checked against Cloudflare's documentation on 2026-12-10:

- "All disk is ephemeral by default." "Cloudflare does not guarantee that any container instance
  will run for a set period." "A host server restart happens on an irregular cadence." There is
  still no persistent volume. The docs offer FUSE to R2 and immutable snapshots
  (`durable_object` policy only). Neither suits a SQLite database that changes.
- An app with no inactivity timeout keeps running. Cloudflare does not stop a container after a
  fixed time.
- Outbound traffic: with `enableInternet` the container reaches any host directly, raw TCP
  included. HTTP to a chosen host name can be routed to Worker code instead. `persist.sh` uses
  that route.
- Containers need the Workers Paid plan ($5 a month).

## Architecture

```
phone --https--> Cloudflare edge --> Worker "vernam-push" (src/index.ts)
                                       '-- push.vernam.chat --> DO PushGateway --> container :8080
self-hosted MollySocket --https POST /push/<id>--> push.vernam.chat
gateway container --http://state.internal/db--> Worker outbound handler --> R2 "vernam-push-state"
cron * * * * * --> keepWarm() on the DO (start if down; restart on a config change)
```

- One Worker, one Container class (`@cloudflare/containers` 0.3.7), a singleton
  (`getByName("main")`, `max_instances: 1`).
- The Worker drops the client-address headers (`cf-connecting-ip`, `x-forwarded-for`, and
  others) before it forwards a request, so the gateway sees no IP. It refuses bodies over
  64 KiB. The gateway's own limit is 4 KiB.
- Workers Logs keep container stdout for 7 days. Invocation logs are off: they would record
  request URLs, and the `/push/<id>` URL is a credential.
- The gateway allows the topics `chat.vernam.signal` and `im.vernam.signal`, and the app ids
  `chat.vernam.android` and `im.vernam.android`. Both prefixes stay while the rename lands.
  Remove `im.vernam.*` after it does. It runs with `retention_days = 180` and no VAPID check,
  so self-hosted MollySockets (Mode B) can push too.

### Always on

A gateway sleep would start from an empty disk. Three mechanisms keep the container up:

1. `onActivityExpired()` is overridden to renew, not stop. `sleepAfter` is only a timer.
2. A cron trigger runs every minute. `keepWarm()` starts a stopped container. After a host
   restart or a crash, the service is back within about a minute. A request also starts it.
3. `keepWarm()` compares a hash of the container's variables and secrets with the hash it
   started with. A Worker deploy or `wrangler secret put` does not restart a running container.
   On a mismatch, `keepWarm()` stops the container (SIGTERM, so `persist.sh` saves first). The
   next run starts it with the new values. Allow up to 2 minutes for a variable change to apply.

### Persistence

`containers/persist.sh` wraps the gateway:

- **At start:** `GET http://state.internal/db` returns the last snapshot. `age` decrypts it,
  and the script writes it to the database path. "No snapshot" starts empty. Any other failure
  exits after 5 tries and does **not** start empty. Otherwise the first save would overwrite a
  good snapshot with an empty database. The cron then tries again.
- **Every 60 s and on SIGTERM:** `sqlite3 .backup`, then `age -r <recipient>`, then
  `PUT http://state.internal/db`. The script skips the PUT when the snapshot did not change.
- `state.internal` is not on the internet. The Worker's outbound handler answers it and
  stores `PushGateway/db.age` in the R2 bucket `vernam-push-state`. The key is the container
  class.
- **Rollout overlap:** each start takes a random instance id, and its GET makes it the owner. A
  PUT from any other instance answers 409, and that instance stops saving. So an old container
  that runs on during a rollout cannot overwrite the new one's state.
- The age identity is the Worker secret `STATE_AGE_IDENTITY`. Its only other copy is
  the operator's offline secret store. R2 holds only ciphertext.

**What can still be lost:** registrations made in the last 60 s before a hard kill. A SIGTERM
saves first; an out-of-memory kill or a host failure does not. A lost gateway row makes a
self-hosted MollySocket mark that account `forbidden` at the next wake. It heals at the app's
next `Sync` (at most 24 h, `CHECK_INTERVAL_SECS` in `crates/vernam-push`). The machine then
re-registers. Losing R2 and the key together loses every row. Each user then heals the same way.

**Trust:** Cloudflare runs the gateway process. It can read the process memory, the key in the
environment and R2. TLS ends at Cloudflare's edge. The gateway holds push tokens and endpoint
ids, never Signal credentials.

## Cost

Rates from https://developers.cloudflare.com/containers/pricing/ (2026-12-10). The base is the
Workers Paid plan, $5 a month. A month is 2,592,000 s.

| Item | Use (one `lite` container, 24/7) | Included | Cost per month |
|---|---|---|---|
| Memory, 0.25 GiB | 648,000 GiB-s | 90,000 GiB-s | $1.40 |
| Disk, 2 GB (billed on the type, not the use) | 5,184,000 GB-s | 720,000 GB-s | $0.31 |
| CPU (active only), mostly idle | about 1,000 to 5,000 vCPU-s | 22,500 vCPU-s | $0 |
| Durable Object (one, in memory with its container) | up to 331,776 GB-s | 400,000 GB-s | $0 [U] |
| Worker requests, cron (86,400 runs) and DO calls | under 1 M | 10 M | $0 |
| R2: under 1 MB stored, at most 86,400 PUTs | | 10 GB, 1 M class A | $0 |
| Egress (keepalives, wakes) | well under 1 TB | 1 TB | $0 |
| **Total above the $5 plan** | | | **about $2** |

[U]: I did not verify whether a container's Durable Object is billed for duration while the
container runs. The row is the upper bound. The one-container figures are recomputed from the
two-container figures of 2026-12-10, not from a bill.

**Scale:** for more load, change `instance_type` to `basic` (1/4 vCPU, 1 GiB) or larger, then
deploy. A size change is a rollout, and `persist.sh` carries the state.

## Limits and risks

- **The `default` scheduling policy is deprecated.** Wrangler warns "DEPRECATED: Legacy container
  scheduling". Cloudflare gives no end date. `@cloudflare/containers` does not support the new
  `durable_object` policy. A migration means a new application and a rewrite on
  `ctx.container`:
  https://developers.cloudflare.com/containers/guides/migrate-to-durable-object-scheduling-policy/
- **Registration is open,** as in `deploy/hosted/README.md` item 4. A flood of random tokens can
  use up the global registration bucket.
- `GET /source` names the commit and `https://github.com/andrewschreiber/vernam`, the public AGPL
  source (AGPL section 13).

## Deploy and operate

Credentials (never print the token):

```sh
export CLOUDFLARE_API_TOKEN="<api token>" \
  CLOUDFLARE_ACCOUNT_ID=<account id> WRANGLER_SEND_METRICS=false
cd deploy/cloudflare && npm ci
```

- **Deploy:** `./deploy.sh`. It builds `services/push-gateway/Dockerfile` for linux/amd64 with
  `VERNAM_GIT_COMMIT=$(git rev-parse HEAD)`. It refuses a dirty gateway tree. It writes
  `wrangler.generated.jsonc` (ignored by git) with that image tag, then runs `wrangler deploy`.
  Extra arguments go to wrangler. `--containers-rollout none` changes only the Worker.
- **First deploy only:** `npx wrangler r2 bucket create vernam-push-state`, then
  `npx wrangler secret put STATE_AGE_IDENTITY < <age identity file>`,
  then `./deploy.sh`.
- **Health:** `curl https://push.vernam.chat/health`.
- **Logs:** Workers Logs in the dashboard (Workers, `vernam-push`, Observability), or the
  telemetry query API (`/accounts/<id>/workers/observability/telemetry/query`). Container lines
  carry the application id as the service name.
- **Containers:** `npx wrangler containers list`. The gateway's application id is
  `<application id from npx wrangler containers list>`.

### Live tests

`livetest/` is a small Rust program that builds every gateway request with
`crates/vernam-push`, the code both apps call through `vernam-ffi`:

```sh
cd livetest && cargo run --release   # optional: --gateway <url>
```

It checks `/health` (dry-run) and `/source`, registers a random APNs token and a random FCM token,
and checks that a foreign topic is refused. It sends MollySocket's three bodies (`urgent`, `test`,
`4409`) with MollySocket's headers to each endpoint, as a self-hosted MollySocket would, plus one
wake to an unknown id. Then it deletes both registrations. A deleted endpoint answers 404, and a
second delete counts as done.

Results on 2026-12-10, from a build Mac to Cloudflare, with the hosted MollySocket then
in place: **22 passed, 0 failed.** On 2026-12-11, after the MollySocket removal (gateway
checks only, commit `fb4cf4e`): **18 passed, 0 failed**, the `GET /health` median 96 ms of 10.
The 2026-12-10 latencies follow.

| Request | Latency |
|---|---|
| `GET /health` (warm) | median 48 ms of 10 |
| `GET /source` | 37 ms |
| `POST /v1/register` | 101 ms first, then 37 ms |
| `POST /push/<id>` (each of 7) | 33 to 47 ms |
| `DELETE /v1/register/<id>` | 48 to 70 ms |
| Cold start (container stopped, request waits) | about 1.2 s |

The gateway log shows the would-be sends, one per provider for the `urgent` body and none for
`test` or `4409`:
`dry-run: push accepted, provider not contacted provider="apns"` and the same with
`provider="fcm"`.

## Adding APNs and FCM

1. **APNs** (needs the Apple team, STATUS items 15 and 16): make an APNs auth key (`.p8`), then:
   ```sh
   npx wrangler secret put APNS_P8 < AuthKey_XXXXXXXXXX.p8
   ```
   In `wrangler.jsonc` `vars`, add `"PUSH_GATEWAY_APNS_KEY_ID"` and `"PUSH_GATEWAY_APNS_TEAM_ID"`.
   Check that `PUSH_GATEWAY_ALLOWED_TOPICS` has the app's bundle id.
2. **FCM** (needs a Firebase project with the Android app registered): make a service-account
   key with the Firebase Cloud Messaging sender role only, then:
   ```sh
   npx wrangler secret put FCM_SERVICE_ACCOUNT_JSON < service-account.json
   ```
   Check that `PUSH_GATEWAY_ALLOWED_APP_IDS` has the package name.
3. Set `"PUSH_GATEWAY_DRY_RUN": "false"`, then run `./deploy.sh --containers-rollout none`.
   Within about 2 minutes `keepWarm()` restarts the gateway with the keys.
   `GET /health` then answers `"mode":"apns"`, `"fcm"` or `"apns+fcm"`. If only one key exists,
   leave the other unset. The gateway refuses to start with dry-run off and no key.
4. `gateway-entry.sh` writes each secret to a private tmp file and points
   `PUSH_GATEWAY_APNS_KEY_FILE` or `PUSH_GATEWAY_FCM_SERVICE_ACCOUNT_FILE` at it. Rotate by
   putting the new secret. The restart follows on its own.

## Turning hosted push on in the apps (not done)

When the keys work and a device test passed:

- iOS `SignalServiceKit/Vernam/Push/VernamPushConfig.swift`: `hostedServersLive` to `true`. The
  gateway URL there already names this host.
- Android `vernam/src/main/java/chat/vernam/push/VernamPush.kt`: `HOSTED_SERVERS_LIVE` to
  `true`.

## Roll back

- **Take it offline, keep the state:**
  `npx wrangler delete vernam-push` removes the Worker, the custom domain and the cron. Then
  remove the container application with `npx wrangler containers list`, then
  `npx wrangler containers delete <id>`. The R2 snapshot stays.
- **Go back to an earlier version:** `npx wrangler deployments list`, then
  `npx wrangler rollback <version-id>`. This rolls back the Worker code and variables.
  Container images change only with a `./deploy.sh` from the older commit. Do not roll back to
  a version before migration `v2` (2026-12-11): those versions still route `molly.vernam.chat`.
- **Delete the hosted data too:** after the above, run
  `npx wrangler r2 object delete vernam-push-state/PushGateway/db.age --remote` and the same
  for `PushGateway/owner`, then `npx wrangler r2 bucket delete vernam-push-state`.
- The site's own Worker (in the site repository) and the apex `vernam.chat` are not touched by any of this.

## Open

- Migrate to the `durable_object` scheduling policy before Cloudflare ends the default one.
- Done 2026-12-17: the `push-gateway` crate inherits `repository.workspace`, so its built-in
  `GET /source` default is https://github.com/andrewschreiber/vernam. The deployed container
  predates this; `PUSH_GATEWAY_SOURCE_URL` still sets it explicitly.
