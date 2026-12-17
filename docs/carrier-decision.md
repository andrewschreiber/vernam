# Carrier decision: how a Vernam envelope rides inside Signal (SPEC-v0 section 3)

Date: 2026-12-06. Status: decided from source code, **not tested on devices**. Every claim below
cites the client source it came from. A device test (the carrier spike) must still confirm the
behaviour before a release, but it no longer blocks the fork work.

## Decision

1. **Primary carrier (text `T_*` and control `C_*` envelopes): an inline protobuf field.** The
   VENV1 envelope goes in a new `bytes` field, number **22094**, of the normal Signal
   `DataMessage`. The `body` is a fixed stub text. No attachment, no CDN.
2. **Fallback carrier, and the carrier for every bulk `B_*` envelope: an attachment.** One
   `AttachmentPointer` with `contentType = "application/vnd.vernam.otp"`, `fileName = "vernam.bin"`,
   and the same stub body. A text envelope uses it only if a fork path cannot carry field 22094.
3. **Rejected:** base64 envelope in the body (all three official clients silently drop a body over
   2 KiB) and a `requiredProtocolVersion` bump (all three show an "update Signal" placeholder).

The source for each official client:

| Client | Checked tree |
|---|---|
| Android | `vernam-android` at Molly `v8.37.3-2` (`9b9e63b194`, Signal-Android 8.37.3). Molly renders like Signal-Android; I did not diff the two. Paths: `S/` = `app/src/main/java/org/thoughtcrime/securesms/`, `L/` = `lib/libsignal-service/src/main/java/org/whispersystems/signalservice/`. |
| iOS | `vernam-ios` at `bfac545b7c` (2026-12-02). `SSK/` = `SignalServiceKit/`. |
| Desktop | `signalapp/Signal-Desktop` `main` at `c1bd1e308c` (2026-12-03), shallow clone (not published). |

## 1. What an official client does with each candidate

### (a) Body text + one attachment `application/vnd.vernam.otp`, `fileName "vernam.bin"`

All three show the body as normal message text and the attachment as a generic file card. None
rejects the unknown content type. None can preview it. A tap downloads it, then offers to save,
share or open it with another app.

| | Android (Molly) | iOS | Desktop |
|---|---|---|---|
| Accepted | Valid if the pointer has a `cdnId` or `cdnKey` (`L/api/messages/EnvelopeContentValidator.kt:174`, `:519-521`). Routed to `handleMediaMessage` (`S/messages/DataMessageProcessor.kt:176`, `S/messages/SignalServiceProtoUtil.kt:94-95`). | At most one non-visual attachment, and no mix with visual media, else the whole message is dropped (`SSK/Attachments/AttachmentLimits.swift:124-154`, drop at `SSK/Messages/MessageReceiver.swift:1602-1609`). | Size is required (`ts/textsecure/processDataMessage.preload.ts:110-112`). Extra attachments of another class are dropped (`ts/util/Attachment.std.ts:829-845`). |
| Rendering | Unknown type falls to `SlideType.DOCUMENT` (`S/util/MediaUtil.java:83-100`, `:116`). `DocumentView` shows the file name ("Unnamed file" if none), the byte size and the extension "bin" (`S/components/DocumentView.java:155-159`; extension rule `MediaUtil.java:156-167`). | `CVComponentGenericAttachment`: top label = `sourceFilename`, else the extension from the MIME type, else "Attachment" (`Signal/ConversationView/Components/CVComponentGenericAttachment.swift:152-161`). | Generic file card: `FileThumbnail`, `fileName`, `formatFileSize(size)` (`ts/components/conversation/Message.dom.tsx:1323-1408`; generic test `:3238-3246`). |
| Tap | Downloaded: passes the file to the conversation's document click listener (`DocumentView.java:160`, `:241-251`), which opens it outside the app. I did not trace that listener. Not downloaded: the card shows a download control. | Pointer: starts the download (`CVComponentGenericAttachment.swift:384-391`). Stream: QuickLook if it can preview, else the share sheet (`Signal/ConversationView/ConversationViewController+CVComponentDelegate.swift:550-575`, `CVComponentGenericAttachment.swift:416-433`). | Not downloaded: starts the download. Downloaded: save dialog (`Message.dom.tsx:3177-3210`). |
| Auto-download | "documents" class (`S/util/AttachmentUtil.kt:76-81`). Default: Wi-Fi yes, mobile data no, roaming no (`app/src/main/res/values/arrays.xml:38-50`). Cap 200 MiB (`AttachmentUtil.kt:30`, `:68`). | `.preference(mediaType: .document)` (`SSK/Messages/Attachments/V2/Downloads/AutoDownloadPolicy.swift:42-54`). Default `wifiOnly` (`.../Preferences/MediaBandwidthPreferenceStore.swift:36-37`). Never above 200 MiB (`AutoDownloadPolicy.swift:24-37`). | "documents" disposition (`ts/util/queueAttachmentDownloads.preload.ts:590-619`). Default **on** for every class (`ts/textsecure/Storage.dom.ts:16-21`). |
| Content check | None for a document. | `.file` type: no content validation, except the 128 KiB cap on `text/x-signal-plain` (`SSK/Messages/Attachments/V2/ContentValidation/AttachmentContentValidatorImpl.swift:466-478`). | None for a generic file. |

