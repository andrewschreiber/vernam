# vernam-push

The push client contract, written once for the iOS and Android apps
(`docs/research/15-push-architecture-2026-12-09.md`, section 4 item 4). Safe Rust, no I/O. The
apps reach it through `vernam-ffi` (`crates/vernam-ffi/src/push.rs`, UniFFI).

```
Signal server <-wss- MollySocket --POST <endpoint>--> push-gateway --> APNs (iOS) | FCM (Android)
                                                  \--> UnifiedPush distributor (Android)
```

The crate builds every request and parses every answer. It also decides the next step. The
app keeps only the transport (URLSession, OkHttp), the store for the state (Keychain,
`SignalStore`), the libsignal device link, and the token source (APNs token, FCM token,
UnifiedPush endpoint).

## API

| Item | Use |
|---|---|
| `Machine` (FFI `PushMachine`) | `handle(PushEvent) -> PushAction`. Save `state().to_json()` (FFI `stateJson()`) after **every** call. |
| `PushEvent` | Triggers: `Enable{target, now}`, `Sync{provider, now}`, `Disable`. Outcomes: `HttpResponse{status, body}`, `HttpFailed{reason}`, `DeviceLinked{device}`, `DeviceLinkFailed{not_primary, reason}`, `DeviceUnlinked`, `DeviceUnlinkFailed{reason}`. |
| `PushAction` | `Http{request}` (send it), `LinkDevice{mollysocket_url}`, `UnlinkDevice{device}`, `Idle`, `Connected{version}`, `Disabled`, `Stopped{error}`. |
| `PushTarget` | `{hosted, mollysocket_url, gateway_url, provider}`. Both apps set `hosted = false` since 2026-12-11 (no hosted MollySocket); the flag stays until the hosted parts are removed. `PushProvider` is `Apns{token, topic, environment}`, `Fcm{token, app_id}` or `UnifiedPush{endpoint}`. |
| `gateway_register_request` / `parse_gateway_register` | `POST /v1/register` with `{apns_token, topic, environment}` or `{fcm_token, app_id}`; the endpoint must be on the gateway's scheme and host and end in `/push/<id>`. |
| `gateway_delete_request` / `parse_gateway_delete` | `DELETE /v1/register/<id>`, `Authorization: Bearer <delete_token>`; 404 and 410 count as done. |
| `mollysocket_discover_request` / `parse_mollysocket_discover` | `GET /discover` (JSON for any User-Agent). |
| `mollysocket_connection_request` / `parse_mollysocket_status` | `POST /` `{uuid, device_id, password, endpoint, ping}`; `ok`, `forbidden`, `internal_error`, `invalid_uuid`, `invalid_endpoint`. |
| `parse_server_url(text, allow_insecure_localhost)` | https only, no user, query or fragment; trims and drops one trailing `/`. |
| `mollysocket_link` / `parse_mollysocket_link` | `mollysocket://link?vapid=<87 chars>&type=webserver&url=<https>` or `type=airgapped`. |
| `is_hosted(url, hosted_url)` / `is_placeholder(url)` | Host compare (case, trailing dot, port and path ignored); a `.example` host is a placeholder. |
| `HOSTED_CONSENT` / `hosted_consent_sha256()` | `deploy/hosted/CONSENT.md`, embedded at build time. Retired 2026-12-11: Vernam runs no hosted MollySocket and no app shows it. |

### The run

1. `GET <MollySocket>/discover`.
2. `POST <gateway>/v1/register`, unless the stored registration has the same gateway and provider.
   UnifiedPush has no gateway: the distributor's endpoint is the endpoint.
3. The linked device is reused if it was given to this MollySocket. Otherwise the replaced devices
   are removed first, then a new device is created.
4. `POST <MollySocket>/` with `ping: true`. On the first `forbidden`, the run makes a new
   registration and a new device and posts again.
5. After `ok` only: delete the replaced registrations (deleting earlier makes MollySocket see 404
   and drop the account) and remove the replaced devices. A failure stays listed for the next run.

`Sync` runs when the token changed, something is left over, the last run failed, or 24 h
(`CHECK_INTERVAL_SECS`) passed since the last run. Otherwise it answers `Idle`. `Disable`
deletes every registration and removes every device this phone created, best effort. Then it
clears the state, the consent too.

## Tests

- `tests/vectors.rs` runs every builder and parser against `tests/vectors/push.json`. The
  vectors come from the iOS client (`vernam-ios`, `SignalServiceKit/Vernam/Push/`) and the Android
  code (`VernamPush.kt`, `VernamPushContractTest.kt`, Molly's `MollySocket.kt`). The apps' FFI
  tests can read the same file.
- `tests/machine.rs` is the state machine table: enable, the daily check, a token change,
  forbidden then relink, forbidden twice, a new MollySocket, errors, the hosted consent,
  UnifiedPush, FCM, disable, and the state's JSON round trip.
- `tests/consent.rs` checks that the embedded text is `CONSENT.md` byte for byte. It pins the
  SHA-256 and checks the shape both apps parse.

## Differences from the current app code

Deliberate. Each one is small.

1. **A failed enable is retried.** iOS sets the mode only after a successful connect, so a failed
   first enable left push off. Here the target is stored at `Enable`, and the next `Sync` retries.
   The settings screen shows `last_status`.
2. **A URL with a query is refused for the link too.** Android's `webServerLink` accepted a query.
   iOS refused it. Both now refuse it.
3. **Characters outside RFC 3986 are refused** (a space, a quote, non-ASCII). `URLComponents`
   refuses most of them on iOS. The `url` crate would escape them instead.
4. **The MollySocket POST goes to `<url>/`**, as on iOS. Molly posts to the URL as typed. For a
   URL with no path, this is the same request.
5. **Headers:** `Content-Type: application/json` (iOS). Molly sends `application/json;
   charset=utf-8`.
6. **Errors are recorded the same way for every step.** iOS did not record a `/discover` failure
   in `lastStatus`. Here every stopped run sets `last_status` and `last_check`.
7. Swift's `JSONEncoder` writes `/` as `\/`. The bodies here do not. The JSON is the same.
