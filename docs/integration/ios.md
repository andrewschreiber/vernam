# Vernam iOS integration map (Signal-iOS fork)

Date: 2026-12-06. Fork: `vernam-ios`, branch `vernam`, at upstream `bfac545b7c`
("Update translations", 2026-12-02), app version `8.40` (tags `8.40.0.2052-beta`, `8.40.0.2047`).
The contract is `docs/SPEC-v0.md`. No app code is changed yet. This file names the exact files and
symbols to change.

Tags: [V] read in the fork's source today; [B] observed in a build today; [U] not verified.

**Status (critic pass, 2026-12-06):** the fork does **not** build yet with the installed
Xcode 26.2: upstream code needs the iOS 27.1 SDK (section 11.1). Open items: section 12.

**Update (phase 2 foundation, 2026-12-06):** the `vernam` branch was reset to the release tag
`8.39.1.2043`, which builds with Xcode 26.2 (section 13). Line numbers in sections 1-10 were read
at `bfac545b7c` (8.40); most files are unchanged, but re-check a line before you patch it.
Paths without a prefix are relative to `vernam-ios`.

Convention for every fork change: put it behind a `// VERNAM:` marker comment (the same idea as
Ivy's `// Ivy:` marker), and keep new code in new files under `Signal/Vernam/` and
`SignalServiceKit/Vernam/`. Upstream merges then touch few lines.

---

## 1. Own bundle ids, App Group, keychain group, entitlements

### 1.1 Where the ids come from [V]

| Thing | Value today | Defined in |
|---|---|---|
| `SIGNAL_BUNDLEID_PREFIX` | `org.whispersystems` | `Signal.xcodeproj/project.pbxproj`, **project-level** build settings, 4 configs: `Debug` (line ~2706), `Testable Release` (~2199), `Profiling` (~2450), `App Store Release` (~2808) |
| `DEVELOPMENT_TEAM` | `U68MSDN6DR` | same 4 project-level blocks (~2156, ~2410, ~2662, ~2771) |
| `SIGNAL_MERCHANTID` | `org.signalfoundation` | same project-level blocks (Apple Pay; drop) |
| App bundle id | `$(SIGNAL_BUNDLEID_PREFIX).signal` | pbxproj target `Signal` |
| NSE bundle id | `$(SIGNAL_BUNDLEID_PREFIX).signal.SignalNSE` | pbxproj target `SignalNSE` |
| Share extension | `$(SIGNAL_BUNDLEID_PREFIX).signal.shareextension` | pbxproj target `SignalShareExtension` |
| `SignalServiceKit`, `SignalUI` | `org.signal.SignalServiceKit`, `org.signal.SignalUI` | frameworks; not registered with Apple, can stay |
| App Group | `group.$(SIGNAL_BUNDLEID_PREFIX).signal.group` (+ `.staging`) | the 6 `.entitlements` files; at run time `TSConstants.applicationGroup` |
| Keychain group | `$(AppIdentifierPrefix)$(SIGNAL_BUNDLEID_PREFIX).signal` | the 6 `.entitlements` files (`keychain-access-groups`) |
| Info.plist key | `OWSBundleIDPrefix = $(SIGNAL_BUNDLEID_PREFIX)` | `Signal/Signal-Info.plist:107`, `SignalNSE/Info.plist:44`, `SignalShareExtension/Info.plist:89` |

Run-time readers:
- `SignalServiceKit/Util/Bundle+OWS.swift`: `Bundle.bundleIdPrefix` reads `OWSBundleIDPrefix`
  (falls back to `org.whispersystems`).
- `SignalServiceKit/Environment/TSConstants.swift:220`: `TSConstantsProduction.applicationGroup =
  "group." + Bundle.main.bundleIdPrefix + ".signal.group"` (staging: `:270`, `.staging` suffix).
  Used by `Signal/AppLaunch/MainAppContext.swift:144,149`, `SignalNSE/NSEContext.swift:31,42`.
- `SignalServiceKit/Storage/SSKKeychainStorage.swift`: `baseQuery` sets no `kSecAttrAccessGroup`,
  so items go to the **first** entry of `keychain-access-groups`; accessibility
  `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly` (`:70`). The NSE reads the same group.
- `Signal/AppLaunch/AppLifecycleManager.swift:2094`: quick-action type `<prefix>.quickCompose`.
- Hard-coded strings that are tooling only: `Scripts/sqlclient:10-12`, `Scripts/upload_metadata:26`.

### 1.2 How to switch to our ids

The project-level base configurations are `Config/Project-Debug.xcconfig` (Debug) and
`Config/Project-Release.xcconfig` (the other 3 configs). Each includes `Project.xcconfig` and then
`User-Debug.xcconfig` / `User-Release.xcconfig`; `Project.xcconfig` includes `User.xcconfig`
(all `Config/User*.xcconfig` are gitignored; only `User.xcconfig.sample` is in git). These
xcconfigs **cannot** override the values above: the pbxproj sets them in the same project-level
blocks that use these files as their base, and a block's own settings beat its base xcconfig.
Two working options:

1. **Fork change (recommended):** delete `SIGNAL_BUNDLEID_PREFIX`, `DEVELOPMENT_TEAM` and
   `SIGNAL_MERCHANTID` from the 4 project-level blocks in the pbxproj and set them in
   `Config/Project.xcconfig` (`SIGNAL_BUNDLEID_PREFIX = <our.prefix>`, for example
   `org.vernam`). Each developer then sets `DEVELOPMENT_TEAM` in `Config/User.xcconfig`.
2. **No pbxproj change:** pass them on the command line, which beats everything:
   `xcodebuild ... SIGNAL_BUNDLEID_PREFIX=org.vernam DEVELOPMENT_TEAM=<TEAMID>`.

Then register in our Apple team: 3 App IDs (`<prefix>.signal`, `.signal.SignalNSE`,
`.signal.shareextension`), the App Group `group.<prefix>.signal.group` (and `.staging` if we keep
the `Signal-Staging` scheme; it is a scheme over the same `Signal` target, not a separate target), and the keychain group comes free with the team prefix. The bundle ids keep
the `.signal` infix because `TSConstants.applicationGroup` and the entitlements add it; renaming
the infix is more churn for no gain.

### 1.3 Entitlements: which we cannot get, and how to strip them [V files; U Apple policy]

Build configuration to entitlements file:

| Target | Debug / Testable Release / Profiling | App Store Release |
|---|---|---|
| Signal | `Signal/Signal.entitlements` | `Signal/Signal-AppStore.entitlements` |
| SignalNSE | `SignalNSE/SignalNSE.entitlements` | `SignalNSE/SignalNSE-AppStore.entitlements` |
| SignalShareExtension | `SignalShareExtension/SignalShareExtension.entitlements` | `SignalShareExtension/SignalShareExtension-AppStore.entitlements` |

The AppStore files differ from the dev files only by `com.apple.developer.pushkit.unrestricted-voip`
(app, share ext., NSE) and `com.apple.developer.usernotifications.filtering` (NSE) [V, `diff`].

| Entitlement | Where | Action |
|---|---|---|
| `com.apple.developer.usernotifications.filtering` | NSE (AppStore) | **Strip.** Request-only from Apple. Without it an `alert` push always shows something (section 4.3). |
| `com.apple.developer.pushkit.unrestricted-voip` | all (AppStore) | **Strip.** Request-only. Calls via NSE-relayed VoIP push are out of v0. |
| `com.apple.developer.networking.carrier-constrained.app-optimized`, `.appcategory = messaging-8001` | app, NSE, share | **Strip.** Managed (request-only) [U]. |
| `com.apple.developer.associated-domains` (`applinks:signal.*`, `webcredentials:signal.org`) | app | **Strip** (we cannot host `apple-app-site-association` on Signal's domains). Add our own domain later if needed. |
| `com.apple.developer.in-app-payments` (`merchant.$(SIGNAL_MERCHANTID)`) | app | **Strip** (donations via Apple Pay). |
| `com.apple.developer.wifi-aware` | app | **Strip for v0** [U whether it is request-only]. Could serve pad transfer later (SPEC 5). |
| `com.apple.developer.usernotifications.communication` | app | Keep if our paid team can enable "Communication Notifications" in Xcode [U]; `BUILDING.md` says to turn it off for third parties. Strip if signing fails. |
| `com.apple.developer.ubiquity-kvstore-identifier`, `icloud-container-identifiers` (empty) | app | Keep (standard iCloud capability). KVS is used by `SignalServiceKit/SecureValueRecovery/SVRAuthCredentialStore.swift:21,25`. Strip if we do not enable iCloud; SVR auth caching then just misses. |
| `aps-environment` | app (both files, value `development`) | **Keep**, our own APNs (section 4). Both `Signal.entitlements` and `Signal-AppStore.entitlements` carry `development` [V]; distribution signing rewrites it to `production` from the provisioning profile [U for our team]. The NSE and share extension have no `aps-environment` key. |
| `com.apple.developer.default-data-protection = NSFileProtectionComplete` | app, NSE, share | Keep (standard capability; `BUILDING.md` lists it as one to turn off, which matters only for free personal teams). |
| `com.apple.security.hardened-process*` (6 keys) | app, NSE, share | Keep if our signing accepts them (Xcode 26 "Enhanced Security" capability) [U]; strip on a signing error. |
| `com.apple.security.application-groups`, `keychain-access-groups` | all | Keep (they follow the prefix). |

How to strip: edit the 6 files in place (they are plain plists; an XML comment
`<!-- Vernam: removed X -->` marks the change). Do not add new entitlement files: the pbxproj names
these 6 paths per target and per config, and target-level settings cannot be overridden from an
xcconfig. Also review `Signal/Signal-Info.plist:129-136` `UIBackgroundModes`: keep `fetch`,
`processing`, `remote-notification`, `audio`; `voip` is harmless but invites App Review questions
without CallKit pushes.

Signing for a simulator build needs none of this: `CODE_SIGNING_ALLOWED=NO` (section 11).

---

## 2. Registration with `fetchesMessages = true` and no APNs token at Signal

### 2.1 What exists [V]

- `SignalServiceKit/Network/API/Requests/AccountAttributes/AccountAttributes.swift:19,66`:
  `isManualMessageFetchEnabled` is encoded as JSON `fetchesMessages`.
- `SignalServiceKit/Network/API/Requests/AccountAttributes/AccountAttributesGenerator.swift:41,62`:
  account attributes (`PUT /v1/accounts/attributes`) read
  `tsAccountManager.isManualMessageFetchEnabled(tx:)`.
- `SignalServiceKit/Account/TSAccountManager/TSAccountManagerImpl.swift:115-121`:
  `isManualMessageFetchEnabled` / `setIsManualMessageFetchEnabled`, persisted under key
  `TSAccountManager_ManualMessageFetchKey` (`:659`).
- `Signal/Registration/RegistrationCoordinatorImpl.swift`:
  - `makeRegisterRequest` (`:4553`): `if inMemoryState.existingIsManualMessageFetchEnabled {
    apnRegistrationId = nil } else { apnRegistrationId = try await fetchApnRegistrationId() }`,
    then `isManualMessageFetchEnabled = apnRegistrationId == nil` (`:4577-4584`). "We must set
    exactly one of apnRegistrationId or isManualMessageFetchEnabled."
  - `existingIsManualMessageFetchEnabled` is loaded at `:1441` (false on a fresh install), and the
    server's answer is persisted at `:1606`.
  - `fetchApnRegistrationId()` (`:4915`) → `deps.pushRegistrationManager.requestPushToken()`.
  - `_startSession(e164:)` (`:3001-3007`) also sends the APNs token to
    `POST /v1/verification/session` for the **push challenge**.
- `SignalServiceKit/Network/API/Requests/Registration/RegistrationRequestFactory.swift:276-288`
  asserts `(apnRegistrationId != nil) != accountAttributes.isManualMessageFetchEnabled`.
- Linking (when this phone is a linked device): `Signal/Provisioning/ProvisioningCoordinatorImpl.swift`
  `getApnRegistrationId()` (`:452`) and `makeDeviceAttributes(... isManualMessageFetchEnabled:
  apnRegistrationId == nil ...)` (`:387, :475`); `Signal/Provisioning/DeviceAttributes.swift:11`
  `fetchesMessages`.

### 2.2 Where the APNs token is uploaded to Signal [V]

- The only caller is `Signal/Notifications/SyncPushTokensJob.swift:97-103`
  `updatePushTokens(pushToken:)` → `chatConnectionManager.withAuthService(.devices) {
  try await $0.setPushToken(apns: pushToken) }`.
- `setPushToken(apns:)` lives in libsignal 0.108.8, not in the fork:
  `libsignal/swift/Sources/LibSignalClient/chat/AuthDevicesService.swift:144`
  (`AuthenticatedChatConnection_set_push_token_apns`). The same protocol has `clearPushToken()`
  (`:152`). Both are **gRPC**, not REST: the bridge calls `chat.require_grpc()`
  (`libsignal/rust/bridge/shared/src/net/chat.rs:1239-1247`) and sends
  `org.signal.chat.device.Devices/SetPushToken` / `ClearPushToken`
  (`rust/net/chat/src/grpc/devices.rs:257,334`, `rust/net/grpc/proto/org/signal/chat/device.proto:40,45`).
  The older REST equivalents are `PUT`/`DELETE /v1/accounts/apn`. [V in the SPM checkout under
  DerivedData `SourcePackages/checkouts/libsignal`; U that the server's gRPC handler sets
  `fetchesMessages` the same way as the REST one.]
- `SyncPushTokensJob` is run from:
  - `Signal/AppLaunch/AppLifecycleManager.swift:962` (`SyncPushTokensJob.run()` on every launch; also `:1579`
    when registered) and `:973` (`.rotateIfEligible` via `APNSRotationStore`);
  - `Signal/Notifications/PushRegistrationManager.swift:118` (the OS volunteers a token);
  - `Signal/src/ViewControllers/AppSettings/Notifications/NotificationSettingsViewController.swift:350`
    (`.forceRotation`, a "re-register" button).

### 2.3 Fork changes

1. `Signal/Registration/RegistrationCoordinatorImpl.swift` `makeRegisterRequest`: force
   `apnRegistrationId = nil` (so `fetchesMessages = true`). In `_startSession` pass
   `apnsToken: nil`: Signal's server cannot push to our bundle, so the push challenge never
   arrives; with no token the server asks for a captcha (`registrationCaptchaURL`). [U] that the
   captcha path completes for a new iOS account; Signal-iOS already handles the
   `.captcha` challenge (`attemptToFulfillAvailableChallengesWaitingIfNeeded`, `:3209`).
   Simplest single hook: `Signal/Registration/RegistrationCoodinatorShims.swift:316`
   `_RegistrationCoordinator_PushRegistrationManagerWrapper.requestPushToken()` returns `nil`
   always. It feeds both the session and the register request.
2. `Signal/Provisioning/ProvisioningCoordinatorImpl.swift:452` `getApnRegistrationId()`:
   return `nil` (a linked Vernam iPhone also polls).
3. `Signal/Notifications/SyncPushTokensJob.swift` `run(shouldRotateAPNSToken:)`: never call
   `updatePushTokens`. Instead hand the token to the Vernam gateway registrar (section 4) and
   keep `recordPushTokensLocally`. For accounts that once uploaded a token (none for a fresh
   Vernam install), call `clearPushToken()` once.
4. `Signal/Notifications/PushRegistrationManager.swift:79-80`: skip
   `createVoipRegistryIfNecessary()` (no PushKit without `unrestricted-voip`).
5. Keep `MessageFetchBGRefreshTask` (`AppLifecycleManager.swift:999` `scheduleBgAppRefresh`) as
   the no-push fallback.

What Signal-Server does with `fetchesMessages = true` and no token: the message waits in the queue,
no error (research 06, section 3, [V] in server source). MollySocket wakes us instead (section 3).

---

## 3. Creating the MollySocket linked device headlessly (primary only)

### 3.1 What MollySocket needs [V `mollyim/mollysocket` `README.md` and `src/server/web.rs`, fetched today]

- Registration: `POST /` with `Content-Type: application/json` and body
  `{"uuid": "<account ACI>", "device_id": <u32>, "password": "<device password>",
  "endpoint": "<push URL>", "ping": true}` (`ConnectionData`; `ping` optional).
- Answer: `{"mollysocket": {"status": "...", "version": "..."}}`; status is one of `ok`,
  `forbidden`, `internal_error`, `invalid_uuid`, `invalid_endpoint`.
- Discovery: `GET /discover` returns the version-only JSON. `GET /` returns JSON only when the
  User-Agent contains `Signal-Android` (else HTML), so the iOS client must use `/discover`.
- Server config: `allowed_endpoints` (set it to the apns-gateway origin, SPEC 6), `allowed_uuids`,
  `vapid_privkey` / `vapid_key_file`, `webserver`, `db`, `host`, `port`. TLS by a reverse proxy.
  Endpoints on a private network must be allowed explicitly.
- Air-gapped mode: `webserver = false`; the user pastes the same parameters into the server CLI
  (`mollysocket <params>`). The app can show them as text/QR for self-hosters.
- Molly's link URL (for scanning a MollySocket QR): `mollysocket://link?vapid=<87 chars>&type=
  webserver&url=https://...` or `type=airgapped`
  (`vernam-android/app/src/main/java/im/molly/unifiedpush/model/MollySocket.kt`).
- Security (README): MollySocket holds the linked device's credentials; it cannot read messages,
  but it can delete the account, change the recovery key and remove registration lock. This is
  why Vernam runs no hosted MollySocket (Andrew, 2026-12-11; SPEC 6).

### 3.2 Molly's recipe (to port) [V `vernam-android/app/src/main/java/im/molly/unifiedpush/MollySocketRepository.kt`]

1. `password = Util.getSecret(18)`.
2. `linkDeviceApi.getDeviceVerificationCode()` (`GET /v1/devices/provisioning/code`; 401 for a
   non-primary).
3. Fresh `registrationId`; device name `"MollySocket"` encrypted with the ACI identity key.
4. `DeviceAttributes(fetchesMessages = true, registrationId, pniRegistrationId, name,
   capabilities{storage=false, versionedExpirationTimer, attachmentBackfill, spqr,
   usernameChangeSyncMessage, optionalPhoneNumber})`.
5. Signed + last-resort Kyber prekeys for ACI (and PNI if the account has one), signed by the
   **primary's** identity keys.
6. `registerAsSecondaryDevice(aci, password, verificationCode, attributes, aciKeys, pniKeys,
   apnToken = null)` = `PUT /v1/devices/link` with basic auth `aci:password`. Returns `deviceId`.
7. Set multi-device, then fetch the new device's prekeys and build a session to it (avoids a send
   loop when it is the only linked device).
8. Register with MollySocket (3.1).

### 3.3 The Signal-iOS pieces for each step [V]

| Step | Signal-iOS symbol |
|---|---|
| 2 | `SignalServiceKit/Network/API/DeviceProvisioningService.swift` `DeviceProvisioningServiceImpl.requestDeviceProvisioningCode()` → `DeviceProvisioningCodeResponse.verificationCode` (request: `OWSRequestFactory.deviceProvisioningCode()`, `SignalServiceKit/Network/API/Requests/OWSRequestFactory.swift:140`). The primary's link-a-device flow uses it in `Signal/Provisioning/ProvisioningManager.swift:126`. Throws `DeviceLimitExceededError`. |
| 3 | `RegistrationIdGenerator.generate()` (`SignalServiceKit/Account/TSAccountManager/RegistrationIdGenerator.swift`); `OWSDeviceNames.encryptDeviceName(plaintext:identityKeyPair:)` (`SignalServiceKit/Devices/OWSDeviceNames.swift:21`) |
| 4 | `DeviceAttributes` (`Signal/Provisioning/DeviceAttributes.swift`, internal to the `Signal` target); `AccountAttributes.Capabilities(hasSVRBackups: false)` as in `ProvisioningCoordinatorImpl.makeDeviceAttributes` (`:475`) |
| 5 | `RegistrationIdentityManager.generateIdentity(signedBy:)` (`Signal/Registration/RegistrationIdentityManager.swift:25`) → `PreKeyManagerImpl.createPreKeysForRegistration(signedBy:)` (`SignalServiceKit/Axolotl/PreKeyManagerImpl.swift:179`) → `PreKeyTaskManager.createForRegistration` (`SignalServiceKit/Axolotl/PreKeyTaskManager.swift:72`), which only generates a random-id signed prekey and a last-resort Kyber prekey and returns them; storing happens in `persistFromRegistration` / `finalizePreKeysFromRegistration`. So it is side-effect free for the primary [V code]. Identity keys: `OWSIdentityManager.identityKeyPair(for: .aci / .pni, tx:)` (`SignalServiceKit/Messages/OWSIdentityManager.swift:330`) returns `ECKeyPair?`; pass `.identityKeyPair` (`SignalServiceKit/Cryptography/ECKeyPair.swift:12`) to `generateIdentity(signedBy:)` and `encryptDeviceName`. |
| 6 | `ProvisioningRequestFactory.verifySecondaryDeviceRequest(verificationCode:aci:aciPreKeyBundle:pniPreKeyBundle:authPassword:attributes:apnRegistrationId: nil)` (`Signal/Provisioning/ProvisioningRequestFactory.swift:12`; sets `.registration((aci, password))` auth) and the response handling in `ProvisioningCoordinatorImpl.Service.makeVerifySecondaryDeviceRequest` (`Signal/Provisioning/ProvisioningCoordinatorImpl+Service.swift:21`), which maps 409/411 to `obsoleteLinkedDevice` / `deviceLimitExceeded` and returns `deviceId`. |
| 7 | iOS handles a 409 mismatched-devices answer by fetching prekeys itself (`MessageSender`); [U] whether the Molly "only linked device" loop exists on iOS. Refresh the device list after linking: `OWSDeviceService.refreshDevices()` (`SignalServiceKit/Devices/OWSDeviceService.swift:91`). |
| remove | `GET/DELETE v1/devices/<id>` in `OWSDeviceService.swift:275,285`; the device shows in Linked Devices as "MollySocket" and the user can unlink it there. |

New file: `Signal/Vernam/MollySocketLinker.swift` (in the `Signal` target, because
`ProvisioningRequestFactory` and `DeviceAttributes` are internal there). It returns
`(aci, deviceId, password)`, stores them in the keychain (`SSKKeychainStorage`, service
`vernam.mollysocket`), and posts them to the user's MollySocket URL. Guard: only when
`tsAccountManager.registrationState(tx:).isPrimaryDevice == true`; a linked Vernam iPhone gets
its MollySocket device from the user's primary (for example Molly on Android) and only needs the
endpoint URL (section 4).

Pad accounting: the MollySocket device receives every envelope copy but never decrypts. With the
SPEC 3 carrier the same `DataMessage` goes to every device, so no pad bytes are spent per device.

---

## 4. Our APNs registration (apns-gateway) and the NSE fetch flow

### 4.1 Token path [V]

- `Signal/AppLaunch/AppLifecycleManager.swift:1749` `didRegisterForRemoteNotifications(deviceToken:)`
  → `PushRegistrationManager.didReceiveVanillaPushToken(_:)` (`Signal/Notifications/PushRegistrationManager.swift:113`).
- `PushRegistrationManager.requestPushTokens(forceRotation:timeOutEventually:)` (`:64`) calls
  `UIApplication.shared.registerForRemoteNotifications()` and returns the hex token. On the
  simulator with production service it throws `pushNotSupported` (`:71-75`).
- `didFailToRegisterForRemoteNotifications` substitutes a 32-zero-byte token in `DEBUG` (`:1772`).
- The token is stored in `Preferences.setPushToken` (`SignalServiceKit/Util/Preferences.swift:242`).

### 4.2 Fork change: register with the gateway (SPEC 6)

New `Signal/Vernam/VernamPushRegistrar.swift`, called from `SyncPushTokensJob.run` in place of
`updatePushTokens`:
1. `POST https://<gateway>/v1/register {"apns_token": <hex>, "topic": <app bundle id>,
   "environment": "sandbox"|"production"}` → `{endpoint, delete_token}`. The environment is
   `sandbox` for Debug/dev-signed builds and `production` for TestFlight/App Store (APNs rejects
   a mismatch; research 06 risk 8). Read it from the signed `aps-environment` value at build
   time (an Info.plist key set per config) rather than guessing at run time.
2. Store `endpoint` and `delete_token` in the keychain (`vernam.push`).
3. If the token changed: `DELETE /v1/register/<id>` with the old `delete_token`, register the new
   one, and re-`POST` the new `endpoint` to MollySocket (`ping: true`). `<id>` is the last path
   segment of `endpoint` (`https://<host>/push/<id>`). The gateway accepts the token as
   `Authorization: Bearer <delete_token>` or as a JSON body `{"delete_token": "..."}`; register
   answers `201` [V `services/apns-gateway/src/lib.rs:113-118, 283-305`, uncommitted work in
   progress on 2026-12-06; re-check before coding against it].
4. A settings row "Background delivery" (Settings > Notifications,
   `NotificationSettingsViewController.swift`) shows: gateway URL, MollySocket URL and status.
   (The hosted mode and its consent screen were removed on 2026-12-11: no hosted MollySocket.)

### 4.3 The NSE fetch flow [V `SignalNSE/NotificationService.swift`]

`didReceive(_:withContentHandler:)` (`:83`) → `_didReceive` (`:101`):
1. Low-disk check; `globalEnvironment.setUpDatabase` (keychain DB key; `KeychainError.notAllowed`
   before first unlock → a "DB not available" notification once).
2. `setUpLocalIdentifiers`; ignores the `verificationCodeRequested` push.
3. `APNSRotationStore.didReceiveAPNSPush` (marks the token healthy).
4. `fetchAndProcessMessages` (`:209`): skips if `appExpiry.isExpired`; optional proxy;
   `DependenciesBridge.shared.backgroundMessageFetcherFactory.buildFetcher()`
   (`SignalServiceKit/Messages/BackgroundMessageFetcher.swift`) opens the authenticated socket as
   the real device, drains the queue, decrypts, and posts local notifications through
   `NotificationPresenter` (from `MessageReceiver`, `SignalServiceKit/Messages/MessageReceiver.swift:1815`).
5. Returns a content with only `badge` set; `serviceExtensionTimeWillExpire` (`:182`) returns
   empty content.

This flow needs no change to wake on a gateway push: the gateway payload
`{"aps":{"alert":{"loc-key":"NEW_MESSAGE"},"mutable-content":1}}` starts the same NSE.

Changes needed:
- **No filtering entitlement:** returning empty content does not hide the alert. iOS shows the
  content the NSE returns (or the original if the NSE fails) [U exact behaviour of an empty
  content without the entitlement]. Plan: in `fetchAndProcessMessages`, when Vernam is built
  without filtering, return a generic content (title app name, body "New message") **and**
  suppress the separate local notification for the same message, or return the first decrypted
  message's notification content as the NSE result. Pick one in the carrier spike; do not show two.
- Add `"NEW_MESSAGE" = "New message";` to `Signal/translations/en.lproj/Localizable.strings`
  (and the NSE bundle) so the fallback alert is readable. Signal's own key is `APN_Message` =
  "You may have new messages" (`Localizable.strings:224`); the gateway could send `APN_Message`
  instead and need no string change (a SPEC 6 note for the gateway owner).
- Vernam envelopes are **not** decrypted in the NSE in v0: attachment downloads run only in the
  main app (`AttachmentDownloadManagerImpl.beginDownloadingIfNecessary`, guard
  `CurrentAppContext().isMainApp`, `SignalServiceKit/Messages/Attachments/V2/Downloads/AttachmentDownloadManagerImpl.swift:515`),
  and SPEC 2.3 puts the wrap keys under `kSecAttrAccessibleWhenUnlockedThisDeviceOnly`, which a
  locked phone's NSE cannot read. The notification shows the carrier body ("🔒 Vernam message"),
  which leaks nothing. Decrypt on next foreground (section 5.3).
- NSE budget: ~30 s (code comment) and a memory limit that Apple does not publish (~24 MB is a
  community figure) [U].

---

## 5. Send and receive paths, and the Vernam hook points (SPEC 3)

SPEC 3 carrier: a normal `DataMessage` whose body is replaced; the envelope rides as an attachment
with `contentType = "application/vnd.vernam.otp"` and body `"🔒 Vernam message"`.

### 5.1 Text send path [V]

1. `Signal/ConversationView/ConversationViewController+ConversationInputToolbarDelegate.swift:86`
   `tryToSendTextMessage(_:updateKeyboardState:untrustedThreshold:)` → (edit) `ThreadUtil.enqueueEditMessage`
   or (new) `ThreadUtil.enqueueMessage(body:thread:quotedReplyDraft:linkPreviewDraft:...)`.
2. `SignalUI/Sending/ThreadUtil+SignalUI.swift:13` `enqueueMessage(body:attachments:...)`: on
   `enqueueSendQueue`, prepares oversize text, link preview, `SendableAttachment.forSending`,
   quoted reply; then `UnpreparedOutgoingMessage.build(...)` (`:184`) builds a
   `TSOutgoingMessage` with `unsavedBodyMediaAttachments`.
3. `enqueueMessageSync` (`:133`): `unpreparedMessage.prepare(tx:)` (inserts the message and its
   attachments) → `messageSenderJobQueue.add(...)`.
4. `SignalServiceKit/Messages/MessageSender.swift:377` `sendMessage(_:)` uploads attachments,
   then per recipient builds the plaintext with
   `TSOutgoingMessage._buildPlaintextData(inThread:tx:)` (`SignalServiceKit/Messages/Interactions/TSOutgoingMessage.swift:342`)
   → `contentBuilder` → `buildDataMessage` (`TSOutgoingMessage.m:514`) →
   `_dataMessageBuilder(thread:tx:)` (`TSOutgoingMessage.swift:353`). The body is set at `:378-385`,
   attachments at `:437-444`, quote at `:447-458`, link preview at `:466-473`.
5. The sync transcript to our own linked devices reuses the same proto
   (`_buildSyncTranscriptMessage`, `:499`).

**Key constraint:** `_buildPlaintextData` runs again on every retry and resend (and the
`MessageSendLog` replays stored plaintext). Pad encryption must therefore happen **once, at
enqueue time**, never in the proto builder; otherwise each retry spends new pad bytes.

### 5.2 Hook points: send

| # | Hook | Change |
|---|---|---|
| S1 | `SignalUI/Sending/ThreadUtil+SignalUI.swift:24-53` (inside `enqueueSendQueue`, before `UnpreparedOutgoingMessage.build`) | If the thread is a `TSContactThread` with an active pad and the user chose pad protection: call the FFI `encrypt(kind: text, plaintext)` once → envelope bytes; append a `SendableAttachment` whose data source has MIME `application/vnd.vernam.otp`, no filename, no caption; keep the real `messageBody` for the local record. Block link previews and edits for this message. |
| S2 | `TSOutgoingMessage._dataMessageBuilder` (`TSOutgoingMessage.swift:378`) | If the message has a Vernam envelope attachment: `setBody("🔒 Vernam message")`, no `bodyRanges`; this keeps the plaintext body local only. The envelope attachment pointer is added by the normal attachment code at `:439`. |
| S3 | same function, quote (`:447`) → `QuotedReplyManager.buildProtoForSending` (`SignalServiceKit/Messages/Interactions/Quotes/QuotedReplyManager.swift:934`, text at `:974`) | A reply that quotes a Vernam message must not send the quoted plaintext: send the carrier text instead. |
| S4 | link preview (`:466`), contact share, sticker, poll (`pollMessageManager.buildProtoForSending`, `TSOutgoingMessage.swift:719`) | Not allowed on a Vernam message in v0 (they would leak plaintext metadata). Enforce at S1. Polls and stickers are sent from their own composer paths, not through S1: hide those composer entries in a pad-protected thread [U exact entry points]. |
| S5 | edits: `EditManagerImpl.validateCanSendEdit` (`SignalServiceKit/Messages/Edit/EditManagerImpl.swift:169`) | Refuse edits of Vernam messages (an edit carries a new plaintext body). |
| S6 | attachments: `SignalUI/Attachments/SendableAttachment.swift:16` / `forSending` | Pad-protected attachment (SPEC 2.9): encrypt the whole file into one `B_*` envelope, send the envelope as the attachment with the Vernam MIME, and put the original MIME and filename **inside** the encrypted block (a SPEC gap, see below). Signal-only above 16 MiB. Label each item in the attachment approval UI. |

Group threads: v0 is two-party, so S1 applies only to `TSContactThread`.

### 5.3 Receive path [V]

1. `MessageReceiver.handleIncomingEnvelope(request:dataMessage:registeredState:tx:)`
   (`SignalServiceKit/Messages/MessageReceiver.swift:1030`) → validates body attachments
   (`MessageBodyAttachmentLimits.validateMessageBodyProtos`, `:1602-1609`) → `TSIncomingMessageBuilder`
   (`:1614`) → inserts the message, then `attachmentManager.createAttachmentPointer(...)` per body
   attachment (`:1688`).
2. `attachmentDownloadManager.enqueueDownloadOfAttachmentsForMessage(message, tx:)` (`:1814`) and
   `notificationPresenter.notifyUser(forIncomingMessage:...)` (`:1815`). Edits go through
   `handleMessageEdit` (`:2363`).
3. Downloads (main app only) pass `isDownloadBlockedByAutoDownloadSettings`
   (`AttachmentDownloadManagerImpl.swift:1638`); priority `.userInitiated` bypasses it.

### 5.4 Hook points: receive

| # | Hook | Change |
|---|---|---|
| R1 | `MessageReceiver.swift:1814` | If a body attachment has MIME `application/vnd.vernam.otp`: enqueue its download at `.userInitiated` priority (bypasses auto-download settings), so the envelope always arrives. |
| R2 | download completion in `AttachmentDownloadManagerImpl` (after the stream is validated) | Call FFI `decrypt(envelope)`. On success: write the plaintext body to the `TSIncomingMessage` (an edit-like body update in the same transaction, `databaseStorage.touch(interaction:)` to reload the view) or to a Vernam side table keyed by `interaction.uniqueId`, then delete the envelope attachment. On a SPEC 2.7 reject: keep the carrier text and show the reason (unknown pad, replay, MAC failure). An exact duplicate (same pad_tag, region, offset, tag) from a Signal resend is a silent duplicate, not an alert. |
| R3 | `MessageReceiver.handleMessageEdit` (`:2363`) | Ignore edits targeting a Vernam message. |
| R4 | Notification text (`NotificationPresenter`) | Leave as the carrier body. Never post plaintext from the pad layer to a notification while locked. |

Local sent copies keep the plaintext body in Signal's SQLCipher DB, as Signal already does. Pad
bytes are punctured after use (SPEC 2.3), so the sender cannot re-decrypt its own envelope.

---

## 6. How an unknown attachment content type renders [V]

- `Signal/ConversationView/Components/CVComponentState.swift:1354-1424`: body attachments are
  fetched; `buildMediaAlbumItems` (`:1789`) accepts only visual media
  (`contentType.isVisualMedia` or `MimeTypeUtil.isSupportedVisualMediaMimeType`); otherwise the
  single attachment goes to `buildNonMediaAttachment` (`:1924`), which sends audio to the audio
  component and **everything else to `genericAttachment`** (`:1938`).
- `Signal/ConversationView/Components/CVComponentGenericAttachment.swift` draws a file card (icon,
  filename or a generic label, size, download state); tapping it opens QuickLook / share. Pointer
  states that cannot download use `CVComponentUndownloadableAttachment.swift`.
- So an official Signal-iOS client shows "🔒 Vernam message" plus a file card for an unnamed
  `application/vnd.vernam.otp` file. [U] what official Android and Desktop show (SPEC 3 spike).

Fork change: in `CVComponentState` before `buildNonMediaAttachment`, skip a Vernam envelope
attachment (it is transport, not content), and render the decrypted body through the normal
`CVComponentBodyText`. If not yet decrypted, show the carrier text plus a "Decrypting" or error
state.

---

## 7. UI insertion points [V]

- **Conversation settings, pad screen:** `Signal/src/ViewControllers/ThreadSettings/ConversationSettingsViewController+Contents.swift`
  `updateTableContents` (`:30`); the main section adds rows at `:52-56`. Add
  `addVernamPadItemIfNecessary(to: mainSection)` next to `addSafetyNumberItemIfNecessary`
  (`:482`, guard `!thread.isNoteToSelf, !isGroupThread`). It pushes a new
  `Signal/Vernam/PadStatusViewController.swift` (`OWSTableViewController2`): pad id, entropy grade,
  bytes left per region, "Make pad" (section 8), "Transfer pad" (QR: `Signal/QRCodes/QRCodeGenerator.swift`,
  scan: `SignalUI/ViewControllers/ScanQRCodeViewController.swift` `QRCodeScanViewController`),
  verification words (SPEC 5), "Retire pad".
- **Message lock badge:** `Signal/ConversationView/Components/CVComponentFooter.swift`. Its
  `State` (`:47-63`) already has flags (`displayEditedLabel`, `isPinnedMessage`) and the renderer
  already draws a lock (`smsLockIconView`, `:229-233`) for SMS restored from backup. Add
  `isVernamProtected: Bool` to `State`, set it in `buildState` (`:472`), and draw a lock icon in
  `innerViews` the same way. Optional per-attachment label in `CVComponentGenericAttachment` /
  `CVComponentBodyMedia`.
- **Composer toggle:** `Signal/ConversationView/ConversationInputToolbar.swift` (a lock button
  next to the send button) whose state reaches S1.

---

## 8. Camera Bayer RAW capture as a screen

Probe: the author's unpublished `otp-entropy/ios-probe/Sources` (`Probe.swift` 372 lines, `Runner.swift`,
`Suite.swift`, `App.swift`; XcodeGen `project.yml`, iOS 18, SwiftUI). What to reuse [V]:
- `RawCamera` (`Probe.swift:46`): `AVCaptureSession` + `AVCapturePhotoOutput`;
  `backWide()` = `.builtInWideAngleCamera` back; `configure(_:)` (preset `.photo`);
  `bayerFormats()` = `availableRawPhotoPixelFormatTypes.filter(AVCapturePhotoOutput.isBayerRAWPixelFormat)`;
  `lockExposure(seconds:iso:)` (`setExposureModeCustom`, focus locked, polls until the device
  reports the values, 2 s timeout; it does not await the completion handler because that hung);
  `capture(raw:timeout:)` with `AVCapturePhotoSettings(rawPixelFormatType:)`,
  `photoQualityPrioritization = .speed`, max photo dimensions; delegate continuations keyed by
  `uniqueID`.
