# Vernam research 01: Signal fork landscape and architecture

Date of research: 2026-12-06. Sources were fetched in this session (WebFetch, WebSearch, `gh api`). Anything not fetched is marked UNVERIFIED.

## 1. Molly

- Molly is Android only. The README and site describe "a hardened version of Signal" for Android. No iOS or desktop Molly appears on either page. https://github.com/mollyim/mollyim-android , https://molly.im
- License: AGPL-3.0-only; LEGAL.md says Molly is an "independent project", not affiliated with Signal Messenger LLC or the Signal Foundation, and keeps Signal's notices. https://github.com/mollyim/mollyim-android/blob/main/LEGAL.md
- Changes vs Signal-Android (from the README and site): passphrase-encrypted database at rest, RAM shredding, auto-lock, block unknown contacts, custom backup schedule, SOCKS/Tor proxy, UnifiedPush through MollySocket, open-source FCM replacement, OpenStreetMap instead of Google Maps, Material You theme, no proprietary blobs. https://molly.im
- Flavors: the README says the two older builds (with and without proprietary code) "merged into a single 100% free version". So the old Molly vs Molly-FOSS split no longer exists as of today. https://github.com/mollyim/mollyim-android/blob/main/README.md
- Distribution: own F-Droid repo at molly.im/fdroid, GitHub Releases, and Accrescent. Same README. I could not fetch get.molly.im (DNS failed). It is not on the main F-Droid repo as far as I verified (UNVERIFIED either way).
- Release model: README says updates come "every two weeks". The GitHub release data does not match that claim well. Tags since March 2026: v8.2.2-1 (03-22), v8.4.1-1 (03-28), v8.7.2-1 (04-11), v8.7.3-1/-2 (04-18, 04-29), then a 78-day gap to v8.19.2-2 (07-16), v8.19.2-4 (07-31), then a 113-day gap to v8.34.2-1 (11-21), v8.37.3-1 (12-03) and v8.37.3-2 (12-04). Median gap about 9 days, mean about 23 days. https://api.github.com/repos/mollyim/mollyim-android/releases
- Upstream lag: Signal-Android's newest tags are v8.38.2 and v8.38.1. Molly's newest is v8.37.3-2. So Molly is one minor version behind today (from `gh api repos/signalapp/Signal-Android/tags`).
- Tracking method: Molly keeps branches `upstream-main` and `upstream-stable` beside `main`. This points to a merge-based model, not a pure rebase (inferred from the branch list; the process is not documented in the pages I read). `main` is 1725 commits ahead of `upstream-stable` and touches 300 files in the compare view, but `upstream-stable` is probably an older base, so this is not a clean patch-set size. UNVERIFIED: the true patch set size.
- Team: GitHub contributors list shows the top upstream Signal staff (from merged upstream history) and `valldrac` with 1453 commits as the top Molly-specific author. Recent Molly commits are by Oscar Mira, S1m and Breck Burgess. So the active team is about 3 to 4 people (from the last 12 commits). Source: `gh api repos/mollyim/mollyim-android/contributors` and `/commits`.
- Molly commits in the last 28 days: 208. This number includes merged upstream commits, so it overstates Molly's own work.
- Wiki has four pages (Home, Changelog, Data Encryption At Rest, Migrating From Signal). https://github.com/mollyim/mollyim-android/wiki

## 2. Other clients and libraries (GitHub data on 2026-12-06)

Commits in the last 28 days (since 2026-11-08), counted with `gh api --paginate`:

