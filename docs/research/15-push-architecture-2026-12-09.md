# Vernam research 15: one push architecture for iOS and Android (2026-12-09)

> **Superseded in part (2026-12-11):** Vernam does not offer a hosted MollySocket (Andrew). It
> would hold every user's Signal linked-device credentials, and Cloudflare, which ends TLS for
> Vernam's hosts, would see them too. Every "hosted MollySocket", `molly.vernam.chat` and consent
> step below is history. The hosted push-gateway (`push.vernam.chat`) stays. See `docs/STATUS.md`
> item 18.

Andrew's direction (2026-12-09): "I don't mind hosting a push notification server on Cloudflare
or however Molly did it, just try to share the same codebase with iOS on push."

Method: local source in this repository, https://github.com/andrewschreiber/vernam-ios (branch
`vernam`), https://github.com/andrewschreiber/vernam-android (branch `vernam`) and the earlier
Molly-based fork (not published, reference only); MollySocket source through `gh api`; vendor pages through WebFetch today; one TLS
probe of `chat.signal.org`. Tags: [V] read in source or fetched today; [F] secondary or search
evidence; [U] unverified, estimate, or my inference. Builds on doc 06 (MollySocket, APNs relay).

## 1. Recommendation

**Run one small push stack on a VPS, the same stack for both platforms:**

```
Signal server <-wss (linked-device creds)- MollySocket (upstream, unchanged)
     --POST <endpoint>--> one of:
        (a) vernam push-gateway /push/<id>  --> APNs   (iOS)
                                            --> FCM    (Android, Vernam's own Firebase sender)
        (b) the user's UnifiedPush distributor (Sunup / ntfy)   (Android, no gateway)
Phone wakes --> opens its own websocket as the real device --> fetch, decrypt, pad, notify.
```

1. **Server: keep upstream MollySocket, and grow the existing `services/apns-gateway` into a
   `push-gateway` with two providers, APNs and FCM.** It is one Rust service and one
   `docker compose` file for both apps. MollySocket already speaks to any HTTP endpoint, so it
   needs no patch (doc 06 section 2).
2. **Host it on one small VPS (Hetzner or Fly.io), not on Cloudflare Workers or Durable
   Objects.** About $5 to $10 a month covers 100 users. About $10 to $30 a month should cover 10k
   users [U: estimate, section 3.3]. Cloudflare can stay as DNS. It must not proxy the MollySocket
   host, because that host receives linked-device passwords (section 6).
3. **Client: one contract, written once in a new Rust crate `vernam-push` and used by both apps
   through `vernam-ffi`.** The crate builds and parses every request and holds the state machine
   (off, self-hosted, hosted, forbidden then relink) and the consent text. The apps keep only the
   network calls, the libsignal device link, and the token source (APNs token, FCM token, or
   UnifiedPush endpoint).
4. **Android delivery order:** Vernam's own FCM sender when Play Services is present (the same
   gateway path as iOS); UnifiedPush when the user picks a distributor; the current websocket
   foreground service as the fallback. The F-Droid build has no Firebase code. It offers
   UnifiedPush and the websocket only.
5. **Default stays "use my own server", and hosted push stays behind the consent screen**, as the
   current code and `deploy/hosted/CONSENT.md` already do. The operator of a MollySocket can take
   over the account (section 6). That is the price of push for any non-Signal client.

Why not the alternatives (detail in section 3):

- **Cloudflare Durable Objects** cost about $4.15 per user per month for an always-on outbound
  socket (about $418 a month at 100 users and $41.5k at 10k). Outbound websockets do not
  hibernate. Signal's TLS certificate comes from Signal's private CA, which a Worker `fetch`
  cannot pin. Each DO would also need a rewrite of MollySocket in TypeScript or WASM.
- **Cloudflare Containers** can run upstream MollySocket for about $5 to $25 a month. But the disk
  is ephemeral and Cloudflare does not promise any run time. A restart loses MollySocket's SQLite
  database, and each lost row means a user must relink. It needs a patch or a FUSE mount first.
- **Only UnifiedPush on Android** shares the MollySocket half with iOS but not the gateway half.
  Most users of a free app have Play Services and no distributor installed.
- **A Vernam rewrite of MollySocket** (one service that holds the sockets and sends APNs/FCM
  itself) saves one hop but forks a security-sensitive component. Upstream fixes then become our
  work. Keep it as a later option (section 3.5).

## 2. What exists today [V]