- `StepWriter.add` (`Probe.swift:294`): reads `photo.pixelBuffer` (plane 0, `UInt16` samples,
  `bytesPerRow`), EXIF `ExposureTime` and `ISOSpeedRatings`, and checks they match the request.
- Do **not** port the `IOHID` temperature code (`Probe.swift:170-270`): it `dlopen`s private
  symbols. App Store review would reject it.

What SPEC 4 needs that the probe does not record: the CFA pattern, black level and white level.
Read them from the DNG (`photo.fileDataRepresentation()`, tags `CFAPattern`, `BlackLevel`,
`WhiteLevel`) or from `photo.metadata` [U which keys AVFoundation exposes].

Screen: new `Signal/Vernam/PadCaptureViewController.swift`, pushed from the pad screen (section 7).
Flow: permission (Signal already has `NSCameraUsageDescription`, `Signal/Signal-Info.plist:85`;
reword it to mention entropy) → "cover the lens" instruction → `RawCamera` loop of disjoint frame
pairs → each frame's `CVPixelBuffer` plane is passed as `&[u16]` + width/height/CFA/levels/ISO/
exposure to the FFI (`vernam-entropy`), which returns per-block `(k, m, ε)` and health events →
a progress view (bytes of grade-0 pad so far) → the pad is written by `vernam-otp`. Keep frames in
memory only; never write them to disk (the probe writes `frames.u16`; the app must not). Signal's
own camera code (`Signal/src/ViewControllers/Photos/CameraCaptureSession.swift`) is for photos and
should not be reused; the probe's class is smaller and RAW-specific.

