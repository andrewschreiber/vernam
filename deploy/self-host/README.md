# Self-hosting Vernam push (MollySocket + push-gateway)

This is the default way to get message notifications on the Vernam iOS app (SPEC-v0
section 6). You run three containers on one server:

- **MollySocket** (the upstream image `ghcr.io/mollyim/mollysocket:1`, unchanged). It holds a
  linked-device login for each account and watches Signal's server for new messages.
- **push-gateway** (this repo). MollySocket posts to it; it sends a content-free wake-up to
  Apple's push service (APNs) for the iOS app, or Google's (FCM) for the Android app.
- **Caddy**. It gets TLS certificates and puts both services on HTTPS.

```
Signal server <-ws- MollySocket --POST--> https://PUSH_DOMAIN/push/<id> --> push-gateway --> APNs | FCM --> phone
```

## Trust: read this first

Whoever runs MollySocket holds a linked-device password for every account on it. With that,
the operator **can delete the account, change the recovery key and take the account over**, and
sees **when messages arrive and how big they are**. Content protected by a Vernam pad stays
safe after a takeover; everything else does not. That is why self-hosting is the default: run
it for yourself or for people who already trust you. MollySocket's own README ("About
security") says the same.

The gateway alone learns only "a push for an opaque id happened at time T". It never sees
Signal account ids.

## Two modes

- **Mode A: your own gateway.** You build your own Vernam app: for iOS, your own bundle id
  and an Apple Developer account with an APNs key; for Android, your own package name and a
  Firebase project with a service-account key. You run all three containers:
  `docker-compose.yml` plus `docker-compose.gateway.yml`. `example.env` selects both with
  `COMPOSE_FILE`, so plain `docker compose` commands work.
