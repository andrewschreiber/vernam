# Vernam on Desktop: integration map of the Signal-Desktop fork

Date: 2026-12-07. Fork: `vernam-desktop` (blobless clone of `signalapp/Signal-Desktop`,
remote `upstream`), branch **`vernam`** at the newest stable tag **`v8.37.0`** (`e94e95ec9`).
Upstream `main` was `v8.40.0-alpha.1` (`c1bd1e308`); `v8.38.0` is only a beta, so `v8.37.0` is the
base (same rule as iOS, `ios.md` 13.1). The `vernam` branch had no local commits when it was made.
No app code is changed yet. All paths are relative to `vernam-desktop`. Line numbers are at
`v8.37.0`; `docs/carrier-decision.md` cites `main`, so its Desktop lines differ by a few.

Contract: `docs/SPEC-v0.md` and `docs/carrier-decision.md`. A line tagged **[spec]** is a gap or a
choice the spec must make. **[V]** = verified by running code on 2026-12-07. **[U]** = not
verified. Everything else is read from the source.

File-name suffixes matter in this tree: `*.preload.ts` runs in the main window's preload (Node
available, this is where `MessageReceiver`, the send jobs and the models live), `*.dom.ts(x)` is
renderer-only React/redux, `*.node.ts` is plain Node (main process or the SQL worker),
`*.main.ts` is the Electron main process, `*.std.ts` runs anywhere.

## 0. Summary

- **Role.** Vernam Desktop is a Signal *linked device* of the user's phone (same party, same ACI
  identity key). It gets its pad from its own phone (section 9) and may send only from a
  sub-range assigned by `SPLIT` (SPEC 2.1). Until `SPLIT` exists (STATUS gap 5), Desktop is
  **receive-only** for Vernam: it decrypts and shows, and its composer refuses to send in a
  Vernam conversation.
- **Send hook (wire):** `ts/textsecure/SendMessage.preload.ts`, class `Message`, `toProto()`
  (line 381; the returned object at line 640). Add one `vernamEnvelope` option and emit it as a
  raw unknown field in `$unknown`. The same `Proto.DataMessage.Params` feeds 1:1 sends, group
  sends (`sendToGroup`), the sync-only path and the sent transcript, so one hook covers all.
- **Send hook (content):** `ts/jobs/helpers/sendNormalMessage.preload.ts` `getMessageSendData`
  (line 593): read the plaintext from the Vernam store, seal once per message id, return
  `body = stub` and the envelope.
- **Receive hook:** `ts/textsecure/MessageReceiver.preload.ts` `#handleDataMessage` (line 2479) and
  `#handleSentMessage` (line 2121). Read field 22094 from `msg.$unknown` before `#processDecrypted`.
  The protopiler decoder keeps each unknown field as its raw bytes, tag included **[V]**.
- **Storage:** the message row keeps the stub in `messages.body` (so search, quotes, notifications,
  backups and the conversation list see only the stub). The plaintext goes to a separate Vernam
  store. Rendering swaps the text in `getPropsForMessage`
  (`ts/state/selectors/message.preload.ts` line 904, `text: message.body` at line 1088).
- **Native code:** ship a napi-rs Node addon (`vernam-node`) as a workspace package
  `packages/vernam-node`, loaded like `@signalapp/libsignal-client` (prebuilds +
  `node-gyp-build`), marked external in `rolldown.config.ts` and unpacked from the asar.
- **Identity:** change `productName`, `name`, `build.appId`, `desktopName`, the Linux names, the
  URL schemes and the update URLs (section 11). The userData directory and the Keychain item
  follow `productName`, so "Vernam" does not collide with an installed Signal Desktop.
- **Build:** `pnpm install` 40 s, `pnpm run generate` 5 s, unpacked macOS arm64 `.app` 14 s, all
  green through `heavy.sh` (section 12). Electron was not launched.

## 1. Send path (text)

1. Composer: `ts/state/ducks/composer.preload.ts` `sendMultiMediaMessage` (line 646) promotes draft
   attachments, takes the quote, calls `getLinkPreviewsForSend(message)` and then
   `conversation.enqueueMessageForSend(...)` (line ~731). Other callers of
   `enqueueMessageForSend`: `ts/util/maybeForwardMessages.preload.ts`,
   `ts/util/enqueueSharedContactForSend.preload.ts`, `ts/util/enqueuePollCreateForSend.dom.ts`,
   `ts/state/ducks/stories.preload.ts`.
2. `ts/models/conversations.preload.ts` `enqueueMessageForSend` (line 4340): drops attachments if a
   link preview is present, runs `upgradeMessageSchema(...)` with `body`, `quote`, `preview`,
   `attachments`, registers a `MessageModel` and calls `conversationJobQueue.add(...)`; the job and
   the message row are saved in one transaction (`window.MessageCache.saveMessage(model, {jobToInsert})`).
3. `ts/jobs/helpers/sendNormalMessage.preload.ts` `sendNormalMessage` (line 82) loads the row, then
   `getMessageSendData` (line 593) reads `body`, trims an over-2 KiB body (`trimBody`) and uploads
   the long-text `bodyAttachment`, the attachments, contacts, previews, quote and sticker, then
   saves the row again.
4. Three send branches in `sendNormalMessage`:
   - sync only (Note to Self, lonely group): `messaging.getDataOrEditMessage(...)` (line ~297) then
     `sendSyncMessageOnly`;
   - group: `sendToGroup({ groupSendOptions: {...} })` (`ts/util/sendToGroup.preload.ts`);
   - 1:1: `messaging.sendMessageToServiceId({ messageOptions: {...} })` (line ~398).
   All three build `new Message(options)` and call `message.toProto()`.