So a non-Vernam recipient, and an official linked Desktop of a Vernam user, see the stub text and
a "vernam.bin" file card. Desktop downloads it by default; a user can save the ciphertext. That is
harmless (it is ciphertext) but confusing.

### (b) A `DataMessage` with an unknown protobuf field number

All three decoders keep the field as opaque unknown bytes and render the rest of the message.
None shows an "unsupported" notice for an unknown field.

| | Android (Wire) | iOS (SwiftProtobuf) | Desktop (`@indutny/protopiler`) |
|---|---|---|---|
| Decode | Generated `DataMessage.ADAPTER.decode`: `else -> reader.readUnknownField(tag)` (`lib/libsignal-service/build/generated/source/wire/.../push/DataMessage.kt:822`); the bytes stay in `unknownFields` (`:204-205`). Re-encode keeps them. | Generated `decodeMessage`: `default: break` (`SSK/Protos/Generated/SignalService.pb.swift:6157`); the decoder keeps the bytes in `unknownFields` (`:1221`). The wrapper exposes them read-only: `SSKProtoDataMessage.unknownFields` (`SSK/Protos/Generated/SSKProto.swift:9532-9534`). | `Proto.Content.decode` (`ts/textsecure/MessageReceiver.preload.ts:2648`). Unknown fields go to `$unknown` (`ts/util/inspectProtobufs.std.ts:4-32`; tool `package.json:33`, `:158`). `processDataMessage` copies named fields only (`ts/textsecure/processDataMessage.preload.ts:691-694`). |
| With a body | Rendered as a normal text message (`DataMessageProcessor.kt:177`). | Rendered as text (`MessageReceiver.swift:1353-1366`, `:1652-1664`). | Rendered as text (`ts/util/isMessageEmpty.preload.ts:30`, `:70-102`). |
| With no body and nothing else | No `when` branch matches, so nothing is stored (`DataMessageProcessor.kt:165-185`). | "Ignoring empty" (`MessageReceiver.swift:1652-1664`). | "Dropping empty message" (`ts/messages/handleDataMessage.preload.ts:642-643`). |

The only "unsupported" path is `requiredProtocolVersion` greater than the client's `CURRENT`
(8 on all three: `lib/libsignal-service/src/main/protowire/SignalService.proto:371-384`; Desktop
`protos/SignalService.proto:386`):

- Android: `Result.UnsupportedDataMessage` (`L/api/messages/EnvelopeContentValidator.kt:80-85`,
  `S/messages/MessageDecryptor.kt:206-208`) → an error row instead of the message
  (`S/messages/MessageContentProcessor.kt:446-450`), text "sent you a message that can't be
  processed or displayed because it uses a new Signal feature" (`app/src/main/res/values/strings.xml:1966`).
- iOS: inserts `OWSUnknownProtocolVersionMessage` and drops the content (`MessageReceiver.swift:1168-1177`).
- Desktop: keeps an "unsupported" placeholder and erases the contents
  (`ts/messages/handleDataMessage.preload.ts:608-610`, `:629-632`; `ts/state/selectors/message.preload.ts:1456-1467`).

A version bump would hide our stub and tell the user to update Signal, which no update fixes. Do
not set `requiredProtocolVersion` above what upstream sets.

### (c) Body text only, and the 2 KiB limit

The inline body limit is 2 KiB of UTF-8 on all three clients. **A larger body is dropped on
receive with no notice to the user:**

- Android: `MAX_INLINE_BODY_SIZE_BYTES = 2 KiB` (`L/api/messages/SignalServiceMessageLimits.kt:13`);
  validator returns `Invalid` (`EnvelopeContentValidator.kt:96-97`); `Invalid` becomes
  `Result.Ignore`, with a notification for internal users only (`MessageDecryptor.kt:196-204`).
