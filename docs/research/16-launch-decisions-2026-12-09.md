# Vernam: launch decisions (recommendations, 2026-12-09)

This is research, not legal advice. Each decision has a recommendation, the reasons, the risk, and
the steps that only Andrew can do. Pages were fetched in this session; the WebFetch tool returns a
model summary of a page, so quotes are as that tool relayed them. "UNVERIFIED" marks a claim that
did not come from a page or a command run in this session. Push architecture is out of scope; where
a decision depends on it, the section says so.

Goal: launch Vernam as a free AGPL app with the least legal and operational risk, kept by a very
small team. Earlier research: `05-legal-licensing-distribution.md` (R05). Fork decision list:
`VERNAM.md` in https://github.com/andrewschreiber/vernam-android section 8 (D1-D7).

## Summary

| # | Decision | Recommendation | Who acts |
|---|---|---|---|
| 1 | App id prefix | **Decided 2026-12-10: `chat.vernam`** (Andrew; reverses the recommendation, which was keep `im.vernam` and register `vernam.im`) | done: ids changed in every repo |
| 2 | Apple export compliance | `ITSAppUsesNonExemptEncryption = YES`; answer "standard algorithms"; no France until an ANSSI declaration; send the BIS/NSA email when the source goes public | Andrew (emails, ASC answers, ANSSI form); agent (plist change) |
| 3 | Signal relationship | Ask Signal before the first public binary. UA: Signal's format plus a ` Vernam/<version>` suffix | Andrew (email); agent (UA change) |
| 4 | Git history | Rewrite once, before the first push: drop `Claude-Session:` lines, author email to GitHub noreply, home paths in core. Keep `Co-Authored-By` | Andrew (freeze, approve); agent (run the plan) |
| 5 | Android minSdk | Keep 27 | none |
| 6 | Molly fork | Freeze now; archive after O1 (push port) and O2 (device run) | agent |
| 7 | Signal free remote backups | Turn off in v0 | agent; Andrew confirms |
| 8 | Android release key | One self-made key for every channel; two offline encrypted copies; register package and key with Google's developer verification | Andrew (key custody, Google account) |
| 9 | Trademark | Use the name; no filing now; counsel clearance before any filing | Andrew (counsel, later) |
| 10 | Site caveats | Keep the three M40 statements, without "yet" | Andrew (confirm) |
| 11 | Channels | Source → GitHub Releases APK → own F-Droid repo → TestFlight → App Store (no France) → Desktop. Play last or never | Andrew (accounts); agent (builds) |
| 12 | Mailboxes | Finish the Fastmail setup already in DNS; not Cloudflare Email Routing | Andrew |