5. `SendMessage.preload.ts`: `getContentMessage` (line 1082) wraps `toProto()` in `Content`
   (`content: { dataMessage }`, or `editMessage`). `getDataOrEditMessage` (line 853) encodes it.
6. Sent transcript: `OutgoingMessage.preload.ts` (line 238-258) and `sendToGroup.preload.ts`
   (line 754) return `Proto.DataMessage.encode(...)` of the same proto as `result.dataMessage`.
   `ts/messages/send.preload.ts` stores it on the row (`attributesToUpdate.dataMessage`, line 79)
   and `sendSyncMessage` sends it as `encodedDataMessage`; `SendMessage.sendSyncMessage`
   (line 1513) decodes it (line 1550) into `SyncMessage.Sent.message`. Protopiler keeps
   `$unknown` through decode and encode, so field 22094 reaches my phone in the transcript **[V]**.
7. Retries: Desktop keeps a send log (`sendLogPayloads` in SQLite) of the exact Content bytes for
   resend requests, and the row keeps `dataMessage` until the sync is sent. Both carry only the
   envelope (ciphertext).

### 1.1 Setting field 22094 (verified)

Protopiler `Params` types accept `$unknown?: Array<Uint8Array> | null`
(`ts/protobuf/compiled.std.d.ts`, generated by `pnpm run build:protobuf`). The encoder writes
each entry verbatim. A probe on the generated module (Node, not Electron) encoded
`DataMessage{ timestamp, body: "stub", $unknown: [varint(22094<<3|2) || varint(len) || env] }`,
decoded it, and got `$unknown.length == 1` with the bytes equal; the same held through
`Content.encode`/`Content.decode` **[V]**. So no `.proto` change is needed.

Hook (`// VERNAM:`), in `Message`:

- `SharedMessageOptionsType` (line 209): add `vernamEnvelope?: Uint8Array<ArrayBuffer>`; copy it in
  the constructor (line 321).
- `toProto()` (line 640): when set, add `$unknown: [encodeField22094(envelope)]` and assert that
  `bodyRanges`, `preview`, `quote`, `contact`, `sticker` are empty and `body` is the stub
  (carrier-decision section 3). The helper lives in `ts/vernam/carrier.std.ts`.
- Pass the option through the three branches of `sendNormalMessage` (they spread fields
  explicitly, so each needs one line).

### 1.2 Sealing (content hook)

`getMessageSendData` (line 593) is the one place that reads the body for every send branch and
every retry. In a Vernam conversation:

1. Look up `vernam_outbox` by `message.id`. If an envelope is stored, reuse it (a job retry, an
   app restart mid-send). Otherwise read the plaintext from the Vernam store, call
   `encrypt_text`, and write the envelope to `vernam_outbox` **before** the first network send.
   Never seal twice for one message id: a second seal spends pad and sends two envelopes.
2. Return `body = "🔒 Vernam message"`, no `bodyRanges`, no `preview`, no `quote`, no long-text
   attachment, plus `vernamEnvelope`.
3. Gate: only message kind "user text" in a 1:1 Vernam conversation with a usable pad and an
   assigned `SPLIT` range. Reactions, polls, contacts, stickers, story replies, expiry-timer
   updates and group sends stay normal Signal. **[spec]** SPEC v0 is two-party; groups are out.
4. Edits: `editedMessageTimestamp` set → refuse in the UI (`canEditMessage`,
   `ts/util/canEditMessage.dom.ts`, used at `message.preload.ts` line 1021). SPEC: no edits in v0.

The composer must also store the plaintext in the Vernam store and put the stub in `body`
**before** `enqueueMessageForSend` writes the row (step 2 above), so the plaintext never reaches
`messages.body`. Hook: `sendMultiMediaMessage` (line 646) → `ts/vernam/composer.preload.ts`.

## 2. Send path (attachments, `B_*`)

- Drafts are processed on disk before send: `enqueueMessageForSend` writes them with
  `upgradeMessageSchema`; `getMessageSendData` calls `uploadSingleAttachment` →
  `ts/util/uploadAttachment.preload.ts` `uploadAttachment` (line 57), which encrypts with
  `ts/AttachmentCrypto.node.ts`, uploads and builds the pointer (line 177-200: `blurHash`,
  `caption`, `flags`, `width`, `height`, `fileName`; `uploadTimestamp = Date.now()` at line 80).
- Hook: for a pad-protected item, in `ts/vernam/composer.preload.ts`, before
  `enqueueMessageForSend`: `encrypt_file` the draft into a new draft file and replace the item
  with one attachment `{ contentType: "application/vnd.vernam.otp", fileName: "vernam.bin" }`,
  no caption, no dimensions, no blurHash. Keep the plaintext path only in the Vernam store.
- `uploadAttachment` copies `width`/`height`/`blurHash`/`caption`/`flags` from the attachment, so
  leaving them unset on the carrier gives the pointer the spec wants. `uploadTimestamp` stays, as
  the spec requires (carrier-decision section 3, amended 2026-12-06).
- One carrier per message: Desktop drops extra attachments of a different class
  (`ts/util/Attachment.std.ts`, `getValidMessageAttachments`). Send each pad-protected file as
  its own message. Same constraint as the other clients.
- **[spec]** SPEC 2.9: the inner content type and file name of a pad-protected file are still not
  defined (carrier-decision open issue 4). Desktop needs them to show a usable file.

## 3. Receive path