| Project | Role | License | Last push | Commits, 28 d | Platforms |
|---|---|---|---|---|---|
| signalapp/Signal-Android | official | AGPL-3.0 | 2026-12-03 | 266 | Android |
| signalapp/Signal-iOS | official | AGPL-3.0 | 2026-12-04 | 341 | iOS |
| signalapp/Signal-Desktop | official, Electron | AGPL-3.0 | 2026-12-03 | 218 | Win, macOS, Linux |
| signalapp/libsignal | Rust core, Java/Swift/Node bindings | AGPL-3.0 | 2026-12-04 | 98 | all |
| mollyim/mollyim-android | fork | AGPL-3.0 | 2026-12-04 | 208 (includes upstream merges) | Android |
| whisperfish/presage | Rust client library | AGPL-3.0 | 2026-12-01 | 28 | any (library) |
| whisperfish/libsignal-service-rs | Rust service layer | AGPL-3.0 | 2026-11-26 | 13 | any |
| AsamK/signal-cli | Java CLI/daemon | GPL-3.0 | 2026-11-14 | 12 | Linux, macOS, Win |
| boxdot/gurk-rs | TUI client on presage | AGPL-3.0 | 2026-11-27 | 24 | terminal |
| whisperfish/whisperfish | Sailfish client | AGPL-3.0 | 2026-12-04 | 42 | Sailfish OS |
| nanu-c/axolotl | Qt/Go client | GPL-3.0 | 2025-07-04, archived | 0 | dead |

- libsignal README: "Use outside of Signal is unsupported." "All APIs and implementations are subject to change without notice." Bindings: Java (Linux, Windows, macOS, Android ABIs), Swift, and an npm package (Win/macOS/Linux, x64/arm64). AGPL-3.0. https://github.com/signalapp/libsignal/blob/main/README.md
- presage: registration (SMS/voice), linking as secondary device, contacts/groups from storage service, attachments, edits, deletes, receipts, stickers, stories, SQLite with optional sqlcipher. It has 287 stars, 83 forks, and no tagged releases. It needs a patched `libsqlite3-sys` for CDSI and has a BoringSSL vs OpenSSL conflict with sqlcipher. https://github.com/whisperfish/presage
- signal-cli: calls itself an unofficial client. It warns that official clients expire after three months, so releases older than three months may break. It needs Java 25+. It exposes JSON-RPC and D-Bus. https://github.com/AsamK/signal-cli
- Flare (GTK, Rust, AGPL-3.0): GitLab shows 1,507 commits and 122 releases, but I could not read a last-activity date. Maintenance status in 2026 is UNVERIFIED. https://gitlab.com/schmiddi-on-mobile/flare
- Whisperfish: Sailfish OS only, Rust backend on libsignal-service-rs, Qt/QML UI, SQLCipher. README says "mostly usable", beta, and recommends Signal Desktop as a linked device. https://github.com/whisperfish/whisperfish
- gurk-rs: maintained at boxdot/gurk-rs (24 commits in 28 days). The schmir/gurk-rs path I tried does not exist.
- "signal-rs": a repo search returned only unrelated SignalR projects. I found no maintained project by that name. UNVERIFIED that one exists.
- Vendoring and patching libsignal-service-rs is a known pattern (presage and gurk-rs build on it).

Candidate shared core: libsignal (crypto + net, official, cross-platform bindings) plus libsignal-service-rs/presage (the service layer). The service layer is community maintained and small (13 and 28 commits in 28 days) while Signal's wire protocol moves quickly (see the 266/341/218 commit rates above).

## 3. Signal's stance on third-party clients