- iOS: `kOversizeTextMessageSizeThresholdBytes = 2 * 1024` (`SSK/Messages/Attachments/OWSMediaUtils.swift:92`);
  "Dropping message with too large body" (`MessageReceiver.swift:1353-1356`).
- Desktop: `MAX_MESSAGE_BODY_BYTE_LENGTH = 2 * KIBIBYTE` (`ts/util/longAttachment.std.ts:7-15`);
  "Dropping too-long message" in `#handleDataMessage` (`ts/textsecure/MessageReceiver.preload.ts:2565-2570`),
  in sent-sync (`:2146-2151`) and in both edit paths (`:2447`, `:3242`).

Senders split longer text into a 2 KiB body plus one `text/x-signal-plain` "long text" attachment
(Android `S/util/MessageUtil.kt:17-25`, total 64 KiB). Long text is always fetched: Android allows
it up to 64 KiB regardless of the user setting (`AttachmentUtil.kt:77`); iOS uses `.always` for it
(`AutoDownloadPolicy.swift:64-65`, `AttachmentDownloadManagerImpl.swift:1658-1663`), capped at
128 KiB (`OWSMediaUtils.swift:97`); Desktop queues it first (`queueAttachmentDownloads.preload.ts:195-224`, `:560`).

Base64 of an envelope is `4/3` of `31 + N + 16` bytes: 404 characters for N = 256, 1428 for
N = 1024, 5480 for N = 4096, 21912 for N = 16384. The two large buckets cannot go inline. The
long-text route would show every non-Vernam recipient a wall of base64. So body armor is out.

## 2. Comparison

| Property | Inline field 22094 | Attachment carrier | Base64 body |
|---|---|---|---|
| Fits every text bucket (287 B to 16 KiB) | Yes. Content cap is 256 KiB (Android remote config default, `lib/remote-config/src/main/java/org/signal/remoteconfig/RemoteConfig.kt:1286-1291`, enforced at `L/api/SignalServiceMessageSender.java:3097-3121`). | Yes | No: 4096 and 16384 exceed 2 KiB |
| Bulk (MiB) | No | Yes | No |
| What a non-Vernam recipient sees | The stub text only | The stub text and a "vernam.bin" file card | Base64 text, or nothing if over 2 KiB |
| Extra network round trip | None: the envelope arrives with the message | Upload, then a CDN fetch | None |
| Who learns the size | The chat server: Content is padded to 160-byte blocks (`L/internal/push/PushTransportDetails.java:48-56`), so the bucket shows | The CDN too: object size is padded to `1.05^n` steps, minimum 541 (`L/internal/crypto/PaddingInputStream.java:58-60`), so the bucket or bulk `k` shows, plus uploader and downloader IP and timing | The chat server |
| Delivery coupling | Atomic with the message | The message can arrive while the file is gone (CDN expiry, failed upload). I did not verify Signal's CDN retention time. | Atomic |
| Auto-download on the fork | Not needed | Must force it: documents are off on mobile data (Android) and Wi-Fi only (iOS) | Not needed |
| Receive code in the fork | Decrypt in the receive pipeline, before the row is stored | A download job, a stub row, then a body update (`docs/integration/android.md` section 2) | Same as inline |
| Retry/resend | The resend logs store the exact Content bytes (Android `S/database/MessageSendLogTables.kt:243`, iOS `SSK/Messages/MessageSendLog.swift:43`), so the field survives a resend | Same | Same |

Linked devices: Signal encrypts the same `Content` for every device of the recipient, and the
sender's own devices get the same `DataMessage` in the sent transcript (Android reuses the built
`Content`, `SignalServiceMessageSender.java:500`, `:603`; iOS calls `buildDataMessage` again,
`SSK/Messages/DeviceSyncing/OutgoingSentMessageTranscript.swift:144`, so the send hook must sit in
`buildDataMessage`). With either carrier one envelope serves every device, so fan-out spends no
extra pad. An official linked Desktop sees the stub in both cases; with the attachment carrier it
also downloads and shows the ciphertext file.

## 3. The decided wire format (the text for SPEC-v0 section 3)

- **Field.** `DataMessage` field `22094`, wire type 2 (`bytes`), name `vernamEnvelope`. It holds
  exactly one VENV1 envelope (SPEC 2.4). A `DataMessage` with more than one occurrence is rejected.
  22094 is far above Signal's highest `DataMessage` field (29) and outside the protobuf reserved
  range 19000-19999. No `.proto` in the three clients uses it today.