---

## 9. Bundling the Rust xcframework (UniFFI)

### 9.1 How LibSignalClient is consumed today [V]

All Swift Package Manager; there is no CocoaPods and no `Podfile` or `Makefile`.
- `Signal.xcworkspace/contents.xcworkspacedata` contains `Signal.xcodeproj`, the local package
  `BinaryDependencies`, and `ThirdParty/blurhash`.
- `BinaryDependencies/Package.swift`: products `LibSignalFfi` and `LibRingRTCFfi`, each a
  `.binaryTarget(url:checksum:)` zip from `build-artifacts.signal.org`
  (`libsignal-client-ios-build-v0.108.8.xcframework.zip`, `ringrtc-ios-build-v2.77.0.xcframework.zip`);
  RingRTC can point at a local path via env `SIGNAL_RINGRTC_FFI_XCFRAMEWORK`.
- The Swift wrapper is the remote package `https://github.com/signalapp/libsignal` @ `0.108.8`
  (`XCRemoteSwiftPackageReference "libsignal"` in the pbxproj); its `Package.swift` has a
  `.systemLibrary(name: "SignalFfi", path: "swift/Sources/SignalFfi")` (a `module.modulemap` +
  `signal_ffi.h`) and the `LibSignalClient` target.
- The `SignalServiceKit` framework target links `LibSignalFfi`, `LibSignalClient`,
  `SignalRingRTC`, `LibRingRTCFfi` (pbxproj `packageProductDependencies`); app, NSE and share
  extension link `LibSignalClient`. The xcframework slices are static libraries:
  `ios-arm64/libsignal_ffi.a` and `ios-arm64_x86_64-simulator/libsignal_ffi.a` [V, in
  `SourcePackages/artifacts/binarydependencies` after package resolution]. RingRTC's Swift
  wrapper is also a remote package (`https://github.com/signalapp/ringrtc` @ `2.77.0`), and its
  FFI is a Rust static library (`libringrtc.a`). The `MobileCoin-Swift` package adds a third one,
  `LibMobileCoin.xcframework` (`libmobilecoin.a`, Rust) [V, `SourcePackages/artifacts/mobilecoin-swift`].
  So **three** Rust staticlibs already link into the app; `vernam-ffi` would be the fourth.