The order that matters: 4 (history) and 1 (domain; decided 2026-12-10, `chat.vernam`) before anything is pushed; 3 (Signal's answer)
before any public binary; 8 (key) before the first signed build leaves our devices.

---

## 1. Bundle and application id prefix: `im.vernam` or `com.usevernam`

**Decision (2026-12-10, Andrew: "chat.vernam, do it now"): the prefix is `chat.vernam`.** It
matches `vernam.chat`, a domain Andrew owns, so `vernam.im` is not needed. This reverses the
recommendation below (keep `im.vernam`). Nothing was published, so no installed app migrates. Only
the prefix changed; every suffix stayed: `chat.vernam.signal`, `chat.vernam.signal.SignalNSE`,
`chat.vernam.signal.shareextension`, `group.chat.vernam.signal.group`, `chat.vernam.android`,
`chat.vernam.desktop`, and the code package `chat.vernam.ffi`. The text below is the 2026-12-09
analysis, kept as written.

**Recommendation (2026-12-09, reversed 2026-12-10): keep `im.vernam`, and register `vernam.im` now.**

Facts found:
- `vernam.im` is **not registered**. `whois -h whois.nic.im vernam.im` returned "The domain
  vernam.im was not found" (2026-12-09). The `.im` registry has no RDAP service in IANA's bootstrap
  file, so WHOIS is the only lookup. `usevernam.im` is also free.
- Related names are taken by others: `vernam.com` (registered 2013-06-15), `vernam.org`
  (2020-03-12), `vernam.app` (2026-06-16), per rdap.org. The owners are not known.
- Every fork already uses the prefix: Android `applicationId = "im.vernam.android"`
  (vernam-android-signal), iOS `SIGNAL_BUNDLEID_PREFIX = im.vernam` (vernam-ios
  `Config/Project.xcconfig`), giving `im.vernam.signal`, `.signal.SignalNSE`,
  `.signal.shareextension`; Desktop `im.vernam.desktop` (placeholder). The Kotlin/UniFFI code
  package `im.vernam.ffi` is a code namespace and does not have to match the app id.
- Permanence. Android: "Once you publish your app, you should never change the application ID ...
  Google Play Store treats the upload as a completely different app"
  (https://developer.android.com/build/configure-app-module). On-device updates also need the same
  id and signing key. Google's developer verification now also binds a package name to a signing
  key and a verified developer (section 8). Apple: the bundle id is fixed once a build is uploaded
  to an app record (UNVERIFIED this session; the two Apple help pages fetched did not state it).
- Nobody checks domain ownership for a reverse-DNS id. Apple and Google do not. The convention
  exists to avoid collisions, and a stranger who later registers `vernam.im` could argue confusion.
  Registering it removes that.

Why not `com.usevernam`: it would match the owned domain, but it changes ids in three forks and in
the push gateway config, for no gain once `vernam.im` is ours. `im.` also follows the Molly pattern
(`im.molly.app`, `molly.im`).

The iOS ids keep upstream's `.signal` suffix (`im.vernam.signal`). Renaming it touches about 20
lines (pbxproj, entitlements, Info.plist, App Group) that conflict with each upstream merge. The id
is not shown to users. Residual risk: Signal's brand page bars using its marks in a "domain"
(R05 §2), and a reverse-DNS id reads like one. If Signal's reply (section 3) objects, rename before
the first App Store upload; until that upload the choice is free.

Risk: low. If `vernam.im` is not registered, the prefix still works, but someone else can take the
domain.

Andrew must:
- (Superseded 2026-12-09: Andrew bought `vernam.chat`, which reverses to `chat.vernam`, an owned
  domain. The prefix choice is now `im.vernam` (needs `vernam.im`) or `chat.vernam` (no new
  domain); Andrew decides before the first public push.) Register `vernam.im` at a registrar that
  sells `.im` (price UNVERIFIED), and point it at vernam.chat or park it. Do it before the first public push, because the ids become public then.
- Register the iOS bundle ids and App Group (STATUS "Andrew: items 15-21") only after section 3's
  answer, or accept the `.signal` suffix as is.

## 2. Apple export compliance and France

**Recommendation: set `ITSAppUsesNonExemptEncryption = YES`. In App Store Connect answer that the
app uses standard encryption algorithms not provided by the OS. Leave France out of the App Store
until an ANSSI declaration exists. Send the one-time BIS/NSA email when the source goes public.**

Facts found:
- Apple: set the key to `NO` "if your app ... doesn't use encryption, or if it only uses forms of
  encryption that are exempt from export compliance documentation requirements. Otherwise, set it
  to `YES`." OS-provided encryption is typically exempt; "the use of proprietary encryption is not"
  (https://developer.apple.com/tutorials/data/documentation/security/complying-with-encryption-export-regulations.md).
- Apple's documentation table
  (https://developer.apple.com/help/app-store-connect/reference/app-information/export-compliance-documentation-for-encryption/):
  only Apple OS encryption → no documents; "an industry standard algorithm, not provided within
  the Apple operating system" → French encryption declaration, and only if distributed in France;
  "proprietary encryption algorithms not accepted by international standard bodies" → CCATS plus
  the French declaration.
- Apple quotes the US definition: non-standard cryptography is "proprietary or unpublished
  cryptographic functionality, including encryption algorithms or protocols that have not been
  adopted or approved by a duly recognized international standards body ... and haven't otherwise
  been published". Apple: "you're responsible for all liabilities associated with misinterpretation
  of export regulations or claiming exemption inaccurately"
  (https://developer.apple.com/help/app-store-connect/manage-app-information/overview-of-export-compliance).
- 15 CFR 742.15(b): publicly available 5D002 encryption source code "is not subject to the EAR".
  Notification by email to `crypt@bis.doc.gov` and `enc@nsa.gov` is required only for source code
  that "provides or performs non-standard cryptography"; a new notice is needed if the location
  changes or the cryptographic functionality is modified
  (https://www.law.cornell.edu/cfr/text/15/742.15). The 2021-03-29 rule (86 FR 16482) removed the
  notice for other open source (law-firm summaries, e.g.
  https://www.goodwinlaw.com/en/insights/publications/2021/03/03_31-spring-cleaning-us-department-of-commerce;
  the Federal Register text was not opened).
- 15 CFR 734.3, note to (b)(2)-(b)(3): "Publicly available encryption object code software
  classified under ECCN 5D002 is not subject to the EAR when the corresponding source code meets
  the criteria specified in § 742.15(b)" (https://www.law.cornell.edu/cfr/text/15/734.3).
- Signal-iOS ships `ITSAppUsesNonExemptEncryption = false` in `Signal/Signal-Info.plist` and the
  share extension (both unchanged in vernam-ios). I do not know Signal's legal basis for it.
- Vernam's primitives are all published standards or textbook constructions: XOR one-time pad
  (Vernam 1919, Shannon 1949), Poly1305 one-time MAC, ChaCha20-Poly1305 and XChaCha20-Poly1305,
  HMAC-SHA256, HKDF, SPAKE2 (SPEC-v0 §2.2, §2.4, §5). The VENV1 envelope is a new protocol, but its
  full specification is published with the code.

Reasoning:
- A Vernam build is not "only OS encryption", so `NO` would rest on the publicly-available
  argument (734.3 note). That argument is plausible, and Signal seems to use it, but the liability
  sits with us and the App Store answer covers France too, where US law does not decide. `YES` with
  "standard algorithms" is the honest answer, and Apple's table attaches no US document to it, only
  the French one.
- Is Vernam "non-standard cryptography"? Every primitive is standardised or published, and the
  protocol spec is public, so it is most likely not. The BIS/NSA email still costs one message and
  removes the question. It is harmless if not required. Send it when the GitHub repos go public,
  and again if the location changes or the crypto changes.
- France: Apple names "Secure Communications" as controlled. The French duty sits with the
  "supplier or first importer", through ANSSI's online procedure; ANSSI says it decides within two
  months of the acknowledgment (search summaries of cyber.gouv.fr; the ANSSI page body did not load
  here). Debian filed a declaration for Debian 5.0 in 2011, so free-software projects do file
  (https://www.debian.org/legal/anssi.fr.html). Whether a free download from abroad needs it at all
  is UNVERIFIED. Leaving France out of the App Store is the lowest-effort lawful path; the
  declaration then opens France later. GitHub and F-Droid downloads reach France anyway; the
  declaration covers those too, which is a reason to file it early rather than late.

Risk: low with this path. The main residual risk is a wrong classification; counsel can confirm in
one review.

Andrew must:
- Send the BIS/NSA email on the day the source is public (draft below). From his own address.
- File the ANSSI "Déclaration relative à un moyen de cryptologie"
  (https://demarche.numerique.gouv.fr/commencer/declaration-relative-a-un-moyen-de-cryptologie)
  when he wants France; it needs a technical description (SPEC-v0 works) and a responsible person.
- In App Store Connect, untick France under Pricing and Availability until then.
- Agent: change the plist key to `true` in vernam-ios (app and share extension, and the NSE if it
  carries one) when the App Store build is prepared. Not changed now (no code changes in this task).

Draft BIS/NSA notice (send to crypt@bis.doc.gov and enc@nsa.gov, subject "Publicly available
encryption source code notification"):

> Pursuant to 15 CFR 742.15(b), this notifies you of publicly available encryption source code.
> Product: Vernam, a free, open-source (AGPL-3.0) messaging client with a one-time-pad layer.
> Locations: https://github.com/<org>/vernam, https://github.com/<org>/vernam-android,
> https://github.com/<org>/vernam-ios, https://github.com/<org>/vernam-desktop.
> Algorithms: XOR one-time pad, Poly1305, ChaCha20-Poly1305, XChaCha20-Poly1305, HMAC-SHA256,
> HKDF-SHA256, SPAKE2 (RFC 9382), plus the Signal Protocol code inherited from Signal's clients.
> Contact: Andrew Schreiber, security@vernam.chat.

## 3. Signal relationship

### 3.1 What Signal has said

- Terms (https://signal.org/legal/, fetched): no mention of third-party clients. "You must not (or
  assist others to) access, use, modify, distribute, transfer, or exploit our Services in
  unauthorized manners"; "create accounts for our Services through unauthorized or automated
  means"; "You may not use our copyrights, trademarks, domains, logos, trade dress, patents"; the
  licence to use the Services is "limited, revocable".
- LibreSignal, 2016-05-05, Moxie Marlinspike: "I'm not OK with LibreSignal using our servers, and
  I'm not OK with LibreSignal using the name "Signal."" and "You're free to use our source code for
  whatever you would like under the terms of the license"; federation is "unlikely ... it makes
  changes really difficult"; "ask yourself why you feel entitled for us to run them for your
  product" (https://github.com/LibreSignal/LibreSignal/issues/37). LibreSignal stopped.
- Molly has used Signal's servers for years with no public objection found. Its LEGAL.md says it is
  "not affiliated with, endorsed by, or sponsored by" Signal (R05 §2). No official Signal statement
  on Molly was found (forum posts only; one says Molly is "tolerated rather than welcomed",
  https://lemmy.ndlug.org/post/9609 and similar, secondhand).
- TeleMessage, 2025: Signal said it "cannot guarantee the data protection and security features of
  unofficial versions of Signal" (R05 §2, heise).
- Molly went from 2026-07-31 to November without a release while upstream fixed a call-audio bug
  (https://alternativeto.net/news/2026/11/signal-fork-molly-goes-3-months-without-updates-leaving-users-exposed-to-vulnerabilities/).
  Signal does not need to object to a fork that falls behind; its own expiry does the work (3.2).

Store rules that turn Signal's tolerance into a store risk:
- Apple 5.2.2: "If your app uses ... a third-party service, ensure that you are specifically
  permitted to do so under the service's terms of use. Authorization must be provided upon request."
  Apple 5.2.1 and 4.1(c) bar another developer's name or brand in the app name or icon
  (https://developer.apple.com/app-store/review/guidelines/).
- Google Play Device and Network Abuse lists "Apps that access or use a service or API in a manner
  that violates its terms of service" (https://support.google.com/googleplay/android-developer/answer/9888379).

### 3.2 User agent: Signal's format with a Vernam suffix

**Recommendation: send `Signal-Android/<upstream version> Android/<sdk> Vernam/<vernam version>`,
and the same suffix on iOS (`Signal-iOS/<v> iOS/<os> Vernam/<v>`) and Desktop
(`Signal-Desktop/<v> <platform> <release> Vernam/<v>`).**

Evidence from Signal-Server source (signalapp/Signal-Server main, read 2026-12-09 through the
GitHub API):
- `UserAgentUtil`: `^Signal-(Android|Desktop|iOS)/([^ ]+)( (.+))?$`. Anything after the first
  space is kept as "additional specifiers", so a trailing `Vernam/0.1.0` still parses.
- `RemoteDeprecationFilter` blocks parsed clients below a minimum version or on a blocked list. An
  unparseable UA is not blocked ("if (userAgent == null) return false").
- `RemoteConfigsManager.getConfigForAccount` picks per-platform flags (`android.*`, `ios.*`,
  `desktop.*`) from the parsed platform. An unparseable UA gets none of them, so the client runs on
  defaults for every server-controlled feature. That is the breakage risk of a pure `Vernam/...` UA.
- The forks now send Signal's UA unchanged: Android `StandardUserAgentInterceptor`
  (`"Signal-Android/" + VERSION_NAME + " Android/" + SDK_INT`), iOS `HttpHeaders.swift`
  (`Signal-iOS/<version> iOS/<os>`), Desktop `getUserAgent.node.ts`. Molly does the same
  (`ApkInfo.signalCanonicalVersionName`).

Why: the prefix keeps remote config and version checks working; the suffix stops the client from
passing itself off as Signal's own build, which is the impersonation risk, and gives Signal a
precise switch if it wants one. That switch is a cost only if Signal wants us off; in that case
hiding would not be a defensible position anyway. The version in the UA must stay the upstream base
version, as the forks already do.

Operational fact for a small team: Signal-Android builds expire 90 days after the build
(`core/util/.../Util.java`, `BUILD_LIFESPAN = TimeUnit.DAYS.toMillis(90)`), and the server can
expire old versions too. Each fork must take an upstream release every 4 to 8 weeks.

Risk: the suffix might be parsed by some server path that does not expect it. I did not test it
against Signal's servers. Test it on the registration, message, attachment and remote-config paths
with a test number before release.

### 3.3 Ask Signal first: yes

The project will contact Signal before the first public binary.

## 4. Git history: rewrite once, before the first push

**Recommendation: yes, one rewrite of every Vernam repo, done once before anything is pushed.
Remove the `Claude-Session:` trailers, change the author and committer email to Andrew's GitHub
noreply address, and replace the home directory path with `~/` in core file contents. Keep the
`Co-Authored-By: Claude ...` trailers.**

Facts (counted 2026-12-09):

| Repo | Vernam commits | With a `Claude-Session:` line | Author/committer |
|---|---|---|---|
| vernam (core) | 147 | 147 | personal address, all |
| vernam-ios (since `8.39.1.2043`) | 72 | 72 | same |
| vernam-android-signal (since `v8.37.3`) | 12 at test time | all | same |
| vernam-desktop (since `v8.37.0`) | 36 | 36 | same |
| the site repository | 36 | 36 | same |

- No repo has a remote other than upstream (fetch). Nothing is on GitHub (true on 2026-12-09; published 2026-12-17). A rewrite now affects no
  outside clone; after the first push it would.
- Core history has home directory paths in two audit JSON files
  (`docs/audits/2026-12-07-fable-audit*.json`) in older revisions. `gitleaks` is installed;
  no private-key header was found in core history.
- The session links open only for Andrew's account; to others they are dead links that disclose
  session ids. The personal address would be public in every commit.
- Keep the `Co-Authored-By` trailers: AI-assisted authorship is a fact, and hiding it would be
  misleading to auditors. It matters for funding: NLnet says LLM-generated work is ineligible
  (R05 §5); that has to be handled openly, not by editing history.

Costs of the rewrite:
- Every Vernam commit id changes. Docs cite many ids (STATUS.md, VERNAM.md, the audits), and the
  Android fork pins core in `vernam/FFI_REV`, checked by `checkVernamNative`. `git filter-repo`
  updates abbreviated ids inside commit messages of the same repo; it does not update ids inside
  files or across repos. Fix: publish one map file per repo (`docs/history-map.tsv`, old → new, from
  `.git/filter-repo/commit-map`), and update `FFI_REV` in one forward commit. Old ids in old docs
  then resolve through the map.
- Every working checkout must move to the new history. Sessions share these checkouts, so all work
  in them must be committed and stopped during the swap.

Tested on an APFS copy of vernam-android-signal's `.git` (a throwaway copy, not the real
repo): both steps below finished in under a second, fetched no blobs, rewrote only the 12 Vernam
commits, and left `v8.37.3` and its upstream commits unchanged (the Signal author on the tag's
commit was untouched).

### Exact plan

0. Freeze: every session commits; nobody works in these five repos until step 6. Run
   `gitleaks detect --source <repo> --log-opts="--all"` on each repo and read the result.
1. Get the noreply address: GitHub → Settings → Emails shows `<id>+<login>@users.noreply.github.com`
   (or `gh api user --jq .id`). Turn on "Keep my email addresses private" and "Block command line
   pushes that expose my email".
2. Work on copies, never in place: `cp -c -R <checkout>/<repo> <publish-dir>/<repo>` (APFS clone, fast,
   keeps the partial-clone promisor config).
3. In each copy (`mailmap` and `paths.txt` live outside the repos):

   ```sh
   # mailmap: one line
   # Andrew Schreiber <ID+andrewschreiber@users.noreply.github.com> <personal address>
   # paths.txt (core only): one line
   # <home directory>/==>~/

   # Forks: rewrite only the Vernam range; upstream commits keep their ids.
   git filter-repo --force --refs vernam ^<base-tag> \
     --mailmap ../mailmap \
     --message-callback 'import re
   return re.sub(rb"\n?Claude-Session: https://claude\.ai/code/session_[A-Za-z0-9]+\n?", b"\n", message).rstrip(b"\n") + b"\n"'
   # base tags: vernam-ios 8.39.1.2043, vernam-android-signal v8.37.3, vernam-desktop v8.37.0
   # (re-check each with `git describe --tags --abbrev=0 $(git merge-base vernam upstream/main)` style
   # checks after any later upstream merge: everything reachable from vernam and not from the
   # newest merged upstream tag is ours)

   # Core and site: whole history.
   git filter-repo --force --mailmap ../mailmap --replace-text ../paths.txt \
     --message-callback '<same callback>'
   ```

   `--replace-text` on a fork range would need the blobs of the edited files; they are local for
   Vernam's own files, but it is not needed there (no home paths were found in fork messages; fork
   file contents were not scanned: run `git grep -n /Users/ $(git rev-list <base>..vernam)` first).
4. Verify each copy: `git log --format=%B | grep -c claude.ai/code/session` is 0;
   `git log --format='%ae %ce' <range> | sort -u` shows only the noreply address; the base tag id is
   unchanged; the build still passes. Save `.git/filter-repo/commit-map` as `docs/history-map.tsv`
   and commit it, plus the new `FFI_REV`, as one forward commit per repo.
5. Push (section 4.1).
6. Move the working checkouts: in each, `git fetch <publish copy> vernam` (or from GitHub), then
   reset `vernam`/`main` to it. This discards nothing only because step 0 froze all work.
7. Set the noreply email for future commits in each repo: `git config user.email <noreply>`.

### 4.1 Pushing partial clones to GitHub forks

- Make the GitHub repos **forks of upstream** for the three apps: `gh repo fork
  signalapp/Signal-Android --fork-name vernam-android --clone=false` (same for Signal-iOS,
  Signal-Desktop). Reasons: the fork network shows provenance (AGPL §5), and the push only has to
  send Vernam's own objects because GitHub already holds upstream history.
- A fork of a public repo is always public. Create the forks on launch day, not earlier.
- Before pushing, check that the fork has the base tag: `git ls-remote --tags <fork> <base-tag>`.
  If it is missing, git would try to send upstream history it does not have locally (`blob:none`)
  and would lazily fetch huge numbers of blobs from upstream. Push the tag first or fetch it into
  the fork via the GitHub UI's "Sync fork".
- Push only the Vernam branch: `git push <fork> vernam:vernam`, then make `vernam` the default
  branch (`gh repo edit <fork> --default-branch vernam`). Do not push upstream's branches.
- vernam-ios's `upstream` remote has a real push URL (`https://github.com/signalapp/Signal-iOS.git`),
  and so does vernam-desktop's; vernam-android-signal uses `no_push`. Set the same guard on both
  (`git remote set-url --push upstream no_push`). Not changed in this task.
- Core and site are ordinary new repos (`gh repo create --private`, then public at launch); they
  are full clones and push normally.

Risk: medium during the swap (concurrent sessions), low afterwards. Not rewriting is also a valid
choice: then the only exposure is the personal address and dead links. The cost of a rewrite only grows
after the first push, so decide now.

Andrew must: approve the rewrite, set the GitHub email settings, and freeze the repos for the swap.

## 5. Android minSdk 27

**Recommendation: keep 27.**

- Upstream Signal-Android is still at 23: `minSdk = "23"` in `gradle/libs.versions.toml` at
  `v8.37.3` and at upstream main `a9e65a59fb` (2026-12-03). Molly is at 27.
- Usage: API 27+ is 99.0% of Android devices, API 23+ is 99.7% (apilevels.com, Statcounter
  October 2026 data, updated 2026-11-03, https://apilevels.com/). Dropping 6.0-7.1 loses about
  0.7%.
- The native library is built for API 27, and the Vernam code assumes it (VERNAM.md D4). Phones
  that old rarely expose Camera2 RAW, which pad making needs.
- Google's developer verification applies to Android 8 (API 26) and higher
  (https://developer.android.com/developer-verification/guides/faq.md.txt), so every supported
  device is covered by it (section 8).

Risk: very low. One line in `gradle/libs.versions.toml` differs from upstream; it rarely conflicts.

## 6. The Molly fork (the earlier Molly-based fork, not published)

**Recommendation: freeze it now (no new features, no new core pins). Archive it after the Signal
fork passes O1 (the UnifiedPush + MollySocket port, which copies code from it) and O2 (a device run
that exchanges pad messages with iOS). Archive means: tag `molly-final`, write a line in its README
that points to vernam-android-signal, keep it local, and do not publish it.**

Why: Andrew moved the Android base to upstream Signal on 2026-12-09. Two Android apps double the
upstream-merge load under a 90-day build expiry. Molly's own 2026 gap (section 3.1) shows the cost
of an extra layer between us and Signal's fixes. But the Molly fork is the only Android build that
has run the full pad flow, and O1 ports its push code, so it is the reference until those pass.

Risk: low. Publishing it would confuse users about which app is Vernam.

## 7. Signal's free remote-backup tier

**Recommendation: turn it off in v0 builds (hide the entry points and refuse the backup jobs), and
keep on-device transfer and local backups with the existing pad exclusions.**

- Signal's free tier stores all text plus 45 days of media, end-to-end encrypted, on Signal's
  servers; the paid tier is US$1.99/month (https://signal.org/blog/introducing-secure-backups/,
  via search summary). The Android fork cannot sell the paid tier: upstream enables Play billing
  only for `org.thoughtcrime.securesms` (VERNAM.md §3).
- Pad text and pad files are excluded from remote archives (android `1c88c3d0c1`, `63a3e71d22`,
  `01b63e04d7`; ios `67f49b84789`), but none of this ran on a device, and attachments archived
  before the fixes stay (STATUS P1).

Why off:
- It uses storage that Signal pays for, by users who can never pay for it. That is the clearest
  "harm to Signal" a fork can cause, and it is the kind of thing that turns tolerance into a "no".
- A restored backup holds only stubs for pad messages, which users will read as data loss.
- It removes an untested path where a pad file could leave the device.
- It can come back in a later version if Signal says yes (question in the section 3 email).

Risk: users who lose a phone lose their history. Say so in the app and on the site.

Andrew must: confirm. Agent: implement as a Vernam feature flag next to donations and payments
(`chat.vernam.VernamFeatures`; changed 2026-12-10: prefix im.vernam -> chat.vernam), on Android and iOS. Not done in this task.

## 8. Android release key

**Recommendation: generate one app signing key yourself (RSA 4096, PKCS12, validity 30+ years) and
use it for every channel: GitHub Releases, our own F-Droid repo, and Play if Play ever happens
(upload it to Play App Signing rather than letting Google make one). Keep two offline encrypted
copies in different places. Register the package name and the key fingerprint with Google's
developer verification before the first public APK.**

Facts:
- "If you want to use the same signing key across multiple stores, make sure to provide your own
  signing key when you configure Play App Signing"; once uploaded, "you cannot retrieve a copy";
  Play App Signing is required for new Play apps; without it, "if you lose your app's signing key,
  you lose the ability to update your app"; validity of "25 years or more", and Play needs validity
  past 2033-10-22 (https://developer.android.com/studio/publish/app-signing).
- Google developer verification: from 2026-09-30, apps from "participating stores" in Brazil,
  Indonesia, Singapore and Thailand need a verified developer on certified devices running Android 8+;
  global expansion "in 2027" (https://developer.android.com/developer-verification). For apps
  outside Play, the Android Developer Console full account costs US$25 and needs ID; a limited
  account (no ID, no fee) reaches only 50 devices. Package names are claimed with the key's SHA-256
  fingerprint; "If you lose your signing key you won't be able to register your packages"; a package
  can carry several keys; F-Droid-re-signed builds need F-Droid's fingerprint added too; unregistered
  apps install only after a one-time "advanced flow" with a 24-hour wait, or by ADB
  (https://developer.android.com/developer-verification/guides/faq.md.txt,
  https://developer.android.com/developer-verification/guides/open-source-app-registration.md.txt).
- The fork already reads signing from a properties file outside the repo (`VERNAM_ANDROID_SIGNING`)
  and refuses keystores in git (VERNAM.md §5). The keygen script is open item O6.

Why self-managed: Molly's model (GitHub, own F-Droid repo, reproducible builds) needs our key.
Users who install from GitHub must get updates from the same key forever; Play App Signing with a
Google-made key would split the user base by channel. Reproducible builds then let anyone check
that our APK matches the source, and let F-Droid ship our signed APK instead of re-signing.

Backup: two offline encrypted copies in separate places, and a test restore before the first release. Custody details are kept outside this repository.
- Optional later: a second upload key for Play, so a lost upload key is recoverable there.

Risk: losing the key ends updates for every installed copy and blocks package registration. A
leaked key lets someone ship malware as Vernam. Both are permanent.

Andrew must: generate or approve the key (O6 script), store the two copies, create the Android
Developer Console account (US$25, ID) or use a Play Console account, and register `chat.vernam.android`
with the fingerprint (changed 2026-12-10: prefix im.vernam -> chat.vernam). Push dependency: none.

## 9. Trademark: "Vernam"

**Recommendation: launch under the name; do not file now. Before spending on a filing, get a
counsel clearance opinion. If a filing is wanted later, file "VERNAM" with the logo in class 9
(and 38), and expect a descriptiveness objection.**

Searches run:
- USPTO (the backend that tmsearch.uspto.gov's page calls, queried 2026-12-09; not an official API):
  no mark "VERNAM" in any class, live or dead. Nearest live marks: VERNAMIC (serial 99127830,
  classes 18 and 21, UK company), VERNAME (98726023, class 16), QIVERNAMY (98501915, class 5),
  EVERNAME (99472060, class 14). None covers software or telecom. A dead "ONE TIME PAD" mark existed
  in class 9 (75491211, filed 1998). Control queries (SIGNAL, MOLLY) returned many hits, so the
  query worked.
- EUIPO / TMview: not reachable from here (the TMview API rejected the request). Method: search
  "VERNAM" and phonetic variants (VERNUM, WERNAM, VERNAMM) in TMview (https://www.tmdn.org/tmview/),
  EUIPO eSearch, and WIPO's Global Brand Database, in classes 9, 38 and 42; then the App Store,
  Google Play, F-Droid, GitHub and company registers. R05 §2 lists existing OTP projects and apps
  that use the name.
- Domains: vernam.com, .org, .app are held by others (section 1).

Reasoning: the name is the name of the cipher (Gilbert Vernam, 1919 patent), so for encryption
software it is likely "merely descriptive" (US Lanham Act §2(e)(1); UNVERIFIED how an examiner
would rule). That makes it weak to register but also hard for anyone else to monopolise. The
practical risks are a conflict with an existing user of the name in the OTP niche, and a store
dispute; neither showed up in the searches. A free OSS project gains little from a registration
now; common-law use starts at launch.

Risk: low to medium. A later dispute could force a rename, which is costly after store ids exist.

Andrew must: decide if a counsel clearance (EU and US) is worth paying for before the App Store
launch. A filing needs the owner entity decided first (individual or a future legal entity), because the
same entity should hold the mark, the domain and the developer accounts.

## 10. Site caveats

**Recommendation: keep the three M40 statements on /security, worded as facts with no "yet":
Vernam gives ε-secrecy, not perfect secrecy; no cryptographer has reviewed the design or the code;
nothing is claimed if the camera or its firmware is compromised. Remove the old "yet" versions that
remain in `variants/a`, `b` and `c` if those pages are ever served.**

Why:
- Andrew's 2026-12-07 rule bans "not yet" copy because it reads as pessimistic and indexes badly
  (the site repository's `docs/claims.md`). The M40 text in `public/security.html` already avoids "yet":
  it states a present fact. It obeys the rule's purpose.
- The site already must not claim review (claims N4). Silence about review, next to Shannon's
  perfect-secrecy claim (M36), leads readers to assume what N4 forbids saying. One plain sentence
  prevents that.
- Apple 2.3: metadata must "accurately reflect the app's core experience", and misleading marketing
  "within or outside of the App Store" is "grounds for removal ... and termination of your
  developer account" (https://developer.apple.com/app-store/review/guidelines/). The site is
  "outside the App Store" marketing.
- Credibility with the audience that matters first (security people, F-Droid users, grant
  reviewers) depends on stating limits. An overclaim found by a cryptographer costs more than the
  sentence.

Risk of keeping: slightly weaker marketing copy. Risk of removing: a credibility hit and an App
Store argument. Change the review sentence the day a review happens.

Andrew must: confirm M40, then the agent marks it settled in `docs/claims.md`.

## 11. Distribution channels and order

**Recommendation, in order:**

1. **Source on GitHub** (core, three app forks, site), with LEGAL.md, SECURITY.md and the not-
   affiliated notice. Send the BIS/NSA email (section 2). No Signal permission needed for this.
2. **Android APK on GitHub Releases**, signed with the section 8 key, with the SHA-256 published on
   the site and in the release notes. Usable with Obtainium. Only after Signal's answer or a decision
   to ship on tolerance (section 3).
3. **Our own F-Droid repository** (fdroidserver, a static repo on vernam.chat or GitHub Pages),
   as Molly does: "GitHub Releases, the Molly F-Droid repo, and Accrescent"
   (https://github.com/mollyim/mollyim-android). The main f-droid.org repository is not a fit yet:
   it requires free software only and bans "Google Play Services and Firebase" unless a flavour
   without them exists (https://f-droid.org/en/docs/Inclusion_Policy/), and the Signal fork still
   links `firebase-messaging`, `play-services-maps`, `play-services-auth` and `lib:billing`
   (`app/build.gradle.kts`), even though FCM is never initialised. A FOSS flavour without them is
   the prerequisite; push design decides how hard that is.
4. **TestFlight** (internal testers, then external after Beta App Review), with export compliance
   answered (section 2). Needs the Apple Developer Program account (US$99/year, UNVERIFIED this
   session) and the APNs path (push research).
5. **App Store**, France excluded, after Signal's answer. Residual risks: 5.2.2 (authorization on
   request), and the AGPL/App Store conflict, where Signal Messenger LLC, as a copyright holder of
   most of the code, could complain (R05 §1.2, the VLC precedent).
6. **Desktop**, after the phones: GitHub Releases with a notarized macOS DMG (Developer ID, same
   Apple account) and Linux AppImage/deb first; Windows later, because unsigned installers trigger
   SmartScreen and code signing costs money (prices UNVERIFIED). Desktop is a linked device and
   needs a phone first.
7. **Google Play: last, or never.** It adds the most risk for the least gain: the Device and
   Network Abuse clause (section 3.1), impersonation review of a Signal-derived app, an AAB build
   track, and for a personal account created after 2023-11-13 a closed test with "a minimum of 12
   testers who have been opted in continuously for at least 14 days"
   (https://support.google.com/googleplay/android-developer/answer/14151465). Google's developer
   verification (section 8) gives non-Play installs a normal install experience without Play.

Scope for v0: Android and iOS only, English UI, two-party pads, no remote backups (section 7),
desktop announced as later. Every extra channel adds an upstream merge and a release task inside
the 90-day expiry window.

Andrew must: create the GitHub organisation or decide on the personal account, the Apple Developer
account (decide individual vs a legal entity: the developer name shows on the store), the Android Developer
Console account, and the F-Droid repo signing key (a separate key, backed up like section 8).

## 12. Support and security mailboxes

**Recommendation: finish the Fastmail setup that the DNS already points to; do not switch to
Cloudflare Email Routing.**

- The site repository's `docs/launch.md`: the zone already has Fastmail MX (`us1`/`us2-smtp.messagingengine.com`),
  SPF, DKIM CNAMEs (`fm1`-`fm3._domainkey`), DMARC `p=none` with `rua` to `dmarc@`, and CAA `iodef`
  to `security@`. The open step is "add vernam.chat to Fastmail, with aliases security@,
  privacy@ and dmarc@ ... Until then mail to the domain bounces, including the security.txt
  contact". SECURITY.md and `security.txt` already publish `security@vernam.chat`.
- Cloudflare Email Routing is free on all plans
  (https://developers.cloudflare.com/email-routing/), but it routes inbound mail only: replying
  "as" security@ needs a separate sending service. It also needs Cloudflare's own MX records in
  place of Fastmail's (general knowledge, UNVERIFIED this session). A disclosure mailbox must be
  able to reply from the same address, so Fastmail is simpler and is already half done. Cost: a
  mail provider plan that allows custom domains; whether the current plan includes it is
  UNVERIFIED.

Setup (Andrew, about 10 minutes):
1. Fastmail → Settings → Domains → add `vernam.chat`; press "Check now" for DKIM.
2. Aliases: `security@`, `support@`, `privacy@`, `dmarc@` (a catch-all is not needed). Optional:
   a filter that labels security@ mail and sends a push notification.
3. Send a test from an outside account to each alias, and reply from security@ once to confirm
   SPF/DKIM/DMARC pass.
4. Later: an OpenPGP key for security@ in `security.txt` (`Encryption:`), and DMARC to
   `p=quarantine` after two clean weeks of reports.
5. Replace the `usevernam.invalid` placeholders in the forks (VERNAM.md O4, D5) with these
   addresses. Agent task.

Risk: low. Until step 1, every published security contact bounces; fix it before the source goes
public.

## Not verified

- The Apple bundle-id permanence rule (not in the two help pages fetched).
- ANSSI's page body (it did not load); whether a free download from abroad needs a declaration.
- The 86 FR 16482 rule text (law-firm summaries only); Signal-iOS's basis for `NO`.
- That a `... Vernam/<v>` suffix is accepted by every Signal server path (not tested).
- That support@signal.org reaches a decision-maker.
- EUIPO/TMview/WIPO results for "Vernam"; the USPTO query used an unofficial backend endpoint.
- `.im` registration price; Apple Developer Program and Windows code-signing prices; whether
  the mail provider plan includes custom domains; that Cloudflare Email Routing replaces MX records.
- Signal's backup-tier details came from a search summary of Signal's blog, not a fetched page.
