# Vernam 04: local pad transfer (research, 2026-12-06)

Evidence tags: **[F]** = page fetched with WebFetch this session. **[S]** = only a WebSearch result summary (page not opened). **[U]** = UNVERIFIED (from memory or inference, no page read). Time budget was short, so many items are [S] or [U]. See "Not verified".

**Round 2 (coordinator request) is the section "Round 2 updates" at the end. Where it conflicts with sections 1-7 above, Round 2 wins.** Sections 1-7 were not rewritten, to keep the diff reviewable.

## 1. AirDrop

- Share sheet: `UIActivityViewController` shows AirDrop as a system activity (`.airDrop`) and an app can hide it with `excludedActivityTypes`. [F-ish: the fetch returned only a title; the answer came from the fetch tool's own knowledge. Treat as [U] until read on developer.apple.com.] https://developer.apple.com/documentation/uikit/uiactivityviewcontroller
- Receiving into the app sandbox via declared document types / "Open in": [U]. Not verified. Standard iOS behaviour is that AirDrop hands a file to an app that declares the type, but I read no page.
- A third-party app cannot drive AirDrop itself (no discovery or send API). Only the system sheet. [U]
- **Internet/iCloud mode exists and must be considered.** iOS 17.1 added a setting (Settings > General > AirDrop > Out of Range > "Use Cellular Data") so an AirDrop that started over Wi-Fi can continue over the internet if devices separate; both users must be signed in to iCloud. MacRumors says the transfer "can be completed over iCloud". https://macrumors.com/2023/09/28/ios-17-1-enables-airdrop-over-cellular [F]. Setting name, toggle location, and "must start in range" are from search results [S] (macrumors.com/how-to/ios-use-airdrop-without-wi-fi/, idownloadblog.com/2023/09/30/apple-ios-17-1-airdrop-cellular-data/). Implication: a pad over AirDrop could touch iCloud if the user moves apart. Vernam cannot control this setting. We must tell users to turn it off, and AirDrop cannot meet "never touches a network" by guarantee. Even though Apple says it stays end-to-end encrypted [S], the pad would leave the local link.
- **Pixel Quick Share <-> AirDrop (Nov 20, 2025):** starts with the Pixel 10 family; works with AirDrop "Everyone for 10 minutes" mode; Google would like to add Contacts Only later; direct peer-to-peer, no server, receiver must approve; Rust interop layer; NetSPI assessment (Google's claim). https://blog.google/security/android-quick-share-support-for-airdrop-security/ [F]. The post says nothing about third-party app access. "Own implementation, no Apple partnership" is from 9to5google.com/2025/11/20/android-quick-share-airdrop-pixel-10/ [S]. Conclusion: it is a system feature on Pixel 10 only. Third-party apps cannot use it (no API found). A Vernam user on any other Android gets no AirDrop interop. [Third-party closed: inferred, not documented.]
- **AirDrop crypto and the 2024 China findings:** The sender includes a truncated SHA-256 hash of its Apple ID identifiers in the handshake; short phone-number space makes these hashes reversible with rainbow tables; hashes are reportedly kept in logs on the recipient; BLE adverts carry a 2-byte hash portion. Darmstadt proposed PrivateDrop (private set intersection). https://blog.cryptographyengineering.com/2024/01/11/attack-of-the-week-airdrop-tracing/ [F]. This is a metadata leak (who sent), not content. That page does not describe content encryption or AWDL; the Beijing authority claim is in techtarget/axios/macrumors search results [S] and is unverified by independent parties.
- Verdict: AirDrop is a convenience channel for Apple<->Apple, and Pixel 10 <-> Apple. Because Vernam wraps the file in its own authenticated encryption (section 6), AirDrop only has to carry ciphertext. Its metadata leak and the iCloud fallback then do not expose pad bytes, but they do expose that a transfer happened.

## 2. Wi-Fi peer-to-peer and libraries

- **Android Wi-Fi Aware (NAN):** API 26+, publish/subscribe discovery, then a socket on a Wi-Fi Aware network with an optional PSK passphrase; messages in discovery are about 255 bytes; higher throughput than Bluetooth; availability can fail if Wi-Fi Direct/SoftAP/tethering is active; needs NEARBY_WIFI_DEVICES on API 33+. https://developer.android.com/develop/connectivity/wifi/wifi-aware [F]. Throughput numbers: not in page.
- **Android Wi-Fi Direct:** no AP needed, WPA2, group owner negotiated, location mode needed for discovery APIs; Android has no ad-hoc mode. https://developer.android.com/develop/connectivity/wifi/wifi-direct [F]. Throughput: not stated.
- **Apple Wi-Fi Aware, iOS 26:** The fetch of Apple's doc page returned only a title [U for details]. Heise reports iOS/iPadOS 26 adopt Wi-Fi Aware under an EU DMA interoperability decision (Wi-Fi Aware 4.0 in iOS 26; 5.0 later). https://heise.de/-10446649 [S]. 9to5Mac says third-party apps can build an AirDrop alternative and in theory cross-platform. https://9to5mac.com/2025/06/20/ios-26-to-let-third-party-apps-build-their-own-airdrop-alternative/ [S]. Apple forum thread 790195 reports iOS 26 <-> Galaxy S25 pairing not working and no reply to NDP request; the thread fetch got HTTP 429, so this is only the search summary [S]. https://developer.apple.com/forums/thread/790195. Whether it is available outside the EU, and whether Aware pairing works with Android in current builds, is UNVERIFIED.
- **Nearby Connections:** Android API; "regardless of network connectivity"; payloads Bytes/File/Stream of any size; connections are encrypted; both sides must accept. https://developers.google.com/nearby/connections/overview [F]. The overview names only Android. The page does not state mediums, iOS support, or throughput. The google/nearby GitHub repo is Apache-2.0 and "not an officially supported Google product" (https://github.com/google/nearby [F]); it does not say which platforms it covers. Cross-platform use (iOS, Windows, Linux) is [U].
- **Multipeer Connectivity:** Apple-only (no Android or Windows); `MCSession` encryption preference required/optional/none. [U: fetch returned only the title; description is the fetch tool's own knowledge.] https://developer.apple.com/documentation/multipeerconnectivity
- **Network framework peer-to-peer (AWDL), Wi-Fi Aware on iOS via `WiFiAware` framework:** [U]. Not read.
- Cross-platform libs: **LocalSend** (see 6), KDE Connect [U], libp2p / iroh-style libs [U]. None verified.

## 3. Bluetooth

- Apple forum reports (search summary [S]): 2M PHY, DLE 251, 15 ms interval: Android about 995 kbps, iOS/macOS about 560-600 kbps (drop reported since iOS 18); an iOS developer reached about 60 KB/s with L2CAP at 15 ms; iOS apps cannot set the connection interval, MTU, or PHY (only an accessory/peripheral can request them); same-parameter iPhones are slower than Android. Sources: https://developer.apple.com/forums/thread/845711, /thread/770717, /thread/723218 (none opened).
- Memfault primer on BLE throughput [S, not opened]: https://interrupt.memfault.com/blog/ble-throughput-primer. Raw 2M PHY ceiling about 1.43 Mbps (vendor article [S]).
- Time for 1 GB (arithmetic on the above): at 60 KB/s, 1 GB = 16,700 s (4.6 h). At 120 KB/s (about 1 Mbps), 8,900 s (2.5 h). At 70 KB/s (560 kbps), 3.9 h. Real-world is worse (retries, backgrounding, two phones, battery).
- Classic Bluetooth RFCOMM on iOS requires an MFi accessory: [U]. Not verified. Treat iOS<->Android classic BT as unavailable.
- **Conclusion:** BLE is only viable for pairing, discovery, and the handshake (a few KB) and as a bootstrap for a Wi-Fi link. Not for GB pads. A small pad (<= ~50 MB, about 10 min) is the limit of tolerance. This is the user's own listed channel, so ship it as "slow fallback, small pads only".

## 4. USB cable

All items here are [U] unless stated. I fetched nothing on USB.

- **iPhone <-> Mac/Windows/Linux:** options: Finder/iTunes File Sharing (`UIFileSharingEnabled`), usbmuxd + libimobiledevice (an app-level TCP tunnel over USB to a port on the phone), Files app. A Vernam desktop app can use usbmuxd to reach a TCP listener inside the iPhone app. Speed is USB 2 class on non-Pro phones (iPhone 15/15 Plus limited to USB 2 speeds; Pro up to 10 Gb/s with the right cable) [S: https://www.androidauthority.com/connect-iphone-15-to-android-phone-usb-c-3366099, macrumors.com/how-to/iphone-15-pro-usb-c-10gbps-transfer-speeds/]. USB 2 practical is about 30-40 MB/s: 1 GB in about 30 s [U estimate].
- **Android <-> computer:** MTP, ADB (`adb push` into app dir or `adb forward` to a local socket), AOA accessory mode, USB tethering as an IP link [all U].
- **iPhone 15+ <-> Android over USB-C:** search results say a direct cable transfer generally does not work; the Android phone draws power from the iPhone; the iPhone cannot read the Pixel's filesystem. Sources (summaries only [S]): https://www.androidauthority.com/connect-pixel-8-pro-iphone-15-pro-usb-c-3374792/ and others. A USB-C flash drive moved between phones (OTG into Android; Files app into iPhone) is a plausible workaround: [U]; one search found no confirmation.
- Phone <-> phone with the same OS, USB-C to USB-C: [U].
- Design note: a **flash drive "sneakernet"** (write the pad to a USB-C drive from a computer, then plug into each phone) is the one cable path that has no protocol dependency. UNVERIFIED on both OSes.

## 5. Optical / NFC

- TXQR (divan/txqr): animated QR codes + fountain codes. README confirms the protocol and fountain codes but gives no throughput. https://cdn.jsdelivr.net/gh/divan/txqr@master/README.md [F]. No measured KB/s found. Other projects named in search results: qrstream (LT codes, PyPI), RaptorQR; throughput claims not opened [S].
- Expect order of 5-30 KB/s [U, my estimate only; not sourced]. At 10 KB/s, 1 MB = 100 s; 1 GB = about 28 h. So optical is for keys, hashes, and the handshake, not a pad.
- NFC for pairing: [U]. iOS NFC peer-to-peer is not general, so QR is the safer cross-platform bootstrap.

## 6. Link security design and prior art

**LocalSend** [F: https://github.com/localsend/protocol, https://github.com/localsend/localsend]:
- REST over HTTPS, port 53317 TCP+UDP; multicast discovery at 224.0.0.167; peer announce then `POST /api/localsend/v2/register`; `prepare-upload` then `upload` (per-file token, session id, parallel uploads), `cancel`; optional PIN (401 on bad PIN); optional SHA-256 checksum (422); fingerprint is SHA-256 of the certificate for HTTPS.
- Each device generates its TLS certificate on the fly. The protocol page does not explain how a peer authenticates the certificate, and says the fingerprint is "ignored in HTTPS mode for register requests". The reverse "download" API (browser) uses plain HTTP.
- Platforms: Windows 10+, macOS 11+, Linux, Android 7+, iOS 13+. License Apache-2.0. Needs a shared LAN/Wi-Fi with no AP isolation; plus firewall opening.
- **Gaps for Vernam:** (1) needs an existing Wi-Fi network (that is a network, which conflicts with "never touches a network" unless it is a private hotspot between the two devices; Vernam only needs it to be local-only, but must avoid public/home Wi-Fi with a router); (2) trust model is "trust the cert you saw", with no human-verified key; MITM possible on an open LAN; (3) protocol is open: building on it gives free interop with the stock LocalSend app, but we should NOT rely on its security. **Recommendation:** reuse the LocalSend discovery + REST shape or code (Apache-2.0) as the *transport*, and add our own authentication layer on top; do not trust LocalSend's TLS.

**Authentication layer (design, [U] from general crypto knowledge, not sourced):**
1. Sender shows a QR with a fresh 128-bit secret + its address/service name (QR is out-of-band and visual: proves physical presence). Fallback when no camera: a short word code run through a PAKE (SPAKE2/CPace, as in Magic Wormhole) and compare a short authentication string (SAS) on both screens.
2. Both sides run a PAKE or key agreement authenticated by the QR secret, giving a fresh session key. Encrypt every chunk with AEAD (e.g. ChaCha20-Poly1305) bound to chunk index so reorder/truncation fails.
3. After transfer, both sides compute a hash (e.g. BLAKE3 / SHA-256) of the whole pad and display a short form (words/emoji); users compare, as Signal safety numbers do. Even a MITM who broke step 1 is caught here. Because the channel key came from the QR secret, the hash is a second check, not the only one.
4. Treat the link as hostile: it may be AirDrop/Quick Share/BT/anything. The pad is wrapped in the session AEAD before it enters any channel.
5. After success, wipe the transfer key and the staging copy; store the pad in app-private storage; mark the pad as sent/received halves (the pad is split so each side uses its own half for sending to avoid reuse; one-time-pad reuse is fatal).

Prior art not read this session: Magic Wormhole, Signal safety numbers, KDE Connect, PairDrop/Snapdrop. [U]. Do not cite them as verified.

## 7. Recommendation

Build on LocalSend's **discovery and REST transport shape** (or its code), not its trust model. Vernam should own a small pairing + AEAD layer so every channel (LAN/hotspot, Wi-Fi Aware, USB tunnel, AirDrop, Quick Share, BLE) carries only authenticated ciphertext. Dealing with channel quirks happens beneath that layer.

### Transfer matrix (1 GB; estimates are my arithmetic or [U]; none was measured here)

| Pairing | Best channel | Expected time for 1 GB | Confidence |
|---|---|---|---|
| iPhone <-> iPhone | AirDrop (turn off "Use Cellular Data"); or app-over-Wi-Fi Aware / local hotspot | Minutes (AirDrop speed [U]) | low |
| iPhone <-> Mac | AirDrop, or USB (usbmuxd) | AirDrop minutes; USB 2 about 30-60 s [U] | low |
| iPhone <-> Android | Local hotspot/Wi-Fi + LocalSend-style transport; Wi-Fi Aware if it works [S: forum reports problems]; Pixel 10 Quick Share<->AirDrop only for the stock UI | Minutes (Wi-Fi) | low-med |
| Android <-> Android | Wi-Fi Direct / Wi-Fi Aware / Nearby Connections / hotspot LAN | Minutes [U] | med |
| Phone <-> Windows/Linux/Mac | Hotspot-on-phone or Wi-Fi LAN with LocalSend-style transport; USB (usbmuxd for iOS; ADB/MTP for Android) | LAN minutes; USB 1-2 min [U] | med |
| Laptop <-> laptop | Ethernet cable or Wi-Fi LAN, or USB drive | Under 2 min on gigabit [U] | med |
| Any <-> any, no Wi-Fi | USB-C flash drive (unverified on iPhone) | Minutes [U] | low |
| Bluetooth LE | Handshake / small pad only | 2.5-4.6 h for 1 GB (from forum rates) | med |
| Animated QR | Keys and hashes only | 1 GB about days; do not use | low |

## Open questions
1. Does iOS 26 Wi-Fi Aware work outside the EU and interoperate with Android (pairing step)? Needs a test on real devices.
2. Can a sandboxed iOS app receive a multi-GB AirDrop file into its container reliably (memory, storage copy)?
3. Is the AirDrop "Use Cellular Data" fallback detectable or blockable by an app? (Apparently not.)
4. Does a local hotspot (phone hotspot with no cellular) count as "no network" for the project's rule? Define the threat model.
5. Throughput on actual Android Wi-Fi Aware / Wi-Fi Direct and iOS peer links.
6. Can an iPhone and Android phone share a USB drive or a USB-C cable data link at all?
7. Should the pad be pre-split into two halves per direction? (Design, affects bytes to move.)
8. Is there a Windows/Linux Nearby Connections or Wi-Fi Aware stack usable by a third party?

## Not verified
- UIActivityViewController, Multipeer, Apple Wi-Fi Aware pages: fetch returned titles only; descriptions are from the fetch tool's general knowledge.
- Search-result-only [S] claims: AirDrop cellular details beyond MacRumors, China/Beijing AirDrop claim, Heise/9to5Mac iOS 26 Wi-Fi Aware, forum threads on BLE and Wi-Fi Aware, TXQR alternatives, iPhone 15 USB-C results, Pixel 10 "own implementation".
- Google's Quick Share security post URL given in the first attempt (security.googleblog.com) was a 404; the blog.google URL worked.
- Everything in section 4 except [S] items; NFC; classic BT on iOS; Magic Wormhole, Signal, KDE Connect, PairDrop; Nearby Connections on iOS/Windows; QR throughput numbers; all transfer times except BLE arithmetic.
- Apple developer forum thread 790195 returned HTTP 429 when fetched.

## Round 2 updates (fetched evidence; supersedes earlier tags)

### USB
- **usbmuxd** [F: https://github.com/libimobiledevice/usbmuxd]: "multiplexing connections over USB to an iOS device"; reaches listening localhost sockets on the device; parallel connections to different ports; tested on Linux, macOS, Windows, Android. The page says it is not used for tethering (that is a separate USB network interface). Upgrade: a Vernam desktop app can open a socket to a listener inside the iPhone app over USB. The page does not say the app must be foreground, and it gives no throughput. Whether the app-side listener is reachable this way is UNVERIFIED (the page only says "listening localhost sockets").
- **libimobiledevice** [F: https://github.com/libimobiledevice/libimobiledevice]: lists device filesystem access; `afcclient` uses AFC/HouseArrest; lists access to documents of file-sharing apps. Tested on Linux, macOS, Windows, Android. The page does not name the Documents folder explicitly.
- **UIFileSharingEnabled** [F: https://developer.apple.com/tutorials/data/documentation/bundleresources/information-property-list/uifilesharingenabled.json]: "If you set this key to YES, your app can share files with the user. Place the files in a Documents folder located in the app's home directory." So a pad placed in Documents is reachable by Finder/iTunes file sharing; that page does not mention libimobiledevice, and does not give a throughput or size limit.
- **Android AOA** [F: https://developer.android.com/develop/connectivity/usb/accessory]: accessory mode lets a USB *host* (the accessory) talk to an Android device that is not a host; "only one connected accessory is supported at a time"; the accessory is host and powers the bus; the protocol bundles packets (512-byte high-speed packets, 16 KB logical packets). Implication: AOA needs a host that speaks the accessory protocol (a computer running our app can; a phone cannot be the accessory host for another phone unless it is a USB host). Phone-to-phone AOA is NOT supported by what I read. Throughput not stated.
- **ADB** [F: https://developer.android.com/studio/command-line/adb]: client/server/daemon structure. The part of the page on `push`, `pull`, `forward` was not read (output truncated). `adb forward` as a USB-to-TCP tunnel is therefore still UNVERIFIED here, and ADB needs USB debugging enabled, which is a poor fit for ordinary users.
- **USB tethering as a local IP link:** not fetched. UNVERIFIED.
- **iPhone Files app and a USB-C drive:** Apple's page "Transfer files from iPhone to a storage device, a server, or the cloud" (https://support.apple.com/guide/iphone/transfer-files-iphone-a-storage-device-iphe9aff429a/ios) was fetched but the body was truncated; I only saw the table of contents. UNVERIFIED whether it covers USB drives. The iPhone 15 <-> Android cable result stays [S]. A courier drive between phones is still UNVERIFIED; I recommend a real-device test.

### iOS receiving big files
- **UIDocumentPickerViewController** [F: https://developer.apple.com/tutorials/data/documentation/uikit/uidocumentpickerviewcontroller.json]: "provides access to documents or destinations outside your app's sandbox"; open mode (edit in place, or optional copy); export mode (move or copy); access requires `startAccessingSecurityScopedResource()`, `NSFileCoordinator`; do not store URLs, store security-scoped bookmarks. "Don't copy the document if you can avoid it." Use for a pad on a USB drive or in Files: open in place rather than copying a multi-GB file.
- **LSSupportsOpeningDocumentsInPlace** [F: https://developer.apple.com/tutorials/data/documentation/bundleresources/information-property-list/lssupportsopeningdocumentsinplace.json]: "whether the app may open the original document from a file provider, rather than a copy of the document." iOS 2.0+. No discussion section; no limit stated.
- **AirDrop "Open in" into the app for multi-GB files:** still UNVERIFIED. No Apple page I fetched covers it. A real-device test is needed.

### Multipeer / Wi-Fi Aware on iOS
- **Multipeer Connectivity** [F: https://developer.apple.com/tutorials/data/documentation/multipeerconnectivity.json]: "message-based data, streaming data, and resources (such as files)". iOS transports: infrastructure Wi-Fi, peer-to-peer Wi-Fi, Bluetooth PAN. macOS/tvOS: Wi-Fi and Ethernet. **The page says it is deprecated and recommends Network framework (TN3213).** (Earlier note "deprecated in Xcode 27 beta" came from a forum reply [S], now consistent with the page.) Apple-only, as it names no other OS.
- **Throughput:** no published MB/s figure found. Search results [S]: a 2013 thread reports about 100 KB/s on iOS 7 and a streams API being better; Apple DTS advice is to move to Network framework (threads 718235, 776069, 785308 [S]). One Apple forum report on **Wi-Fi Aware** measured about 20 MB/s clean and about 8 MB/s congested [S: thread 838963; the page itself returned HTTP 429]. At 8 to 20 MB/s, 1 GB takes about 50 to 125 s; I mark that estimate low-confidence.
- **Apple Wi-Fi Aware** [F: https://developer.apple.com/tutorials/data/documentation/wifiaware.json]: iOS 26.0, iPadOS 26.0, Mac Catalyst 26.0; iPhone 12 and later. Pairing with AccessorySetupKit or DeviceDiscoveryUI; paired connections are authenticated and encrypted at the Wi-Fi layer; no infrastructure, internet, or cloud needed; runs in the background. **The page names only "Wi-Fi Aware certified accessories" and does not mention Android.** This upgrades item "Apple Wi-Fi Aware" from UNVERIFIED to: it exists on iOS 26 for iPhone 12+; phone-to-Android is still reported only through forum threads [S] as not working. No macOS (non-Catalyst) listed, so Mac <-> iPhone via Wi-Fi Aware is NOT supported by that page.

### Prior art, fetched
- **Magic Wormhole** [F: https://magic-wormhole.readthedocs.io/en/latest/welcome.html]: short human-readable one-time code; SPAKE2 PAKE gives a strong shared key from a low-entropy code; default 16 bits of entropy, so one guess succeeds with about 1 in 65,536 and a failed guess shows as an error; mailbox server (WebSocket) for the first messages; direct connection by hints on LAN, else a Transit Relay; payload encrypted with libsodium secretbox. For Vernam: copy the PAKE idea, **drop the mailbox/relay servers** (they are network services). The code must travel on QR or by voice, and the first messages go over the local link itself.
- **Signal safety numbers** [F: https://signal.org/blog/safety-number-updates/]: a per-conversation numeric string of 12 groups of 5 digits; verify by scanning a QR code in person (the QR holds only the safety number) or by comparing numbers over another channel. Vernam's end-of-transfer pad hash can use the same UX (QR or digits on both screens).
- **KDE Connect** [F: https://userbase.kde.org/KDEConnect and https://kdeconnect.kde.org/]: pairing = request on one device, accept on the other, same network required, UDP broadcast discovery, ports 1714-1764, Bluetooth pairing shows a PIN on both. Desktop: Linux (also Windows/macOS builds per the page), Android, iOS (App Store, TestFlight; some features missing). **The pages do not describe the encryption or certificate trust model**; UNVERIFIED.
- **LocalSend certificate verification** [F: https://raw.githubusercontent.com/localsend/protocol/main/README.md]: the protocol document says only that the HTTPS fingerprint is the SHA-256 hash of the certificate, that it "is used to avoid self-discovery and to remember devices", and that the `fingerprint` body field is "ignored in HTTPS mode". The document **does not state** how a peer validates the other's certificate, any pinning rule, or MITM handling. I could not read the reference source (the `security_helper.dart` URL was a 404). So: UNVERIFIED how the app verifies it, and nothing in the spec stops an active LAN attacker. This supports the earlier conclusion: build our own authentication on top. Do not call LocalSend secure against a nearby MITM.

### Phone hotspot without internet
- **LocalOnlyHotspot** [F, partial: https://developer.android.com/reference/android/net/wifi/WifiManager]: `startLocalOnlyHotspot(...)` is "a local only hotspot that an application can use to communicate between co-located devices connected to the created WiFi hotspot"; also `startLocalOnlyHotspotWithConfiguration(SoftApConfiguration, ...)`; the reservation holds the `SoftApConfiguration`. The page excerpt did not show the permissions, API level, or whether internet is shared (the fetch tool filled those in from its own knowledge: "API 26, no internet, one hotspot at a time"; I treat those as UNVERIFIED). Design use: the Android device starts a local-only hotspot, shows SSID/passphrase in the pairing QR, the other device joins, and then a LocalSend-style transport runs over it. iOS has no equivalent app-controlled hotspot that I verified, so iPhone as hotspot host is UNVERIFIED; an iPhone can join an Android local-only hotspot.
- **Caveat:** joining a hotspot by the user changes the phone's Wi-Fi, and an iPhone may keep cellular up for internet. The pad is then on a link without internet routing, but the phone itself still has cellular. The project must define "never touches a network" as "the pad bytes travel only on this local link".

### Matrix changes from Round 2
- iPhone <-> iPhone: Wi-Fi Aware (iOS 26, iPhone 12+) is now a fetched-doc option next to AirDrop. Multipeer is deprecated (use Network framework / Wi-Fi Aware).
- iPhone <-> Android: best fetched-evidence path is **Android LocalOnlyHotspot + LocalSend-style transport + our own authentication**. Wi-Fi Aware cross-OS still shows problems in forum reports [S].
- iPhone <-> computer: USB via usbmuxd (fetched: it exists on Linux/macOS/Windows) with an in-app listener, or UIFileSharingEnabled (fetched: Documents folder shared with the user). Timing still an estimate.
- Android <-> computer: ADB/AOA are real but awkward (AOA needs the computer to speak the accessory protocol; ADB needs USB debugging). Prefer hotspot/LAN.
- Courier drive: open the pad in place with the document picker; real-device test needed.

### Still not verified after Round 2
- Whether an iOS app can receive a multi-GB AirDrop file; AirDrop speed.
- USB tethering as an IP link; `adb forward`; usbmuxd reachability of an app listener; iPhone Files with a USB-C drive; iPhone <-> Android drive courier.
- Magic Wormhole PAKE spec (the protocol-repo URL returned 404); KDE Connect crypto; LocalSend source-level cert check.
- LocalOnlyHotspot permissions/API level/internet behaviour.
- Throughput of Multipeer, Wi-Fi Aware cross-OS (only forum numbers), any NFC claim.
