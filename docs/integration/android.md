# Vernam on Android: integration map of the Molly fork

> **New base (2026-12-09, Andrew's decision): upstream Signal-Android, not Molly.** The Android app
> is now https://github.com/andrewschreiber/vernam-android, branch `vernam`, forked from Signal-Android tag `v8.37.3`
> (the newest stable release; the same Signal version as Molly `v8.37.3-2`, so the hook sites below
> still apply with `S/` and `L/`, and `M/` paths do not exist there). The Vernam layer was ported
> from this Molly fork, which stays unchanged as the reference. What changed (push is websocket-only
> until a UnifiedPush + MollySocket port; no FCM, because Signal's Firebase sender belongs to
> Signal's package), how to build it (`githubProdDebug`) and the open decisions are in
> `VERNAM.md` in that repository. Sections 4, 8 and 9.1 below describe Molly only.

Date: 2026-12-06. Fork: the earlier Molly-based fork (not published), branch `vernam`, at Molly tag `v8.37.3-2`
(`9b9e63b194`, Signal-Android 8.37.3, `canonicalVersionCode = 1786`). No app code is changed yet.
All paths are relative to that fork's root unless stated. Short forms used below:

- `S/` = `app/src/main/java/org/thoughtcrime/securesms/`
- `M/` = `app/src/main/java/im/molly/`
- `L/` = `lib/libsignal-service/src/main/java/org/whispersystems/signalservice/`

Contract: `docs/SPEC-v0.md`. A line tagged **[spec]** is a gap or a choice the spec must make.
A line tagged **[U]** is not verified.

## 0. Summary

- **Send choke point (text):** `S/sms/MessageSender.java` `send(...)`, just before
  `insertMessageOutbox(...)`. Seal the text there into a carrier attachment, the same way Signal
  adds a long-text attachment (`S/util/MessageUtil.kt` `getSplitMessage`).
  `sendPushWithPreUploadedMedia(...)` and `sendMediaBroadcast(...)` **cannot** take the carrier:
  both assert `message.getAttachments().isEmpty()` (section 1.3).
- **Wire choke point:** `S/util/SignalServiceTransformExtensions.kt` `OutgoingMessage.toDataMessage()`.
  The live 1:1 job `S/jobs/IndividualSendJobV2.kt` calls it. When a carrier is present, set the body
  to the stub and send only the carrier pointer.
- **Attachment sealing:** `S/jobs/PushSendJob.kt` `enqueueCompressingAndUploadAttachmentsChains`.
  Put a seal job between compression and upload for each pad-protected item.
- **Receive:** `S/messages/DataMessageProcessor.kt` `handleMediaMessage` stores the message with the
  carrier as a pointer. Force the carrier download, then decrypt in a job that runs after
  `AttachmentTable.finalizeAttachmentAfterDownload` (`S/jobs/AttachmentDownloadJob.kt` `retrieveAttachment`).
  The plaintext replaces the stub body with `MessageTable.updateMessageBodyAndType` (private today).
- **What official clients show:** a document card named by the carrier `fileName` with "Unnamed
  file" as the fallback, the byte size, and the stub body as message text.
- **MollySocket:** keep `M/unifiedpush/*` and `S/jobs/UnifiedPushRefreshJob.kt` untouched. Change
  nothing in `fetchesMessages`.
- **Camera:** the app uses CameraX (`feature/media-send`, `feature/camera`, `lib/qr`). Only
  `S/ringrtc/Camera.java`, `S/ringrtc/CameraFpsRanges.kt` and `feature/camera/.../CameraXUtil.kt`
  import `android.hardware.camera2`. No code uses `RAW_SENSOR` or `createCaptureSession`. Build
  the RAW screen on Camera2 directly in the new `:vernam` module.
- **Native code:** no module in the repo builds a `.so`. libsignal comes as the AAR
  `im.molly:libsignal-android:0.108.0-1`. Ship `vernam-ffi` the same way: a prebuilt AAR or a
  `jniLibs` folder in `:vernam`, built by `cargo ndk`.
- **Build:** see section 8 for the working command. JDK 17 does not work: Molly needs JDK 21.

## 1. Send path and the Vernam hook (SPEC-v0 section 3)

### 1.1 Text message, step by step

1. UI: `S/conversation/v2/ConversationRepository.kt` `sendMessage(threadId, threadRecipient, ..., body, slideDeck, ...)`
   (line ~506). It calls `MessageUtil.getSplitMessage` (body over 2 KiB becomes a `text/x-signal-plain`
   `TextSlide`), builds an `OutgoingMessage` (`S/mms/OutgoingMessage.kt`, a `data class`), then calls
   `MessageSender.send(...)` or `MessageSender.sendPushWithPreUploadedMedia(...)`.
   Other callers of `MessageSender.send` (grep, 2026-12-06): `S/notifications/RemoteReplyReceiver.java`
   (reply from the notification), `S/sharing/MultiShareSender.java`, `S/mediasend/v2/MediaSelectionRepository.kt`
   (also `sendMediaBroadcast` and `sendStories`), `S/mms/AttachmentManager.java`,
   `S/stories/viewer/reply/direct/StoryDirectReplyRepository.kt`, `S/stories/viewer/reply/group/StoryGroupReplySender.kt`,
   `S/recipients/RecipientUtil.java`, `S/groups/GroupManagerV2.java`,
   `S/components/settings/app/privacy/expire/ExpireTimerSettingsRepository.kt` (an expiration-timer
   update), and the internal `DataSeedingPlaygroundViewModel.kt`. Several of these are not user text,
   so the seal hook must gate on the message kind (section 1.3).
2. `S/sms/MessageSender.java` `send(...)` (line ~214): `insertMessageOutbox(...)` (line ~228), then
   `sendMessageInternal` (line ~606) → `sendMediaPush` (line ~633). With no upload job ids (the
   `send(...)` path) it calls `IndividualSendJobV2.enqueue(...)`. With upload job ids (the
   pre-upload path) it calls `IndividualSendJobV2.create(...)` directly and **skips**
   `enqueueCompressingAndUploadAttachmentsChains`. Groups: `PushGroupSendJob`; distribution lists:
   `sendDistributionList`. `MessageSender.resend(...)` (line ~558) re-runs `sendMessageInternal` on
   the stored row; it does not rebuild the message.
3. `S/jobs/IndividualSendJobV2.kt` `enqueue` calls `PushSendJob.enqueueCompressingAndUploadAttachmentsChains`
   (compression → optional waveform → `AttachmentUploadJob` per attachment), then adds the send job
   with those upload jobs as dependencies.
4. `IndividualSendJobV2.doWork()` (line ~149) loads the `OutgoingMessage`, checks the 2 KiB inline body
   limit (`L/api/messages/SignalServiceMessageLimits.kt` `MAX_INLINE_BODY_SIZE_BYTES`), and calls
   `message.toDataMessage()` (`S/util/SignalServiceTransformExtensions.kt` line ~56). That function builds
   the wire `DataMessage`: `body`, `bodyRanges`, `preview`, `quote`, `attachments`
   (`toAttachmentPointerProto()`, which needs the upload's `remoteLocation/remoteKey/remoteDigest`).
5. `sendPrimaryMessage` wraps it in `Content` (or `EditMessage`), then
   `SignalNetwork.messageService.sendMessage(...)`. `sendSyncMessage` sends a `SentTranscript` with the
   **same** `Content` to my own linked devices.

`S/jobs/IndividualSendJob.kt` (V1, `deliver()` builds `SignalServiceDataMessage` with
`.withBody(message.body).withAttachments(...)`, line ~224) is still registered in
`S/jobs/JobManagerFactories.java` for old queued jobs. `MessageSender` no longer enqueues it.
Hook V2. Leave V1 alone: its queued jobs drain once after the upgrade. V1 is constructed only by
its `Factory` (`IndividualSendJob.kt` line ~346, registered under `IndividualSendJob.KEY` and the
legacy key `"PushTextSendJob"`). No code creates a new V1 job, so no flag routes sends to it.

### 1.2 Attachment message

Same path. The differences:
- With media picked in the media-send screen, `S/mediasend/MediaUploadRepository.java` (line ~167) and
  `S/mediasend/v3/MediaSendV3PreUploadRepository.kt` (line ~28) **pre-upload** each item while the user
  is still composing (`MessageSender.preUploadPushAttachment`, line ~461: compression job + upload
  job). `sendPushWithPreUploadedMedia` then reuses those uploads.
- **For a pad-protected item, pre-upload must be off.** Otherwise the plain file is already on the CDN
  (Signal-encrypted only) before the user picks "pad-protected". A pre-uploaded item also never
  passes through `enqueueCompressingAndUploadAttachmentsChains` (see 1.1 step 2), so the seal job
  would not run. Hook: skip `preUploadPushAttachment` when the chat is a Vernam chat and the item is
  pad-protected, and send that message through `MessageSender.send(...)` with the attachments on
  the `OutgoingMessage` (in `ConversationRepository.sendMessage`, `preUploadResults` is then empty).
- The media-send screen's own send button uses `MediaSelectionRepository` →
  `MessageSender.sendMediaBroadcast(...)`, which also requires pre-uploads and no attachments on the
  message. It must route a Vernam chat to `MessageSender.send(...)` as well.
- `S/jobs/AttachmentCompressionJob.java` `compress()` resizes images and transcodes video. It passes
  any other content type through ("Not compressing.") when the size limit is met.

### 1.3 The hook design (recommended)

Signal's long-text attachment is the model: a hidden attachment that is created at compose time,
uploaded by the normal chain, and folded back into the body on display.

**Text:**
1. In `MessageSender.send(...)`, before `insertMessageOutbox`:
   `message = VernamHooks.sealOutgoing(context, message)` (one line, marked `// VERNAM:`).
   Not in `sendPushWithPreUploadedMedia(...)` or `sendMediaBroadcast(...)`: both start with
   `Preconditions.checkArgument(message.getAttachments().isEmpty(), ...)`, so adding a carrier there
   throws. When a Vernam chat reaches either method, the caller must use `send(...)` instead
   (section 1.2). Gate: seal only a 1:1 chat with an active pad and Vernam mode on, and only user
   content. Skip `isExpirationUpdate`, a story or story reply (`storyType`, `parentStoryId`), a group
   update, a profile-key update, a poll, a payment and a gift badge (the callers in 1.1 step 1 send
   all of these through `send(...)`). For a sealed message, it:
   - encrypts the full body (not the 2 KiB split body; also fold any `text/x-signal-plain` slide back
     in) with `vernam-ffi` `encrypt(kind = Text)`. Per spec 2.6 step 3, the FFI reserves and persists
     state before reading pad bytes, so a crash after this point burns the range and never reuses it.
   - adds one carrier `Attachment` (blob URI, `contentType = "application/vnd.vernam.otp"`,
     `fileName` constant, no caption, no width/height, no blurhash) to `attachments`,
   - drops the `TextSlide`, keeps `body` = the plaintext for **local** display.
   - clears `linkPreviews`, `sharedContacts` and the quote's attachment.
     `PushSendJob.enqueueCompressingAndUploadAttachmentsChains` (line ~75) uploads link-preview
     thumbnails, shared-contact avatars and the quote attachment with the message, so they must be
     gone before the row is inserted, not only from the wire message.
   The sender's local row keeps the plaintext body (Molly's SQLCipher DB) plus the hidden carrier.
2. In `toDataMessage()`: if the message carries a Vernam carrier, then `body = "🔒 Vernam message"`,
   `attachments = [carrier pointer]` only, `bodyRanges = []`, `preview = []`, `contact = []`, no
   `sticker`, and the quote is reduced to `id + author` with `text = ""` and no attachments (the
   quoted text is plaintext otherwise). `toDataMessage` (line ~56) sets each of these fields from the
   `OutgoingMessage`.
   This also covers the sync transcript, because `sendSyncMessage` reuses the same `Content`.
3. Retries reuse the stored carrier. The job never re-encrypts, so a retry burns no new pad.

**Pad-protected attachment:**
1. In `PushSendJob.enqueueCompressingAndUploadAttachmentsChains`, for each pad-protected item build
   the chain `AttachmentCompressionJob(orig)` → `VernamSealAttachmentJob(orig)` → upload of the carrier.
   The seal job encrypts the **compressed** file (encrypting first would spend pad on an uncompressed
   original), writes the carrier row, and uploads it (or enqueues `AttachmentUploadJob(carrierId)`; then
   the send job must depend on that id, so pre-create the carrier row at enqueue time).
   The original is never uploaded. `markAttachmentsUploaded` must skip it.
2. `toDataMessage()` sends only carrier pointers for a Vernam message, as for text.
3. Signal-only items in the same message go through unchanged; the UI labels each item (spec 2.9).
   Simplest v0 rule: a message is either all-Vernam or all-Signal. Split mixed picks into two messages.

**Not covered in v0 (keep Signal-only, label them):** groups (`PushGroupSendJob`, v0 is two-party),
stories, reactions, stickers, polls, payments, edits (`EditMessage`; disable "Edit" on Vernam
messages), view-once, typing and receipts.

**[spec]** gaps found while mapping:
- Spec 2.6 says `content` but defines no inner format. Text needs at least the UTF-8 body. Styles
  (`bodyRanges`), a quote and a link preview are plaintext metadata today; v0 drops them. An inner
  format (for example a small protobuf: body, ranges, quote text) is a spec decision.
- Spec 2.9 encrypts "the whole file" but carries no content type, file name or dimensions. The
  receiver cannot tell a JPEG from a PDF. The bulk plaintext needs a small header inside the
  envelope (content type, file name, width, height, duration) or a paired text envelope.
- Carrier `AttachmentPointer` fields: set `contentType`, `size`, `fileName` only. `blurHash`, `width`,
  `height`, `caption` and `flags` (voice note, gif) would leak the content. The CDN sees the padded
  envelope size, which reveals the bucket only.
- Text inline in the body (base64 of the envelope, ~404 chars for the 256 bucket) avoids a CDN
  round trip per message, but official clients would show base64 text, and the 4096 and 16384
  buckets exceed the 2 KiB inline limit. Record it in the carrier spike; the attachment stays the
  v0 choice.
- Linked devices: the envelope is built once per message. Signal encrypts the same envelope for
  each device, including the MollySocket device, so fan-out spends no extra pad (this answers
  research 06, risk 6). The peer's linked devices and my own linked devices get the stub unless
  they hold the pad.

## 2. Receive and decrypt path

1. Websocket or push wake → `S/messages/IncomingMessageObserver.kt` `processEnvelope(...)` (line ~326)
   → `processMessage` → `MessageDecryptor.decrypt(...)` (`S/messages/MessageDecryptor.kt` line ~99,
   Signal protocol / sealed sender) → `MessageContentProcessor.process(...)`.
2. `S/messages/MessageContentProcessor.kt` `handleMessage(...)` (line ~465) routes
   `content.dataMessage` to `DataMessageProcessor.process(...)` and `content.syncMessage` to
   `SyncMessageProcessor.process(...)`.
3. `S/messages/DataMessageProcessor.kt` `process(...)` (line ~123) picks a handler. A message with an
   attachment goes to `handleMediaMessage(...)` (line ~816): it builds an `IncomingMessage` with
   `body`, `attachments = message.attachments.toPointersWithinLimit()`, the quote and previews, calls
   `SignalDatabase.messages.insertMessageInbox(...)` in a transaction, then (in
   `runPostSuccessfulTransaction`) enqueues `AttachmentDownloadJob(forceDownload = false)` per attachment
   and updates the notification.
4. `S/jobs/AttachmentDownloadJob.kt` `doWork()` (line ~214): skips when
   `AttachmentUtil.isAutoDownloadPermitted` (`S/util/AttachmentUtil.kt` line ~51) says no, unless
   `forceDownload`. `retrieveAttachment(...)` (line ~317) downloads, checks the digest, and calls
   `SignalDatabase.attachments.finalizeAttachmentAfterDownload(messageId, attachmentId, input)`.

The carrier bytes are on the CDN, so the plaintext cannot exist when the message row is first
inserted. Decrypting inside `DataMessageProcessor` would block the receive pipeline on a download.
**Hooks (recommended):**
- `handleMediaMessage`: if any pointer has `contentType == application/vnd.vernam.otp` and the sender
  is a Vernam peer, (a) insert as today (the row holds the stub body, so nothing secret is stored
  or shown yet), (b) create its download job with `forceDownload = true, isHighPriority = true`. The
  default policy blocks "documents" on mobile data (`res/values/arrays.xml`
  `pref_media_download_mobile_data_default` = image, audio).
- `AttachmentDownloadJob.retrieveAttachment`, after `finalizeAttachmentAfterDownload`:
  `VernamHooks.onAttachmentDownloaded(messageId, attachmentId)`. This enqueues a `VernamOpenJob`.
- `VernamOpenJob` reads the carrier through `PartAuthority`/`AttachmentTable`, calls `vernam-ffi`
  `decrypt` (spec 2.7: reject with no state change, constant-time tag check, 16 failures burn the range).
  On success:
  - text: write the plaintext body. `MessageTable.updateMessageBodyAndType` (`S/database/MessageTable.kt`
    line ~797) is `private`; add one public wrapper (pattern: `updateBundleMessageBody`, line ~820).
    The wrapper must pass `maskOff = 0, maskOn = 0` to keep the row's type; `updateBundleMessageBody`
    resets the type to inbox, which is wrong for a sent row. The function updates the thread snippet
    (`threads.update`) and calls `notifyConversationListeners`. It does not touch the notification.
    Then delete the carrier
    (`AttachmentTable.deleteAttachment(id)`, line ~1709) and call `messageNotifier.updateNotification`.
  - pad-protected file: insert the plaintext as a new attachment with the content type from the inner
    header (**[spec]** above) via `AttachmentTable.insertAttachmentsForMessage(mmsId, ...)` (line ~2544),
    then delete the carrier. That function inserts one attachment row per item keyed by `mmsId`
    (`insertAttachmentWithData` when `uri != null`) and does not write the message row, so it looks
    safe on an existing row. **[U]** whether it notifies attachment observers; I did not trace
    `insertAttachmentWithData`.
  - record the per-message Vernam metadata (section 5.2) for the lock badge.
  On failure: set the body to a fixed local string ("Vernam: could not decrypt (<reason>)") and keep the
  carrier for a manual retry.
- `S/messages/SyncMessageProcessor.kt` `handleSynchronizeSentMediaMessage` (line ~841): my own linked
  devices get the same carrier. In v0 (one sending device per party) they show the stub.
- `S/messages/EditMessageProcessor.kt` `process`: ignore an edit that targets a Vernam message (v0).

The notification shows "🔒 Vernam message" until `VernamOpenJob` finishes, then it updates. Decrypted
plaintext lives in Molly's SQLCipher database like any message. Pad shredding (spec 2.3) does not
reach that copy: disappearing messages are the matching control.

**[spec]** Signal's own backup format exports that copy. `S/backup/v2/exporters/ChatItemArchiveExporter.kt`
serializes message bodies for Signal backups (`S/backup/v2/BackupRepository.kt`), which this
codebase also uses for remote backups and for message-history sync to a newly linked device. A
decrypted Vernam body in `message.body` therefore leaves the phone in those flows. Options: exclude
Vernam message ids in the exporter (one more hook), or keep the decrypted body only in the `:vernam`
database and show it at bind time. **[U]** which of these flows Molly exposes to users; I did not
trace the Molly settings for remote backups or link-and-sync.

## 3. How an unknown content type renders (`application/vnd.vernam.otp`)

This is what Molly and Signal-Android show, read from the code (I did not run an official client):
- `S/util/MediaUtil.java` `getSlideTypeFromContentType` (line ~83): not gif, image, video, audio, mms,
  long text or view-once → `SlideType.DOCUMENT` → `DocumentSlide`.
- `S/components/DocumentView.java` (line ~155): title = `fileName`, else the caption, else
  `R.string.DocumentView_unnamed_file` ("Unnamed file"). Size = `ByteSize(...).toUnitString(2)`. The
  type label = `MediaUtil.getFileType(fileName, uri)` (the extension).
- The `"🔒 Vernam message"` body shows as normal message text with the card.
- Auto-download: "documents" downloads on Wi-Fi only by default
  (`pref_media_download_wifi_default`); on mobile data the card waits for a tap. Tapping a downloaded
  card opens it with an external app (`OpenClickedListener`), which fails for this type.
- Recommendation for the carrier spike: `fileName = "vernam-message.vernam"`, so the card reads
  "vernam-message.vernam · 1.2 KB · vernam" with the stub text below it. Signal-iOS and Desktop must be
  checked in their own spikes (spec section 3).

## 4. MollySocket / UnifiedPush: what Vernam keeps

Files (all Molly code, keep them unchanged):
- `M/unifiedpush/MollySocketRepository.kt`: `createDevice()` → `verifyNewDevice(password)`:
  `linkDeviceApi.getDeviceVerificationCode()` (primary only), then
  `registrationApiV2.registerAsSecondaryDevice(aci, password, code, DeviceAttributes(fetchesMessages = true, name = "MollySocket", ...))`,
  then `loadPreKeys(deviceId)` so the primary has a session for it. `registerDeviceOnServer(url, device, endpoint, ping)`
  posts `ConnectionRequest{uuid, deviceId, password, endpoint, ping}` (`M/unifiedpush/model/ConnectionRequest.kt`).
- `S/jobs/UnifiedPushRefreshJob.kt` `onRun()` / `checkRegistrationStatus()` (line ~111): needs a VAPID
  key, an active distributor (`M/unifiedpush/UnifiedPushDistributor.kt`), an endpoint, and a MollySocket
  URL unless air-gapped. Creates the device once (`SignalStore.unifiedpush.device`), then re-registers.
- `M/unifiedpush/receiver/UnifiedPushReceiver.kt` (manifest line ~1574): `onNewEndpoint` →
  `refreshEndpoint`; `onMessage` → `FcmReceiveService.handleReceivedNotification(...)` (fetch now), or a
  "may have messages" notification while the app is locked.
- Settings UI: `M/unifiedpush/components/settings/app/notifications/*` (QR scanner for air-gapped mode).
- State: `S/keyvalue/UnifiedPushValues.kt` (`mollysocket.*`, `up.*` keys).
- `fetchesMessages` for the **primary**: `S/jobs/RefreshAttributesJob.java` line ~140
  (`!SignalStore.account().isFcmEnabled()`), at registration
  `S/registration/data/RegistrationRepository.kt` lines ~438 and ~523, and
  `S/registration/v2/AppRegistrationNetworkController.kt` line ~887. It is not always `true`: Molly
  ships its own FCM client (`core-gms/cloud-messaging`), and `ApplicationContext.java` (line ~626)
  sets `fcmEnabled` from the user's notification method (`NotificationDeliveryMethod.FCM` when Play
  Services is present). With FCM chosen, the primary reports `fetchesMessages = false`; with
  UnifiedPush or WebSocket, `true`. Do not touch these.

For the iOS plan (spec 6): only a primary can call `getDeviceVerificationCode`. If the iOS app is a
linked device of a Vernam Android primary, the Android app can create a second MollySocket device for
the iPhone with `MollySocketRepository.createDevice()` and pass `{uuid, deviceId, password}` to the
iPhone, which registers it with MollySocket and the APNs gateway endpoint. Each such device takes a
linked-device slot. This flow is a proposal; it is not in the spec.

## 5. Where to add UI

All new screens live in the `:vernam` module (Compose, like `feature/*`). The app only gets entry points.

### 5.1 Per-conversation pad screen (generate, transfer, budget)
- Entry 1, the conversation overflow menu: `S/conversation/ConversationOptionsMenu.kt` (inflates
  `R.menu.conversation` at line ~133). Add one item "Pad" for 1:1 secure chats. Handle it in
  `S/conversation/v2/ConversationFragment.kt`, then start `chat.vernam.pad.PadActivity(recipientId)`.
- Entry 2, conversation settings: `S/components/settings/conversation/individual/IndividualSettingsScreen.kt`
  (Compose; the "View safety number" row at lines ~190-193 sends `IndividualSettingsEvent.ViewSafetyNumberClicked`).
  Add a "Vernam pad" row next to it. Actions: `S/components/settings/conversation/ConversationSettingsFragment.kt`.
- The pad screen shows: pad id/tag, grade (0 TRNG, 1 TRNG⊕CSPRNG, 2 CSPRNG, never "one-time pad"
  for grade 2), the remaining bytes per region (`T_*`, `B_*`, `C_*`), Generate (camera, section 6),
  Transfer (QR pairing and TCP over a local link, spec 5; the courier file was removed from the
  app on 2026-12-09, spec 5.10 and 5.11), Retire.
- Composer state: a lock state on the send button or a chip above the composer when the next send
  will be sealed. The send button is `S/components/SendButton.kt`, declared in
  `res/layout/conversation_input_panel.xml` (line ~296, `@id/send_button`) and reached in
  `ConversationFragment.kt` as `binding.conversationInputPanel.sendButton` (line ~923; listener set
  up at line ~1767).

### 5.2 Lock badge per message
- Template: the starred and pinned footer icons, which Molly/Signal wired through both renderers:
  - V2 items: `S/conversation/v2/items/V2ConversationItemTextOnlyViewHolder.kt` `presentFooterStarred()`
    (line ~560), `presentFooterPinned()`; binding fields in `V2ConversationItemTextOnlyBindingBridge.kt` and
    `V2ConversationItemMediaBindingBridge.kt`; layout `res/layout/conversation_item_footer.xml`
    (`footer_starred`, `footer_pinned`); position logic `V2FooterPositionDelegate.kt`.
  - V1 footer: `S/components/ConversationItemFooter.java` (`starredStub`, `presentStarredIcon`).
- Storage: `isStarred` is a `message.starred` column (`S/database/MessageTable.kt` line ~236), which
  needs a DB migration. Upstream adds migrations every release, so a new column in `SignalDatabase`
  conflicts on every merge. `MessageExtras` (`app/src/main/protowire/Database.proto` line ~535) is a
  `oneof`, already used by polls and pins. **Recommendation:** keep a Vernam table in a separate
  SQLCipher file owned by `:vernam` (`vernam_message(message_id, direction, pad_tag, region, offset, len, grade)`),
  keyed by Molly's database secret, with a per-thread in-memory cache read at bind time.
- Hide the carrier slide in both renderers. On the sender it is never shown. On the receiver it shows
  "🔒 Decrypting…" until `VernamOpenJob` finishes. One place covers both: `MediaUtil.getSlideForAttachment`
  (`S/util/MediaUtil.java` line ~102) or the `SlideDeck` build (`S/mms/SlideDeck.java`).

### 5.3 Settings
- App settings root: `S/components/settings/app/AppSettingsFragment.kt` routes `AppSettingsRoute`
  (module `feature/app-settings`, package `org.signal.appsettings.routes`). Privacy screen:
  `S/components/settings/app/privacy/PrivacySettingsFragment.kt`.
- Add one "Vernam" entry (under Privacy, or a top-level row) that opens `chat.vernam.settings.VernamSettingsActivity`:
  default mode for new chats, Signal-only threshold for attachments (spec default 16 MiB), camera
  calibration status, transfer transports, pad and state backup exclusion status.

## 6. Camera: CameraX versus Camera2, and a RAW_SENSOR screen

What the app uses today:
- CameraX 1.6.1 (`gradle/libs.versions.toml` `androidx-camera`; app deps `camera-core`, `camera2`,
  `extensions`, `lifecycle`, `view`): `feature/media-send/src/main/java/org/signal/mediasend/screens/capture/CameraXFragment.kt`
  and `MediaCameraCaptureScreen.kt` (photo/video capture), `feature/camera/src/main/java/org/signal/camera/CameraScreen*.kt`,
  `lib/qr/src/main/java/org/signal/qr/ScannerView21.kt` and `QrProcessor.kt` (QR scanning with `ImageAnalysis`).
- Camera2 classes only for characteristics: `feature/camera/src/main/java/org/signal/camera/CameraXUtil.kt`,
  `S/ringrtc/Camera.java` (WebRTC `Camera2Capturer` for calls) and `S/ringrtc/CameraFpsRanges.kt`. The legacy Camera1 QR view is
  `lib/qr/src/main/java/org/signal/qr/kitkat/QrCameraView.java`.
- Permission `android.permission.CAMERA` is already in `app/src/main/AndroidManifest.xml` (line ~32).

Plan (research 03 verdict: Camera2 directly; CameraX DNG capture is still-only with no NR control):
- `:vernam` module, `chat.vernam.entropy.RawCaptureActivity` (Compose UI + a plain Camera2 controller).
- Probe: `CameraManager.getCameraCharacteristics(id)`: `REQUEST_AVAILABLE_CAPABILITIES` contains
  `RAW` and `MANUAL_SENSOR`; `SCALER_STREAM_CONFIGURATION_MAP.getOutputSizes(ImageFormat.RAW_SENSOR)`
  is not empty; read `getOutputMinFrameDuration` / `getOutputStallDuration` for the real rate.
- Session: an `ImageReader(w, h, ImageFormat.RAW_SENSOR, maxImages = 4)` surface, plus an optional
  small preview surface. `TEMPLATE_MANUAL` repeating request with `CONTROL_MODE_OFF`, `CONTROL_AE_MODE_OFF`,
  `CONTROL_AF_MODE_OFF`, `NOISE_REDUCTION_MODE_OFF`, `SHADING_MODE_OFF`, `HOT_PIXEL_MODE_OFF`,
  `SENSOR_SENSITIVITY` ≤ `SENSOR_MAX_ANALOG_SENSITIVITY`, fixed `SENSOR_EXPOSURE_TIME` and frame duration.
- Per frame: `Image.planes[0]` (16-bit samples, `rowStride`), with `TotalCaptureResult`
  (`SENSOR_SENSITIVITY`, `SENSOR_EXPOSURE_TIME`, `SENSOR_DYNAMIC_BLACK_LEVEL` /
  `SENSOR_BLACK_LEVEL_PATTERN`, `SENSOR_INFO_WHITE_LEVEL`, `SENSOR_INFO_COLOR_FILTER_ARRANGEMENT`,
  `SENSOR_INFO_LENS_SHADING_APPLIED`). Copy into a `ByteArray` and hand it to `vernam-entropy` through
  the FFI (spec 4 input). Keep two disjoint frames per symbol on the Rust side.
- Calibration is stored per camera in `no_backup/vernam/calibration/camera-<id>.vcal`
  (`EntropyHub`). (2026-12-08: the core now writes `VCAL2` and loads a `VCAL1` file as
  `EntropyException.StaleCalibration`; from the pin at `93fda75` the app deletes the old file and
  asks for a new calibration.)
- Run capture with the app in the foreground only. No foreground service is needed. **[U]** the RAW
  rate on any named phone (research 03: plan for 15 fps).
- Do not reuse `CameraXFragment`: it is a media-send screen, and upstream changes it often.

## 7. Bundling the Rust library via UniFFI

How native code is consumed today:
- No module compiles native code. `app/build.gradle.kts` sets `ndkVersion` (28.0.13004108),
  `ndk.abiFilters = armeabi-v7a, arm64-v8a, x86_64`, and `packaging.jniLibs.useLegacyPackaging = true`
  (compressed `.so`, one APK for all ABIs). It excludes `libsignal_jni_testing.so` from release.
- libsignal: `implementation(libs.libsignal.android)` = `im.molly:libsignal-android:0.108.0-1`
  (plus `libsignal-client`), from Maven Central. `settings.gradle.kts` also declares local Maven repos
  `prebuilts/libsignal`, `prebuilts/ringrtc` and `prebuilts/libaesgcm` (gitignored `/prebuilts/*/`; they
  do not exist in this checkout, so Gradle falls back to Maven Central). `libsignalClientPath` in
  `gradle.properties` swaps in a source build through `includeBuild`. Other native AARs:
  `im.molly:native-utils`, `molly.argon2`, ringrtc.
- `repositoriesMode = FAIL_ON_PROJECT_REPOS`: a module cannot add its own repository. A new local Maven
  repo goes in `settings.gradle.kts`.

Recommended layout:
- New Gradle module `vernam/` (`include(":vernam")` in `settings.gradle.kts`; plugin `id("signal-library")`
  from `build-logic/plugins/src/main/java/signal-library.gradle.kts`, which sets compileSdk, minSdk 27
  and JDK 21). `app/build.gradle.kts` gets `implementation(project(":vernam"))`.
- **Prerequisite (2026-12-17):** `crates/vernam-ffi` builds the UniFFI library
  (`crates/vernam-ffi/scripts/build-android.sh`); the commands below predate it. It carries a small
  `uniffi-bindgen` binary (`crates/vernam-ffi/src/bin/uniffi-bindgen.rs`).
- Kotlin bindings: `uniffi-bindgen generate --library target/aarch64-linux-android/release/libvernam_ffi.so --language kotlin`
  into `vernam/src/main/java/uniffi/vernam_ffi/` (generated; commit it or generate it in the build). The
  bindings need `net.java.dev.jna:jna:<v>@aar` (add to `gradle/libs.versions.toml`).
- **Dependency verification:** the root `build.gradle.kts` applies `dependency-verification`, and
  `gradle/verification-metadata.xml` has `<verify-metadata>true</verify-metadata>`. It holds only
  `net.java.dev.jna:jna:5.6.0` (the jar, a build-tool dependency), not the `@aar`. Every new
  dependency (JNA aar, a `vernam-ffi` AAR) needs its checksums written, for example
  `./gradlew --write-verification-metadata sha256 :app:assembleProdStoreDebug`, and the diff reviewed.
  Otherwise the build fails.
- **Licensee:** `app/build.gradle.kts` (line ~581) allows Apache-2.0, BSD and MIT. JNA declares
  LGPL-2.1-or-later and Apache-2.0. **[U]** whether licensee accepts a dependency when only one of
  its licenses is allowed; check on the first build, or add `allowDependency("net.java.dev.jna", "jna", "<v>")`.
- `.so` files: `cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 -P 27 -o vernam/src/main/jniLibs build --release -p vernam-ffi`.
  Run it from this repository. A Gradle `Exec` task `cargoNdkBuild` in `vernam/build.gradle.kts`,
  wired with `tasks.named("preBuild") { dependsOn("cargoNdkBuild") }`, does the same in the build.
  Better for reproducible builds and upstream merges: build an AAR `chat.vernam:vernam-ffi-android:<v>`
  in this repository's CI and serve it from a local Maven repo `prebuilts/vernam` declared in
  `settings.gradle.kts`, exactly like `prebuilts/libsignal`.
- Toolchain on this box: the Rust targets `aarch64-linux-android`, `armv7-linux-androideabi`,
  `x86_64-linux-android` and `i686-linux-android` are installed. `cargo-ndk` is **not** installed
  (`cargo install cargo-ndk`). NDK `28.0.13004108` is required by Molly (see section 8).
- `vernam-ffi` must keep its `KeyVault` callback (spec 2.3) as a UniFFI callback interface;
  implement it in Kotlin over Android Keystore (`setRollbackResistant(true)` where
  `FEATURE_KEYSTORE_*` allows; `setUnlockedDeviceRequired(true)`). Backups (spec 2.3): the manifest
  (line ~85) sets `android:allowBackup="true"`, `android:backupAgent=".absbackup.SignalBackupAgent"`
  and `android:fullBackupOnly="false"`. There are no backup-rule XML files. The agent is a key/value
  agent that backs up only `SvrAuthTokens`, and with a key/value agent and `fullBackupOnly="false"`
  Android does not run file Auto Backup. So pad and state files under the app's private storage are
  not in Android backups today. Keep them out of any Signal backup path too (section 2).
  **[U]** device-to-device migration on Android 12+; I did not test it.

## 8. Build

Run on the build Mac, 2026-12-06. The logs are not published.

**Flavors.** This Molly version has no separate "foss" flavor. Play Services is replaced for every
variant by the FOSS `core-gms/*` modules. The dimensions are `environment` (`prod`, `staging`) and
`distribution` (`website` = with the in-app updater, `store` = without). The enabled variants are
listed in `app/build.gradle.kts` `selectableVariants`. The FOSS/prod-like debug variant is
`prodWebsiteDebug` (the default). For Vernam, prefer `prodStoreDebug` (no Molly updater, section 9.1).

**JDK 17 fails.** The first attempt was:
```sh
cd <molly-fork-checkout>
JAVA_HOME=/opt/homebrew/opt/openjdk@17 ANDROID_HOME=$HOME/Library/Android/sdk nice -n 10 ./gradlew tasks
```
It failed after 56 s with: `Could not resolve project ':build-logic:plugins'. Dependency requires at
least JVM runtime version 21. This build uses a Java 17 JVM.` `gradle/libs.versions.toml` sets
`javaVersion = "21"` and `kotlinJvmTarget = "21"`.

**Working commands (JDK 21):**
```sh
cd <molly-fork-checkout>
export JAVA_HOME=/opt/homebrew/opt/openjdk@21 ANDROID_HOME=$HOME/Library/Android/sdk
nice -n 10 ./gradlew tasks --console=plain                       # exit 0, 234 s (cold daemon)
nice -n 10 ./gradlew :app:assembleProdWebsiteDebug --console=plain # exit 0, 764 s (12m 35s)
```
- The assemble ran 759 tasks (748 executed). It produced
  `app/build/outputs/apk/prodWebsite/debug/app-prod-website-debug.apk` (377,588,451 bytes; one APK for
  all ABIs, and it includes `libsignal_jni_testing.so`, which `app/build.gradle.kts` excludes only from
  release variants).
- AGP downloaded and installed the missing SDK parts by itself, because the licenses were already
  accepted: Build-Tools 36.0.0 and Platform 37.0 (rev 2). They are now in `~/Library/Android/sdk`.
- NDK `28.0.13004108` (`ndkVersion`) is **not** installed (only `27.0.12077973`). The build did not need
  it, because no module compiles native code. A `cargo ndk` step will need an NDK; use
  `sdkmanager "ndk;28.0.13004108"` to match Molly's `Dockerfile`.
- The APK's native libs (arm64-v8a, armeabi-v7a, x86_64) include `libsignal_jni.so`, `libringrtc.so`,
  `libsqlcipher.so`, `libargon2.so`, `libnative-utils.so`, `libaesgcm.so`. `libvernam_ffi.so` will join them.
- The build left `git status` clean (build outputs are ignored).
- I did not install or run the APK. I did not run the unit tests.
- Only the stock `prodWebsiteDebug` variant was built. `prodStoreDebug`, a `:vernam` module, the JNA
  dependency and a `cargo ndk` build have not been tried.
- Re-checked by the completeness pass (2026-12-06): the APK above exists with that byte size and
  native lib list; NDK `27.0.12077973` is the only NDK; Build-Tools 36.0.0 and `android-37.0` are
  present; `openjdk@21` is installed; `cargo ndk` fails with `no such command: ndk`.
- `gradle.properties` sets `org.gradle.jvmargs=-Xmx12g`; parallel builds on this box should take that into account.

## 9. A separate app ("Vernam") and the upstream-merge strategy

### 9.1 Identity changes
- `app/gradle.properties`: `baseAppTitle=Vernam`, `baseAppFileName=Vernam`, `basePackageId=chat.vernam.android` (changed 2026-12-10: prefix im.vernam -> chat.vernam).
  `app/build.gradle.kts` reads these into `applicationId`, `app_name` and `package_name`. CI can
  override them with `-PCI` and `CI_APP_TITLE`, `CI_APP_FILENAME`, `CI_PACKAGE_ID`. Staging adds `.staging`.
- The manifest already uses `${applicationId}` for providers (`.avatar`, `.part`, `.blob`, `.fileprovider`)
  and the `ACCESS_SECRETS` permission. Keep `namespace = "org.thoughtcrime.securesms"`: changing it
  rewrites every `R` import.
- In-app updater: the `website` flavor sets `MANAGE_MOLLY_UPDATES = true` (`store` sets `false`).
  `FDROID_UPDATE_URL = https://molly.im/fdroid/repo` is set in `defaultConfig` (line ~184) for every
  variant (users: `S/jobs/ApkUpdateJob.kt`,
  `S/apkupdate/ApkUpdateRefreshListener.java`, `S/components/settings/app/updates/AppUpdatesSettingsViewModel.kt`,
  `S/megaphone/Megaphones.java`). A Vernam build must use the `store` flavor (no updater) or point the URL
  at a Vernam F-Droid repo. A Molly APK must never be offered as an update.
- Branding strings: `app/src/main/res/values/strings2.xml` (`website_url`, `install_url` = molly.im),
  `res/values/strings.xml` `SupportEmailUtil_support_email` (support@molly.im),
  `res/xml/network_security_config.xml` (molly.im domain). The `mollyify` plugin
  (`build-logic/plugins/src/main/java/mollyify.gradle.kts`, task `updateTranslations`) rewrites "Signal"
  to "Molly" in translations. A Vernam pass would rewrite "Molly" to "Vernam" in user-facing strings only.
- Keep: `SIGNAL_PACKAGE_NAME`, `SIGNAL_AGENT = "OWA"`, the user agent `Signal-Android/<canonical version>`
  (`S/net/StandardUserAgentInterceptor.java`), and `canonicalVersionCode` (server version gating and
  `AppExpiry` follow upstream). The MollySocket device name stays `"MollySocket"`.
- Version: `versionCode = canonicalVersionCode * 100 + mollyRevision + hotfix`. Add a Vernam revision
  inside the 100 hotfix slots, or keep Molly's code and use a separate `versionName` suffix.
- Signing: debug uses `~/.android/debug.keystore`; release reads `CI_KEYSTORE_*`. A new
  applicationId and key give a clean install next to Molly and Signal.

### 9.2 Upstream merge strategy
- Molly merges upstream release lines with merge commits (research 06 section 5). Vernam does the
  same: `git fetch upstream`, `git merge v8.xx.y-z` into `vernam`. Never rebase the `vernam` branch.
  The `upstream` remote has a push URL; set `git remote set-url --push upstream no_push` so nobody pushes to Molly by accident.
- **All Vernam logic lives in `:vernam`** (crypto calls, pad store, Vernam DB, jobs, screens, camera,
  transfer) plus app glue in `app/src/main/java/chat/vernam/` (the same pattern as `im/molly/`).
  `:vernam` cannot depend on `:app`, so it defines a `VernamHost` interface that the app glue implements
  (DB writes, job enqueue, notifications).
- Hook patches in upstream files: one or two lines each, marked `// VERNAM:` (Molly uses `// MOLLY:`,
  85 markers in `app/src/main/java`). Expected list:
  1. `settings.gradle.kts`: `include(":vernam")` (+ `prebuilts/vernam` repo if the AAR route is used).
  2. `app/build.gradle.kts`: `implementation(project(":vernam"))`.
  3. `S/sms/MessageSender.java`: `sealOutgoing` before `insertMessageOutbox` in `send(...)` (1 site).
     `ConversationRepository.sendMessage` and `MediaSelectionRepository`: route a Vernam chat to
     `send(...)` instead of the pre-upload methods.
  3a. `S/backup/v2/exporters/ChatItemArchiveExporter.kt`: skip or stub Vernam messages (section 2), if
     the decrypted body stays in `message.body`.
  4. `S/util/SignalServiceTransformExtensions.kt` `toDataMessage`: carrier rewrite.
  5. `S/jobs/PushSendJob.kt` `enqueueCompressingAndUploadAttachmentsChains`: seal job in the chain;
     `markAttachmentsUploaded`: skip sealed originals.
  6. `S/mediasend/MediaUploadRepository.java` and `S/mediasend/v3/MediaSendV3PreUploadRepository.kt`: no
     pre-upload for pad-protected items.
  7. `S/messages/DataMessageProcessor.kt` `handleMediaMessage`: force the carrier download.
  8. `S/jobs/AttachmentDownloadJob.kt` `retrieveAttachment`: `onAttachmentDownloaded`.
  9. `S/database/MessageTable.kt`: a public wrapper for `updateMessageBodyAndType`.
  10. `S/util/MediaUtil.java` (or `SlideDeck`): hide the carrier slide.
  11. Footer badge: `V2ConversationItemTextOnlyViewHolder.kt`, the two binding bridges,
      `conversation_item_footer.xml`, `ConversationItemFooter.java`.
  12. Entry points: `ConversationOptionsMenu.kt` + `res/menu/conversation.xml`, `IndividualSettingsScreen.kt`,
      the privacy settings screen, `S/jobs/JobManagerFactories.java` (register Vernam job factories).
  13. `app/gradle.properties` identity and the `store` flavor choice.
- Hot spots for conflicts (research 06): the send job and the receive processors. `IndividualSendJobV2`
  is new upstream code ("alternate implementation") and is likely to move again. Keep the wire rewrite in
  `toDataMessage` (a small pure function) and not inside the job. V1 `IndividualSendJob.deliver()`
  does not use `toDataMessage`; if upstream ever routes sends back to V1, it needs the same rewrite.
- A unit test in `:vernam` for the carrier rewrite (given an `OutgoingMessage` with a carrier, the
  `DataMessage` has only the stub, the carrier pointer, no ranges, no previews, an empty quote text)
  catches a merge that silently drops hook 4.
- Copy Ivy's weekly upstream-watch idea later (research 06): a CI job that tries the merge and reports
  conflicts. Not needed for v0.

## 10. Verification status (completeness pass, 2026-12-06)

- Every file path named in this document exists in the fork at `v8.37.3-2`. The line numbers for
  the hook functions were re-checked by `grep` (`MessageSender`, `IndividualSendJobV2`, `PushSendJob`,
  `SignalServiceTransformExtensions`, `DataMessageProcessor`, `AttachmentDownloadJob`, `MessageTable`,
  `AttachmentTable`, `MediaUtil`, `DocumentView`, the MollySocket files, the UI entry points).
- Verified by reading the code: the send and receive chains, the pre-upload bypass, the
  `isEmpty()` preconditions, the sync transcript reusing the primary `Content`
  (`IndividualSendJobV2.sendSyncMessage`), `DataMessage.isMediaMessage` routing a carrier message to
  `handleMediaMessage`, the document card fields, the auto-download defaults, the backup agent, the
  dependency-verification setup.
- Not verified: anything at runtime. No hook is written, no `:vernam` module exists, no Vernam
  build has run, and no official client has displayed a carrier (spec section 3 spike).
- Corrections made in this pass: the pre-upload and `sendMediaBroadcast` paths cannot take a
  carrier; the seal hook needs a message-kind gate; link previews, contacts and quote attachments
  upload unless stripped before insert; `fetchesMessages` is `false` under FCM; the
  `updateMessageBodyAndType` wrapper must keep the row type; Signal backup export carries decrypted
  bodies; `vernam-ffi` is a stub and dependency verification gates new dependencies;
  `FDROID_UPDATE_URL` is in `defaultConfig`; one more Camera2 user (`CameraFpsRanges.kt`); the send
  button and the backup rules are located.

## 11. Audit fixes (2026-12-07) [B build; U at run time]

From the Fable audit (`docs/audits/2026-12-07-fable-audit.json`, P1 and P6). FFI pin `4e67405`
since `66735f9630` (bindings unchanged).

- **P1, remote media archive** (`1c88c3d0c1`). New hooks, all in the `checkVernamHooks` list:
  - `AttachmentTable.kt` (2): `VernamExport.archiveExclusion(...)` in
    `buildAttachmentsThatCanArchiveQuery` (so every archive query built on it) and in
    `createRemoteKeyForAttachmentsThatNeedArchiveUpload`. It excludes every attachment of a
    pad-protected message (by peer and sent timestamp, `VernamMessageDatabase.padKeySnapshot()`)
    and every `application/vnd.vernam.otp` carrier; a failed lookup throws.
  - `UploadAttachmentToArchiveJob.kt`, `CopyAttachmentToArchiveJob.kt`,
    `ArchiveThumbnailUploadJob.kt` (1 each): `VernamExport.blocksArchive(attachmentId)` resets the
    archive state to NONE and returns success, as upstream does for stories and view-once. This
    covers the direct enqueues (`AttachmentDownloadJob`, `MessageSender`).
- **P6, media pre-upload** (`2924d2fa5a`). `MessageSender.java` (1 hook):
  `preUploadPushAttachment` returns null when `VernamAttachmentChoice.blocksPreUpload(context,
  recipient)` (one individual recipient with a bound pad, or a failed lookup). v2
  `MediaUploadRepository` and v3 `MediaSendV3PreUploadRepository` then fall back to un-uploaded
  media, which reaches `VernamAttachmentChoice.ask`.
- **Open:** a Signal-only message that quotes a pad image gets a thumbnail row
  (`AttachmentTable.insertQuoteAttachment`) that the archive filter passes; flows where the chat is
  picked after the media (`MediaSendFlowActivityContract.Mode.ChooseAfterMediaSelection`, camera
  first, share) pre-upload with no recipient and send through `MediaSelectionRepository.sendMessages`
  with no pad choice (Signal-only); `archiveExclusion` lists every pad message id, texts included,
  so its `NOT IN` clause grows with the chat.