1. `MessageReceiver.preload.ts` decrypts the envelope, then `#innerHandleContentMessage`
   (line 2644): `Proto.Content.decode(plaintext)` (line 2648) → `#handleDataMessage` (line 2666),
   `#handleEditMessage` (line 2695), or the sync path → `#handleSentMessage` (line 3095 → 2121).
2. `#handleDataMessage` (line 2479): story/blocked/group checks, then
   `#processDecrypted` → `processDataMessage` (`ts/textsecure/processDataMessage.preload.ts`
   line 641), which copies **named fields only** into a `ProcessedDataMessage`
   (`ts/textsecure/Types.d.ts` line 256); `$unknown` is lost here. Then the 2 KiB body check
   (line 2565) and a `MessageEvent`.
3. `ts/background.preload.ts` `onMessageReceived` (line 2664) → `handleDataMessage`
   (`ts/messages/handleDataMessage.preload.ts` line 99), which sets `body` on the model
   (line 553-567), drops an empty message (line 621-622) and saves through
   `saveAndNotify` (`ts/messages/saveAndNotify.preload.ts`: save, attachment downloads, notify).
4. Sent sync: `onSentMessage` (`background.preload.ts` line 3257) → the same `handleDataMessage`.

### 3.1 Reading field 22094

`Proto.DataMessage` (the decoded type) always has `$unknown: Array<Uint8Array>`; each entry is
`data.subarray(tagOffset, end)` of one unknown field, the tag varint included (protopiler 4.0.2
`dist/index.mjs`; `ts/util/inspectProtobufs.std.ts` reads the tag the same way). Parse: varint tag,
require `tag >>> 3 == 22094` and `tag & 7 == 2`, varint length, then exactly that many bytes. More
than one 22094 entry → reject the message (carrier-decision section 3).

Hook (`// VERNAM:`): in `#handleDataMessage` and `#handleSentMessage`, call
`extractVernamEnvelope(msg)` (`ts/vernam/carrier.std.ts`) before `#processDecrypted`, and attach
the result to the processed message as `vernamEnvelope` (add the optional field to
`ProcessedDataMessage`). `processDataMessage` itself stays untouched.

### 3.2 Decrypt and store

- In `handleDataMessage`, before `message.set({... body ...})` (line 553): if `vernamEnvelope` is
  present, call `decrypt_kept` (STATUS gap 4: the OK record and the plaintext in one transaction),
  write the plaintext to the Vernam store keyed by the message id, and keep `body` = the stub.
  The message id is created earlier in that function, so the key exists before the save.
- No pad for `pad_tag` → keep the stub and record "no pad on this device" in the Vernam store.
- Desktop has no locked state like the iOS NSE, but the pad vault key may be unavailable
  (safeStorage failure, section 10). Then store the raw envelope (`vernam_inbox`) and decrypt
  later, as carrier-decision open issue 3 describes.
- **Sent transcripts and own-party envelopes.** Desktop receives (a) my phone's outgoing envelopes
  in `SyncMessage.Sent` and (b) peer envelopes. (b) is a normal decrypt. (a) is from a region
  **my party owns**, which SPEC 2.7 rejects ("region not owned by the peer"). **[spec]** Define a
  same-party transcript decrypt: allowed only for my party's regions, it marks the range as
  consumed in this device's copy (so this device can never send from it) and needs the `SPLIT`
  map to know which device sent it. The phone needs the same rule for Desktop's sends.
- Carrier attachment (`B_*`) receive: Desktop auto-downloads documents by default
  (carrier-decision table). Hook after the download finishes in
  `ts/jobs/AttachmentDownloadManager.preload.ts` `runDownloadAttachmentJob` (line 550): if
  `contentType == "application/vnd.vernam.otp"`, run `decrypt_file_kept` into a new local file and
  point the Vernam store at it; never render the carrier itself.
- Edits: `#handleEditMessage` (line 2410) and the sync edit (line ~3242). An edit whose target is
  a Vernam message is dropped (SPEC: no edits in v0).

## 4. How the body is stored, and the Vernam store

- Main DB: SQLCipher via `@signalapp/sqlcipher`, file `userData/sql/db.sqlite`, opened in the SQL
  worker (`ts/sql/mainWorker.node.ts`, `ts/sql/Server.node.ts`). The key is random, encrypted with
  Electron `safeStorage` and kept in `userData/config.json` (`getSQLKey`, `app/main.main.ts`
  line 1783).
- `messages` table: `body` is a column; most other attributes are in a `json` column
  (`saveMessage`, `Server.node.ts` line 3250). Generated columns `searchableText` (`body`, or the
  poll question) and `isSearchable`; triggers `messages_on_insert` / `messages_on_update` copy
  `searchableText` into the FTS5 table `messages_fts`
  (`ts/sql/migrations/1500-search-polls.std.ts`).
- Migrations are a strict numbered list (`ts/sql/migrations/index.node.ts`, `SCHEMA_VERSIONS`,
  last `1890`) checked against `PRAGMA user_version`. A fork migration in this list would collide
  with upstream's next number at every rebase. **Do not add Vernam tables to the main DB.**
- **Recommended Vernam store:** a separate SQLite file `userData/vernam/store.sqlite`, its own
  `user_version`, opened by `vernam-node` (rusqlite, bundled SQLCipher or an AEAD per row) with a
  key wrapped by `safeStorage` like the main DB key. Tables: `vernam_text(message_id, plaintext,
  state)`, `vernam_outbox(message_id, envelope)`, `vernam_inbox(message_id, envelope)`,
  `vernam_file(message_id, path, content_type, file_name)`. Pads stay in their own `VPAD1`
  directories under `userData/vernam/pads/<peer>/` (SPEC 2.2).