### 9.2 Plan for `vernam-ffi`

1. In the core repo (`vernam`): build `vernam-ffi` as `staticlib` for `aarch64-apple-ios`,
   `aarch64-apple-ios-sim`, `x86_64-apple-ios` (the generic simulator build compiles x86_64 too
   [B]); `lipo` the two simulator slices; `xcodebuild -create-xcframework -library ... -headers
   ...` → `VernamFfi.xcframework` (UniFFI-generated header + `module.modulemap` named
   `VernamFfiFFI` or similar); `uniffi-bindgen generate --language swift` → `Vernam.swift`.
   A script `crates/vernam-ffi/build-ios.sh` owns this.
2. In the fork: a local package `VernamKit/Package.swift` with
   `.binaryTarget(name: "VernamFfi", path: "VernamFfi.xcframework")` (path overridable by env
   `VERNAM_FFI_XCFRAMEWORK`, as `BinaryDependencies` does for RingRTC) and a Swift target
   `VernamKit` holding the generated `Vernam.swift`. Add `VernamKit` to
   `Signal.xcworkspace/contents.xcworkspacedata` as a `FileRef`, and add the product to the
   `SignalServiceKit` target's frameworks (so the app, NSE and share extension all get it through
   SSK). For releases, publish the zip with a checksum and switch to `url:checksum:`.
3. Risk [U]: duplicate Rust runtime symbols when a fourth Rust staticlib joins `libsignal_ffi.a`,
   `libringrtc.a` and `libmobilecoin.a`. Precedent says it works; if the link fails, build
   `vernam-ffi` as a dynamic framework instead.
4. `SWIFT_VERSION = 5.0` (set per target in the pbxproj, 8 configs) and `-warnings-as-errors`
   (`OTHER_SWIFT_FLAGS` in `Config/Project.xcconfig`, with `GCC_TREAT_WARNINGS_AS_ERRORS = YES`)
   apply to the generated Swift if it is compiled in a project target. A local SPM package
   (`VernamKit`) does not inherit the project's xcconfig, so this matters only if the generated
   file is added to `SignalServiceKit` directly [U whether Xcode passes the flags to local packages]; generate with a UniFFI version whose output compiles warning-free, or add
   `// swiftlint:disable` and per-file flags in `VernamKit` only.
5. The `KeyVault` callback (SPEC 2.3) is a UniFFI callback interface implemented in Swift over
   the Keychain (`kSecAttrAccessibleWhenUnlockedThisDeviceOnly`, service `vernam.wrap`, items
   deleted with `SecItemDelete`). Pad and state files live in the App Group container with
   `NSURLIsExcludedFromBackupKey = true` and `FileProtectionType.complete`.

---

## 10. AppExpiry (90 days) [V]

- `SignalServiceKit/Util/AppExpiry.swift`: `defaultExpirationInterval = 90 * .day` from
  `buildDate` (`:182-186`). Modes `default`, `immediately`, `atDate`.
  `setHasAppExpiredAtCurrentVersion` on HTTP **499** (`appExpiredStatusCode`, `:13`) from
  `SignalServiceKit/Network/API/HTTPUtils.swift:60-63`, `OWSUrlSession.swift:361-367` and the
  chat socket (`OWSChatConnection.swift:668`). Remote expiry from remote config
  `minimumVersions` (`SignalServiceKit/Environment/RemoteConfigManager.swift:1299-1300, 1322`),
  only earlier than the default.
- `buildDate` comes from `Info.plist` `BuildDetails.Timestamp` (`SignalServiceKit/Util/AppVersion.swift:235-245`),
  which the build phase "Run Script: update_plist_info" (`Scripts/update_plist_info.sh`) writes
  **only for the `App Store Release` configuration**. Other configs fall back to `Date()` at
  launch, so Debug/Testable builds never expire locally.
- UI: `Signal/src/views/ExpirationNagView.swift`, chat-list reminders
  (`ChatListViewController+Reminders.swift`), conversation bottom bar
  (`ConversationViewController+BottomBar.swift`); the NSE stops fetching when expired
  (`NotificationService.swift:210`).
- User agent sent to Signal: `Signal-iOS/<CFBundleShortVersionString>.<build> iOS/<ver>`
  (`SignalServiceKit/Network/HttpHeaders.swift:151-152`).

Policy for Vernam: keep AppExpiry unchanged. It protects users from a client the server will
refuse (499) anyway, and the server, not the client, is the real gate. Ship a rebased build at
least every 6-8 weeks (TestFlight builds also expire after 90 days). Keep `CFBundleShortVersionString`
equal to the upstream version we are based on, so the version Signal's server sees is a real one.
[U] whether Signal-Server gates on the User-Agent beyond 499.

---

## 11. Build

Toolchain: `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer`, Xcode 26.2 (`17C52`),
iPhoneSimulator SDK 26.2 (`23C53`). Upstream pins `.xcode-version` = `Xcode 27.2` and CI uses an
`xcode-27-xlarge` runner; we must not use the installed 27 beta
(`/Applications/Xcode-27.0.0-Beta.5.app`).

`BUILDING.md` steps (upstream): clone, open `Signal.xcworkspace`, set the Team on every target,
turn off Push Notifications / Apple Pay / Communication Notifications / Data Protection, keep
Background Modes and App Groups, set `SIGNAL_BUNDLEID_PREFIX`. There is **no `make dependencies`
any more**: no `Makefile`, no CocoaPods; dependencies are SPM packages that `xcodebuild` resolves.

### 11.1 Simulator build attempts on 2026-12-06 [B]

Command (from `vernam-ios`, unmodified upstream `bfac545b7c`, no signing):

```sh
DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer xcodebuild \
  -workspace Signal.xcworkspace -scheme Signal -configuration Debug \
  -destination "generic/platform=iOS Simulator" \
  -derivedDataPath <scratch>/dd CODE_SIGNING_ALLOWED=NO build
```

Results, in order (logs `vios/build*.log`, not published):

1. **Package resolution works.** `xcodebuild -list` resolves all SPM packages and downloads the
   binary artifacts (`LibSignalFfi`, `LibRingRTCFfi`, `LibMobileCoin`, `WebRTC`).
2. **Fails: missing Metal Toolchain** (exit 65): `error: cannot execute tool 'metal' due to missing
   Metal Toolchain`. Fix, once per box: `xcodebuild -downloadComponent MetalToolchain` (704.6 MB;
   it installed `Metal Toolchain 17C7003j`).
3. **Fails: a warning becomes an error under Xcode 26.2** (exit 65):
   `SignalUI/ViewControllers/ModalActivityIndicatorViewController.swift:155:31: error: constant
   'delay' inferred to have type '()'`. This is a warning promoted by `-warnings-as-errors`
   (`Config/Project.xcconfig`). Workaround for a local check only:
   `'OTHER_SWIFT_FLAGS=$(inherited) -no-warnings-as-errors'` on the command line (this keeps the
   per-target `-DTESTABLE_BUILD` flags).
4. **Fails: the `Signal` app target needs the iOS 27.1 SDK** (exit 65, with the step-3 workaround):
   `Signal/src/ViewControllers/HomeView/Chat List/ChatListViewController.swift:694:27: error: value
   of type 'UIBarButtonItem' has no member 'axisBehavior'` (inside `if #available(iOS 27.1, *)`).
   `HomeTabBarController.swift:1416` uses another 27.1 API (`reservedRegions(kind: .division)`) and
   will fail the same way. `#available` does not help: the symbol must exist in the SDK at compile
   time. Before the stop, `SignalServiceKit.framework` was compiled and linked for arm64 and x86_64
   simulator; the `SignalUI`, `SignalNSE` and `SignalShareExtension` binaries were not produced.

**Conclusion: upstream `bfac545b7c` does not build with Xcode 26.2.** It needs an Xcode with the
iOS 27.1+ SDK (upstream pins `Xcode 27.2` in `.xcode-version`). The installed
`Xcode-27.0.0-Beta.5` was not tried; it very likely lacks the 27.1 symbols too [U]. Options:

- **A (recommended):** install Xcode 27.2 when it is released (non-beta), and build with it. The
  "never a beta for external testers" rule is then met automatically.
- **B:** pin the fork to an older upstream tag that builds with Xcode 26.2 (one before the
  iOS 27.1 code arrived) [U which tag]. This costs a rebase later.
- **C:** a fork patch that wraps the two 27.1 call sites in `#if compiler(>=6.3)` or a similar
  SDK check [U which compiler version ships the 27.1 SDK]. Small, but it is a fork change that
  every upstream merge must keep.

Not run, therefore not verified: a full app link, an Archive / App Store build, any signed build,
the `vernam-ffi` xcframework, and the app running in a simulator (booting one is out of scope).

---

## 12. Open items and unverified claims (critic pass, 2026-12-06)

Checked against the source on 2026-12-06: every file path and line number in sections 1-10 was
read in the fork (or the libsignal SPM checkout, the probe, the Molly fork, the gateway). Lines
that were wrong were fixed in place. What remains open:

1. **Build:** section 11.1. No complete build exists; the Xcode choice blocks every later step.
2. **Captcha registration with no push token** (2.3 step 1) [U]. It is the riskiest assumption in
   the iOS plan: test it on a real phone before writing other code.
3. **Signal's gRPC `SetPushToken` vs `fetchesMessages`** (2.2) [U]. The fork never calls it, so
   this matters only for an install that once uploaded a token.
4. **NSE alert behaviour without the filtering entitlement** (4.3) [U]. The upstream comment in
   `serviceExtensionTimeWillExpire` says that with no NSE result "the OS will present whatever the
   raw content of the original notification is", so on timeout our user sees the gateway's
   `NEW_MESSAGE` alert. That is acceptable, but the string must be localized (4.3).
5. **Apple entitlement policy** (1.3): carrier-constrained, `wifi-aware`, communication
   notifications and hardened-process keys are [U] for a normal paid team.
6. **Molly's "only linked device" send loop on iOS** (3.3 step 7) [U].
7. **Vernam send-time hooks for polls and stickers** (5.2 S4): the composer entry points are not
   located yet.
8. **DNG/metadata keys for CFA pattern and black/white level** (section 8) [U].
9. **The apns-gateway API** used in 4.2 is uncommitted work in progress; re-read
   `services/apns-gateway/src/lib.rs` before coding against it.

---

## 13. Phase 2 foundation (2026-12-06) [B]

### 13.1 Base: release tag `8.39.1.2043`, not upstream main

Upstream main (`bfac545b7c`, 8.40) needs the iOS 27.1 SDK (section 11.1). The two 27.1 call
sites came in on 2026-11-30: `d6e3c3ad6b` (`UIBarButtonItem.axisBehavior`,
`ChatListViewController.swift`) and `15e14f92fc` (`reservedRegions(kind: .division)`,
`HomeTabBarController.swift`). The only release tags that contain them are `8.40.0.2047` and
the `8.40.0.*-beta` tags. The newest release tag before them is **`8.39.1.2043`** (2026-12-01,
`6eb531d14f` "Feature flags for .production."). It is on a release branch, not on main (202
main commits are not in it). Its other `#available(iOS 27, *)` checks use no iOS 27 symbols.

Before the reset, `git log upstream/main..vernam` was empty: the branch had no Vernam commits.
`git reset --hard 8.39.1.2043` on `vernam`. Upstream merges: merge the next release tag that
builds with our Xcode (or move to main once Xcode 27.2 is released, option A in 11.1).

**Review base: the local tag `vernam-upstream-base` (= `8.39.1.2043`, `6eb531d14f`).** Diff the
fork with `git diff vernam-upstream-base..vernam`. Never use `git merge-base vernam upstream/main`
(`45372289a9`): the release tag is not on main, so that diff adds 11 upstream release commits
(fastlane notes, VideoTranscoding, every `Localizable.strings`) that look like Vernam changes.
Move the tag when an upstream release is merged. The tag is local (never pushed).

Under Xcode 26.2 the tag has exactly **one** warning in the whole app build, and
`-warnings-as-errors` makes it the one error: `ModalActivityIndicatorViewController.swift:155`
(`async let delay` inferred as `()`). The fork fixes it with an explicit `: Void`
(commit `2046b895c7`), so the upstream warnings-as-errors setting stays on and no command-line
override is needed.

### 13.2 What the fork has now (branch `vernam`)

