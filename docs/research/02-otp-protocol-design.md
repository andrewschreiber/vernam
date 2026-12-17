# Vernam: protocol and key-management research (02)

Date: 2026-12-06. Scope: protocol and key-management design for a Signal-compatible messenger with a one-time-pad (OTP) layer.
Builds on an unpublished research brief (Shannon, two-time pad, malleability, Wegman-Carter, extractors, NIST, Bonneau, Schneier). I do not repeat that material except where the design needs it.

Method note. Every factual claim below cites a page I fetched in this session. Where a WebFetch summary was cut off or a search returned only snippets, I say so. Items I could not verify are tagged **UNVERIFIED**. Anything marked **(my inference)** or **(proposal)** is my own reasoning, not a sourced fact.

---

## 0. Bottom line

1. The only deployed-style prior art (Jericho Comms, MIT One Time Chat, Karl Fogel's OneTime) agrees on four things: pads are split by direction, used ranges are recorded, used pad is deleted, and an offset or ID travels with each message. None of them solve crash and backup rollback, flash deletion, or multi-device well.
2. Jericho's "information-theoretic MAC" is not one. By its own text the tag is `H(K || M)` with a computational hash. MIT's tag is HMAC-SHA256. Vernam must use a real Wegman-Carter MAC, or call its integrity computational.
3. Signal already has a hybrid post-quantum design (PQXDH in 2023, SPQR "Triple Ratchet" in 2025). So the honest value of Vernam is narrow: confidentiality that does not depend on any computational assumption, and an independent integrity layer. Metadata stays Signal's.
4. The pad file is the weak point. Secure deletion on flash is not achievable by overwrite (Wei et al. 2011). The workable approach is crypto-shredding, and it is only as strong as the platform keystore. After at-rest encryption, history confidentiality is computational in the worst case.
5. Pad budget: text is cheap (1 GB lasts decades). Photos, voice and video are not. Attachment OTP must be an explicit, visible policy.

---

## 1. Prior art in depth

### 1.1 Jericho Comms (Joshua David)

Source fetched: https://joshua-m-david.github.io/jerichoencryption/information.html (the fetch tool read characters 0 to 200,000 of 207,609; the last 7.6 KB was not read).

Facts from the spec:
- **Pad size.** Each pad is 1536 bits (section 12.2, section 18). One pad is consumed per message, whatever the message length. The maximum message is 115 bytes (section 18).
- **Pad layout (section 18, 21).** 56-bit pad ID (first 7 bytes, sent in clear), then 968 bits of message parts (920-bit padded plaintext, 8-bit length, 40-bit timestamp), then 512 bits used to encrypt the MAC tag. Total 1536.
- **Why an ID and not a sequence number.** The document says the ID avoids revealing how many messages have been sent (section 18).
- **Per-direction split (section 13).** "The one-time pads are divided up equally amongst the group members and allocated to each user for sending." Every member can read the other members' pads, so they can decrypt. A sender takes the first available pad allocated to it (section 19).
- **Groups.** 2 to 7 users (section 8.2). All members share one API key, so the server operator could impersonate users, and members can impersonate each other because all hold all pads (section 8.2).
- **Multi-device.** A user on two devices needs two names ("Bob (Laptop)", "Bob (Phone)") so each has its own pads (section 8.2).
- **Long messages.** Up to 7 pads (739 bytes). Each later part has an 11-byte header `|Root Pad Identifier|Message Count|` (section 8.4).
- **Deletion.** Sender deletes the pad from its local database when it selects it for encryption (section 19; the diagram says "after encryption, before send"). Receiver deletes after decrypt and successful authentication (section 20, 23).
- **Decoys.** Decoy packets are sent at random 1,000 to 90,000 ms intervals and stop after 5 idle minutes (section 9).
- **Pads delivered in person only** (section 6).
- **MAC (section 21).** The document calls it "a temporary solution". The tag is `H(K || M)` where K is the whole 1536-bit pad and M is the ciphertext. H is Skein-512 or Keccak-512, chosen by the pad's last byte mod 2. The 512-bit tag is XORed with the pad's last 512 bits. It plans a later Carter-Wegman replacement.
- **Forgery bound.** The document gives no forgery bound beyond "0.5 probability to guess the hash algorithm". It also claims the tag is "information-theoretically secure" (section 3). That claim does not match the construction, because the hashes are computational (the fetch tool also flagged this).

Design lessons for Vernam:
- Fixed-size pad units waste pad (115 bytes max per 192 bytes) and do not suit attachments. Use variable ranges.
- Clear-text pad IDs look random but are a lookup key and a replay fingerprint. Carry the ID inside the Signal-encrypted layer.
- The MAC key must be fresh pad bits that are never also used as keystream. Jericho's MAC key (the whole pad, which includes the encryption bits) overlaps with the keystream. The fetch tool flagged this as unexplained. I agree it should be reviewed (my inference).
- The spec does not say what happens when a send fails after the pad is already deleted (the fetch tool flagged this gap). Vernam needs an explicit reserve, then send, then confirm lifecycle.
- A self-published spec with no third-party audit (see the brief). Treat it as prior art for ideas, not as validated design.

### 1.2 MIT 6.858 "One Time Chat" (Barnwell, Perez, Steele, Dec 2015)

Source fetched: https://css.csail.mit.edu/6.858/2015/projects/jb16-anpere-mlsteele.pdf (the web fetch returned raw PDF; I extracted the text with `pdftotext`, and read through section 6.2; I did not read the rest, including sections 6.3 and 6.4 beyond the group-chat footnote).

- **Roles.** A trusted "pad device" (a Raspberry Pi in the design) holds the pad, a client does the UI, and an untrusted relay server moves messages. A malicious client must never read any part of the pad.
- **Package format.** `package := index || (pbody XOR body)`, `body := ciphertext || tag`, `ciphertext := ptext XOR message`, `tag := HMAC(pkey, ciphertext)`, tag = 32 bytes, pkey = 16 bytes. The index (offset) is in clear.
- **Pad cost.** `2 * |message| + 48` bytes per message (the whole body, including the tag, is itself XORed with pad). Their 1 TB lifetime-pad estimate assumes 100-byte messages.
- **Integrity is computational.** They state: "The SHA256-based HMAC is assumed to be a computationally hard to reverse. If this assumption is broken, our system still preserves secrecy." They say they are "not sure" integrity survives an HMAC break.
- **Pad split.** The pad file is divided in two. Alice encrypts from index 0 moving forward through the top half. Bob encrypts from index n-1 moving backward through the bottom half. The two cursors move toward the centre so a movable `split index` could later rebalance, but "this feature has not been implemented".
- **Metadata file.** Per contact: `split index`, `direction`, `encrypt index`, `decrypt log` (list of `i-j` ranges already used to decrypt), `decrypt max`, checksum (accident detection only).
- **Dropped packages.** The index lets the receiver decrypt without desync when packages are dropped.
- **Pad generation.** `/dev/random` blocks and gives "a few hundred bytes" at a time. A USB diode HRNG was "very slow for more than several megabytes". `urandom` was used for development and is labelled insecure.
- **Group chat.** Implemented as multiple pairwise sends.
- **Non-goals stated.** Availability, server security, a stolen pad device ("we do not guarantee the security of any messages, past, present, or future").

Lessons:
- Opposite-direction cursors with a movable boundary is a neat trick, but rebalancing was never built. My "gift a slab" scheme (section 6) is a conflict-free way to do it.
- Keeping the pad on a separate trusted device is a strong idea that conflicts with a phone-only app. It is a possible future "pad on hardware token" profile.
- Pad generation speed is the practical bottleneck for any large pad. Their numbers (megabytes from a hobby HRNG) are the same order as the brief's measured Apple Silicon source (about 0.29 MB/h).

### 1.3 Karl Fogel's OneTime

Sources: https://red-bean.com/onetime/ (fetched), plus the search summary of the source design comments (https://red-bean.com/onetime/onetime-2.0-beta15 and https://sources.debian.org/src/onetime/1.122-1/onetime/; I did not fetch those two directly, so the compression and header-format details come from search summaries only).

- Usage records in `~/.onetime/pad-records` (ranges used, not pad contents). `-n` disables records. `--offset=N` sets the start.
- Recommends one pad per direction (`alice_to_bob.pad`, `bob_to_alice.pad`). With separate pads and its bookkeeping, simultaneous messages do not reuse pad.
- Does not delete used pad; advises retiring a pad when its capacity is used (the page; the GitHub issue summary says the author thinks the tool should not destroy pad data itself).
- Message header carries a pad ID (64 hex digits) and a decimal offset, then base64 (search summary, UNVERIFIED against the source).
- Compresses plaintext with bzip2 before XOR (search summary, UNVERIFIED against the source).
- No authentication (page does not mention a MAC; search summary silent).
- License: homepage says MIT-style, Debian says public domain (conflict, not resolved).

Lessons: "pad ID plus offset in the header" and "one pad per direction" are the simplest correct core. Compression before XOR is cheap pad savings. No MAC and no deletion are the gaps Vernam must close.

### 1.4 Patent prior art on the header

US 8,467,533 B2, "One-time-pad encryption with key ID and offset for starting point", Vadium Tech, priority 2000-03-29, granted 2013-06-18; Google lists it as expired, adjusted expiration 2023-06-06 (https://patents.google.com/patent/US8467533). Google marks status as an assumption, not a legal conclusion. The claims were truncated in my fetch. **Not legal advice; check before shipping an ID-plus-offset header.** (The expiry suggests the idea is free to use, but I did not verify.)

### 1.5 OTP messaging RFCs and drafts

I did not find an OTP-messaging RFC or Internet-Draft in my searches (I searched for Fogel and general OTP material; I did not run an IETF datatracker search). **UNVERIFIED: absence of an RFC.** The nearest standard for the authentication layer is the Poly1305/GHASH family (section 3).

### 1.6 Historical systems and what they teach

| System | Fact (source) | Lesson for Vernam |
|---|---|---|
| Soviet pads / VENONA | Moscow Centre apparently produced duplicate key material in 1941-42, which let the US and UK read some VENONA traffic; "only a few thousand of several hundred thousand intercepted messages" (https://en.wikipedia.org/wiki/One-time_pad) | Reuse kills even once. Make reuse structurally impossible, including after restore from backup (section 2.5). |
| Soviet typed pads | Espionage pads were typed on typewriters, "less random because certain sequences appeared more often" (same page) | Randomness quality is an engineering requirement. Test and mix sources. |
| KGB flash paper | Pads printed on flash paper that burns with no ash. Abel and the Cohens were found with physical pads when arrested (same page) | Disposal is a design goal, and a seized pad is evidence and a risk. |
| Cuban numbers station | Matt Blaze found messages with no digit 9 from about 2005, likely fill traffic from a defective random generator, which could let observers tell fill from real messages (https://www.mattblaze.org/blog/neinnines/). He presents the FBI link as his inference. | Decoy and padding traffic must be statistically indistinguishable from real. A generator bug is a distinguisher. |
| Moscow-Washington hotline (1963) | ETCRRM II teletype encryption with a shared OTP; "each country delivered keying tapes used to encode its messages via its embassy abroad" (https://en.wikipedia.org/wiki/Moscow%E2%80%93Washington_hotline). The page does not say how tapes were generated, stored or destroyed. | Each side generated and delivered the key for its OWN sending direction. This supports "sender generates its own direction's pad" (section 2.1). |
| SIGSALY (WWII) | Key noise on phonograph records, duplicated to both ends, only one pair of each ever produced; each record held 12 minutes of key; two turntables so the next record was queued; synchronized by precision time-of-day clocks (https://en.wikipedia.org/wiki/SIGSALY). The page does not say whether records were destroyed (**UNVERIFIED**). | Fixed-size key units, a standby unit queued before the active one runs out, and explicit synchronization. |
| ANC Operation Vula (from 1988) | Disk-based pads carried by courier, needing regular resupply; "could not secure data storage so a later stream cipher was added" (https://en.wikipedia.org/wiki/One-time_pad) | Disk pad at rest was the unsolved part, 35 years ago too. |
| NSA volumes | 86,000 one-time pads in FY1972; about 1.66 million tape rolls in 1955 (same page) | Logistics at scale was why OTP was dropped for machines. |
| Che Guevara pads | I searched and found nothing tying Guevara to an OTP (only a French Q&A saying he enciphered messages to Castro, no method). | **UNVERIFIED.** Do not cite. |

### 1.7 OneCryption "ONE" (Neelixx, Germany): the closest shipping product

Added 2026-12-08. Sources: https://www.onecryption.com/ and its /onetimepad, /second-device, /features, /legalnotice, three /blog guides, /glossary (truncated), and the App Store listing https://apps.apple.com/app/id1399893476. I did not install or test the app.

- **What it is.** An iPhone (also Apple-silicon Mac, visionOS) encryption tool, not a messenger: "It does not run a message-delivery network." It encrypts text, audio, photos, video and files; the user sends the ciphertext over any channel. One maker (Neelixx, Germany). v1.0 2018-11-29; rebuilt as 2.0.0 on 2025-10-23; 2.1.1 current. One App Store rating.
- **Pad source.** The iOS CSPRNG: "the iPhone's cryptographically secure random generator". No physical entropy, no tests, no extractor. This is a stream cipher seeded by the OS DRBG, so its secrecy is computational, not information-theoretic. The site never says this.
- **Pad size.** Gigabytes ("Key exchanged · 2 GB"), which only a CSPRNG can fill on a phone in a meeting.
- **Exchange.** "in person and never touch a server", "directly between your devices". The transfer method is **not specified**: "has not yet been specified for this preview. Do not assume that a particular cable, QR scan or wireless transfer is supported." A QR code carries identity only, not key. Encryption of the transfer is not stated.
- **Authentication.** None described. The guides say integrity and sender authentication are "separate properties". Raw XOR is malleable, so a tampered message would decrypt to altered text without warning, if there is truly no MAC. **UNVERIFIED in the app.**
- **Pad lifecycle.** Material is "reserved before encryption and never used again"; a counter that "cannot be reset by stale saves" (2.1.1 notes). Deletion of used pad and encryption at rest are not described.
- **Second-device mode.** An offline iPhone holds keys and plaintext; an online phone carries ciphertext. A useful idea Vernam does not have (Vernam runs on the online phone, inside Signal).
- **Claims.** Careful and well caveated: perfect secrecy only "under its strict conditions", the math "is distinct from a security assessment of an app, its random generator…", "Above military grade" is "a positioning phrase". Quantum-safe and HNDL claims are stated for an *ideal* pad. No AI angle.
- **Business.** Free for text; Premium (photos, video, audio, files) at $49.99 a month or $500 a year. Closed source, no license, no audit found.

Lessons for Vernam:

1. **This is our nearest competitor, and the differences are the pitch.** Vernam has a physical entropy source (camera shot noise, NIST 800-90B tested, Toeplitz extractor), a specified transfer (QR secret by camera plus an encrypted local stream), a Wegman-Carter MAC, chunked deletion, open source, and Signal delivery. ONE has none of these on its public pages.
2. **Do not claim "the only one-time pad app".** ONE exists and ships. Say what is different instead.
3. **Their caveat style is good and matches our claims register** (math property vs app assessment). It shows a careful competitor can still market hard ("cannot be broken") while hedging in the FAQ.
4. **Consider an offline-device mode later.** Their second-device split answers malware on the online phone, which Vernam lists as out of scope.

---

## 2. Pad management

### 2.1 Where the pad comes from

- **Sender-generated per-direction pads (proposal).** Each person's device generates the bytes used for its own sending direction, and transfers them to the other over a cable during the meeting. This matches the hotline practice above and removes the question of "who trusts whose entropy": each person only has to trust their own source for their own messages. The other side only reads.
- **Mixing sources (proposal).** XOR an OS CSPRNG, a hardware source and (optionally) the other party's contribution. XOR with an independent source cannot reduce randomness, but the independence assumption must hold. This is NOT information-theoretic if one input is a CSPRNG and is the only good one. The honest label is "at least as random as the best independent true-random input".
- **Speed (arithmetic from the brief).** The brief measured about 0.29 MB/h from the best Apple Silicon candidate. A 1 GB pad would take about 3,400 hours (144 days) from that source alone, so a 1 GB pad needs a dedicated hardware TRNG or a very large entropy-extraction pipeline. MIT's experience (megabytes only) agrees. The product must be explicit about which grade of pad it made ("true-random grade" vs "OS CSPRNG grade"), and the second must not be called an OTP in the UI.

### 2.2 Direction split

All three prior-art systems (MIT halves, Fogel's two files, Jericho per-user allocation) split by sender. Vernam does the same, but with structure:

- Roles from a deterministic rule: the party with the lexicographically smaller Signal identity public key is "initiator" (I), the other "responder" (R). No coin flip or negotiation needed, so simultaneous first contact is safe.
- Regions of the pad, each owned by exactly one sender: `I->R text`, `R->I text`, `I->R bulk`, `R->I bulk`, `control`, `reserve`.
- Two pools (text and bulk) so a big attachment can never starve plain messages. Text pool is spent only on text and control messages. When the bulk pool is empty, attachments fall back to Signal-only protection with a visible label.
- Each sender advances a monotonic cursor in its own region. A cursor never moves backward.

### 2.3 Rebalancing without conflict (proposal)

MIT proposed a movable split but did not build it. A conflict-free version:
- Divide each region into slabs (for example 1 MiB).
- Reserve slabs are owned by nobody, so they are never used.
- Only the current owner of a slab can give it away, via an OTP-authenticated "gift" control message naming the slab and the new owner.
- Since only the owner can gift, two simultaneous requests cannot assign the same slab twice. A receiver of a gift records it durably before using it, and the giver marks it gone before sending the gift.

### 2.4 Multi-device (proposal, informed by Jericho 8.2)

- A pad is per device pair. Signal already addresses each linked device separately, so the OTP layer follows that.
- At the meeting, each party's primary device holds the full pad. When the user links a second device, the primary gifts a slab range to the new device ("device D2 of Andrew now owns slab X"). The peer already has every byte, so only the primary-to-D2 transfer is needed. That transfer must be a local channel (cable, short-range scan), not the network. A transfer over Signal would be computationally protected only.
- Compartment benefit: seizure of D2 exposes only D2's slabs.
- **UNVERIFIED:** how Signal's linked-device model exposes per-device addressing to a fork like Molly, and how a custom content type can be added to Signal's message protobuf. I did not read libsignal or Molly sources.

### 2.5 Offset sync, lost messages, and crash and backup rollback

Normal path (all inside the Signal-encrypted payload, so the Signal server and network never see offsets):
1. Sender reserves `[offset, offset+len)` from its cursor and durably writes the new cursor (fsync).
2. Sender reads the range, XORs, wipes the range (crypto-shred, section 4), builds the message with the offset, hands it to Signal.
3. Receiver finds the range, verifies the tag, decrypts, records the range as consumed in an interval set, and wipes it.

Failure cases:
- **Lost or delayed message.** The sender's range is already burned. The receiver holds an unused range. Keep it until a gap policy fires: after N days (policy, default 30) or on an explicit "resend" request, the receiver shreds the range and the sender resends under a new offset. This mirrors how Signal handles skipped message keys with a cache limit (my analogy). Cost is a late message that may be undecryptable.
- **Out-of-order arrival.** The offset in the header makes order irrelevant. MIT's "index allows dropping packages without desync" is the same property.
- **Replay.** The receiver rejects any offset already in its consumed interval set. A replayed ciphertext would otherwise just fail, since the range is wiped, but the interval set makes the refusal explicit and cheap.
- **Crash after reserve, before send.** The range is wasted. Never rolled back. This is the opposite of the Jericho gap (see 1.1).
- **Backup restore / VM snapshot / device clone (most dangerous).** If the pad state is restored to an older point, the sender's cursor rewinds, and the sender reuses ranges, which is exactly VENONA. Mitigations (proposal): (a) exclude pad state and keystore from OS backups; (b) bind the cursor to a platform monotonic or rollback-resistant counter where available (Android KeyMint rollback resistance is documented, see section 4.2; iOS equivalent **UNVERIFIED**); (c) if a restore or clone is detected, or on any doubt, start a new epoch: skip to the next epoch boundary (for example the next 64 MiB mark), abandoning the rest of the current epoch, and tell the peer in the first message. Epoch skipping is needed because a message sent before the crash may have been captured by an adversary while the sender no longer remembers sending it.
- **Peer cursor hints.** On resync, each side reports the highest offset it has seen from the other. The sender jumps beyond the maximum of its own cursor and the peer's report plus the epoch margin. Peer reports alone are not enough because of messages in flight.

### 2.6 Exhaustion warnings

- Per-pool remaining bytes and an estimated time to empty from a rolling usage average.
- Warnings at 20 percent, 5 percent, and 1 percent of each pool. Show "you can still send N text messages" in plain units, not bytes.
- At exhaustion in the text pool, the app stops OTP-protecting and says so, per message, or refuses to send under a "strict" setting. Never silently fall back (the failure that matters here is the user believing messages are OTP-protected when they are not).
- Top-up requires a new physical meeting. There is no network way to grow an information-theoretic pad. (See re-keying.)

### 2.7 Group chats

- Pairwise pads only, one per pair. A group message is sent N-1 times and costs `(N-1) * size`. This matches MIT's approach (group chat as multiple pairwise sends) and avoids Jericho's problem where a shared pad pool lets members impersonate each other (section 8.2 of the Jericho spec).
- A "shared group pad" would give no sender authentication inside the group, and every member would hold every message's key. Vernam should not do it.
- Practical group size is small (Jericho caps at 7). Pad cost per member grows linearly, and the number of in-person pairings grows as N(N-1)/2, which is the real limit.
- Signal's group messaging features (sender keys) are computational; the OTP layer can only wrap the per-recipient copy. **UNVERIFIED:** how Signal's group send path exposes per-recipient content to a client fork.

### 2.8 Re-keying

- A new in-person meeting makes a new pad with a new random ID. Old and new pads can coexist.
- There is no information-theoretic remote re-key. Shannon's bound (key at least as long as the message, brief section A) rules it out. Do not offer "extend the pad" by expanding existing pad bits with a PRG as an OTP feature. That is a stream cipher. If offered at all it must be an off-by-default, labelled "computational" mode.
- If a pad is suspected compromised, the only fix is a new meeting. Compromise of a pad is silent (like any symmetric key), so the app should make rotation cheap.

---

## 3. Authentication

### 3.1 Why a MAC is still needed (brief section D, restated for design)

OTP is malleable: flipping a ciphertext bit flips the plaintext bit. Prior art shows the pattern (MIT: HMAC over ciphertext; Jericho: hash over pad and ciphertext), but both use computational MACs.

### 3.2 Wegman-Carter with a polynomial hash

Construction (standard, per the Poly1305 and GCM pages below): tag = `hash_r(AD || ciphertext) + s`, where `r` is a hash key and `s` is a one-time pad for the hash output. `(r, s)` must be fresh per message and never reused.

Concrete options and their sources:
- **Poly1305 style (prime field 2^130-5).** 32-byte one-time key `(r, s)`, r is a clamped 16-byte evaluation point, s is a 16-byte one-time pad. Bound from the Wikipedia Poly1305 page: forgery probability at most `8 * ceil(L/16) / 2^106` for a message of up to L bytes, for an adversary who does not know `(r, s)` (https://en.wikipedia.org/wiki/Poly1305). The same page says the key "must not be reused for two messages". Reuse reveals candidate values for r, then s, then enables forgeries (it states this for Poly1305 directly).
- **GHASH / POLYVAL style (GF(2^128)).** From the GCM page: forgery probability for a given attempt is roughly `n * 2^-t` where n is the number of blocks and t the tag length (https://en.wikipedia.org/wiki/Galois/Counter_Mode). The page also warns about long messages and short tags.

Worked numbers (my arithmetic from the Poly1305 bound):

| Message size | Bound `8*ceil(L/16)/2^106` | About |
|---|---|---|
| 300 bytes (text + header) | 19 blocks, 152 / 2^106 | 2^-98.8 |
| 300 KB (photo) | 18,750 blocks, 150,000 / 2^106 | 2^-88.8 |
| 100 MB (video) | 6.25M blocks, 5e7 / 2^106 | 2^-80.4 |

Key cost per message: 32 bytes of pad. Tag size: 16 bytes on the wire. With text messages near 256 bytes the MAC key costs about 11 percent of the pad. The tag does not need to be OTP-encrypted again if `s` is a pad value (that is what `s` is; MIT and Jericho's extra tag encryption is a different construction).

**Multiple forgery attempts (my inference, not sourced).** The bound is per attempt against a key never revealed. For q verification attempts against the same `(r, s)` the bound is at most q times larger (union bound). So the receiver should cap failed attempts per range (for example 16) and then burn the range. That lets a network attacker burn pad, but only if they can inject into the Signal-authenticated channel first (see 3.4). The QKD literature (arXiv 1707.03331, snippet only) records the same denial-of-service concern: an attacker can exhaust a pre-shared authentication key by forcing failures.

QKD parallel (search snippets only; I did not read the full papers): Wegman-Carter authentication is the standard for QKD classical channels and needs a pre-shared key that is consumed per tag (https://arxiv.org/pdf/1903.10237.pdf, https://arxiv.org/pdf/quant-ph/0611009v2). Cederlof and Larsson argue the key needed grows only logarithmically with message length (snippet). This is the closest "real deployment" body of analysis for pad-keyed Wegman-Carter. I did not verify exact parameters.

### 3.3 Authenticating the metadata and offset

Put in the MAC's associated data (AD), in a fixed encoding:
`version || pad_id || region || offset || length_bucket || per-direction message counter || sender device id || recipient device id || conversation id`.

Why: an attacker who could rewrite the offset to make the receiver use different pad bits would otherwise get garbage. A modified offset must also fail authentication, not just yield garbage plaintext. Binding sender and recipient ids and the conversation id blocks cross-conversation splicing. The message counter prevents replay of a valid earlier message if ranges are ever recycled (they should not be).

Order of operations: encrypt then MAC. The receiver verifies the tag before decrypting, as Jericho does (section 20).

The MAC key (`r`, `s`) comes from the first 32 bytes of the range. The keystream starts after it. They must not overlap (the Jericho overlap, see 1.1).

### 3.4 Is the OTP MAC useful inside Signal?

Honest answer: partly.

- Signal's message authentication is computational. An attacker has to break it AT THE TIME OF ATTACK to forge. Confidentiality is retroactive (recorded ciphertext can be broken later); forgery is not. That is why the IT MAC adds less than the IT confidentiality.
- Where the IT MAC still matters: (a) a future attacker with a quantum computer who actively sits on the network at that time, if the Signal layer's authentication fell to them. Signal's PQXDH post says "we will need to make further upgrades to address the threat of an attacker with a contemporaneous quantum computer" (https://signal.org/blog/pqxdh/); (b) bugs in the Signal layer or in a modified client; (c) an independent integrity check that holds even if the Signal session keys were stolen but the pad was not.
- The MAC adds a second reason to burn on failure and a clear signal to the UI ("pad-layer check failed").
- Because the outer Signal channel authenticates the sender, a malicious third party generally cannot even deliver a forged OTP envelope. This also limits the DoS concern in 3.2 to a malicious contact or a broken Signal layer.

### 3.5 What OTP adds over Signal's post-quantum ratchets (honest version)

Facts (fetched):
- PQXDH, announced 2023-09-19, mixes X25519 with CRYSTALS-Kyber and targets "harvest now, decrypt later". The post says more upgrades are needed against an attacker with a contemporaneous quantum computer (https://signal.org/blog/pqxdh/).
- SPQR, announced 2025-10-02, adds ML-KEM-768 based "ML-KEM Braid" ratcheting, mixed into the Double Ratchet through a KDF, giving the "Triple Ratchet". It keeps forward secrecy and post-compromise security (https://signal.org/blog/spqr/). Cryspen reports a formal verification collaboration and that the implementation uses libcrux ML-KEM (search snippet: https://cryspen.com/post/signal-spqr-verification/; not fetched). The NIST talk says the post-quantum PCS overhead target is 40 bytes per message (snippet: https://csrc.nist.gov/csrc/media/events/2025/sixth-pqc-standardization-conference/post-quantum%20ratcheting%20for%20signal.pdf; not fetched).

So harvest-now-decrypt-later against the key exchange is already addressed by Signal if the hybrid assumption holds (that X25519 and ML-KEM and the symmetric layer are not all broken).

What OTP adds:
1. Confidentiality for the covered messages that does not rest on any computational assumption (lattices, elliptic curves, AES, SHA). It survives a future break of all of them, and survives an implementation bug in ML-KEM, as long as the pad stays secret.
2. An independent layer: an attacker has to break Signal AND get the pad.
3. A MAC that holds against an unbounded attacker (section 3.4 caveats).

What OTP does not add:
- Metadata. The Signal server, sealed-sender metadata and traffic timing stay as Signal's. The OTP layer neither hides who talks to whom nor when.
- Anything if the pad is stolen. It is a pre-shared symmetric secret held on a phone.
- Protection against a compromised endpoint (it reads plaintext).
- Post-compromise recovery over the network. A leaked pad stays leaked until a new meeting (Signal's ratchet heals; the pad cannot).
- Anything for people who cannot meet.

The doc should state this threat model in one table (see section 8).

---

## 4. Secure deletion on flash, and the pad at rest

### 4.1 Why overwrite does not work

Wei et al., "Reliably Erasing Data From Flash-Based Solid State Drives" (FAST 2011), PDF fetched and read as text: https://www.usenix.org/legacy/event/fast11/tech/full_papers/Wei.pdf. Conclusions from its abstract:
1. Built-in sanitize commands are effective but manufacturers sometimes implement them incorrectly.
2. Overwriting the whole visible address space twice is usually, but not always, enough.
3. "None of the existing hard drive-oriented techniques for individual file sanitization are effective on SSDs."

They conclude reliable SSD sanitization needs "built-in, verifiable sanitize operations". The paper tested SATA SSDs from 2011; I did not find or fetch a comparable study for eMMC/UFS phone storage. **UNVERIFIED:** current phone-flash behaviour. The wear-levelling mechanism is the same in principle (the FTL redirects writes), so I expect the conclusion to carry over, but that is my inference.

Therefore: deleting a file, overwriting it, or even zeroing a range does not reliably destroy the old bytes. The app must not rely on overwrite as its security property. It can still overwrite as a best-effort extra.

### 4.2 Crypto-shredding (the approach that works if the keystore works)

Store the pad encrypted at rest. Destroy the key to destroy the data.

Platform facts (fetched):
- **iOS/macOS.** Data Protection gives each file a new 256-bit key generated at creation, used by the hardware AES engine as the file is written to flash. APFS can use separate keys per extent. Wrapped file keys are handled in the Secure Enclave (https://support.apple.com/guide/security/data-protection-for-apple-devices-secf6276da8a/web, and a search summary of https://support.apple.com/guide/security/sece8608431d/web). Effaceable Storage is a small directly-addressable area of NAND for keys that can be wiped quickly; Apple states the effaceable key adds no confidentiality, it exists for fast erase, and erasing the key makes files cryptographically inaccessible (search summary of Apple's guide). **On Macs with Apple silicon the default is a volume key, not per-file keys; a developer must opt into a higher class for per-file or per-extent keys** (first Apple page above). **UNVERIFIED:** whether deleting an individual file on iOS destroys that file's key immediately and irrecoverably. The pages I read did not say so, and I did not find the exact on-flash layout of Effaceable Storage.
- **Android.** File-based encryption (FBE) with Credential Encrypted (CE) and Device Encrypted (DE) classes. Keys are managed by `vold`, wrapped with AES-256-GCM using a Keystore key inside the TEE. Keystore keys "can be securely deleted when KeyMint supports rollback resistance". Without rollback resistance, a fallback hashes 16,384 random bytes from a `secdiscardable` file as an application-ID tag, and deleting that file is meant to destroy the key (https://source.android.com/docs/security/features/encryption/file-based). The page does not say what happens to a deleted file's contents or its per-file key. The page itself does not claim the fallback is secure in every case.
- **Desktop.** macOS: as above. **Windows (BitLocker/TPM), Linux (LUKS, fscrypt): UNVERIFIED, not fetched.** Treat them as "volume key only, no per-file shred" until checked.

Design (proposal):
- Chunk the pad (for example 4 KiB chunks, about 262,000 chunks per GB). Encrypt each chunk with its own key using an AEAD (ChaCha20-Poly1305 or AES-GCM-SIV). Chunk keys come from a puncturable key tree (GGM-style): a root key and a tree of PRF outputs. To delete a chunk's key, replace the tree state with one that no longer derives that leaf. State is O(log n) nodes (about 18 nodes for 2^18 chunks) and can be wrapped by a hardware-backed key (Secure Enclave key, Android Keystore/StrongBox key, TPM). **UNVERIFIED: the literature name and exact security statement for puncturable PRFs; I did not fetch any paper.**
- Sequential cases can use a hash chain per region (`K_{i+1} = H(K_i)`, delete `K_i` after use), plus a small cache of skipped keys, like Signal's skipped message keys (my analogy).
- Each rewrite of the tree state creates a new wrapped blob. The old blob is a copy of the old keys. Its destruction relies on the platform again: Android rollback-resistant Keystore keys, iOS effaceable key, or an in-hardware counter. This is the true root of trust. If the platform cannot delete a wrapping key irrecoverably, shredding is best-effort.
- Granularity trade-off: a chunk key can only be destroyed when no live range remains in that chunk. Small text messages share a chunk, so a consumed range inside a still-live chunk is zeroed in place (best effort) and the chunk key is destroyed when the chunk is finished. This leaves a window where consumed bytes are recoverable from flash by someone who gets the chunk key. Smaller chunks (512 bytes) shrink the window at the cost of a larger key state; a per-message slot design is also possible. This is an open design question (section 10).
- Backups: pad state must be excluded from iCloud, Android auto-backup and desktop backup tools, or the shredding is undone and the cursor can roll back (2.5). **UNVERIFIED:** exact per-platform backup exclusion APIs.

### 4.3 What an adversary with the device gets (seizure)

- **Unused pad.** Gives future messages and any not-yet-received messages already captured. This is the classic OTP key-compromise scenario. MIT states it plainly: "we do not guarantee the security of any messages, past, present, or future" if the pad device is stolen.
- **Used pad.** Protected only if deletion worked. If the chunk keys are destroyed, a captured ciphertext of an earlier message cannot be decrypted even by the owner. If deletion failed, every past message falls.
- **At-rest encryption means the "information-theoretic" claim stops at the keystore.** Once the pad is stored under AES and a device key, an attacker who can unlock the device (or extract the key) gets the pad. Against an attacker who only recorded network traffic, the claim holds. Against one who seizes the device, security is computational at best. Docs must say this.
- **Plaintext history.** The decrypted messages live in the Signal database. Molly (https://github.com/mollyim/mollyim-android) adds passphrase encryption of the local database and a RAM wiper, so a fork has a place to build on. For the pad, the Operation Vula lesson (disk pads could not be secured, so a stream cipher was added) is the same weak spot.
- **RAM.** Pad bytes and plaintext are in memory during use. Use pinned, zeroed buffers and short lifetimes.
- **Duress options (proposal).** A remote or panic wipe of the pad keystore (Apple's crypto-erase model, above) and a "burn pad" action.
- Coercion is out of scope (OTP has no deniability story beyond deleting the key; a user cannot "decrypt to a different message" for an adversary who holds the ciphertext unless the pad is already gone; that gives plausible deniability, but I did not research it).

---

## 5. Length, traffic leakage, attachments, compression

### 5.1 Padding

- Perfect secrecy hides content, not length (brief section A). The OTP layer must pad plaintext to a bucket before XOR, since the ciphertext is exactly as long as the plaintext.
- Padding consumes pad. Proposed text buckets: 128, 256, 512, 1024, 2048 bytes. Pad cost per message is `bucket + 32`.
- The length leaks only against someone who can already see the Signal-layer ciphertext, and Signal pads too. **UNVERIFIED:** Signal's padding scheme. My search found no confirmation of the often-quoted 160-byte bucket; check Signal-Android and libsignal sources.
- Padding with random bytes inside the OTP-encrypted body is fine, since the body is XORed with pad. Include a length field in the plaintext (Jericho does: 8-bit length).
- Fill and decoy traffic: Jericho sends decoys at random 1-90 s intervals, and the Cuban numbers-station lesson says decoys must be indistinguishable from real traffic (Blaze). For Vernam, decoys would cost pad and add little over Signal's existing network-level properties, so default is off. **Recommendation, not a verified finding.**

### 5.2 Pad budget (my arithmetic; all assumptions stated)

Assumptions: pad size 1 GB = 10^9 bytes, split evenly so each direction gets 500 MB. Text message = 256-byte bucket + 32-byte MAC key = 288 bytes of pad. Photo = 300 KB after resize and re-encode (assumption). Voice = 24 kbit/s (3 KB/s, an Opus-like rate; assumption, I did not check what Signal uses). Video 720p about 2 Mbit/s (250 KB/s), 1080p about 8 Mbit/s (1 MB/s) (assumptions). Attachments add 32 bytes, negligible.

| Usage (per direction, 500 MB) | Result |
|---|---|
| Text only, 200 messages/day | 57.6 KB/day, 500 MB / 57.6 KB = about 8,700 days = 23.8 years |
| Text only, 1,000 messages/day | about 4.8 years |
| Photos at 300 KB | about 1,667 photos total; 5/day lasts about 333 days; 20/day about 83 days |
| Voice at 3 KB/s | 180 KB/min; 500 MB is about 2,780 minutes = 46 hours |
| 720p video | about 2,000 s = 33 minutes |
| 1080p video | about 500 s = 8 minutes |
| Mixed day: 100 texts + 3 photos + 2 min voice | 28.8 KB + 900 KB + 360 KB = 1.29 MB/day, about 388 days = 1.06 years |

Cross-check against MIT: their cost is `2*|m| + 48`, so a 100-byte message costs 248 bytes. Their claim of "over 150,000 texts per day for 80 years" on a 1 TB pad would be 1e12 / 248 / 29,200 days = about 138,000 per day by my arithmetic, so their number is a little high or assumes no halving. (Minor; my reading of their footnote.)

Implication: a 1 GB pad is effectively a lifetime for text but about a year for a photo-heavy relationship. Bigger pads are cheap to store (a 64 GB USB drive was "roughly $20" in the MIT report) but slow to generate with true entropy (2.1), and each pad is more exposure on a phone at rest.

### 5.3 Attachments

- Signal sends attachments via a CDN, encrypted with a key carried in the message. Wrapping only the small key in OTP does NOT give OTP confidentiality for the file: the file would still be protected by the computational cipher alone. To give the file an information-theoretic guarantee, its bytes must be XORed with pad, costing pad equal to file size. **My reasoning from the definition of the pad; I did not read Signal's attachment code.**
- Policy (proposal): text always OTP. Attachments: per-item choice with a visible lock state ("pad-protected" vs "Signal-protected only"). Default for photos: pad-protected under a size cap, others Signal-only. Never imply OTP when the file is not.
- Re-encode images to a target size and strip metadata (EXIF and location) before XOR. Fixed size buckets for attachments to hide exact length.
- The MAC bound degrades slowly with size (table in 3.2), so big files are fine for authentication.

### 5.4 Compression

> **Note (2026-12-16): Vernam does not compress text.** The library review found that choosing
> the bucket from the DEFLATE-compressed size made the bucket depend on how well the content
> compresses near a bucket edge, a CRIME-style leak for an attacker who can place text next to a
> secret and watch the bucket. The bucket now comes from the plaintext length (SPEC-v0 2.5), and
> the compressor is removed from vernam-otp. The bullets below are the original 2026-12 research.

- Compress text before padding (OneTime does bzip2, per search summary; UNVERIFIED against source). For short chat messages compression gains are small. Dictionary-based compression with a shared dictionary can help, at complexity cost.
- Compression changes the length distribution, which is itself a side channel for a Signal-layer-breaker. Pad to a bucket after compressing. The CRIME and BREACH class of attack needs an attacker who can inject chosen plaintext next to a secret and observe sizes, which does not map cleanly to chat, but bucket-padding makes the issue moot (my inference).
- Photos and voice are already compressed. The saving comes from choosing a lower-quality encoding, not from a zip pass.

---

## 6. Academic analyses and critiques

### 6.1 What I found and did not find

- Shannon 1949 and the theory of Wegman-Carter authentication are in the brief.
- For OTP-keyed authentication in a deployed setting, the closest analysed system I found is QKD authentication. Snippets above (arXiv 1903.10237, quant-ph/0611009, 1707.03331, 2603.25496, 2606.30636). **I did not fetch the full papers.** One result worth reading: Abidin and Larsson extend Wegman-Carter authentication theory to keys that are only epsilon-perfect, which matters because a real pad has an extractor error (brief sections F and H).
- I did not find a formal security analysis of an OTP chat protocol that is layered under Signal. **UNVERIFIED: absence.** A formal model (for example in the style of Signal's own ratchet analyses) would be new work for Vernam.
- Matt Green: I searched for a dedicated one-time-pad post. The only hits were incidental mentions (the random oracle model post uses XOR with a random string as an example). **I could not find a Matt Green critique of OTP; do not attribute one to him.**

### 6.2 The standard critiques, and how Vernam should answer

Sources: Bonneau (https://blog.citp.princeton.edu/2015/03/25/be-wary-of-one-time-pads-and-other-crypto-unicorns/, from the brief), Schneier (https://www.schneier.com/blog/archives/2009/09/the_history_of.html, fetched; the tool read the first 100,000 of 140,095 characters).

| Critique | Source | Honest answer in Vernam's docs |
|---|---|---|
| "Phones stretch a seed with a PRNG; that is a stream cipher" | Bonneau | Agree. Vernam labels a pad's entropy grade and refuses to call a CSPRNG-only pad an OTP in the UI. |
| "The pad must move over a secure high-bandwidth channel" | Bonneau | Agree. That is why the pad is exchanged in person by cable, and why the product is for people who can meet. No remote setup. |
| "No integrity" | Bonneau | Agree. Vernam adds a Wegman-Carter MAC (section 3), and says what its limits are. |
| "Circularity: delivering the pad needs symmetric crypto anyway" | Bonneau | The cable transfer is physical, so it does not need computational crypto. It does rely on the meeting being private. That is a real limit. |
| "Takes a message security problem and turns it into a just-as-difficult key distribution problem. Does not scale. Ill-suited to computer networks." | Schneier (the tool paraphrased and quoted these) | Agree for the general case. Vernam is for pairs and small groups who can meet, not for the internet. |
| "Reuse is fatal" | VENONA, brief | State the rollback and backup risks plainly and build epoch skipping (2.5). |
| "Better to just use a tested symmetric cipher" | Schneier, in the comments | That is what Signal is, and Vernam keeps it as the outer layer. The OTP layer is an addition for one specific threat. |

Wording guidance for docs (proposal): never write "unbreakable" or "military-grade". Say: "an extra layer whose confidentiality does not depend on any computational assumption, valid only while the pad is secret and unreused, and only for messages you chose to protect with it". Publish the threat-model table and the explicit non-goals (metadata, endpoint compromise, device seizure). Label every shortcut (CSPRNG-grade pad, Signal-only attachment) in the UI.

---

## 7. Open design risks collected from the prior art

1. No prior system deletes reliably on flash. Treat deletion as best-effort with crypto-shredding as the real mechanism.
2. No prior system handles restore from backup. This is a new risk for phones, which back up by default.
3. Prior systems' MACs are computational despite the claims. A correct pad-keyed MAC is feasible and cheap (32 bytes).
4. Group chats and multi-device are weak in all prior art.
5. Everyone punts on pad generation speed.

---

## 8. Suggested threat-model table for the docs (proposal)

| Adversary | Signal alone | Signal + Vernam |
|---|---|---|
| Records traffic today, has a future quantum computer | Protected by PQXDH and SPQR if ML-KEM holds (https://signal.org/blog/pqxdh/, https://signal.org/blog/spqr/) | Also protected for OTP-covered messages without any computational assumption |
| Records traffic, later breaks ML-KEM or AES by new math | Not protected | Protected for OTP-covered messages |
| Active attacker with a contemporaneous quantum computer | Signal says further upgrades are needed | MAC check is independent of Signal |
| Learns who talks to whom and when | Signal's metadata properties | Same, unchanged |
| Steals the unlocked phone | Reads local history | Also gets unused pad; used pad only if deletion failed |
| Compromises an endpoint | Reads plaintext | Same |
| Contact is malicious | Can leak | Same |

---

# STRAWMAN PROTOCOL (not a specification; everything below is a proposal for discussion)

## S1. Parameters

- Pad: P bytes, default 1 GiB. Chunk size C = 4 KiB (open question).
- Roles: I = holder of the lexicographically smaller Signal identity public key, R = the other.
- Regions (offsets in bytes into the logical pad), proportions are defaults:
  - `T_IR`, `T_RI`: text pools, 10 percent each.
  - `B_IR`, `B_RI`: bulk pools, 38 percent each.
  - `CTL_IR`, `CTL_RI`: control pools, 0.5 percent each (gifts, resync, acks).
  - `RES`: 3 percent reserve, owned by nobody until gifted.
- Slab size for gifts: 1 MiB. Epoch size for rollback skips: 64 MiB.

## S2. Pad file format ("VPAD1")

Plaintext header (non-secret, 256 bytes):

```
magic          8   "VERNPAD1"
version        2
pad_id        16   random, independent of pad content
created        8   unix seconds
total_len      8
chunk_size     4
entropy_grade  1   0=TRNG, 1=TRNG+CSPRNG mix, 2=CSPRNG only (UI must not say OTP for 2)
region_count   2   then region table: {id u8, owner u8 (I|R|none), start u64, len u64}
slab_size      4
epoch_size     4
hdr_mac       16   MAC under a header key held in the keystore (accident and tamper detection)
```

Body: `ceil(P / C)` encrypted chunks. Each chunk is `AEAD(chunk_key[i], nonce=i, pad bytes)`, with a 16-byte tag. Chunk keys are leaves of a puncturable key tree whose state is wrapped by a hardware-backed key.

Mutable state (separate encrypted file, rollback-protected where the platform allows):
- per region: `cursor` (monotonic, senders only);
- per peer region: consumed interval set, plus a watermark;
- slab ownership table;
- epoch counter;
- state version number (monotonic counter bound to the keystore).

Both parties hold the whole pad. Each only sends from regions it owns.

## S3. Message envelope

Carried as a custom content item inside a Signal message, so the Signal layer encrypts and authenticates it and hides it from the server. **UNVERIFIED: how to extend Signal's content types in a Molly-style fork.**

```
v         1   envelope version
pad_id8   8   first 8 bytes of SHA-256(pad_id) (disambiguates multiple pads)
region    1
offset    8   absolute byte offset of the start of the range
bucket    1   length bucket code
counter   8   per-direction message counter
ct        N   ciphertext, N = bucket size
tag      16
```

Pad range consumed: `[offset, offset + 32 + N)`.

## S4. Encrypt

1. Choose the region (text pool for text, bulk pool for attachments, control pool for control).
2. Pad the plaintext: `plain = len(2 bytes) || content || random fill` up to N bytes. Compress content first for text.
3. Reserve: `offset = cursor[region]`; `cursor += 32 + N`; write the cursor and state version durably (fsync). Never roll back.
4. Read `pad[offset .. offset+32+N)`. Let `r = pad[0..16)` (clamped as in Poly1305), `s = pad[16..32)`, `ks = pad[32..32+N)`.
5. `ct = plain XOR ks`.
6. `AD = v || pad_id || region || offset || bucket || counter || sender_dev || recipient_dev || conversation_id`.
7. `tag = Poly1305-style(r, AD || ct) + s mod 2^128` (a prime-field polynomial hash with a one-time key, per the Poly1305 and Wegman-Carter structure above).
8. Shred the range (zero in place, and drop the chunk key when the chunk is fully used or abandoned).
9. Hand the envelope to Signal.

If a crash occurs between step 3 and step 9, the range is lost. Nothing else changes.

## S5. Decrypt

1. Look up the region, offset and bucket. Reject if the offset is outside the sender's region, already in the consumed set, or not on a valid boundary.
2. Read the range, recompute the tag over `AD || ct`, constant-time compare. If it fails, increment a per-range failure count. After 16 failures, burn the range and raise an alert in the UI. Do not decrypt on failure.
3. On success: `plain = ct XOR ks`, strip the length and fill, mark the range consumed, shred it, and update the state version.
4. Update the watermark: if all ranges below some offset are consumed or abandoned, advance it, and shred anything below older than the gap policy.

## S6. Control messages (from the control pool)

- `ACK {highest_seen_offset per region}` for resync hints.
- `GIFT {slab_id, new_owner}` (owner only, MAC-authenticated, durably recorded by the sender before sending).
- `EPOCH {region, new_epoch}` after a suspected rollback; the sender advances its cursor to the next epoch boundary first.
- `LOW {region, remaining}` to request gifts.
- `RETIRE` to end a pad and shred everything.

## S7. Deletion and rollback summary

- Shred each range on use. The mechanism is key destruction; overwrite is a best-effort extra.
- Pad state is excluded from backups. State version is bound to a hardware counter where available. A detected rollback or clone starts a new epoch.
- On `RETIRE`, destroy the root key and wrapped state.

## S8. What the strawman does not do

- It does not hide metadata.
- It does not protect against endpoint compromise or a seized and unlocked device.
- It does not provide remote re-keying or pad growth.
- It does not claim IT confidentiality for attachments unless the user chose pad protection for them.
- It does not yet specify the entropy-extraction pipeline for generating the pad (brief sections F to H apply).

---

# Open questions

1. Chunk and slot granularity: what size balances the leftover-bytes window (consumed text bytes in a still-live chunk) against key-state size and write cost? Is a per-message slot design simpler?
2. Does iOS destroy a single file's key on delete, and can an app get per-file keys on iOS and macOS today (the Apple pages I read said macOS defaults to a volume key)? Is there a rollback-resistant counter on iOS comparable to Android KeyMint?
3. How should the app detect a restore or clone on each platform?
4. What is the right gap policy for lost messages (30 days?), and should the receiver ever keep an unused range longer under a "strict" mode?
5. Entropy: which hardware sources are acceptable for a 1 GiB pad (dedicated TRNG dongle, camera shot noise per the brief, multi-source XOR)? What is the target min-entropy and statistical-distance bound, using the epsilon-perfect-key analysis for Wegman-Carter?
6. Group and multi-device: how does a Signal fork expose per-recipient and per-device content? What is the pairing UX for N people?
7. Do we want a formal model (EasyCrypt, Tamarin or ProVerif) of the layered scheme, including the rollback and epoch logic?
8. Legal: freedom to use an ID-plus-offset header (US 8,467,533 is listed as expired; confirm).
9. Should there be an off-by-default "computational extension" mode, and how would the UI avoid mislabelling it?
10. Attachment policy defaults and size caps.

# Not verified

- Che Guevara OTP practice (no source found).
- A dedicated Matt Green critique of OTP (not found; do not attribute).
- Any OTP messaging RFC or Internet-Draft (only a limited search; absence not confirmed).
- SIGSALY record destruction after use (page silent).
- Signal's message padding scheme, including the "160-byte bucket" (search could not confirm).
- Signal's attachment encryption internals and how a fork can add a custom content item or per-recipient group content (no Signal or Molly source read; Molly facts come from the GitHub README summary only).
- Whether iOS destroys a deleted file's key; Effaceable Storage on-flash layout; iOS rollback-resistant counter.
- Windows and Linux at-rest encryption and per-file key support.
- Phone eMMC/UFS wear-levelling behaviour for deletion (Wei et al. tested 2011 SATA SSDs).
- Puncturable-PRF literature and exact security statement.
- Full text of the QKD authentication papers (snippets only), Cryspen's SPQR verification post, the NIST SPQR talk, and the Poly1305 paper itself (the direct fetch failed; the bound is from Wikipedia).
- Jericho sections 19 to 21 were summarized by the fetch tool, and the last 7.6 KB of its page was not read. MIT report sections after 6.2 were not read.
- Fogel's OneTime header format and bzip2 step (search summaries only).
- US 8,467,533 claims (page truncated) and its legal status beyond Google's assumption.
- Audio/video bitrates and typical photo sizes in the pad budget are my assumptions, not measurements.
- The bound on q forgery attempts, the sender-generated-pad idea, the epoch-skip scheme, the slab-gift scheme and every item in the strawman are my own proposals and have not been reviewed by a cryptographer.

# Source list (fetched in this session)

- https://joshua-m-david.github.io/jerichoencryption/information.html
- https://css.csail.mit.edu/6.858/2015/projects/jb16-anpere-mlsteele.pdf
- https://red-bean.com/onetime/
- https://patents.google.com/patent/US8467533
- https://signal.org/blog/spqr/
- https://signal.org/blog/pqxdh/
- https://en.wikipedia.org/wiki/One-time_pad
- https://en.wikipedia.org/wiki/Moscow%E2%80%93Washington_hotline
- https://en.wikipedia.org/wiki/SIGSALY
- https://www.mattblaze.org/blog/neinnines/
- https://www.usenix.org/legacy/event/fast11/tech/full_papers/Wei.pdf
- https://support.apple.com/guide/security/data-protection-for-apple-devices-secf6276da8a/web
- https://source.android.com/docs/security/features/encryption/file-based
- https://en.wikipedia.org/wiki/Poly1305
- https://en.wikipedia.org/wiki/Galois/Counter_Mode
- https://www.schneier.com/blog/archives/2009/09/the_history_of.html
- https://github.com/mollyim/mollyim-android
- Search-snippet only (not fetched): the arXiv QKD papers, Cryspen, NIST SPQR talk, Apple sece8608431d, Fogel source pages, Bonneau (via the brief).