| Part | State |
|---|---|
| `services/apns-gateway` (Rust, 1,220 lines) | `POST /v1/register` (APNs token, topic, environment) gives `https://<host>/push/<id>` and a delete token. `POST /push/<id>` sends a content-free APNs alert with `mutable-content`. It stores `sha256(id)` only. VAPID check is optional. Rate limits are per device token. Tested against a mock APNs over HTTP/1.1 only. The Docker image builds for arm64. Nothing is deployed. |
| `deploy/self-host/` | Caddy + MollySocket (`ghcr.io/mollyim/mollysocket:1`) + optional gateway. Mode A runs your own gateway. Mode B uses the public gateway. |
| `deploy/hosted/` | README (data table, ops, secrets) and `CONSENT.md`. The hosts are placeholders (`push.vernam.example`, `molly.vernam.example`). |
| iOS `SignalServiceKit/Vernam/Push/` (800 lines) | `VernamPushConfig` (`hostedMollySocketURL = nil`, `defaultGatewayURL = nil`), `VernamMollySocketLinker` (headless link from the primary, a port of Molly's `createDevice`), `VernamPushClients` (gateway and MollySocket clients, `MollySocketStatus`), `VernamPushStore` (keychain state), `VernamPush` (enable, disable, re-check). Settings screen, hosted consent screen, NSE. No APNs token ever goes to Signal; `check-push-contract.sh` guards the hooks. Built, never run. |
| Android `vernam-android-signal` | Websocket only: no FCM token, so `fetchesMessages = true` and `IncomingMessageObserver` keeps the socket in a foreground service. `VernamFcmPolicy` blocks Signal's sender; `:vernam:checkVernamNoSignalFcm` fails the build if sender `312334754206` appears. `vernam/src/main/java/chat/vernam/push/VernamPush.kt` holds the two modes, the `mollysocket://link` builder and the consent contract. The Molly UnifiedPush code (about 1,500 lines, `im/molly/unifiedpush/*`) is not ported (VERNAM.md open item O1, decision D2). |
| Android `vernam-android` (Molly fork) | Reference: `MollySocketRepository.kt`, `UnifiedPushRefreshJob.kt`, `VernamPushSetupActivity.kt`. |

**A correction to the starting facts.** "A fork cannot receive Signal's FCM pushes" is true for
iOS, and true for Vernam Android by policy, but not true in general. The Molly fork ships
`app/src/main/res/values/firebase_messaging.xml` with `gcm_defaultSenderId = 312334754206`
(Signal's sender) and an open-source FCM client (`core-gms/cloud-messaging`). Signal's server then
pushes to Molly through Signal's own Firebase project [V local source]. Molly's README lists an
"Open-Source FCM implementation" as one of three delivery options [V]. Vernam chose "FCM never"
for Signal's sender (VERNAM.md section 4). That choice is kept here: it depends on Signal's
tolerance and Signal's Firebase project, and it cannot share anything with iOS. It is listed as
option A0 in section 3.4 so the choice stays visible.

## 3. Alternatives, trade-offs and cost

### 3.1 The per-user cost: one always-on outbound websocket

MollySocket opens one authenticated websocket per account to `chat.signal.org` and sends a
keepalive every 30 s with a 40 s timeout (`src/ws/websocket_connection.rs`:
`KEEPALIVE = 30 s`, `KEEPALIVE_TIMEOUT = 40 s`) [V]. It reconnects with a back-off of 10 s ×
attempt (`signalwebsocket.rs`) [V]. It pushes only for `urgent` envelopes and at most once a second
(`PUSH_TIMEOUT = 1 s`) [V]. So the socket is never idle for long, and anything that bills
"duration while a socket is open" bills 24/7.

`chat.signal.org` presents a certificate issued by `O=Signal Messenger, LLC, CN=Signal Messenger`
(probe today, `openssl s_client`, valid 2026-04-01 to 2027-05-03) [V]. It is Signal's private CA,
not a public one. MollySocket pins it (`src/ws/certs/signal-messenger.pem`) [V].

### 3.2 Cloudflare

| Question | Answer |
|---|---|
| Can a Worker or DO hold an outbound websocket? | Yes: `new WebSocket(url)` or `fetch` with `Upgrade: websocket` [V CF websockets example]. The page does not say whether an `Authorization` header can be set [U]. |
| Does it hibernate? | No. "Hibernation is only supported when a Durable Object acts as a WebSocket server." "Outgoing WebSockets do not hibernate." [V CF DO websockets] |
| Does it stay up 24/7? | "An open outbound WebSocket connection prevents eviction for up to 15 minutes." [V] A DO would need an alarm or re-entry to keep the socket, and would still be evicted and reconnect at times [U]. |
| TLS to Signal | Signal's private CA (3.1). The TCP sockets page documents no custom CA or pinning option for `connect()`/`startTls()` [V: absent]. A Worker would need TLS in WASM (rustls) over a raw `connect()` socket [U: not tried]. |
| APNs from a Worker | APNs requires HTTP/2 and TLS 1.2+ [F Apple docs via search]. A package `@fivesheepco/cloudflare-apns2` claims Workers support, but I did not verify how it does HTTP/2 [U]. FCM HTTP v1 works over HTTP/1.1 [U: known, not fetched]. |
| DO price | Paid plan $5/month; 400,000 GB-s included, then $12.50 per million GB-s; billed on 128 MB whatever the use; "Pending I/O operations keep an object in memory for up to 15 minutes each." Incoming websocket messages count 20:1 as requests ($0.15 per million after 1 M) [V CF DO pricing]. |
| Containers price | Workers Paid $5 includes 25 GiB-h memory, 375 vCPU-min, 200 GB-h disk; then $0.0000025/GiB-s, $0.000020/vCPU-s (active only), $0.00000007/GB-s. Types: lite 1/16 vCPU 256 MiB, basic 1/4 vCPU 1 GiB [V CF Containers pricing]. |
| Containers persistence | "All disk is ephemeral by default." "Cloudflare does not guarantee that any container instance will run for a set period." [V CF Containers FAQ] |

**Durable Objects cost (one DO per user, always in memory):**
0.128 GB × 2,592,000 s = 331,776 GB-s per user per month.

| Users | GB-s per month | Duration cost | Total with $5 plan |
|---|---|---|---|
| 100 | 33.2 M (33 M billed after the 0.4 M included, rounded up) | $412.50 | about $418 |
| 10,000 | 3,318 M | about $41,467 | about $41,470 |

Requests add little: about 4,320 billed requests per user per month for keepalive answers
(86,400 ÷ 20), about $6 a month at 10k users [U: my arithmetic from the published rates]. One DO
holding many sockets would cut the duration cost, but then it is a VPS process with worse limits.

**Containers cost (upstream MollySocket image, 24/7), my arithmetic from the rates:**

| Size | Memory | Disk | CPU (worst case, fully busy) | Total with $5 plan |
|---|---|---|---|---|
| lite (100 users) | $1.40 | $0.31 | up to $2.79 | about $6 to $10 |
| basic (10k users) | $6.26 | $0.68 | up to $12.51 | about $12 to $25 |

Cheap, but MollySocket keeps its registrations in SQLite. An ephemeral disk loses them on every
host restart. A lost row means the account goes `forbidden` at the next push, and the user must
link a new MollySocket device (`services/apns-gateway/README.md` note 12). Making it safe needs a
persistent store (FUSE to R2, or a MollySocket patch). The outbound IPs and the container
networking under load are also untested.

**Verdict:** Cloudflare does not fit the socket-holding half. The gateway half fits a Worker
technically (stateless, small), but it would then be TypeScript next to a Rust MollySocket, or
workers-rs without a native HTTP/2 client. That splits the codebase, against the direction.
Revisit Containers if Cloudflare adds a persistent volume.

### 3.3 VPS or Fly.io (recommended)

One process holds all sockets. MollySocket is Rust with tokio, so one socket is one task plus TLS
state.

| Item | Value |
|---|---|
| Fly.io shared-cpu-1x, 24/7 | 256 MB $2.19, 512 MB $3.69, 1 GB $6.70 a month; volume $0.15/GB; dedicated IPv4 $2; egress NA/EU $0.02/GB [V Fly pricing] |
| Hetzner Cloud | Shared "Regular Performance" from €5.49 a month; US sites Ashburn and Hillsboro exist [V Hetzner page; specs and US prices not shown] |
| Memory per socket | 50 to 200 KB [U: estimate]. 10k users = 0.5 to 2 GB. Measure it in staging (section 9). |
| Keepalive egress | 2,880 keepalives a day × 2 directions × about 80 B = about 14 MB per user a month [U]. 10k users = about 140 GB a month: $2.80 on Fly, inside Hetzner's included traffic. |
| Envelopes | MollySocket gets one ciphertext copy of every message (its own device queue) and acks it. Text envelopes are small. Attachments are pointers. [V doc 06] |

| Users | Box | Cost a month |
|---|---|---|
| 100 | Fly 512 MB + 1 GB volume, or the smallest Hetzner | about $4 to $7 |
| 10,000 | Fly 2 GB (shared-cpu-2x, $13.39) or Hetzner 4 to 8 GB | about $10 to $30 |

Add a domain (already owned) and the Apple Developer membership ($99 a year, needed
anyway for TestFlight). Firebase Cloud Messaging is free with no listed limit on the Spark plan
[V Firebase pricing]. APNs is free.

Risks: one IP opens 10k authenticated sockets to Signal. Signal may rate-limit that [U]. Public
MollySocket instances exist, which suggests it is tolerated today [F Molly README "public
instance"]. A restart reconnects every socket at once; MollySocket's back-off (10 s × attempt) is
per socket, not staggered [V]. Shard by account across two or more boxes if Signal pushes back.

### 3.4 Android delivery options

| Option | How | Shares with iOS | F-Droid | Cost | User effort | Notes |
|---|---|---|---|---|---|---|
| **A0 Signal's FCM sender (Molly's way)** | Register FCM with sender `312334754206`; Signal's server pushes | Nothing | No (Firebase/Play) | $0 | None | Rejected by VERNAM.md policy (section 2). Signal can end it at any time. |
| **A1 Vernam's own Firebase project** | App gets a token for Vernam's sender; registers it with the push-gateway; MollySocket posts to the gateway; gateway sends an FCM high-priority data message | **Full**: same gateway, same register contract, same MollySocket flow | No: F-Droid forbids "Google Play Services and Firebase" [V F-Droid inclusion policy]. The Play and GitHub builds only. Molly's open-source FCM client (`core-gms/cloud-messaging`) could avoid the proprietary SDK [U: would still need Play Services on the device at run time] | $0 | None | FCM lowers priority "if FCM detects a pattern in which messages don't result in user-facing notifications" (7-day window) [V FCM priority doc]. The app must post a notification for each wake, or at least most. |
| **A2 UnifiedPush** | App gets an endpoint from the user's distributor (Sunup uses Mozilla's autopush; ntfy; NextPush) and gives it to MollySocket directly | MollySocket half and the client contract; not the gateway | Yes. Sunup is in F-Droid main and IzzyOnDroid, Apache-2.0, by S1m (MollySocket's author) [V F-Droid blog, F IzzyOnDroid] | $0 | Install a distributor | Molly's code exists to port. UnifiedPush now requires RFC 8291 encryption and VAPID [V F-Droid blog 2026-01-08]. MollySocket fakes `Content-Encoding: aes128gcm` with a plain JSON body (doc 06; its PR #139 is open). Test it against Sunup and ntfy before release [U]. |
| **A3 Websocket only** (today) | Foreground service with a persistent notification | Nothing | Yes | $0 | Persistent icon; battery | Keep as the fallback. |

**Choice: A1 + A2 + A3, in that order of default.** A1 is the only path with no user setup on
most phones, and it is literally the iOS path with a different provider. A2 is the private,
F-Droid path, and it uses the same MollySocket client code. A3 already works.

### 3.5 Server shape

| Option | For | Against |
|---|---|---|
| **S1 Upstream MollySocket + Vernam push-gateway (recommended)** | No fork of the socket holder. Upstream fixes and reviews come for free. The gateway exists and has tests. Self-hosters can mix (their MollySocket, our gateway: Mode B). | Two processes. MollySocket is one maintainer, slow (release 1.7.1 on 2026-03-25; last push 2026-11-21) [V gh]. The gateway depends on MollySocket's 403/404/410 rule and its ping bodies. |
| S2 Patch MollySocket with APNs/FCM senders | One process | A fork of a security component; heavier config; diverges (doc 06). |
| S3 Vernam rewrite: socket holder + providers in one Rust service | One codebase we own; could encrypt the stored passwords with a per-user key held by the app | Highest work. Same account-takeover power: the linked-device password is the same credential. Upstream improvements lost. |

## 4. The exact component list

Server (this repository):

1. `services/push-gateway` (rename of `services/apns-gateway`; keep the crate name or add an alias
   so the deploy files change once):
   - `POST /v1/register` takes one of `{"apns_token","topic","environment"}` or
     `{"fcm_token","app_id"}`. It answers `{"endpoint","delete_token"}` as today.
   - `POST /push/<id>`: APNs as today; FCM: HTTP v1
     `POST https://fcm.googleapis.com/v1/projects/<project>/messages:send` with
     `{"message":{"token":...,"android":{"priority":"HIGH","ttl":"3600s","collapse_key":"incoming-message"},"data":{"w":"1"}}}`.
     No sender, no ACI, no count. Map FCM `UNREGISTERED` or `INVALID_ARGUMENT` on the token to 410
     (row deleted) like APNs `Unregistered`. 429 and 5xx keep today's mapping.
   - FCM auth: a Google service-account key, an OAuth2 JWT bearer grant, an access token cached
     for its lifetime (the same pattern as the APNs JWT cache in `jwt.rs`).
   - Keep: `{"test":true}` and `{"code":4409}` push nothing; hashed ids; no IP, body, token or id
     in logs; per-token rate limits; `retention_days`.
   - Add `GET /source` (or a `source` field in `/health`) with the repository URL and commit, for
     AGPL §13 (section 7).
2. `deploy/self-host/` and `deploy/hosted/`: add the FCM key path
   (`secrets/fcm-service-account.json`, 0400, uid 10001), a multi-arch image (`linux/amd64` and
   `arm64`), a Fly `fly.toml` as a second recipe next to compose, and a backup job for the two
   SQLite files (MollySocket's holds passwords: encrypted, off-site, or none by policy).
3. `deploy/hosted/CONSENT.md`: make the text platform-neutral ("your phone", not "your iPhone"),
   and name the push provider ("Apple" or "Google" learns when your phone is woken). Both apps
   check this file byte for byte (iOS `check-push-contract.sh`, Android
   `VernamPushContractTest.kt`); after step 3 of section 8 they read it from the Rust crate.

Shared client core (`crates/` in this repository):

4. `crates/vernam-push` (safe Rust, no I/O, `unsafe_code = "forbid"`):
   - Types: `PushMode {Off, SelfHosted, Hosted}`, `Provider {Apns{token,topic,env}, Fcm{token},
     UnifiedPush{endpoint}}`, `GatewayRegistration`, `MollySocketDevice {aci, device_id, password}`,
     `MollySocketStatus {Ok, Forbidden, InternalError, InvalidUuid, InvalidEndpoint}`.
   - Request builders and parsers (method, URL, headers, JSON body; status + body to result):
     gateway register and delete, MollySocket `POST /` connection `{uuid, device_id, password,
     endpoint, ping}` and its status answer, `mollysocket://link?vapid=..&type=webserver&url=..`
     parse and build, the HTTPS-only and VAPID-format checks now in `VernamPush.kt`.
   - The state machine: `next_action(state, event) -> Action` with events such as
     `TokenChanged`, `EndpointChanged`, `StatusForbidden`, `GatewayGone`, `DailyCheck`,
     `UserDisabled`, and actions such as `RegisterGateway`, `LinkDevice`, `PostConnection`,
     `UnlinkDevice(id)`, `DeleteGateway`. Today this logic lives twice (Swift `VernamPush.swift`,
     Kotlin `UnifiedPushRefreshJob.kt`).
   - The consent document as a `const` plus its SHA-256, and `is_hosted(url)` (host compare, as in
     `VernamPush.isHosted`).
   - Exported through `crates/vernam-ffi` (UniFFI) to Swift and Kotlin, like the OTP core.
   - Not shared: HTTP transport (URLSession, OkHttp), keychain or `SignalStore` persistence, and
     the libsignal device link. The link needs each app's identity store and network stack;
     iOS has it (`VernamMollySocketLinker`), Android ports Molly's `MollySocketRepository`.

5. Unchanged: MollySocket upstream image `ghcr.io/mollyim/mollysocket:1`.

## 5. Client changes per platform

### 5.1 iOS (https://github.com/andrewschreiber/vernam-ios)

1. Replace the request building and parsing in `VernamPushClients.swift` and the decisions in
   `VernamPush.swift` with calls into `vernam-push` (through `sync-ffi.sh`). Keep the URLSession
   transport and `VernamPushStore`.
2. Set `VernamPushConfig.defaultGatewayURL` and `hostedMollySocketURL` to the deployed hosts.
   Until then, the self-hosted path works with typed URLs.
3. Read the consent text from the core; keep `check-push-contract.sh` for the hooks.
4. Handle `forbidden` (relink and re-register) on the daily check, as the gateway README notes.
5. Run it: APNs sandbox from an Xcode build, then production from TestFlight
   (`environment` must match the signing).
6. Optional: ask Apple for `com.apple.developer.usernotifications.filtering` so the NSE may end
   with no visible alert. Without it the NSE always shows something (current design).
7. Constraint kept: only a primary iOS install can create the MollySocket device (doc 06). A
   linked iOS install gets push only if the primary (Android) creates the device and gives the
   endpoint, which MollySocket does not support for a second endpoint today [U]. Treat a linked
   iOS install as "no push" in v1.

### 5.2 Android (https://github.com/andrewschreiber/vernam-android)

1. Port the MollySocket client: Molly's `MollySocketRepository` (device creation through
   `getDeviceVerificationCode` + `registerAsSecondaryDevice` with `fetchesMessages = true`),
   `UnifiedPushRefreshJob`, `UnifiedPushValues`, and `VernamPushSetupActivity`, with the decisions
   moved into `vernam-push`. Keep it in the `vernam` module behind `// VERNAM:` hooks.
2. Add the FCM provider for the Play/GitHub flavor:
   - A new Gradle flavor dimension `push`: `fcm` (Vernam's `google-services` values, sender =
     Vernam's project number) and `foss` (no Firebase classes).
   - Keep `VernamFcmPolicy` and `checkVernamNoSignalFcm` for Signal's sender; give the Vernam
     token path its own class so Signal's `FcmRefreshJob` stays off. **The FCM token never goes
     to Signal**: the account stays `fetchesMessages = true`, as on iOS.
   - A `FirebaseMessagingService` (or Molly's open-source client) that, on any data message,
     starts the normal fetch (`IncomingMessageObserver` / `FcmFetchManager` equivalent) and posts
     notifications.
   - The `push-gateway` registration (`fcm_token`) through the core; endpoint to MollySocket.
3. Add the UnifiedPush provider (`org.unifiedpush.android:connector`), both flavors.
4. Choose the provider at run time: a distributor is installed and chosen, then UnifiedPush; else
   Play Services is present and the flavor is `fcm`, then FCM; else the websocket service.
5. While push is healthy, let `shouldStayConnected` drop the foreground service (as Molly does with
   UnifiedPush). Fall back to it when MollySocket answers `forbidden` or no wake comes for a long
   time.

### 5.3 Shared consent and settings model

One screen design, one text, three choices: "Use my own server" (default), "No push" (websocket
on Android, open-to-fetch on iOS), "Hosted push" (consent first). Android adds "Push provider:
automatic / UnifiedPush distributor". Both apps show the account's MollySocket status and a
"Relink" action.

## 6. Privacy and security

**What each party learns:**

| Party | Learns | Can do |
|---|---|---|
| MollySocket operator | The account ACI; the linked-device id and password (plain text in SQLite); the time and size of each incoming envelope; the source for envelopes that are not sealed sender; the endpoint URL | "It can remove your account", "change your recovery key, to then take over your account", "remove your registration lock". It cannot read messages or contacts. "The capacity of actions of linked devices ... increased" over time [V MollySocket README "About security"]. |
| push-gateway operator | APNs or FCM token, bundle id, the time of each wake; the opaque endpoint id (stored hashed) | Send content-free wakes to that phone |
| Same operator for both, same host | Can join ACI to device token by timing | As above |
| Apple / Google | The time of each wake for a device token (as for any app) | Nothing more: the payload is empty |
| Signal | One more linked device, its datacenter IP, a 24/7 socket | Nothing new about content |
| A Cloudflare proxy in front of MollySocket | The linked-device password in the registration request (TLS ends at Cloudflare) | Do not proxy MollySocket through Cloudflare; DNS only |

**Minimisation:**

1. Default to self-host. The hosted option needs the verbatim consent.
2. No payload: APNs `loc-key` only, FCM `data: {"w":"1"}`, UnifiedPush empty or `{"urgent":true}`.
3. Gateway: hashed ids and delete tokens, `secure_delete`, no logs of IPs, tokens, bodies or ids,
   `retention_days = 180` on the hosted instance.
4. MollySocket: `RUST_LOG=warn` (it logs ACIs at debug), `allowed_endpoints` = our gateway only,
   VAPID on, encrypted disk, no plain-text backups.
5. Offer a split: gateway and MollySocket on different hosts and operators. A self-hoster can run
   MollySocket at home and use our gateway (Mode B); the gateway then never sees the ACI.
6. Pad-protected content stays safe even after an account takeover (CONSENT.md).
7. Abuse: registration is unauthenticated. Add App Attest (iOS) and Play Integrity (Android, `fcm`
   flavor only) on `POST /v1/register` later; the per-token limits stay the backstop.

**Signal's policy and limits:**

- Up to 5 linked devices per account; the MollySocket device takes one [V Signal support]. Molly
  handles `DeviceLimitExceeded`; iOS throws `linkFailed("... maximum number of linked devices")`.
- "Linked devices will also become unlinked after 45 days of inactivity", and the primary must
  come online once every 30 days [V Signal support]. MollySocket stays active, but the 30-day rule
  on the primary still applies.
- I found no Signal notice sent to the user when a device is linked [U: none found]. The device
  name is encrypted with the account key ("MollySocket"), so Signal's server does not see it.
- Signal's terms do not name third-party clients; Molly and public MollySocket instances operate
  today [F]. Many sockets from one IP is the main operational risk (section 3.3).

## 7. AGPL §13 for the hosted service

AGPL-3.0 §13: if you modify the program, the modified version must "prominently offer all users
interacting with it remotely through a computer network ... an opportunity to receive the
Corresponding Source" (https://www.gnu.org/licenses/agpl-3.0.html) [F: text quoted from the
license, page not fetched today].

- MollySocket (AGPL-3.0) runs unmodified, so §13 adds no duty. Still link its source and version
  in the hosted README.
- The push-gateway is ours (`AGPL-3.0-only`, workspace `Cargo.toml`) and is modified as we go.
  Serve the source URL and commit at `GET /source`, and list both in the app's About screen and
  in `deploy/hosted/README.md`. The apps are already AGPL (doc 05).

## 8. Migration plan from the current code

Each step lands as its own commit, with tests, in the repo named.

1. **Core: `crates/vernam-push`** (vernam). Port the logic of `VernamPushClients.swift`,
   `VernamPush.swift` and `VernamPush.kt`. Golden JSON vectors in `tests/vectors/` taken from the
   current Swift and Kotlin tests, so behavior does not change. Export through `vernam-ffi`.
2. **Gateway: FCM provider** (vernam). Rename to `push-gateway` (or keep the name and add the
   provider). New tests against a mock FCM.
3. **Consent text neutral** (vernam `deploy/hosted/CONSENT.md`, then both apps' copies).
4. **Staging deploy**: one Fly app or Hetzner box, compose with
   MollySocket + push-gateway + Caddy, `dry_run` first, then APNs sandbox.
5. **iOS on the core** (vernam-ios): swap logic to `vernam-push`, set the staging URLs in a
   staging config, run the first end-to-end wake on the iPhone 13 mini.
6. **Android MollySocket client + FCM** (vernam-android-signal): port Molly's device creation and
   refresh job onto the core; add the `fcm` flavor and gateway registration; end-to-end wake on the
   moto g.
7. **Android UnifiedPush** (both flavors): connector, distributor choice, Sunup and ntfy tests.
8. **Production deploy**: real hosts, APNs production key, FCM service account, VAPID key,
   monitoring on `/health` and MollySocket `/discover`.
9. **Turn on hosted push** in both apps (`hostedMollySocketURL`, `HOSTED_MOLLYSOCKET_URL`,
   `HOSTED_VAPID_PUBLIC_KEY`, `defaultGatewayURL`), behind the consent screen.
10. **Later:** App Attest and Play Integrity on registration; a second MollySocket shard; revisit
    S3 if MollySocket stalls.

## 9. Tests

| Level | Test |
|---|---|
| `vernam-push` unit | Every builder and parser against golden vectors; the state machine table (forbidden then relink; token change then re-register then post connection, with the old gateway row kept until MollySocket has the new endpoint, note 11 of the gateway README); `is_hosted` host spellings; consent SHA-256. |
| FFI | Swift and Kotlin call the core and get the same vectors (`sync-ffi.sh`, the bindings-drift CI check). |
| push-gateway | Existing 6 tests, plus FCM: register, push gives the exact HTTP v1 body and an OAuth bearer, `UNREGISTERED` gives 410 and row deleted, 503 one retry, token cache refresh; `/source`. |
| Compose smoke | `docker compose up` with `dry_run`; a script posts `{"urgent":true}` to `/push/<id>` and reads the counters. MollySocket pins Signal's CA, so a fake Signal server is not practical; use a real test account on staging. |
| Device, iOS | Phone locked; app in background; app force-quit; Low Power Mode. Measure wake latency (send time to notification). NSE under 30 s with a pad chat. TestFlight `production` environment. |
| Device, Android | `fcm` flavor locked and in Doze (`adb shell dumpsys deviceidle force-idle`); `foss` with Sunup and ntfy; websocket fallback when MollySocket is stopped; the FCM deprioritisation check (every wake posts a notification). |
| Failure | Gateway row deleted (expect `forbidden` then automatic relink); MollySocket restart (all sockets reconnect); the 5-device limit; a revoked APNs key (502, alert in monitoring). |
| Capacity | 5 to 20 test accounts on staging: RSS per socket and egress per socket, then extrapolate to 10k before opening hosted push. |

## Sources

- MollySocket README and source (security section, keepalive, push rules):
  https://github.com/mollyim/mollysocket ;
  https://github.com/mollyim/mollysocket/blob/main/src/ws/websocket_connection.rs ;
  https://github.com/mollyim/mollysocket/blob/main/src/ws/signalwebsocket.rs (read through `gh api`).
- Molly README (push options, MollySocket, F-Droid repo): https://github.com/mollyim/mollyim-android
- UnifiedPush distributors (Sunup, ntfy, NextPush, Conversations, gCompat-UP):
  https://unifiedpush.org/users/distributors/ ; https://unifiedpush.org/developers/implementations/
- F-Droid, "5 years of UnifiedPush" (RFC 8291 and VAPID now required, Sunup on autopush):
  https://f-droid.org/2026/01/08/unifiedpush-5-years.html
- Sunup on IzzyOnDroid: https://apt.izzysoft.de/fdroid/index/apk/org.unifiedpush.distributor.sunup
- F-Droid inclusion policy: https://f-droid.org/docs/Inclusion_Policy/
- Cloudflare DO websockets: https://developers.cloudflare.com/durable-objects/best-practices/websockets/
- Cloudflare DO pricing: https://developers.cloudflare.com/durable-objects/platform/pricing/
- Cloudflare Workers websockets: https://developers.cloudflare.com/workers/examples/websockets/
- Cloudflare TCP sockets: https://developers.cloudflare.com/workers/runtime-apis/tcp-sockets/
- Cloudflare Containers pricing and FAQ: https://developers.cloudflare.com/containers/pricing/ ;
  https://developers.cloudflare.com/containers/faq/
- APNs over HTTP/2: https://developer.apple.com/documentation/usernotifications/establishing-a-connection-to-apns
- cloudflare-apns2 (unverified Workers APNs client): https://www.npmjs.com/package/@fivesheepco/cloudflare-apns2
- Fly.io pricing: https://docs.fly.io/about/pricing
- Hetzner Cloud: https://www.hetzner.com/cloud/
- Firebase pricing: https://firebase.google.com/pricing
- FCM message priority: https://firebase.google.com/docs/cloud-messaging/android/message-priority
- Signal linked devices: https://support.signal.org/hc/en-us/articles/360007320551
- GNU AGPL-3.0: https://www.gnu.org/licenses/agpl-3.0.html
- Local: `services/apns-gateway/README.md`, `deploy/hosted/README.md`, `deploy/hosted/CONSENT.md`,
  `docs/research/06-molly-fork-mollysocket-apns.md`, `VERNAM.md` in vernam-android,
  `SignalServiceKit/Vernam/Push/*.swift` in vernam-ios,
  `app/src/main/res/values/firebase_messaging.xml` in the earlier Molly-based fork (not published).

## Not verified

- Memory and egress per socket (section 3.3) are estimates. Measure on staging.
- Whether Signal rate-limits many sockets from one IP.
- Whether a Worker can set `Authorization` on an outbound websocket, pin Signal's CA, or speak
  HTTP/2 to APNs.
- Whether Sunup or ntfy accept MollySocket's plain body with a faked `aes128gcm` header now that
  UnifiedPush requires RFC 8291.
- Whether MollySocket can serve a second endpoint for one account (a linked iOS install).
- The FCM HTTP v1 error names and the OAuth flow were not fetched today; check them when writing
  the provider.
- The AGPL §13 quote is from the license text as I know it; the page was not fetched today.