| Commit | Change |
|---|---|
| `2046b895c7` | The Xcode 26.2 warning fix above. |
| `933b761084` | Rebrand (1.2 option 1): `SIGNAL_BUNDLEID_PREFIX = im.vernam`, `SIGNAL_MERCHANTID`, `DEVELOPMENT_TEAM` (empty, `TODO(andrew)`) moved to `Config/Project.xcconfig`. Built ids: `im.vernam.signal`, `im.vernam.signal.SignalNSE`, `im.vernam.signal.shareextension`; App Group `group.im.vernam.signal.group`; keychain group `$(AppIdentifierPrefix)im.vernam.signal` (changed 2026-12-10: prefix im.vernam -> chat.vernam; the built ids are now `chat.vernam.signal` and so on, with App Group `group.chat.vernam.signal.group`). `CFBundleDisplayName = Vernam` (`PRODUCT_NAME` stays `Signal`: it is the module name). Placeholder icon (a plain V in `Signal/AppIcons/AppIcon.icon`; the 10 alternate icons are still Signal's). Entitlements stripped as in 1.3 (filtering, unrestricted-voip, communication, carrier-constrained x2, associated-domains, in-app-payments, wifi-aware), each marked `<!-- VERNAM: removed ... -->`. Kept: `aps-environment`, data protection, iCloud KVS, hardened-process, App Groups, keychain groups. |
| `e24ed71276` | `VernamKit/` local package (9.2): `binaryTarget VernamFfiFFI` (path `VernamFfiFFI.xcframework`, gitignored, env `VERNAM_FFI_XCFRAMEWORK` overrides) + Swift target `VernamFfi` (the committed UniFFI bindings). In the workspace, and a product dependency of `SignalServiceKit` only. `Scripts/vernam/sync-ffi.sh [--build]` runs `build-ios.sh` through `heavy.sh` and copies both. |
| `25c684933f` | `SignalServiceKit/Vernam/` (a synchronized group, so no pbxproj entry): `VernamKeyVault`, `VernamStorage`, `VernamLaunch`. Hooks: `AppLifecycleManager` (after `SyncPushTokensJob.run()`) calls `VernamLaunch.didFinishLaunching()`; `OutgoingDeviceTransferTask.buildManifest` filters Vernam paths. |

Code in `SignalServiceKit/Vernam/` must use `public import VernamFfi` when a public signature
names an FFI type: SSK refuses a public conformance to `KeyVault` through a plain `import`.

### 13.3 KeyVault on iOS

- Wrap keys: service `vernam.wrap`, account `w-<uuid>`, 32 bytes from `SecRandomCopyBytes`.
  Counters: service `vernam.counter`, account `c-<pad id hex>`, `u64` little-endian, raised only.
  All items `kSecAttrAccessibleWhenUnlockedThisDeviceOnly`, `kSecAttrSynchronizable = false`, in
  the first `keychain-access-groups` entry (as `SSKKeychainStorage`; the NSE shares it).
- **No hardware rollback counter on iOS.** `readCounter` returns the Keychain counter (a missing
  item is 0), not `nil` as the FFI doc comment says for iOS. It rolls back together with the
  Keychain (an encrypted backup restored to the same phone), so it only catches a rollback of
  the pad files alone and the crash window before `advanceCounter`. Real rollback detection on
  iOS relies on the peer's `ACK` (SPEC-v0 2.8). Therefore `VernamLaunch` marks every pad due for
  an `ACK` on each launch, and `launchAcks(for:)` builds one `ACK` per peer fixed region plus
  `takePendingControls()`. The carrier stage must send them. Per-slab `RES` ACKs are not built:
  the FFI does not list the peer's slabs.
- Keychain items survive an app uninstall on iOS. Orphaned wrap keys after a reinstall seal
  nothing that still exists; a cleanup pass is an open item. `forgetCounter(padId:)` removes a
  shredded pad's counter.

### 13.4 Backups

- Pads live in `<App Group>/Vernam/pads/<pad id hex>/`. `VernamStorage.prepare()` sets
  `FileProtectionType.complete` and `isExcludedFromBackup` on the root and on every item below
  it (through `OWSFileSystem.protectFileOrFolder`). It runs once the app is active (a `.complete`
  file cannot be touched while locked).
- Signal's own exports: device transfer copies a fixed folder list (`Attachments/`, avatars,
  stickers, ...), which never included `Vernam/`; the `VERNAM:` filter guards a future change.
  Message backups export database rows and attachments only. Rule: store nothing Vernam-related
  in the database or in `UserDefaults.standard` (device transfer copies standard defaults).

### 13.5 Build result

Step 0 on a fresh clone (or after `git clean -fdx`): `Scripts/vernam/sync-ffi.sh --build`. The
xcframework is gitignored, and without it package resolution of the whole workspace fails;
`VernamKit/Package.swift` then stops with that instruction.

```sh
cd vernam-ios
Scripts/vernam/sync-ffi.sh --build   # step 0, once per clone or FFI change
../vernam/scripts/heavy.sh env DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer \
  xcodebuild -workspace Signal.xcworkspace -scheme Signal -configuration Debug \
  -destination "generic/platform=iOS Simulator" -derivedDataPath <scratch>/dd -jobs 2 \
  CODE_SIGNING_ALLOWED=NO build
```

`** BUILD SUCCEEDED **`, exit 0, 0 warnings in fork sources. The app links (x86_64 + arm64
simulator). `SignalServiceKit` exports 147 `uniffi_vernam_ffi_*` symbols, so the fourth Rust
staticlib links next to libsignal, RingRTC and MobileCoin (risk 9.2.3 closed for the simulator).
`Info.plist` of the built products: `im.vernam.signal`, `im.vernam.signal.SignalNSE`,
`im.vernam.signal.shareextension`, display name `Vernam`. A clean build of `8.39.1.2043` with
`-no-warnings-as-errors` also succeeded before the changes. (Those are the ids of that build;
the prefix is now `chat.vernam` (changed 2026-12-10: prefix im.vernam -> chat.vernam).)

Not run, therefore not verified: a device (arm64 iPhoneOS) build, any signed build, the app in a
simulator, and the Keychain code at run time. No tests were added: the Keychain needs a signed
host app.

---

## 14. Phase 2 push (2026-12-06) [B build; U at run time]

> **Update 2026-12-09:** the push logic now lives in the shared core (`crates/vernam-push`,
> exposed as `PushMachine` through `vernam-ffi`; plan in `docs/research/15-push-architecture-2026-12-09.md`).
> Swift keeps only the URLSession transport (`VernamPushClients.swift`), the libsignal device link
> (`VernamMollySocketLinker.swift`), the APNs token, the Keychain store (service `vernam.push`) and the
> UI. The gateway is now `services/push-gateway` (APNs and FCM), hosted at `push.vernam.chat`,
> behind `VernamPushConfig.gatewayLive = false` until it sends real pushes.
>
> **Update 2026-12-11:** Vernam runs no hosted MollySocket (Andrew). It would hold every user's
> Signal linked-device credentials, and Cloudflare, which ends TLS for Vernam's hosts, would see
> them too. The hosted choice, `VernamHostedConsentViewController`, `enableHosted` and
> `hostedMollySocketURL` were removed; `check-push-contract.sh` now fails if they come back. The
> details below describe the earlier Swift-only design, hosted mode included, and are kept for
> history.

SPEC-v0 6 on the iOS side. Every change is behind `VernamPushConfig.neverUploadPushTokenToSignal`
(a computed `true`) or in new files. `Scripts/vernam/check-push-contract.sh` (no build) fails if a
hook goes missing, if any new `setPushToken(apns:` / `clearPushToken(` / `accounts/apn` call
appears, or (since 2026-12-11) if hosted-MollySocket code comes back.

### 14.1 No APNs token at Signal, `fetchesMessages = true`

| Hook (`// VERNAM:`) | Effect |
|---|---|
| `RegistrationCoodinatorShims.swift` `requestPushToken()` returns `nil` | No token in `POST /v1/verification/session` (no push challenge: captcha) and none in the register request, so `isManualMessageFetchEnabled = true`. |
| `ProvisioningCoordinatorImpl.getApnRegistrationId()` returns `nil` | A linked Vernam iPhone also registers with `fetchesMessages = true`. |
| `TSAccountManagerImpl.isManualMessageFetchEnabled` returns `true` | Account attributes always say `fetchesMessages`, also for a database from an install that once used Signal push. |
| `SyncPushTokensJob.run` | Calls `VernamPush.shared.apnsTokenDidSync(token)` instead of `updatePushTokens` (gRPC `Devices/SetPushToken`). `clearPushToken` is never called. The token is still recorded locally. |
| `PushRegistrationManager.requestPushTokens` | No `PKPushRegistry` (unrestricted-voip is stripped). |

### 14.2 The MollySocket device and the gateway (`SignalServiceKit/Vernam/Push/`)

- `VernamMollySocketLinker` (3.2 recipe, in SSK, not the `Signal` target): device code from
  `DeviceProvisioningServiceImpl`, 18-byte random password (base64), new registration ids, name
  "MollySocket" encrypted with the ACI identity key, then `PUT /v1/devices/link` with
  `.registration(aci, password)` auth and `fetchesMessages = true`, no `apnToken`. Prekeys
  (random-id signed + last-resort Kyber, ACI and PNI) are signed by the primary's identity keys
  with `SignedPreKeyStoreImpl.generateSignedPreKey` / `KyberPreKeyStoreImpl.generatePreKeyRecord`
  and are **not** stored: in 8.39.1 `PreKeyTaskManager.createForRegistration` persists keys into the
  primary's stores, so 3.3 step 5 does not hold on this base. After linking:
  `deviceService.refreshDevices()`. Primary only (`VernamPushError.notPrimary` otherwise).