- Delete paths: deleting a message (`ts/util/deleteForMe.preload.ts`, `Server.node.ts` `removeMessage*`),
  expiring timers and "delete all data" (`signalProtocolStore.on('removeAllData')`,
  `background.preload.ts` line 461) must also delete the Vernam rows. Hook one listener on the
  message-deleted path; full wipe on unlink.
  Correction (2026-12-07): Settings > "Delete all data" (`ts/shims/deleteAllData.preload.ts`)
  does not emit `removeAllData`, so it needs its own hook; both paths now call `vernamWipe`, which
  removes all of `userData/vernam` (store, pads, vault keys and counters, tmp) through the vault
  IPC op `wipe`.

## 5. Places that read `body` (they all see the stub)

| Feature | Where | What Vernam does |
|---|---|---|
| Message bubble | `getPropsForMessage` (`message.preload.ts` line 904), `text: message.body` (line 1088) | Swap in the plaintext from an in-memory Vernam cache (`ts/vernam/textCache.preload.ts`, filled from the store by message id). Add a lock badge prop. |
| Notifications | `ts/messages/maybeNotify.preload.ts` (line 95, text at line 203) → `ts/util/getNotificationTextForMessage.preload.ts` → `getNotificationDataForMessage` (line 78) | Keep the stub. The OS notification store is outside the encrypted DB. |
| Conversation list | `ConversationModel.getLastMessageData` (`conversations.preload.ts` line 4802; `lastMessage` at line 4845 via `getNotificationTextForMessage`) | Keep the stub. |
| Search | `messages_fts` on `searchableText`; `searchMessages` (`Server.node.ts` line 2258) | Stub is indexed; plaintext is not searchable in v0. |
| Quotes | `ts/util/makeQuote.preload.ts` (line 29, `getQuoteBodyText` at line 60); `getPropsForQuote` (`message.preload.ts` line 734) | A quote of a Vernam message carries the stub in Signal's clear channel, which is correct. Disable "reply" with quote on Vernam messages in v0, or quote the stub only. |
| Link previews | composer `maybeGrabLinkPreview` (`ts/services/LinkPreview.preload.ts` line 84, called from `composer.preload.ts` line 1233); `getLinkPreviewsForSend` (line 258) | Disable in a Vernam conversation: a fetch sends the URL to the content proxy, and the preview would go in clear. |
| Forward / copy | `canForward` (`message.preload.ts` line 2711), `maybeForwardMessages` | Forward would send the stub; disable forward of Vernam messages. Copy uses the rendered text. |
| Backups | `ts/services/backups/export.preload.ts` `#toStandardMessage` / `#toTextAndLongTextFields` (around line 3620-3720); `BackupsService.exportLocalBackup` (line 297), `exportPlaintext` (line 422, "export chat history"), `exportForRemote` (line 231) | They export the stub. The Vernam store and pads are never exported. That is the intended behaviour. |
| Link-and-sync import | `BackupsService.importBackup` (line 677), `import.preload.ts` line 2264-2273 | History from the phone arrives with whatever body the phone exports (the stub on Android/iOS forks). Old Vernam plaintext does not move to Desktop in v0. |

## 6. Linked-device provisioning (how Desktop becomes a device)

- `ts/textsecure/Provisioner.preload.ts` `Provisioner` (line 111): opens the provisioning socket,
  makes a `ProvisioningCipher` key pair (line 358), and builds the QR URL with
  `linkDeviceRoute.toAppUrl({ uuid, pubKey, capabilities })` (line 427):
  `sgnl://linkdevice?uuid=…&pub_key=…&capabilities=…`. The phone scans it and sends an encrypted
  `ProvisionMessage`.
- `Provisioner.prepareLinkData` (line 148) checks the result: ACI and PNI identity key pairs,
  profile key, `masterKey` or `accountEntropyPool`, `ephemeralBackupKey` (link-and-sync).
- `ts/textsecure/AccountManager.preload.ts` `#createAccount` (line 964) registers the device with
  `deviceName` (encrypted with the identity key, line 334).
- UI: `ts/components/InstallScreen.dom.tsx`, `ts/components/installScreen/*`, smart container
  `ts/state/smart/InstallScreen.preload.tsx`.
- Vernam facts that follow: Desktop holds **my party's ACI identity key pair**
  (`signalProtocolStore.getIdentityKeyPair(ourAci)`, `SignalProtocolStore.preload.ts` line 377,
  a libsignal `IdentityKeyPair`; `publicKey.serialize()` is the 33-byte form) and the peer's
  identity key (`loadIdentityKey(serviceId)`, line 2025). So Desktop computes the same role
  (SPEC 2.1) as my phone. Normalize the peer key with `PublicKey.deserialize(k).serialize()`
  before the comparison; I did not verify that every stored record is already 33 bytes **[U]**.
- The Signal linking is unchanged. The pad transfer is a second, separate step (section 9).

## 7. UI insertion points

- **Settings:** `ts/types/Nav.std.ts` `enum SettingsPage` (line 67). Add `Vernam` (left nav) and,
  if needed, sub-pages. Rendered by `ts/components/Preferences.dom.tsx` (pages switch around
  line 1688 for `Privacy`; nav buttons around line 2686), smart container
  `ts/state/smart/Preferences.preload.tsx`. Put the page itself in
  `ts/vernam/components/PreferencesVernam.dom.tsx` and add one `// VERNAM:` branch and one nav
  button.