- **Mode B: public gateway.** You use the published Vernam app. Only the publisher's APNs
  key and Firebase project can push to it, so you run MollySocket + Caddy yourself
  (`docker-compose.yml` alone) and point MollySocket at the public gateway. The public gateway learns push timing only.
  Mode B does not use `PUSH_DOMAIN`. (Only `docker-compose.gateway.yml` makes that name an
  alias for the local Caddy, so the public gateway's host always resolves to the real one.)

## What you need

- A Linux server with a public IP, Docker and Docker Compose v2.
- Ports 80 and 443 open (Caddy needs 80 for the certificate challenge).
- DNS names pointing at the server: `molly.example.org` (MollySocket) in both modes, and
  `push.example.org` (gateway) in Mode A only.
- Mode A only, for iOS: an APNs auth key (`AuthKey_XXXXXXXXXX.p8`) from developer.apple.com
  (Certificates, Identifiers & Profiles -> Keys -> new key with "Apple Push Notifications
  service"), its 10-character Key ID, your 10-character Team ID, and your app's bundle id.
- Mode A only, for Android: a Firebase project with your app registered under its package
  name, and a service-account key (JSON) that may send FCM messages (Project settings ->
  Service accounts -> Generate new private key).

## Step by step

1. Get the files. Clone this repo on the server (the gateway image builds from it):
   ```sh
   git clone <vernam repo url> vernam && cd vernam/deploy/self-host
   ```
2. Create the settings file:
   ```sh
   cp example.env .env
   ```
   Set `MOLLY_DOMAIN`. Mode A: keep the `COMPOSE_FILE` line and set `PUSH_DOMAIN`.
   Mode B: delete the `COMPOSE_FILE` and `PUSH_DOMAIN` lines.
3. Allow MollySocket to push **only** to the gateway. In `.env`:
   ```sh
   MOLLY_ALLOWED_ENDPOINTS=["https://push.example.org"]      # Mode A: your PUSH_DOMAIN
   # MOLLY_ALLOWED_ENDPOINTS=["https://push.vernam.chat"] # Mode B: the public gateway
   ```
   It is a JSON array with no spaces. MollySocket compares scheme, host and port; the path does
   not matter. Do not leave it at `["*"]`: inside this compose network the gateway name resolves
   to a private address, and MollySocket refuses private addresses unless they are listed.
4. Limit MollySocket to your own accounts (recommended). Put the Signal account ids (ACIs) in
   `MOLLY_ALLOWED_UUIDS`, for example `["0d2ff653-3d88-43de-bcdb-f6657d3484e4"]`. Leave `["*"]`
   only if anyone who knows the URL may use your server.
5. Make a VAPID key, so MollySocket signs its pushes:
   ```sh
   docker compose run --rm mollysocket vapid gen
   ```
   Put the output in `MOLLY_VAPID_PRIVKEY`. Then print the matching public key:
   ```sh
   docker compose run --rm mollysocket vapid test https://push.example.org/
   ```
   The output is `vapid t=...,k=<PUBLIC KEY>`. Mode A: put the `k=` value in
   `MOLLY_VAPID_PUBKEY`. The gateway then accepts pushes only from your MollySocket.
6. Mode A: install the APNs key and fill in its settings.
   ```sh
   cp ~/AuthKey_XXXXXXXXXX.p8 secrets/apns.p8   # secrets/ comes with the repo
   sudo chown 10001 secrets/apns.p8 && sudo chmod 0400 secrets/apns.p8   # the gateway's uid
   ```
   In `.env`: `APNS_KEY_ID`, `APNS_TEAM_ID`, and `APNS_TOPIC` (your app's bundle id).
   The gateway refuses to start without `APNS_TOPIC` (an APNs key can push to every app of
   your team). `secrets/*` and `.env` are gitignored; never commit them.

   For Android (FCM), the same with the Firebase key:
   ```sh
   cp ~/vernam-firebase-adminsdk.json secrets/fcm-service-account.json
   sudo chown 10001 secrets/fcm-service-account.json && sudo chmod 0400 secrets/fcm-service-account.json
   ```
   In `.env`: `FCM_SERVICE_ACCOUNT_FILE=/run/secrets/fcm-service-account.json` and
   `FCM_APP_ID` (your Android package name, required for the same reason as `APNS_TOPIC`).
7. Start it.
   ```sh
   docker compose up -d --build     # COMPOSE_FILE in .env picks the services for your mode
   ```
   For a first test without touching Apple, set `PUSH_GATEWAY_DRY_RUN=true` in `.env`: the
   gateway then accepts pushes and only logs them.
8. Check it.
   ```sh
   curl https://push.example.org/health      # Mode A: {"mode":"apns+fcm","providers":["apns","fcm"],"status":"ok"}
   curl https://push.example.org/source      # the repository and commit (AGPL-3.0 section 13)
   curl https://molly.example.org/discover   # {"mollysocket":{"version":"..."}}
   docker compose logs --tail 50
   ```
9. In the Vernam app: Settings -> Notifications -> Push server. Enter your MollySocket URL
   (`https://molly.example.org`) and, in Mode A, your gateway URL (`https://push.example.org`).
   The app registers its APNs token with the gateway, gets an endpoint, and registers it with
   MollySocket together with a MollySocket linked device. MollySocket answers `ok` and sends
   one test ping, which shows nothing on the phone.
   Only a Signal **primary** device can link a new device or remove one. If the iPhone is
   the primary, the app links the MollySocket device itself. If the iPhone is linked to
   another primary (for example Molly on Android), link the MollySocket device from that
   primary.

## Operating notes

- **Updates:** `git pull && docker compose pull && docker compose up -d --build`.
- **A lost gateway row does not recover by itself.** MollySocket reads 403, 404 and 410 from
  the gateway as "registration removed": it marks the account `forbidden` and closes its
  Signal connection. If the app then registers again with the same linked device, MollySocket
  answers HTTP 200 with status `forbidden` and changes nothing. Only new linked-device
  credentials clear it. So the app must treat `forbidden` as "link a new MollySocket device,
  get a new gateway endpoint, register again" (from the primary, see step 9). The test ping
  cannot detect a dead endpoint: MollySocket only logs a failed ping. Causes of a lost row:
  APNs reports the token dead (410), the retention sweep, or a lost `gateway-data` volume.
- **Backups:** the volumes `mollysocket-data` (linked-device passwords: treat as a secret) and
  `gateway-data` (APNs and FCM tokens). Losing `gateway-data` breaks push for every account until
  each one is linked again (see the point above), so back it up in Mode A.
- **Logs:** no request is logged. Caddy writes no access log, and `caddy/Caddyfile` drops its
  per-request error log, which would hold the client IP and the `/push/<id>` URI. The
  gateway logs no IPs, tokens, ids or bodies. MollySocket runs at `RUST_LOG=warn`; at `info`
  or `debug` it logs more (account ids). Docker keeps container logs on disk (json-file).
- **Removing a user:** they turn push off in the app. That deletes the gateway row, and
  MollySocket drops the account at the next message (404). The linked device and its
  password stay in MollySocket's database until the device is removed from the user's
  primary (the app does this when the iPhone is the primary). After that, MollySocket gets
  403 from Signal and drops the account.
- **Retention:** `PUSH_GATEWAY_RETENTION_DAYS=180` deletes gateway rows with no push in 180
  days. Such an account then needs a new linked device (see the first point), so keep it
  at 0 unless you need the limit.
- **Metrics:** MollySocket's `/metrics` is blocked at Caddy.
- **VAPID mismatch:** if `MOLLY_VAPID_PUBKEY` does not match `MOLLY_VAPID_PRIVKEY`, every
  push gets 401, which MollySocket ignores. The gateway logs "push refused: VAPID" at most
  once a minute; check `docker compose logs push-gateway` when notifications stop.
- **Wrong environment:** an Xcode debug build uses APNs `sandbox`; TestFlight and App Store
  builds use `production`. A mismatch shows up as 410 `BadDeviceToken` and the row is deleted.