- `VernamGatewayClient`: `POST /v1/register` (201 `{endpoint, delete_token}`; the endpoint must be
  on the gateway's scheme and host and end in `/push/<id>`), `DELETE /v1/register/<id>` with
  `Authorization: Bearer`; 404/410 on delete count as done.
- `MollySocketClient`: `GET /discover`, then `POST /` `{uuid, device_id, password, endpoint,
  ping: true}`; statuses `ok`, `forbidden`, `internal_error`, `invalid_uuid`, `invalid_endpoint`.
  Ephemeral `URLSession`, no redirects, https only (http to localhost in DEBUG).
- `VernamPush` (actor) `connect`: discover, register with the gateway unless the stored
  registration matches token/topic/environment, reuse the device only if it was given to this
  MollySocket, post to MollySocket; only after `ok` delete replaced registrations (earlier would
  make MollySocket see 404 and drop the account) and unlink replaced devices.
- **410:** the app never sees the gateway's 410; MollySocket does and marks the account
  `forbidden` for good. The app re-posts its connection on every token change and at most once a
  day at launch (`SyncPushTokensJob`); `forbidden` -> new gateway registration + new linked
  device + register again. Replaced devices are unlinked before every new link, so a MollySocket
  that always says `forbidden` cannot fill the device limit.
- State: one JSON item in the Keychain (service `vernam.push`, `AfterFirstUnlockThisDeviceOnly`,
  not synchronizable): mode, URLs, registration + delete token, device credentials, stale lists,
  consent date, last status. Nothing in the database or `UserDefaults.standard`.
- Turning push off deletes the registrations and unlinks the device this phone created
  (CONSENT.md promise).

### 14.3 UI

Settings > Notifications > "Background delivery" (`Signal/Vernam/VernamPushSettingsViewController.swift`,
hook in `NotificationSettingsViewController`): Off / My own server (MollySocket URL, optional
gateway URL) / Hosted by Vernam. Hosted opens `VernamHostedConsentViewController`, which shows
`Signal/Vernam/VernamHostedConsent.md` (a byte copy of `deploy/hosted/CONSENT.md`) below its
first `---`, renders `##`/`**`/`-`, and turns the last line into the three buttons; "Use my own
server" is the prominent default, and swiping the sheet away counts as it. English strings only.

### 14.4 NSE

`SignalNSE/Vernam/VernamNotificationContent.swift` + two hooks in `NotificationService.swift`.
Without the filtering entitlement the returned content is always shown, so: if this NSE run
posted notifications, the newest one becomes the push's content and its separate copy is
removed (each message shows once); otherwise a generic `NEW_MESSAGE` ("New message", added to
`en.lproj/Localizable.strings`, the same loc-key the gateway payload carries). The timeout path
returns the generic content instead of an empty one. [U] on a device: the delivered-notification
lookup, the dedup under parallel NSE runs, and what iOS shows for each case.

### 14.5 Config points (TODO(andrew))

- `VernamPushConfig.hostedMollySocketURL` and `defaultGatewayURL`: `nil` until deployed (`nil`
  hides hosted mode and makes the user type a gateway).
- `VernamPushConfig.apnsTopic` = `<prefix>.signal` (`chat.vernam.signal`): must be in the gateway's
  `allowed_topics`.
- `VERNAM_APNS_ENVIRONMENT` in `Config/Project.xcconfig` (Debug `sandbox`, others `production`) ->
  `VernamAPNSEnvironment` in `Signal/Signal-Info.plist`. A development-signed non-Debug build
  must override it in `Config/User.xcconfig`.
- APNs key, team id and `aps-environment` signing: still absent.

### 14.6 Not verified

No run time at all: no device, no simulator, no real MollySocket or gateway, no Signal server
(rules of this stage). In particular [U]: that Signal accepts the headless `PUT /v1/devices/link`
from the primary's own process and that the primary's next send includes the new device without a
409 loop (3.3 step 7); captcha registration with no token (12.2); NSE behaviour (14.4). A linked
(non-primary) Vernam iPhone cannot create the device and has no way yet to receive credentials from
its primary.

### 14.7 Commits and build

Fork commits on `vernam`: `b6633ba018` (SSK push module, xcconfig/Info.plist environment),
`c1e837a53b` (no token to Signal), `5b61c48e98` (settings + consent), `5cb2dff057` (NSE),
`17aaa2923d` (contract check). Build: the 13.5 command through `heavy.sh` -> `** BUILD SUCCEEDED **`,
exit 0, no warnings in Vernam files. The built `Signal.app` carries `VernamHostedConsent.md`,
`VernamAPNSEnvironment = sandbox` (Debug) and `"NEW_MESSAGE" = "New message"`. No tests were added
beyond `Scripts/vernam/check-push-contract.sh` (its negative control fails as expected).

---

## 15. Phase 2 carrier (2026-12-06) [B build; U at run time]

SPEC-v0 3 on the iOS side, as decided in `docs/carrier-decision.md`: text and control envelopes
ride in `DataMessage` field 22094. New code is in `SignalServiceKit/Vernam/Carrier/`; hooks are
marked `// VERNAM:`. Section 5 above describes the attachment carrier, which this stage does
not use (iOS sends no `B_*` envelope yet).

### 15.1 Send

| Hook | Effect |
|---|---|
| `ThreadUtil+SignalUI.swift` `enqueueMessage(body:...)` (S1) | `VernamOutgoing.prepareSend` runs once on `enqueueSendQueue`, before anything is stored. Chat with an active pad + text <= 2 KiB: `encryptText` -> `padProtected(envelope)`. With attachments: `signalOnly`. Text over 2 KiB or a pad error: `failed(reason)`. No link preview with a Vernam message. |
| same file, `enqueueMessageSync` | `VernamOutgoing.record` stores the label (and the envelope) in the insert transaction, before the send job can run. |
| `TSOutgoingMessage._buildPlaintextData` | `checkSendable` throws `VernamSendRefused` (not retryable, not an assertion) for a `failed` label, and for any message with a body in a pad chat that has no label: forward, notification reply and share extension fail closed instead of sending plaintext. |
| `-[TSOutgoingMessage buildDataMessage:transaction:]` | `vernam_finalizeDataMessage`: for `padProtected`, stub body, no body ranges, previews, contacts or attachments, quote text replaced by the stub, then serialize + append `tag(22094,2) len envelope` + parse again (`UnknownStorage.append` is `package`). Returns nil for `failed`. In a pad chat, a non-Vernam message's quote text is also replaced by the stub. This one hook covers the send, every retry and the sent transcript, always with the stored envelope (no new pad per retry). |
| `EditManagerImpl.validateCanSendEdit` | Refuses an edit of a Vernam message (S5). |

### 15.2 Receive

| Hook | Effect |
|---|---|
| `MessageReceiver.processFlaglessDataMessage`, after the body check | `VernamInbox.carrier(in:)` reads `unknownFields.data`. A control envelope (bucket byte `0x40` at header offset 22) is stored in the inbox and **no message** is created. A text envelope, or a malformed field (twice, wrong wire type), replaces the body with the stub. |
| same function, after the insert | `VernamInbox.didInsert`: label `pending` + inbox item (group thread or malformed field: label `failed`). In the main app, processing is scheduled after the commit. |
| `EditManagerImpl.checkForValidEdit` | An incoming edit of a Vernam message is ignored (R3). |

`VernamInbox.processPending()` (main app only, serial queue; on launch, on every
`OWSApplicationDidBecomeActive` and after each receive commit): `envelopePadTag` ->
`VernamPadRegistry` link -> the link's peer must be the sender -> `VernamPads.open` -> `decrypt`.
Text: `-[TSMessage vernam_updateWithBody:transaction:]` (new, in `TSMessage.m`; `body` has no
Swift setter) replaces the stub and the label becomes `padProtected`. A control message is applied;
on `rollbackDetected` the queued controls are sent. `Vault`/`Io`/`Closed`/`Internal` errors (a
locked phone) leave the envelope for the next run; every other error labels the message `failed`
with a short reason ("no pad on this device", "already opened (replay)", "failed
authentication (n/16)", ...). Then it sends the due launch ACKs (`VernamLaunch`).

**NSE:** the NSE runs the same receive code, so it only stores the envelope and the stub row. It
makes no FFI call and reads no pad file or Keychain item, so the NSE memory budget is not touched.
The notification shows "🔒 Vernam message", never plaintext (R4).

### 15.3 Storage

- Labels (`VernamMessageLabel`: `padProtected | pending | failed | signalOnly`, reason, outgoing
  envelope) and waiting envelopes are in Signal's `keyvalue` table, collections
  `VernamMessageLabel` and `VernamInbox`. **Deviation from 13.4** ("nothing Vernam-related in the
  database"): the NSE stores on a locked phone in the same transaction as the stub row, and the
  conversation view reads labels inside its read transaction; a `.complete` file allows neither.
  Only labels and ciphertext live there, never pad bytes, pad state or keys. A device transfer
  copies them; the new phone has no pad and labels stay as they were.
- Chat-to-pad links: `Vernam/links.json` (`VernamPadRegistry`: peer ACI, pad directory, pad tag),
  `completeUntilFirstUserAuthentication` so the send path can see a pad chat on a locked phone
  (`VernamStorage.prepare` now skips it when it applies `.complete`). The pad setup flow (not
  built yet) must call `VernamPadRegistry.link(peerAci:padId:)` after `PendingPad.confirm()`.
  Until then no chat has an active pad and every hook is a no-op.
- The label shows in the message footer, appended to the timestamp text
  (`CVComponentFooter.buildState`): "🔒 Pad", "🔒 Opening…", "⚠︎ Pad: <reason>", "Signal only".
  (Changed in section 16: "Pad" plus the lock icon.)

### 15.4 Deviations and limits

- **Control envelopes carry no body** (SPEC-v0 3 says every Vernam message has the stub body).
  Official clients drop an empty `DataMessage` silently (carrier decision 1(b)), so a peer's
  official linked Desktop shows nothing per ACK instead of a stub bubble. The Android receive hook
  must look for field 22094 before its empty-message drop.
- Vernam text is at most 2 KiB of UTF-8 on iOS (Signal's inline body). Longer text would use the
  oversize-text attachment and upload the plaintext as a Signal attachment. Received text up to
  the 16 KiB bucket is stored as the body as it is.
- Body ranges (mentions, styles) are not sent on a Vernam message.
- A crash after `decrypt` and before the body write loses that message: the pad range is
  consumed, the next run gets `Replay` and labels it "already opened (replay)". (Section 17: a
  background task now covers the suspension case; a kill in that window still loses it.)
- Sent transcripts of my own Vernam messages from another linked device show the stub
  (v0: one sending device per party).
- The fork's `VernamKit` bindings predate `e145b36` (`destroy` -> `shred`). No carrier code calls
  either; run `Scripts/vernam/sync-ffi.sh --build` before the pad UI uses it.

### 15.5 Tests and build

`Scripts/vernam/test-carrier.sh` compiles `VernamCarrierWire.swift` (Foundation only) with
`Scripts/vernam/tests/main.swift` for macOS and runs 13 checks: the tag bytes `F2 E4 0A`, round trip
through every wire type, a 16 KiB envelope, absent, a duplicate field, a wrong wire type, a
truncated length, and control routing (also on a `Data` slice). A mutated copy (duplicate check
and bucket offset broken) fails 3 of them. No XCTest was added: the `SignalServiceKitTests`
target is a full extra build.

Build: the 13.5 command through `heavy.sh` -> `** BUILD SUCCEEDED **`, exit 0, no warnings in
Vernam files (log `p4-carrier3.log`, not published). Two earlier runs failed on compile
errors in the new files (a missing `LibSignalClient` import; an unused `write` result and a
double-optional `try?` that made `hasPad` always true), fixed before the passing run. Fork commits
on `vernam`: `405fda7e30` (module), `bda75cd684` (hooks), `56413316dc` (checks). Nothing ran on
a device or a simulator; there is no pad setup UI yet, so no chat has an active pad.

---

## 16. Phase 2 pad UI (2026-12-06) [B build; U at run time]

The pad screen, the RAW camera entropy screen, the lock badge, the per-file choice and the
local TCP transfer. Non-UI code is in `SignalServiceKit/Vernam/Setup/` (plain Swift values, no FFI
types in public signatures: the project sets `INTERNAL_IMPORTS_BY_DEFAULT`, so the `Signal` target
cannot see `VernamFfi`). UI is in `Signal/Vernam/Pad/`. English strings only.

### 16.1 Hooks (`// VERNAM:`)

| Hook | Effect |
|---|---|
| `ConversationSettingsViewController+Contents.swift` `updateTableContents` | `addVernamPadItemIfNecessary(to: mainSection)`: "One-time pad" row (On/Off) in 1:1 chats, below the safety number. |
| `ConversationViewController+ConversationInputToolbarDelegate.swift` `tryToSendAttachments` | `VernamAttachmentChoice.confirm`: in a pad chat every file needs an explicit "Pad" or "Signal only" choice, nothing preselected. "Pad" is offered only up to 16 MiB and when `recommendAttachmentMode` says so. The `B_*` file carrier is not built, so "Pad" stops the send with an explanation and never falls back to Signal-only (same as Android `f0a1ad0f10`). |
| `CVComponentFooter.swift` | `State.isVernamPadProtected` (defaulted, so the two other `State(...)` calls are unchanged) and one line in `isRepresentingSmsMessageRestoredFromBackup`: a `padProtected` message draws the existing SMS lock icon. The label text is now "Pad" (the icon carries the lock). |
| `Signal-Info.plist`, `en.lproj/InfoPlist.strings` | Camera and local-network purpose strings mention pad bytes and pad transfer. Other languages still say Signal's text. |
| `Signal.entitlements`, `Signal-AppStore.entitlements` | Added `com.apple.developer.networking.HotspotConfiguration` (TODO(andrew): enable Hotspot Configuration on the App ID). |

`Scripts/vernam/test-carrier.sh` now also checks these three code hooks.

### 16.2 Pad screen (`VernamPadViewController`)

Status (size, pad tag, "You can send" / "<peer> can send": 256-byte texts and file bytes per
direction, reserve, grade label, role, retired and rollback warnings, queued notices). With no
pad: 1. make the pad (camera, or "without the camera" = `PadSource.csprng(16 MiB)`, labelled
grade 2 "not a one-time pad"), 2. send (scan QR, type code + address, courier file), or receive
(show QR, show code, courier QR, open courier file, forget courier QR). With a pad: send queued
notices, retire, or shred (after the peer retired). A new pad needs the old one retired first.

- **Install rule** (`VernamPadDirs`, the Android layout): each transfer writes into a fresh
  `Vernam/pads/pad-<16 hex>/` with a sibling `pad-<hex>.unconfirmed` marker. "They match" calls
  `PendingPad.confirm()`, `VernamPadRegistry.link(peerAci:padId:padDirectory:)` (new parameter:
  the directory name is not the pad id), `VernamPads.adopt`, then removes the marker. The pad
  screen runs `shredUnconfirmed()` on every appearance (open + `shred()`, or file removal),
  skipping directories live in this process. A crash between `confirm()` and the link write
  loses the pad on this phone (it is shredded next time).
- **Parties:** my ACI identity key and the peer's current identity key, both
  `IdentityKey.serialize()` (33 bytes). A safety-number change means a new pad.
- **Retire:** `pad.retire()` plus queued controls go into `VernamControlMessage.send` (the durable
  job queue keeps the envelope), then the pad is shredded at once, unlinked and its Keychain
  counter removed. Deviation from the FFI note "shred after it is delivered": the job holds the
  envelope, so nothing needs the pad.
- **Pad bytes waiting to be sent** are in `VernamEntropyHub` (process memory, a Rust
  `PadSource`); quitting the app drops them. A failed transfer that sent no pad byte leaves the
  source usable (FFI note 5).

### 16.3 Transfer (`VernamTransferSession`, `VernamTransferViewController`)

- **QR / code over TCP:** `TransferListener.bind("0.0.0.0:0")`; hints from `getifaddrs`
  (`VernamLocalNetwork`): `en*` and `bridge*` (this iPhone's Personal Hotspot), IPv4 first, global
  or ULA IPv6 in brackets, no cellular, VPN, loopback or link-local; at most 8 and 400 bytes.
- **Android hotspot:** the sender reads `qrWifiHint`; if present it joins with
  `NEHotspotConfiguration(joinOnce)`, waits 2 s for DHCP, sends, and removes the configuration.
  iOS cannot start a hotspot from an app, so an iPhone receiver never puts a Wi-Fi hint in its QR;
  the UI says to use Personal Hotspot by hand.
- **Courier (removed from the app on 2026-12-09, SPEC 5.10 and 5.11: the share sheet can send the
  file over the internet; the text below describes the code being removed):** the receiver shows a hint-less QR and keeps `ReceiverPairing.toBytes()` in
  `Vernam/courier/<aci>.pairing` (`.complete`, backup-excluded) until a file is read or the user
  forgets it. The sender scans it, writes `tmp/vernam-<id>.vpadx`, and opens the share sheet
  (AirDrop, Files, ...); the screen says that this is untrusted transport carrying ciphertext only.
  The receiver picks the file with `UIDocumentPickerViewController(asCopy: true)`.
- **Verify:** 4 words and 12 digits (grouped by 4); "They match" confirms, "They don't match",
  Cancel or leaving the screen discards. The courier sender's `PendingPad` is in memory only, so
  the sender must keep the screen open until the codes are compared.
- Every FFI call runs on a serial queue; `cancel()` stops the listener and the progress callback.

### 16.4 Camera entropy (`VernamRawCamera`, `VernamEntropyViewController`, `VernamEntropy`)

- Port of the probe's `RawCamera`: wide camera, preset `.photo`, first Bayer RAW format, largest
  photo size, `setExposureModeCustom` with a 2 s poll, focus and white balance locked,
  `photoQualityPrioritization = .speed`. No IOHID code, no file output.
- **CFA from the pixel format** (`rgg4`, `bgg4`, `grb4`, `gbr4`): the probe found the iPhone 17
  back wide camera is `bgg4` and the front cameras `rgg4`, so a fixed RGGB would pick the wrong
  plane. **Black/white level** from `photo.metadata["{DNG}"]`, else from the DNG file's
  properties; black = highest of a per-cell list, white = lowest. No level found: refuse.
  Item 12.8 is therefore answered in code, but [U] which source a real iPhone fills.
- EXIF exposure and ISO are checked against the request (5 %); a mismatch fails the frame.
- Frames: a centred 1536 x 1536 crop with even offsets (CFA phase kept), copied into a
  `CameraFrame` and released. Calibration: 4 levels x 6 frames, `onlyPlanes [R]`, no external
  assessed bound (vernam-entropy note 3); stored as `VCAL1` in `Vernam/calibration/<camera>-iso-exp-crop.vcal`. (2026-12-08: the core
  now writes `VCAL2` and loads a `VCAL1` file as `EntropyError.StaleCalibration`; after the FFI
  pin bump the app must delete the old file and calibrate again.)
- **Lit scene** (back camera): guidance for a flat, evenly lit, out-of-focus surface; the user
  changes the light between levels. **Face-down** (front camera on white paper): a white overlay,
  screen brightness 0.25/0.5/0.75/1.0 per level and 1.0 while collecting, vibration when done.
- Live report: ready MiB vs target (16/32/64 MiB), frames, pairs, blocks passed/dropped, failures,
  grade, last block `n k m eps`, min k, union eps, and the last 8 health events. "Keep as grade 0"
  only with no failure; "Mix with the system generator (grade 1)" is a separate button; a halt
  shows "Continue (grade 1 at best)".
- Throughput [U]: at about 19 KB per pair (README estimate of 0.26 bit per symbol on a 1536 crop
  red plane), a 16 MiB pad needs about 900 pairs. The crop is a memory trade-off; measure on a
  device.

### 16.5 Not verified / open

Nothing ran on a device or a simulator. [U]: RAW capture and the DNG level keys on a real iPhone,
throughput, the Local Network prompt on the first TCP transfer, `NEHotspotConfiguration` against
an Android LocalOnlyHotspot (and the capability on a signed build), AirDrop of a `.vpadx` file to
Files, and iOS<->Android transfers end to end. The pad-protected file carrier (`B_*`, send and
receive) is still to build. Strings are not localized.

### 16.6 Commits and build

Fork commits on `vernam`: `da007458d2` (bindings synced: `wifiHint`, `qrWifiHint`, `shred`),
`0c3cbd6127` (SSK services), `e355e44932` (pad screen, transfer, camera), `d6d231edeb` (lock
badge, per-file choice), `121a4caa0e` (hook checks). vernam: `4a1ad17` (Swift bindings
regenerated). Build: the 13.5 command through `heavy.sh` -> `** BUILD SUCCEEDED **`, exit 0, no
warnings in Vernam or hooked files (log `p5-ui2.log`, not published). The first run
failed on two compile errors (`maxPhotoDimensions` needs iOS 16, the deployment target is 15; a
shadowed `error` binding), fixed before the passing run. The built app carries the new purpose
strings. `Scripts/vernam/test-carrier.sh` passes.

---

## 17. Review fixes (2026-12-06) [B build; U at run time]

A code review of sections 13 to 16 found places where pad plaintext left through a Signal path.
The opened text of a Vernam message, and my own typed text, is the message `body` in Signal's
database (15.3), so each Signal reader of `body` is an exit. New: `SignalServiceKit/Vernam/Carrier/VernamPlaintextGuard.swift`
(`hidesBody`: any label except `signalOnly`; `quoteNeedsStub`: the quoted message has such a
label, found by timestamp + author, whatever the pad state; `refusesEdit`; `threadHasPad`).

| Exit | Fix (`// VERNAM:` hook) |
|---|---|
| BackupArchive (Secure Backups, link-and-sync to a new Desktop) exported bodies and quote text | `BackupArchiveTSMessageContentsArchiver.archiveStandardMessageContents`: the stub, no body ranges, no link preview for a hidden message; `archiveQuote(vernamStubText:)` for a quote of one. |
| Reaction notification "Reacted X to <text>" (NSE, locked phone) | `TSMessage.notificationPreviewText` returns the stub for a hidden message. Covers every path that previews a message. |
| Edits skipped both guards (`OutgoingEditMessage` never calls `buildDataMessage`) | `EditManagerImpl.validateCanSendEdit` refuses an edit of any labelled message, any edit in a pad chat, and an edit of a message that quotes a Vernam message. `checkSendable` repeats the check for `OutgoingEditMessage`. |
| Quote stub depended on the chat having a pad now | `finalize` stubs the quote when the quoted message is a Vernam message, also after retire or shred. |
| Composer fetched link previews in a pad chat | `ConversationInputToolbar.updateInputLinkPreview` disables the fetch while the chat has a pad (checked through the delegate, so a restored draft does not fetch either). |
| Location went Signal-only without a choice; a caption went Signal-only silently | `didPickLocation` asks first (`VernamAttachmentChoice.confirmSignalOnly(.location)`); the per-file sheet says that the caption is Signal-only too. |

Other fixes:

- **Inbox window** (`VernamInbox.processPending`): an `OWSBackgroundTask` holds the app from
  before `decrypt` until the last write, so a suspension between the pad consumption and the
  body write no longer loses the text. A kill in that window still does (15.4).
- **Resend after a locked pad:** a `failed` label with the reason "pad locked, unlock and resend"
  (now also for `Closed`/`Internal`) is retryable. On Resend, `checkSendable` seals the text again
  in the send's write transaction and relabels it; with no pad any more it stays refused ("pad gone,
  text not sent"), never plaintext. Every other failed label stays final.
- **`shredUnconfirmed`** skips (and clears the marker of) any directory a registry link names, and
  shreds nothing when `links.json` cannot be read. `markConfirmed` logs a failed marker removal.
- **`VernamKit/Package.swift`** stops with "run Scripts/vernam/sync-ffi.sh --build" when the
  xcframework is missing (checked with `swift package describe` on a copy without it).
- **Rebrand:** the app registers `vernam://`, not `sgnl://` (`Signal-Info.plist`); `UrlOpener.parseUrl`
  maps `vernam://x` to `sgnl://x` (`Signal/Vernam/VernamUrlScheme.swift`). In-app QR scans of an
  official Desktop's `sgnl://linkdevice` code are unchanged. Links that others build with `sgnl://`
  now open Signal, not Vernam. The two `DevelopmentTeam = U68MSDN6DR` `TargetAttributes` lines are
  gone. Extension display names: `Vernam` (share) and `VernamNSE`. Settings > Appearance hides the
  app icon row (`VernamBranding.offersAlternateAppIcons = false`): the 10 alternate icons are still
  Signal's artwork and still ship in the bundle. The 46 non-English `InfoPlist.strings` lose
  `NSCameraUsageDescription` and `NSLocalNetworkUsageDescription`, so iOS falls back to the English
  Vernam text in `Info.plist`; an upstream translation merge brings them back (check after each merge).
- `VernamStorage.swift` no longer claims that nothing Vernam-related is in the database.
- `Scripts/vernam/test-carrier.sh` checks the new hooks.

Still open:

- A quote of a Vernam message whose target was deleted, in a chat that has no pad now: the quote
  text is not stubbed (no label to find). Backups have the same gap.
- Device transfer copies the database, opened Vernam texts included, to the user's new phone.
- Other `InfoPlist.strings` keys and the alternate icon artwork still say Signal.

---

## 18. Pad-protected files, long text, streaming receive (2026-12-06) [B build; U at run time]

STATUS gaps 1 (SPEC-v0 2.9 `B_*` carrier) and 9 (text length) on iOS, and the receive side of
gap 8 (streaming). Bindings synced to vernam `c52e4a2` (`Scripts/vernam/sync-ffi.sh --build`).
New code: `SignalServiceKit/Vernam/Carrier/VernamFiles.swift`, `SignalUI/Vernam/ThreadUtil+Vernam.swift`.

### 18.1 Send

| Hook (`// VERNAM:`) | Effect |
|---|---|
| `ConversationViewController.tryToSendAttachments` | `VernamAttachmentChoice.confirm` returns the indices of the files chosen as "Pad" (nil = stop). With at least one, `ThreadUtil.vernamEnqueue` sends: each "Pad" file as its own message, the "Signal only" files together in one message, then the caption as a pad text of its own. Without any, the original send runs unchanged. "Pad" is offered up to 16 MiB, when `recommendAttachmentMode` agrees, and never for view-once media. |
| `ThreadUtil.enqueueMessage` (new parameter `vernamPadFile`) | `VernamOutgoing.prepareSend(..., padFile:)` runs once on `enqueueSendQueue`. `VernamFiles.seal` copies the processed file (the `SendableAttachment` data, metadata already stripped) to `Vernam/files/<uuid>.<ext>`, then `encryptFile` writes the `B_*` envelope to a temporary file (ciphertext only). The message's only attachment becomes that file (`SendableAttachment.vernamCarrier`: `application/vnd.vernam.otp`, `vernam.bin`). A failure stores the message with the body "📎 <name>", the label "⚠︎ Pad: <reason>" and no attachment; it is never sent and never falls back to Signal only. |
| same, body | Every text in a pad chat stays inline in the local message (`VernamInlineMessageBody`), never as an oversize-text attachment, which Signal would upload with the message. |
| `SendableAttachment.swift` (extension) | `vernamCarrier(fileUrl:)` (the initializer is private to that file). |
| `PreparedOutgoingMessage` init | The debug assertion on the inline body length allows 64 KiB. |
| `-[TSOutgoingMessage buildDataMessage:]` (existing `vernam_finalizeDataMessage`) | For a file label: `wrapCarrierAttachment` checks there is exactly one carrier pointer and rebuilds it with only `cdnId`/`cdnKey`/`cdnNumber`, `key`, `digest`, `size`, `uploadTimestamp`, `contentType`, `fileName` (no `clientUuid`, `blurHash`, size hints, `caption`, `flags`, `incrementalMac`); stub body, no ranges, previews or contacts, quote stubbed, no field 22094. Anything else returns nil (fail closed). Every retry and the sent transcript reuse the stored envelope. |

**Long text (gap 9).** `VernamOutgoing.maxTextBytes` is now 64 KiB (Signal's long-text send cap).
`encryptText` is tried first: up to 16380 bytes (the 16 KiB text bucket less its `len`; no
compression since 2026-12-16) it rides inline in field 22094, as before. On `MessageTooLarge`, `VernamFiles.sealLongText` writes the text to
`Vernam/outbox/` (`.complete`) for the `encryptFile` call, removes it, and sends a `B_*` carrier of
type `text/x-signal-plain` with an empty file name. Over 64 KiB: refused, "text over 64 KiB".

### 18.2 Receive

| Hook | Effect |
|---|---|
| `VernamInbox.carrier(in:)` | No field 22094 and exactly one attachment of type `application/vnd.vernam.otp`: `.file`. A carrier next to other attachments: `.invalid` (stub, "malformed envelope"). The body becomes the stub, the label `pending`, and an inbox item with `isFile` is stored (the NSE does the same and nothing more). |
| `MessageReceiver`, the download enqueue | A `.file` message downloads at `.userInitiated`, which passes the auto-download setting (R1). |
| `AttachmentDownloadManagerImpl`, after a stream is saved | A carrier stream schedules `VernamInbox` processing (main app only). |

`VernamInbox.openFile` (main app, the inbox queue, inside the existing background task): waits
until the carrier is a stream, makes a plaintext copy of the attachment (that is the envelope),
reads the pad tag from its header, checks the link and the sender, and calls `decryptFile` into
`Vernam/files/` (`.complete`, excluded from backups, filtered from device transfer). A
`text/x-signal-plain` file up to 128 KiB becomes the message body and is not kept; anything else is
kept under a generated `<uuid>.<ext>` name (never the sender's file name). Temporary pad errors
leave the item for the next run; every other error labels the message "⚠︎ Pad: <reason>".

**Rendering.** `CVComponentState.buildNonMediaAttachment` asks `VernamFileDisplay.forAttachment`:
for a long text the card is not drawn (the body shows the text); otherwise the generic file card
shows the file's own name and size (or "Opening…" / "Not opened"), the existing footer label
"Pad" with the lock, and a tap opens the opened copy in QuickLook, or the share sheet with that
copy when QuickLook cannot show it. The envelope itself is never previewed or shared from the card.

`VernamFiles.sweepOrphansOncePerLaunch` removes opened files whose message is gone.

### 18.3 Streaming receive

`VernamTransferSession.receive` and `readCourier` call `receiveQrObserved` / `receiveCodeObserved`
/ `readCourierObserved`. The pad goes to its directory one chunk at a time. `ReceiveObserver.onHeader`
refuses a pad when the free space is below its size plus 256 MiB, with a message that says so
(nothing stays on disk). `maxPadLen` is the core default, 8 GiB. The sender still holds its
`PadSource` in memory (gap 8, sender side).

### 18.4 Deviations and limits

- **Inline previews.** A pad-protected image or video shows as a file card with its own name,
  not as an inline thumbnail; QuickLook shows it full screen. Drawing it through Signal's media
  components needs a Signal attachment stream, which would put the plaintext in Signal's store.
- **One message per pad file.** The carrier is one attachment per message, so an album becomes
  several messages, and the caption is a separate pad text.
- **The envelope stays in Signal's attachment store** on both sides (at most 16 MiB plus the
  header). It is ciphertext under punctured pad bytes. The long-press "Share" and "Forward"
  actions and the media gallery's file list still act on that envelope ("vernam.bin"): harmless,
  but confusing. Not changed.
- **Opened files and deletion.** A deleted or expired message's opened file is removed at the
  next launch, not at once.
- **Resend of a long text** that failed on a locked pad and is over the 16 KiB bucket is refused
  ("long text: send it again from the chat"): a stored message cannot gain a carrier attachment
  at send time. The pad range reserved for that attempt is lost, never reused.
- **Android interop.** The long-text carrier uses `text/x-signal-plain` inside the VFM1 framing.
  The Android fork must use the same content type to show it as text. I did not check the Android
  side.
- A carrier whose download never succeeds (CDN expiry) stays "Opening…" with Signal's
  "Tap to download" on the card.

### 18.5 Tests and build

`Scripts/vernam/test-carrier.sh` checks the new hooks (send split, `padFile`, carrier attachments,
inline body, `vernamCarrier`, download priority, download completion, the two conversation-view
hooks) and passes. No new unit test: the new paths need the database, the attachment store and
the FFI in a host app.

Build: the 13.5 command through `heavy.sh` (derived data `<scratch>/vios/dd`) ->
`** BUILD SUCCEEDED **`, exit 0, no errors or warnings in the log (log `p3-ios-files.log`, not
published). First run, no fix-ups. Fork commits on `vernam`: `df7ad33319` (bindings),
`2b74134732` (send, long text), `d32f4b7d1a` (receive, render), `3903e9341a` (streaming
receive), `1454494b31` (hook checks). Nothing ran on a device or a simulator.

---

## 19. Pad text outside Signal's table, quote ids, crash window, automatic controls (2026-12-06) [B build; U at run time]

STATUS gaps 2, 3, 4 and 6 on iOS. New code: `SignalServiceKit/Vernam/Carrier/VernamTextStore.swift`,
`VernamControls.swift`; core API `decryptKept` / `decryptFileKept` (vernam `0259c47`, ffi Spec
note 16), bindings synced at `e042b32`.

### 19.1 `VernamTextStore` (gap 2)

- **Where:** `Vernam/texts/<message unique id>` in the App Group container (the NSE could write;
  it never opens a pad, so it does not). One file per message: AES-256-GCM (CryptoKit), the
  message id as associated data, JSON `{text, file, envelopeId}` inside.
- **Key:** `VernamKeyVault.textStoreKey()`, Keychain service `vernam.texts`,
  `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`. Files `completeUntilFirstUserAuthentication`,
  excluded from backups with the rest of `Vernam/`. **Deviation:** the pad keys are
  `WhenUnlocked`; this key is `AfterFirstUnlock`, like Signal's database key, so the chat renders
  and a send or resend stores its text on a locked phone after the first unlock.
- **Signal's table keeps only the stub** as the body of every Vernam message, sent or received
  (`VernamSendDecision.localBody`; the inbox no longer writes the body, and
  `-[TSMessage vernam_updateWithBody:]` is removed). Every reader of `body` therefore gets the stub:
  search (the index holds the stub, so pad text is not searchable), the chat list preview,
  notifications, quote drafts, BackupArchive, exports. Device transfer copies the database
  (stubs) and skips `Vernam/`; the key is `ThisDeviceOnly`.

| Hook (`// VERNAM:`) | Effect |
|---|---|
| `ThreadUtil.enqueueMessage` | Keeps the typed text (`vernamText`) before `localBody` turns it into the stub. |
| `VernamOutgoing.record` (insert transaction) | `VernamTextStore.put` under the message id for a sealed text, a long text, and a failed text (for Resend). A sealed text whose copy fails still goes out; a failed text becomes "text not kept, not sent". |
| `VernamOutgoing.resealForResend` | Reads the text from the store, not from `body`. |
| `CVComponentBodyText.bodyDisplayableText` | `VernamTextStore.displayText(for:)`: only for a stub body; the text with no body ranges. Copy, Share, "Read more" and `LongTextViewController` use the same displayable text. |
| `InteractionDeleteManager.didRemove` | `VernamTextStore.didRemove`: after the commit, deletes the copy and its opened file (stub bodies only). |
| `VernamTextStore.sweepOrphansOncePerLaunch` | Removes copies older than an hour whose message is gone (a delete path that skips the manager). |

### 19.2 What the user sees differently

- The chat list and notifications show "🔒 Vernam message" also for opened and sent texts.
- Search does not find pad text.
- A quote of a pad message shows the stub in the quote box (the send path stubbed it already).

### 19.3 Quote ids (gap 3)

`VernamMessageStore.messageIds` (`keyvalue` collection `VernamMessageIds`): key
`<author ACI>|<timestamp>` for every message that hides its body (sent: in `record`, my ACI;
received: in `didInsert`, the sender's ACI). Never removed, not tied to a pad.
`VernamPlaintextGuard.quoteNeedsStub` checks it first, so a quote of a deleted message, in a chat
whose pad is retired or shredded, is stubbed in a send and in BackupArchive. The ids are not
secret (timestamps and ACIs are in Signal's table already).

### 19.4 Crash window (gap 4)

`decrypt` used to consume the range (chunk punctured, state written) before it returned, so a kill
before the body write lost the message. Now:

1. `VernamInbox.open` calls `pad.decryptKept(envelope, keeper: TextKeeper)`. The core calls
   `keep` after the MAC check and before the state write; the keeper writes the store copy with
   the envelope id (`VernamCarrierWire.envelopeId`: pad_tag, region, counter from the clear
   header) and returns `true`. `false` leaves the pad state unchanged; the item waits.
2. Files: `VernamFiles.open` calls `decryptFileKept`; the core fsyncs and renames the output, then
   `CarrierKeeper` moves it to its final name (or reads the long text), writes the copy with the
   file info and the envelope id, and only then the core consumes the range.
3. A kill after `keep` and before the state write: the next run opens the envelope again and the
   keeper overwrites the copy (idempotent). A kill after the state write and before the label:
   the next run gets `Replay`, finds the copy for this message id with this envelope id, and
   finishes the label. A replay of the same envelope as a new message has a new message id and
   still shows "already opened (replay)".
4. `VernamFiles.sweepOrphansOncePerLaunch` keeps a file named by such a copy while its inbox
   item waits.

`Scripts/vernam/tests/main.swift` checks the envelope id (text and bulk counter offsets, short
header). The core has regression tests for the keep order (`keep_runs_before_consumption`, and
a refusing `FileKeeper` in `vernam-ffi/tests/ffi.rs`).

### 19.5 Automatic controls (gap 6)

`VernamControls.flush(link)` (inbox queue, main app, registered only): `controlsPending()`, then
`lowStatus()` (logged for each low region) and `takeDueControls()` (queued `EPOCH`/`GIFT`, then a
due `LOW`), sent as `VernamControlMessage`s. Called after every pad send (`record` schedules it
after the commit), after every processing run for each pad that received something, and on
launch (`VernamLaunch.launchAcks` now takes `takeDueControls()` instead of `takePendingControls()`).
A received control no longer sends its own `EPOCH`s; the flush after the run does.

### 19.6 Deviations and limits

- **No migration.** Bodies stored as plaintext by builds before this one stay in Signal's table.
  No build ran on a device, so there is no such data.
- **Text key accessibility** is `AfterFirstUnlock` (19.1), weaker than the pad keys.
- **The store is read on every render of a stub message** (one small file read and decrypt, then
  an in-memory cache for the process). Not measured.
- **Forward** of a pad message forwards the stub.
- **A refused keep** (store not writable) leaves the envelope waiting; it is retried on every run
  and never labelled failed.
- The NSE does not write the store; on a locked phone before the first unlock nothing opens anyway.

### 19.7 Tests and build

`Scripts/vernam/test-carrier.sh` passes (envelope id checks, hook checks for the body render, the
delete hook and the `record(..., text:)` call). No XCTest: the store needs the Keychain in a
signed host app.

Build: the 13.5 command through `heavy.sh` (derived data `<scratch>/vios/dd`) ->
`** BUILD SUCCEEDED **`, exit 0; the only warnings in the log are two `appintentsmetadataprocessor`
lines, none in fork sources (log `p3-ios2-build.log`, not published). First run.
Fork commits on `vernam`: `a0ee7649c6` (bindings), `8d7eed9742` (text store, keepers, controls),
`371c4cccaf` (quote ids), `404e0aac3b` (checks). Core: `0259c47`, `e042b32`, `6f11944`. Nothing
ran on a device or a simulator.

---

## 20. Rebrand leftovers (2026-12-06) [B build; U at run time]

STATUS gap 10, iOS part. Fork commits on `vernam`: `4d38a38c0a` (icons), `8bca5c6904`
(purpose strings, guard script), `2fcf95879d` (Localizable), `883765c2a0` and `bfb85a6436`
(build fixes).

### 20.1 Alternate app icons

Signal shipped 11 alternate icons, not 10 as sections 13 and 17 say (`AppIcon-color`, `-bubbles`,
`-white`, `-dark`, `-dark-variant`, `-chat`, `-yellow`, `-news`, `-notes`, `-weather`, `-wave`).
All were Signal artwork. They are deleted, with their 11 previews in
`AppIcon.xcassets/AppIconPreview` and the `ASSETCATALOG_COMPILER_ALTERNATE_APPICON_NAMES` line in
the 4 build configurations. `ASSETCATALOG_COMPILER_INCLUDE_ALL_APPICON_ASSETS = YES` stays: it
now finds only `AppIcon`. The app cannot switch to an icon that is not in the bundle.

The default preview (`Signal-180x180.png`, Signal's logo) is now `Vernam-180x180.png`, a render
of the placeholder V on the icon's blue. Hooks (`// VERNAM:`): `AppIcon.previewImageResource`
returns the default preview, `AppIconSettingsTableViewController.appIcons` is `[.default]`. The
Settings > Appearance row stays hidden (`VernamBranding.offersAlternateAppIcons = false`). Signal's
`AppIcon` enum keeps its cases, so an upstream merge of that file stays small.

### 20.2 Purpose strings

`Signal-Info.plist` and `en.lproj/InfoPlist.strings`: the Apple Music, contacts, Face ID,
location, microphone and both photo strings now say Vernam (camera and local network already
did). "Signal" stays where it names the network: "find people you know on Signal", "not stored
on the Signal server".

The 46 non-English `InfoPlist.strings` hold only a `VERNAM:` comment. Each had 7 keys left, and
every one named Signal as the app (Arabic and Persian as a transliteration; Turkish, Hungarian
and Ukrainian inflect it, so a word swap would be wrong). iOS falls back to the English Vernam
text. Translated Vernam text is future work.

### 20.3 Guard against upstream merges

`Scripts/vernam/check-rebrand.sh` (no build, about 1 s). Run it after every upstream merge and
after `Scripts/translation/pull-translations`, which rewrites every `*.lproj/InfoPlist.strings`.
It fails when:

- an `AppIcon-*.icon`, a preview other than `default.imageset`, the alternate icon build setting
  or `Signal-180x180` comes back;
- a non-English `InfoPlist.strings` has a key (`--fix` empties those files again);
- a `NS*UsageDescription` in `Signal-Info.plist` or `en.lproj/InfoPlist.strings` does not contain
  "Vernam";
- the `VERNAM_*` key literals in Swift and the `VERNAM_*` keys in `en.lproj/Localizable.strings`
  differ (either way).

Checked by hand: restoring the old `de.lproj/InfoPlist.strings` fails the check, and `--fix`
writes back a byte-identical file.

### 20.4 Vernam UI strings in Localizable.strings

212 `VERNAM_*` keys, English, in `en.lproj/Localizable.strings` after `VERIFY_*` (genstrings
order). Every call is `OWSLocalizedString("VERNAM_...", comment: "...")` with literals, so
`Scripts/translation/auto-genstrings` keeps the keys and their English values (it merges old values
by key). `genstrings -s OWSLocalizedString` on the changed files extracts all 212 with no comment
conflict. Values with embedded text use `String.nonPluralLocalizedStringWithFormat` with `%@` or
`%n$@` only (it fails on other specifiers); the three numeric camera readouts use
`String(format:)`.

Covered: the pad screen, transfer, camera pad bytes, QR scan, the per-file protection sheet,
background delivery, camera errors, and in SignalServiceKit the text built at display time
(grade labels, pad, transfer and entropy errors, the pad file card, the footer labels "Pad",
"Opening…", "Pad: %@", "Signal only"). `VernamPadServiceError.noIdentity` now carries `isMine`, so
each sentence is whole. Generic buttons use `CommonStrings`. Two instructions that named rows that
do not exist now name the real rows.

Not localized, on purpose:

- **Short failure reasons stored with a message label** (`VernamMessageLabel.reason`, for example
  "pad used up"). They are data written at send or receive time; a locale change must not change
  them. They appear inside "Pad: %@" and inside some error sentences, in English.
- **The stub body** `VernamCarrierWire.stubBody`: it is stored as the message body.
- **The camera screen's numeric report lines** (frames, blocks, eps): diagnostics.
- **Push client errors** (`VernamPushError`, MollySocket link failures) and other technical
  reasons embedded in `%@`.

Plurals are not handled ("%@ pad notice(s)"). No translation exists yet; non-English phones see
the English values.

### 20.5 Build

`Scripts/vernam/check-rebrand.sh`, `check-push-contract.sh` and `test-carrier.sh` pass. Build:
the 13.5 command through `heavy.sh` (derived data `<scratch>/vios/dd`, log `ios3-build.log`,
not published) -> `** BUILD SUCCEEDED **`, exit 0, on
the second run. The first run failed in `VernamPadViewController.swift`: `CommonStrings` has no
`sendButton` (it is `MessageStrings.sendButton`; fixed in `883765c2a0`). The only warnings are the
two `appintentsmetadataprocessor` lines, none in fork sources (log `ios3-build2.log`). The built
`Info.plist` has no `CFBundleAlternateIcons`, `en.lproj/Localizable.strings` has 212 `VERNAM_*`
keys, and `de.lproj/InfoPlist.strings` is empty. The build's `Scripts/update_plist_info.sh` rewrites
`Signal-Info.plist` with PlistBuddy and drops XML comments, so that file carries no `VERNAM:`
comment (`bfb85a6436`). Nothing ran on a device or a simulator.

## 21. Audit fixes (2026-12-07) [B build; U at run time]

From the Fable audit (`docs/audits/2026-12-07-fable-audit.json`). The gitignored xcframework is
rebuilt at core `4e67405`; `VernamFfi.swift` did not change.

- **P1** (`67f49b84789`): one new `// VERNAM:` hook in
  `BackupAttachmentUploadScheduler.Eligibility.forAttachment` refuses the
  `application/vnd.vernam.otp` carrier for the backup media tier. All three scheduler entry points
  use it. Opened pad files live in `Vernam/files/`, never in Signal's attachment store.
- **P6** does not apply: iOS has no media pre-upload; attachments upload after the send.