- **Conversation details:** `ts/components/conversation/conversation-details/ConversationDetails.dom.tsx`
  (rows near "notifications", line 632). Add one `PanelRow` "Vernam pad" that opens a new panel.
  Panels: `ts/types/Panels.std.ts` `enum PanelType` (line 6), routed in
  `ts/state/smart/ConversationPanel.preload.tsx` (line 402 and the switch at line 472). Add
  `PanelType.VernamPad` → `ts/vernam/components/VernamPadPanel.dom.tsx` (budget, transfer, verify
  code, retire).
- **Message bubble badge:** `ts/components/conversation/Message.dom.tsx` (status/metadata area).
  One prop `isVernam` from `getPropsForMessage`.
- **Composer:** disable send (until `SPLIT`), link previews and attachments that are not
  pad-protected in a Vernam conversation; show the pad budget.

## 8. Native module: `vernam-node`

How Desktop loads its native code today:

- `@signalapp/libsignal-client` 0.108.0 ships `prebuilds/<platform>-<arch>/@signalapp+libsignal-client.node`
  and loads it with `node-gyp-build` (`dist/Native.js`: ``load(`${import.meta.dirname}/../`)``).
- Workspace native packages (`packages/clonefile`, `packages/mute-state-change`, `packages/windows-ucv`)
  build with node-gyp at install and are depended on as `"workspace:*"` (`package.json` line 134-140).
- `rolldown.config.ts` `external` (line 11) lists every native package so the bundle `require`s it
  at run time.
- electron-builder: `asarUnpack: ["**/*.node"]`; `files` lists each native path explicitly
  (`node_modules/@signalapp/libsignal-client/prebuilds/${platform}-${arch}/*.node`, …); on macOS
  `mergeASARs` + `singleArchFiles` for the universal DMG.
- `pnpm install` runs `electron-builder install-app-deps` (`@electron/rebuild`, Electron 45.4.1,
  `buildFromSource=false`) for node-gyp modules. A napi-rs addon with Node-API needs no rebuild.
- The packaged app has `.node` files under `Contents/Resources/app.asar.unpacked/` **[V]** (the
  dry run listed libsignal-client, sqlcipher, ringrtc, clonefile, mute-state-change,
  mac-screen-share, fs-xattr).

Plan:

1. New crate `crates/vernam-node` in the core repo (napi-rs, Node-API 8+). It wraps the same calls as
   `vernam-ffi` (`VernamPad::open/create/encrypt_text/encrypt_file/decrypt_kept/decrypt_file_kept/
   take_due_controls/budget/info`, transfer receive, `envelope_pad_tag`) and the Vernam store.
   Like `vernam-ffi`, it opts out of the workspace `unsafe_code = "forbid"` (napi's generated glue
   needs `unsafe`); its own source keeps `#![deny(unsafe_code)]` except the generated module.
   Heavy work (file encrypt, transfer) runs on the libuv thread pool (`AsyncTask`) so the preload
   thread does not block.
2. Build with `heavy.sh cargo build --release` per target (`aarch64-apple-darwin`,
   `x86_64-apple-darwin`; Linux/Windows later) and copy to
   `packages/vernam-node/prebuilds/<platform>-<arch>/vernam-node.node`. Commit the prebuilds or
   build them in a script; do not build Rust in `pnpm install`.
3. `packages/vernam-node/package.json` (`"name": "@vernam/node"`, `main` uses `node-gyp-build`),
   `"@vernam/node": "workspace:*"` in the root `package.json`, `'@vernam/node'` in rolldown
   `external`, its prebuild path in `build.files`, and its arm64/x64 paths in
   `mac.singleArchFiles`. Only the host addon (darwin-arm64) is built today; since 2026-12-07
   `scripts/vernam/check-vernam-node.mjs` (afterPack) fails any pack whose arch has no addon, so
   the x64 zip and the universal DMG need `TARGET=x86_64-apple-darwin` built first (the
   `x86_64-apple-darwin` rustup target is not installed on the build Mac).
4. Call it only from `*.preload.ts` / `*.node.ts` files under `ts/vernam/`.

## 9. Pad for Desktop: party-internal transfer

- Desktop is the **receiver** in SPEC 5.1: it shows `vernam-xfer:2:` + base64url(secret ||
  x25519_pub || hints) as a QR code; my phone scans it and sends. No camera needed on Desktop.
  Desktop already renders QR codes for linking (install screen); reuse that component.
- Code mode (SPEC 5.2): Desktop shows or types the 10-digit SPAKE2 code.
- Courier (SPEC 5.10): **removed from app UI on 2026-12-09** (SPEC 5.11: no pad material over
  the internet; a share sheet can send the file over it). Desktop's courier import and its
  stored pairing go. The copy runs over the local network or a cable only, and the listener's
  hints must pass `transfer_address_allowed`.
- TCP listener: in `vernam-node` (Rust `std::net`), started from the preload. A first listen
  triggers the macOS application firewall prompt for an unsigned/ad-hoc app **[U]**.
- The verify code (SPEC 5.8) is compared on both screens before the pad is usable.
- **[spec]** SPEC 5.6 metadata carries `sender_identity` and `receiver_identity` as the two
  *parties*. In a party-internal transfer both devices are the same party. Define that the meta
  names the pad's two parties (me and the peer), add a flag "party-internal copy", and have the
  receiver check `sender_identity == my identity` instead of the peer's.
- **[spec]** The copy must carry my party's current consumed set and cursors (or the phone must
  reserve a `SPLIT` range first), otherwise Desktop could send from keystream the phone already
  used. A plain pad copy is not enough. Until `SPLIT` exists, Desktop must not send.

## 10. Pad vault on Desktop