- Terms of Service do not mention third-party clients or forks by name. Relevant clauses: you may not "access, use, modify, distribute, transfer, or exploit our Services in unauthorized manners"; no creating accounts "through unauthorized or automated means"; no bulk or automated messaging; trademarks and logos may not be used without written approval. https://signal.org/legal/
- Signal Foundation, on TeleMessage (2025): "We cannot guarantee the data protection and security features of unofficial versions of Signal." It adds that open source lets others build versions with insecure additions. https://heise.de/-10373325 (the signal.org blog URL I guessed returned 404).
- LibreSignal (2016): TechCrunch reports Moxie asked the developers to stop using Signal's name and servers, and they stopped. It reports his complaint that supporting them was complex and expensive. https://techcrunch.com/2016/11/07/signal-app-maker-rebuts-criticism-of-dev-direction-by-calling-for-more-community-help . The exact quote "I'm not OK with LibreSignal using our servers..." is only second hand. I did not fetch the original GitHub issue (#37). UNVERIFIED wording.
- Enforcement: I found no documented case of Signal banning Molly, signal-cli, presage or Flare accounts. Evidence is absence only, plus anecdotal forum posts. Treat as UNVERIFIED, not as permission.
- Can a fork talk to production Signal? Yes technically. Molly, signal-cli, presage and Whisperfish all do it today, and they interoperate with normal Signal users. The risks are policy, not protocol: ToS "unauthorized manners" language, name/trademark, and client expiry (signal-cli's three-month warning).
- Trademark: Molly's route is to disclaim affiliation and not call itself Signal. Vernam must not use the "Signal" mark or Signal's icon. ("Signal-compatible" in descriptive use needs legal review. I did not find a standalone trademark policy page.) UNVERIFIED.
- iOS push is a hard limit. Signal-iOS BUILDING.md: push features "are known to be not working for third-party contributors since Apple's Push Notification service pushes will only work with Open Whisper Systems production code signing certificate." https://github.com/signalapp/Signal-iOS/blob/main/BUILDING.md . Signal-Server sends APNs itself (`APNSender.java` exists in Signal-Server). So an iOS fork gets no normal background push. Workarounds (a persistent websocket, a relay that holds a linked device and pushes through our own APNs) are not verified. Android avoids this with UnifiedPush/MollySocket (Molly) or a websocket.

## 4. Carrying OTP ciphertext inside Signal

Facts from `SignalService.proto` (raw file on Signal-Android main):
- `Content` has fields 1 to 11 (dataMessage 1, syncMessage 2, callMessage 3, nullMessage 4, receiptMessage 5, typingMessage 6, senderKeyDistributionMessage 7, decryptionErrorMessage 8, storyMessage 9, pniSignatureMessage 10, editMessage 11). No extensions range is declared. The file is proto2.
- `DataMessage.body` is field 1 (string). It also has attachments (2), `requiredProtocolVersion` (12), and many structured fields up to 29.
- `AttachmentPointer` carries key, digest, size, contentType, fileName, flags, caption.
- Padding fields exist only on NullMessage (1) and SyncMessage (8).

Options:

| Option | How | Official client sees | Risks |
|---|---|---|---|
| A. Body text | OTP ciphertext as base64/base85 text in `DataMessage.body` | Garbage text bubble | Ugly, body is long-text capped in the UI (Android shows 1000 chars then "read more"; `MAX_BODY_DISPLAY_LENGTH = 1000`). Longer text becomes an attachment (content type `text/x-signal-plain` appears in Android's `ContentTypeUtil`). Server and client byte limits not verified. Base64 expands data by 33%. |
| B. Attachment | Encrypted blob as attachment, with a marker in `fileName` or `contentType`, plus a short body | A file attachment (or a placeholder) | Costs CDN upload per message. Large OTP payloads fit well. Official clients may refuse to render unknown types; they offer a download. Good for bulk (pad material, files). |
| C. Unknown protobuf field | Add a field (for example number above 100) on `Content` or `DataMessage` | Unknown. Protobuf parsers normally keep or skip unknown fields. Android uses Wire, iOS uses SwiftProtobuf, Desktop uses protobufjs. I did not verify how each handles it or whether any client re-serialises and drops the field. | If the message has no known field, the client may render nothing or log an error. Safe form: normal `body` placeholder text plus the extra field. UNVERIFIED on all three clients; needs a test with real clients. |
| D. Tunnel in structured fields | Hide data in an existing field (for example the `body` ranges, `preview`, `quote`) | Odd UI | Fragile, not recommended. |

- Sealed sender: it only hides the sender identity from the server. The server never sees `Content`. So extra fields or bigger bodies stay invisible to the server. Padding and size limits still apply to the envelope. I did not verify the maximum envelope size (UNVERIFIED).
- Two Vernam users detect each other with a marker: for example a profile or capability flag, or a key exchange message over Signal itself. A normal Signal client then sees ordinary Signal messages (option A/B placeholder) or nothing.
- How forks add fork-only features: Molly's feature list is mostly local (storage encryption, locking, proxy, push). I found no case of Molly adding a wire-level feature that only Molly users see. UNVERIFIED that none exists. So there is no prior art for this in the fork landscape; the Vernam wire format is new ground.
- Crypto note: Signal's protocol now has a post-quantum triple ratchet (SPQR, announced 2025-10-02) and Signal plans to force it once enough clients support it. https://signal.org/blog/spqr/ , https://heise.de/-10725380 . A fork must track this in libsignal or it will be cut off. This is evidence of how fast the transport changes.

Product point to settle (not research): an OTP layer needs pre-shared pad material exchanged in person. The Signal channel is the transport only; the pad must never travel inside Signal.

## 5. Architecture recommendation

Maintenance evidence (commits per 28 days, upstream): Android 266, iOS 341, Desktop 218, libsignal 98. Three forks would mean tracking about 825 upstream commits per four weeks across three codebases in three languages (Kotlin/Java, Swift, TypeScript). Molly shows the cost on one platform: a team of about four, one minor version behind, with two gaps of 78 and 113 days between releases in 2026. The iOS fork also cannot receive Signal's push.

Options:
1. Fork all three official clients. Best UI parity and the highest merge burden. Android is proven by Molly. iOS is blocked on push and App Store distribution for an AGPL fork (Apple terms vs AGPL not researched; UNVERIFIED). Desktop is feasible (Electron fork). Not recommended for iOS.
2. Shared Rust core (libsignal + libsignal-service-rs/presage + our OTP crate) with native UIs. One OTP implementation, one wire format. Cost: presage and libsignal-service-rs are small community projects and track Signal's protocol with lag. libsignal itself says use outside Signal is unsupported and APIs change without notice, so budget a pin-and-bump routine. Missing features compared to the official apps (full group UX, calls, storage-service sync) must be built or skipped.
3. Flutter or Tauri UI on the Rust core. Gives one UI for all five targets with FFI to the core. Tauri covers the three desktops; Flutter or native covers mobile. Not researched in depth. UNVERIFIED claims about each framework's mobile maturity.

Recommendation (an opinion based on the evidence above):
- Build one shared Rust core: libsignal plus a vendored libsignal-service-rs, plus a separate `vernam-otp` crate that owns the pad store, the wire format, and the OTP framing. Keep the OTP crate independent of Signal so it can be audited and fuzzed alone.
- Do not fork the three official apps for the first versions. Carry OTP as option B/C hybrid: normal `body` placeholder, OTP data in an attachment or an extra field, chosen after testing real clients.
- Ship Desktop and Linux first (Tauri or native on the Rust core, as a linked device). Then Android (native UI over the core, UnifiedPush so no Google dependency). Treat iOS as the hardest: no Signal push for a non-Signal bundle ID. Plan a relay or a foreground-connection design and test it early.
- Run a spike before committing: send OTP-framed messages with a prototype to official Android, iOS and Desktop and record exactly what each shows or drops.
- Keep a fallback: if the shared core slips behind Signal's protocol, a Molly-style Android fork with the OTP crate linked in is the cheapest proven path.

## Open questions

- What does each official client (Android Wire, iOS SwiftProtobuf, Desktop protobufjs) do with an unknown field on `Content` or `DataMessage`, and with an unknown attachment content type? Needs an experiment.
- What is the real maximum message and envelope size on the production server, and the effective limit for text body?
- Would Signal enforce against a new, more visible client with a different name? No documented policy; ask Signal or have counsel review.
- Can an iOS client get timely delivery without Signal's APNs? Options: a linked relay device holding the websocket, or a foreground-only model. Not verified.
- Does Apple permit an AGPL app on the App Store under Vernam's own developer account (and what about Signal's code licence terms)? Not researched.
- How far behind is libsignal-service-rs on the SPQR triple ratchet and other 2026 protocol changes? I did not check.
- Who maintains Flare today? Only an old activity date was missing.

## Not verified

- Molly's real patch set size and its upstream merge method (rebase vs merge): inferred from branch names only.
- The Molly F-Droid location claim beyond the README; get.molly.im did not resolve.
- The exact words of Moxie's LibreSignal statement (second-hand only).
- Any enforcement action or absence of one against Molly or other clients.
- The Signal trademark policy page and what "Signal-compatible" wording is allowed.
- Server and client byte limits for message bodies and envelopes.
- Behaviour of official clients on unknown protobuf fields.
- Flare's maintenance state in 2026. The "signal-rs" project's existence.
- Flutter and Tauri maturity for this use.
- Molly's "every two weeks" claim: the release list contradicts it for 2026.