- **Body.** The constant stub `"🔒 Vernam message"` (UTF-8, well under 2 KiB). No `bodyRanges`,
  `preview`, `quote` text, `contact` or `sticker` on a Vernam message.
- **Which carrier.** `T_*` and `C_*` envelopes go inline. `B_*` envelopes always go as an
  attachment: `contentType = "application/vnd.vernam.otp"`, `fileName = "vernam.bin"`, and only the
  fields needed to fetch it (CDN pointer, key, digest, size), plus `uploadTimestamp`. Signal clients set
  `uploadTimestamp` on attachment pointers they upload, so a carrier without it would stand out;
  both forks copy it (amended 2026-12-06). No `blurHash`, `width`,
  `height`, `caption`, `flags` or `incrementalMac`. A text envelope uses the attachment carrier only as the
  fallback (a path that cannot set field 22094).
- **No `requiredProtocolVersion` change.**
- **Receive rule.** A Vernam fork reads field 22094 from `DataMessage.unknownFields`. If it is
  present and the sender is a Vernam peer with a pad, decrypt (SPEC 2.7) and replace the stub
  body. If there is no pad for `pad_tag`, keep the stub and show "Vernam message: no pad on this
  device". A carrier attachment is recognized by its `contentType` alone.
- **Edits.** A Vernam message cannot be edited in v0. An `EditMessage` that targets one is ignored.

## 4. Fork hook points (for the implementation stage)

- **Android send.** Wire's public `Message.Builder.addUnknownField(tag, FieldEncoding.LENGTH_DELIMITED, value)`
  sets the field with no `.proto` change. The proto is built in
  `SignalServiceMessageSender.createDataMessage` (`L/api/SignalServiceMessageSender.java:1032`,
  called from `createMessageContent`, `:1011-1019`) from the `SignalServiceDataMessage` model, so
  the model needs one optional `vernamEnvelope` value set by `toDataMessage()`
  (`S/util/SignalServiceTransformExtensions.kt`). Both are small `// VERNAM:` patches.
- **Android receive.** `DataMessageProcessor.process` (`S/messages/DataMessageProcessor.kt:123`),
  before the dispatch at `:165`: read `message.unknownFields` with `ProtoReader`, decrypt, and pass
  the plaintext body on.
- **iOS send.** SwiftProtobuf's `UnknownStorage.append(protobufData:)` is `package`-scoped
  (`swift-protobuf/Sources/SwiftProtobuf/UnknownStorage.swift:36`), so code outside the module
  cannot add an unknown field. Protobuf concatenation is a merge, so: in
  `-[TSOutgoingMessage buildDataMessage:transaction:]` (`SSK/Messages/Interactions/TSOutgoingMessage.m:514`)
  serialize the built message, append `tag(22094, 2) || varint(len) || envelope`, and re-parse with
  `SSKProtoDataMessage(serializedData:)` (`SSKProto.swift:9585-9586`). This one hook covers the send
  (`TSOutgoingMessage.m:538`) and the sent transcript.
- **iOS receive.** In `MessageReceiver` after the body check (`MessageReceiver.swift:1353`), parse
  `dataMessage.unknownFields?.data` (public read, `UnknownStorage.swift:32`).
- **Desktop.** No Vernam Desktop in v0. Official Desktop shows the stub.

## 5. Open issues

1. **Device confirmation.** Nothing here ran on a device. Send one inline-field message and one
   carrier-attachment message from a fork build to official Android, iOS and Desktop before release.
2. **Field-number collision.** If Signal ever assigns 22094 in `DataMessage`, official clients
   would parse our envelope as that field. Add a check to the upstream-merge routine:
   `grep -rn '= 22094' --include='*.proto'` in both forks must stay empty.
3. **Deferred decrypt on iOS.** A locked phone's NSE cannot read the pad state
   (`kSecAttrAccessibleWhenUnlockedThisDeviceOnly`, SPEC 2.2). With the inline carrier there is no
   CDN copy, so the receiver must store the raw envelope (a Vernam side table keyed by the message)
   until it can decrypt. Android has the same need if decryption is not possible at receive time.
4. **Bulk inner header.** SPEC 2.9 still carries no content type or file name for a pad-protected
   file (`docs/integration/android.md` section 1, [spec] gaps). This decision does not settle it.
5. **iOS content cap.** I verified the 256 KiB Content cap only on Android (remote config). I did
   not find the iOS or Desktop cap. A 16 KiB text envelope is far below 256 KiB, so this matters
   only if bulk ever goes inline (it does not in v0).