- `vernam-ffi` asks for a `KeyVault` (wrap key + monotonic counter). On Desktop the wrap key can be
  stored with Electron `safeStorage` (macOS Keychain item named after `productName`, so
  "Vernam Safe Storage" **[U]**: I did not check Electron's exact service name).
- There is no hardware monotonic counter. The counter lives with the wrap key, so a restore of the
  user's disk and Keychain rolls both back (same class of limit as STATUS gap 7).
- **Shredding is by overwrite (a SPEC 2.3 deviation, audit D9, 2026-12-07).** Each wrap key is a
  file sealed with the one long-lived `safeStorage` key; `destroy` overwrites and unlinks it. An
  APFS local snapshot (hourly, about 24 h, not covered by `tmutil addexclusion`) or the SSD can
  keep an old key file, which opens with the login Keychain. A per-key Keychain item would not
  help: it is also a row in a file on the same disk. Settings, "One-time pad", states the limit
  (`3b9625921`); the `vaultStore.node.ts` header names it.
- The counter files are never removed (`VaultStore` has no `forgetCounter`, unlike the phones).
  A new copy of a pad that was on this computer before starts below the old counters, and since
  core `4e67405` (hand-off counter) it would burn if the old copy had called `release()`.
- `getSQLKey` (`app/main.main.ts` line 1783) shows how Signal handles safeStorage backend changes
  on Linux; copy its failure handling (refuse to open, do not fall back to plaintext).

## 11. Identity, updates, telemetry, URL schemes

### 11.1 Names (`package.json`)

| Key | Signal value | Vernam value |
|---|---|---|
| `name` | `signal-desktop` | `vernam-desktop` (also AUMID: `app/startup_config.main.ts` uses `org.whispersystems.${name}`; change that string to `chat.vernam.${name}`) |
| `productName` | `Signal` | `Vernam` |
| `build.appId` | `org.whispersystems.signal-desktop` | `chat.vernam.desktop` (changed 2026-12-10: prefix im.vernam -> chat.vernam) |
| `desktopName` | `signal.desktop` | `vernam.desktop` |
| `build.linux.executableName` | `signal-desktop` | `vernam-desktop` |
| `build.linux.desktop.entry.StartupWMClass` | `signal` | `vernam` |
| `build.win.signtoolOptions` | Signal's certificate | remove (unsigned) until we have one |
| `build.mas*` `ElectronTeamID` | `U68MSDN6DR` | remove (no Mac App Store build) |

`scripts/prepare_staging_build.mjs` changes exactly this set of keys for "Signal Staging"; use it as
the checklist for a `scripts/vernam/prepare-vernam-identity.mjs` or commit the values directly.

**userData.** `app/user_config.main.ts` sets userData only for `storagePath`, `storageProfile`
(`Signal-<profile>`, dev/test/staging) or AppImage. Otherwise Electron's default
`appData/<productName>` applies: `~/Library/Application Support/Signal` today, and
`~/Library/Application Support/Vernam` after the rename. Also change the `Signal-${storageProfile}`
template to `Vernam-…` so a dev build does not use `Signal-development`. The single-instance lock
and the SQLCipher key (config.json) follow userData, and the safeStorage Keychain item follows the
app name, so nothing is shared with an installed Signal Desktop.

**Hazard seen in the dry run:** the unpacked build is `release/mac-arm64/Signal.app` with bundle id
`org.whispersystems.signal-desktop`. Opening it before the rename would use the real Signal's
userData and Keychain item. I deleted the dry-run output.

### 11.2 Updates (must be off)

- `config/production.json`: `"updatesEnabled": true`; `config/default.json`:
  `"updatesUrl": "https://updates2.signal.org/desktop"`, `"resourcesUrl": "https://updates2.signal.org"`,
  `updatesPublicKey`, `appImageUpdatesPublicKey`.
- `ts/updater/index.main.ts` `autoUpdateDisabled()` (line 70): `!app.isPackaged ||
  !config.get('updatesEnabled')`. `ts/updater/common.main.ts` line 1082 reads `updatesUrl`.
- electron-builder `publish` targets: `mac.publish` and `win.publish` =
  `https://updates.signal.org/desktop` (generic provider, used to write `latest*.yml`); NSIS
  downloads its custom binary from `updates.signal.org/desktop/nsis/…`.
- Vernam: `updatesEnabled: false` in `production.json`, `updatesUrl` and both update keys set to
  empty/invalid, `publish: null` (or `--publish never`) for every platform, and a hard
  `return true` in `autoUpdateDisabled()` (`// VERNAM:`). Remove the Windows custom NSIS URLs or
  build only macOS for now.
- `resourcesUrl` also serves badges, sticker/emoji assets and story onboarding images
  (`ts/textsecure/WebAPI.preload.ts` line 1840, 2207, 2705); keep it (it is Signal content, like
  any linked device) or point it at nothing and accept missing badges.
- **Build expiry.** `scripts/get-expire-time.mjs` writes `buildExpiration = creation + 90 days`
  (30 for non-updatable versions) into `config/local-production.json`; with auto-download off,
  `ts/util/buildExpiration.std.ts` `getBuildExpirationTimestamp` subtracts 60 more days, and a
  server value (`remoteBuildExpiration`) can shorten it. An expired build stops working. So a
  Vernam build lives **30 days** with updates off. Either rebuild monthly from a new upstream tag
  (Signal's servers also refuse old client versions) or extend it locally; rebasing is the honest
  answer.

### 11.3 Crash reporting and telemetry

- `app/crashReports.main.ts`: `crashReporter.start({ uploadToServer: false })` (line 113). Dumps
  stay local; nothing is sent automatically.
- Debug logs: `ts/logging/uploadDebugLog.node.ts` uploads to `https://debuglogs.org` only when the
  user presses "submit debug log". Vernam: remove the upload button or point `BASE_URL` at
  nothing; crash dumps may be offered for upload in the same dialog.
- Spell check dictionaries on Windows/Linux download from
  `https://updates.signal.org/desktop/hunspell_dictionaries/<electron version>/`
  (`app/updateDefaultSession.main.ts` line 17); macOS uses the system checker.
- Donations (`signaldonations.org`) and support links are user-initiated web links; hide them.
- I found no third-party analytics SDK in `app/` or `ts/`.

### 11.4 URL schemes

- electron-builder `protocols`: `{ name: "sgnl-url-scheme", schemes: ["sgnl", "signalcaptcha"] }`
  (in the packaged `Info.plist` `CFBundleURLSchemes` **[V]**).
- `app/main.main.ts` line 2808-2825 calls `app.setAsDefaultProtocolClient('sgnl')` and
  `('signalcaptcha')` **at every start** if not already default. A fork keeping this would steal
  `sgnl://` links from the user's real Signal. Vernam: register only `vernam` (for
  `vernam-xfer:`-style deep links if we want them), and remove both calls.
- Routes: `ts/util/signalRoutes.std.ts` (`SignalRouteProtocols` line 31) parses `sgnl:`
  (`signal.me`, `joingroup`, `linkdevice`, `addstickers`, `show-conversation`, …). Keep parsing
  `https://signal.me/...` links inside messages; drop OS-level `sgnl:` handling.
- `signalcaptcha:` is how signalcaptchas.org returns a solved challenge (used for rate-limit
  challenges, `ts/challenge.dom.ts`). Without it, a send that hits a challenge cannot be solved
  in Vernam. **Open:** keep `signalcaptcha` handling without making Vernam the default handler,
  or let the phone solve challenges.

## 12. Build (done 2026-12-07)

Toolchain: Node 24.22.3 (`~/.nvm/versions/node/v24.22.3`, per `.nvmrc`), pnpm **11.24.0** (from
`devEngines.packageManager`; not installed on the box). The first build used
`npm i -g --prefix <scratch>/pnpm11 pnpm@11.24.0`, in a temporary folder that a cleanup or a
reboot deletes. For a durable copy use `npm i -g --prefix ~/.local/share/pnpm11 pnpm@11.24.0` and put
its `bin` first in `PATH`. `scripts/heavy.sh` takes its lock from `$VERNAM_HEAVY_LOCK`, else
`vernam-heavy.lock` under `$TMPDIR`; it creates the folder (before 2026-12-07 a missing folder
made it wait forever).
Both scripts set `PATH` to that pnpm and Node, `CI=true`, `CSC_IDENTITY_AUTO_DISCOVERY=false`.

| Step | Command (inside `heavy.sh`) | Time | Result |
|---|---|---|---|
| Install | `NODE_OPTIONS=--max-old-space-size=4096 pnpm install --frozen-lockfile --child-concurrency=2 --network-concurrency=8` | 40 s | OK. Built fs-xattr, clonefile, mute-state-change with node-gyp; ringrtc prebuild fetched; `electron-builder install-app-deps` for Electron 45.4.1 arm64; postinstall `build:acknowledgments`. |
| Generate | `pnpm run generate` (= `build:protobuf`, `build:emoji-data`, `build:rolldown:prod`, then icu types, compact locales, styles, expire time, policy files, db-schema) | 5 s | OK. `build:db-schema` skips in CI without `--check`. |
| Package (dry run) | `SKIP_SIGNING_SCRIPT=1 SIGNAL_ENV=production NODE_OPTIONS='--import=tsx --max-old-space-size=4096' pnpm exec electron-builder --config.extraMetadata.environment=production --config.directories.output=release --mac dir --arm64 --publish never` | 14 s | OK. Unpacked `release/mac-arm64/Signal.app`, 323 MB, unsigned, notarize skipped (no `APPLE_USERNAME`). Deleted after inspection (section 11.1 hazard). |

Notes:

- `pnpm run build:dev` = `generate` + a second `build:rolldown:prod`; `generate` already bundles, so
  it is enough for a dev bundle.
- The full release is `pnpm run build` (= `generate`, `build:rolldown:prod`, `build:release`),
  which makes zip + universal DMG; the dry run above skips the DMG and signing.
- Not run, by the rules: `pnpm run test-node` (electron-mocha starts Electron), `test-electron`,
  `test-mock`, `pnpm start`. Unit tests for `ts/vernam/**` must run under plain Node
  (`vitest.config.mts` exists for some packages; or `node --test` with `--import=tsx`). `pnpm run
  check:types` (tsc over the tree) was not run; it is safe and should gate Vernam commits.
- The install and build left `git status` clean: generated files (`ts/protobuf/compiled.*`,
  `config/local-production.json`, `release/`) are ignored.
- Workspace safety: `pnpm-workspace.yaml` has `minimumReleaseAge: 4320` (3 days) and
  `blockExoticSubdeps: true`; keep them when adding `@vernam/node`.

## 13. Upstream merge strategy

- Keep Vernam code in `ts/vernam/**`, `packages/vernam-node/**` and `ts/vernam/components/**`.
  Every edit to an upstream file is a small hook marked `// VERNAM:`.
- Hooks expected (about 15): `SendMessage.preload.ts` (options type, constructor, `toProto`),
  `sendNormalMessage.preload.ts` (`getMessageSendData` + 3 pass-throughs), `MessageReceiver.preload.ts`
  (2 extract calls), `Types.d.ts` (`ProcessedDataMessage.vernamEnvelope`),
  `handleDataMessage.preload.ts` (decrypt before `message.set`), `composer.preload.ts`
  (`sendMultiMediaMessage`, link preview gate), `message.preload.ts` (`text`, `isVernam`, edit and
  forward gates), `AttachmentDownloadManager.preload.ts` (carrier decrypt), `Nav.std.ts` +
  `Preferences.dom.tsx`, `Panels.std.ts` + `ConversationPanel.preload.tsx` +
  `ConversationDetails.dom.tsx`, `updater/index.main.ts`, `main.main.ts` (URL schemes),
  `user_config.main.ts`, `startup_config.main.ts`, `package.json`, `rolldown.config.ts`, config JSON.
- Rebase onto each new stable tag (`git tag -l 'v*' --sort=-v:refname | grep -vE 'alpha|beta'`);
  `grep -rn 'VERNAM:'` lists what to re-check. Also run the field-number check from
  carrier-decision open issue 2 (`grep -rn '= 22094' protos/` must stay empty).

## 14. Open issues

1. **[spec] `SPLIT`** (STATUS gap 5) blocks Desktop sending. Until then Desktop is receive-only.
2. **[spec] Same-party transcript decrypt** (section 3.2): my phone's outgoing envelopes must be
   readable on Desktop and the reverse, without breaking the "region not owned by the peer" rule
   for peer traffic.
3. **[spec] Party-internal transfer metadata and consumed-state copy** (section 9).
4. **[spec] SPEC 2.9 inner file header** (content type, file name) for `B_*` on Desktop.
5. Build expiry: a Vernam Desktop build stops after 30 days with updates off (section 11.2).
6. `signalcaptcha:` challenge handling without stealing the scheme (section 11.4).
7. Not verified: Electron's safeStorage Keychain service name, the macOS firewall prompt for the
   transfer listener, that all stored peer identity keys are 33 bytes, and every hook above at run
   time (nothing was launched).
8. Reverse-DNS app id for Vernam: `chat.vernam.desktop`. Andrew chose the prefix on 2026-12-10
   (research 16 decision 1) (changed 2026-12-10: prefix im.vernam -> chat.vernam).

## 15. What the fork does now (stages 1 to 3, 2026-12-07)

Branch `vernam` in `vernam-desktop`. Vernam code is in `ts/vernam/**`; each upstream hook
is marked `// VERNAM:` (`git grep -n "VERNAM:"`). Nothing below has run in the app: Electron was
never launched, and no transfer with a phone has completed.

- **Stage 1** (`82f363075`..`f349aee43`): the rebrand (section 11), the `@vernam/node` workspace
  package and its sync script, and the `KeyVault` on Electron `safeStorage`
  (`vault.main.ts`, `keyVault.preload.ts`).
- **Stage 2** (`3bed99a46`..`b42f428b2`): field 22094 (`carrier.std.ts`), the Vernam text store
  (`store.node.ts`, AES-256-GCM under a vault key), the engine (`engine.node.ts`: seal once per
  message id, open inside the keep callback), and the send, receive, bubble, search, edit and
  delete hooks. A linked device sends only from its own non-revoked `SPLIT` text entries
  (`model.std.ts` `computeSendStatus`).
- **Stage 3** (`fa8ddf940`..`cab2dc759`):
  - The per-file choice (SPEC 2.9): a dialog offers "Over the pad" (at most 16 MiB, and only
    when `recommendAttachmentMode` says `PadProtected`) or "Signal only". Text in a pad chat
    still goes over the pad or not at all.
  - A lock badge in the metadata row of a message the pad opened or sealed.
  - The "One-time pad" panel in a one-to-one chat's details: status, this computer's `SPLIT`
    entries, the file budget, "Get pad from my phone" (QR code or 10-digit code with the
    listener's IPv4 addresses, progress, then the 4 words and 12 digits to compare), courier
    import (`*.vpadx`, for the QR pairing kept in the Vernam store), and Retire (`RETIRE` to the
    peer plus a sent transcript to our devices, then shred). Section 9 is the protocol.
  - `controlSend.preload.ts`: a control envelope goes as field 22094 of a stub DataMessage that
    makes no chat row. Best effort, no job queue.
  - Settings, "One-time pad": why a computer cannot make pads, and how the phone sends them.
- **Audit fixes (2026-12-07, `docs/audits/2026-12-07-*.json`):** an unreadable pad registry
  blocks every one-to-one send, forward, edit and link preview instead of reading as "no pads"
  (`700fe4600`, D1); `canForward()` refuses a pad message, so select mode cannot forward one
  (`daf64548e`, D2); the kept text carries its envelope id, so a redelivery after a crash finds it,
  and an hourly sweep after the queue drains confirms or deletes marked records (`f65ad43c0`, D3);
  controls go with no body, like the phones, and a control envelope never makes a row
  (`17b5abbdc`, `f65ad43c0`, D6); Settings states the shredding limit (`3b9625921`, D9, section
  10). The addon and typings follow core `4e67405` (`f931c2366`). Review follow-ups are in
  STATUS ("Desktop", "Open on Desktop").
- **Tests:** `pnpm run test:vernam` (plain Node, the real addon; no Electron).
- **Still open:** Desktop sends no `ACK`, `LOW` or `RELEASE`; there is no unlink `RELEASE`;
  there is no UI to save an opened file; a Signal-only file in a pad chat has no label in its
  bubble (only the missing lock shows it); the phone side of the device copy is not checked
  against this receiver.
