# MEDIA PIPELINE — MSE, the attachment handshake, and the decode registry

> The watch-the-web track (M1…M7). This file records the mechanisms that are easy to get subtly
> wrong and expensive to rediscover. M1 (the MSE byte pipe) is landed; M3–M5 (demux/decode) are not.

## Adaptive streaming never touches `<video src="file.mp4">`

Every site that matters for watching — YouTube, Netflix, Twitch, Vimeo — and every player library
(hls.js, dash.js, shaka, video.js) does the same thing instead: construct a `MediaSource`, hand the
element a `blob:` URL for it, wait for `sourceopen`, `addSourceBuffer(mime)`, then `appendBuffer()`
media segments fetched over XHR in a loop clocked by `updateend`.

The consequence for an engine that lacks MSE is worse than "video does not play". Those players run
`new MediaSource()` inside a capability probe at **module-evaluation** time, so a missing name is a
`ReferenceError` that kills the player script before it renders a single control — and takes the
surrounding bundle's evaluation with it. A player that cannot construct its source object cannot
fall back to progressive download either. It just stops.

## The attachment handshake is the ONLY channel from element to MediaSource

`video.src = URL.createObjectURL(mediaSource)` is the single moment the element learns which
`MediaSource` it is playing. There is nothing else — no attribute, no registry lookup by name.

That makes `URL.createObjectURL` load-bearing rather than a convenience: it registers the object
against the returned `blob:` id, and the `src` **setter** must intercept the assignment, resolve the
id back to the object, and flip the source `closed` → `open`. Miss the interception and the object
URL is stored as an ordinary attribute string, the source stays `closed`, `sourceopen` never fires,
and the player waits on that event **forever** — a hang with nothing wrong in the DOM to see. That
is exactly the failure `g_mse`'s `syncopen:` claim is positioned to catch.

Two details that bite:

- **Revocation must not detach.** Players call `URL.revokeObjectURL(url)` immediately after
  assigning `src`. Once attached, the element holds the reference; revoking only removes the id from
  the registry. Tearing the stream down there kills it at the instant it starts.
- **Look the reflected `src` accessor up lazily, on the prototype chain, at call time.** Reflection
  installs `src` on the prototype and the interception is installed per element; resolving it
  eagerly bakes in an install-order assumption that is not ours to rely on.

`srcObject = mediaSource` is the newer form of the same handshake with no object URL in between, and
needs its own interception.

## The decode registry: a `false` is worth more than an unbacked `true`

`MediaSource.isTypeSupported()` answers from `__mseCodecs`, the registry of what something
downstream can **genuinely** decode. It is empty until a real decoder lands, so every answer is
`false` and every player takes its documented fallback path.

This is the opposite of the instinct to stub `true`. A `true` that is not backed by a decoder steers
the player onto the adaptive path, where it appends segments and then polls `buffered` for a range
that can never grow — hanging forever, with the failure surfacing far from its cause. The honest
`false` fails immediately, legibly, and in a branch the player already handles.

The registry is the hand-off seam for the rest of the track: M3 (demux) and M4/M5 (AAC / VP9 decode)
push the types they land, and `isTypeSupported` starts saying yes for exactly what can be played,
with no change to any of the surrounding machinery. `g_mse` asserts the `false` **first** and then
registers a codec and asserts the answer flips — which is what proves the honesty is a seam and not
a hardcoded constant.

## `buffered` is a media timeline, not a byte count

Bytes appended are held in order (that queue is what a demuxer will read), but nothing is demuxed,
so no media timeline exists and `buffered` is honestly empty. Reporting a fabricated range from
byte counts would be the same unbacked-`true` mistake in a different place.

## The append sequence is a task sequence, and that is load-bearing

`updatestart` fires synchronously inside `appendBuffer`; `update` and `updateend` fire on a **later
task** (`setTimeout`, not a microtask). A player that re-enters `appendBuffer` from its own
`updateend` must find `updating` already `false` and the previous task fully unwound — a microtask
would not guarantee that. Getting this wrong makes the steady-state fill loop throw on its second
segment.

The spec's `InvalidStateError` on a re-entrant `appendBuffer` (and on `endOfStream()` while a buffer
is updating) exists so the player can queue instead of corrupting the stream; players branch on that
exact error name.

## An `updateend` handler that appends is re-entered by its own append

Worth stating separately, because it cost a tick. A listener that appends a segment is re-invoked by
the very append it just made — an unbounded append/timer chain that never lets the event loop drain.
The page does not fail; it **hangs**, at full CPU, indistinguishable from a slow build. `g_mse`
therefore drives its sequence from one listener dispatching on a step counter, never from a listener
that registers another listener.

This is a real player's fill-loop shape, so the same hazard exists in page content. Note the engine
consequence: a runaway timer chain in page script currently spins `Page::load` without a bound.

## Gates: flush the record on every push, not at the end

`g_mse` writes its result to the DOM on **every** push. The sequence is asynchronous and only
completes on `sourceended`, so a single end-of-run write means any earlier break — source never
opened, append threw, listener never fired — reports the identical empty `-`, naming no claim and
pointing at no mechanism. Per-push flushing makes the last recorded claim the failure's location.
This was not hypothetical: the first RED probe reported `got: -` and proved nothing until fixed.

## M2: the segment corruption at the fetch boundary (found t227, FIXED t228)

Tick 223 built the pipe a player appends into. What it appends comes from an `XHR`/`fetch` with
`responseType = 'arraybuffer'`, usually over a byte `Range`. That path was measured with a 260-byte
probe segment — a real EBML magic followed by all 256 byte values — and it was **broken**:

```
sent 260 bytes  →  received 407.   magic:false   allbytes:differs@0=194
```

**It is not truncation, and it is not U+FFFD replacement** (which is what the probe was originally
written to catch, and what the codebase's earlier lossy-storage bugs looked like). It is UTF-8
**inflation**. The response body crosses the boundary as a Rust `&str`
(`Page::resolve_fetch(id, status, body: &str, …)`), so every byte above `0x7F` is carried as a
codepoint and re-encoded as two bytes on the way back out: `0xDF` → `0xC3 0x9F`, and the `194` in
`differs@0` is `0xC2`, that lead byte.

**Why it hid.** Every byte below `0x80` survives perfectly. JSON, HTML, SSE, form bodies — everything
the fetch path has been used for so far — round-trips exactly. Only binary is destroyed, and the
first binary consumer is the media track.

**Why it was a hard blocker for M3.** `appendBuffer` accepts the segment (it accepts any bytes), and
the demuxer then rejects a stream that was valid when it left the server. The symptom appears in the
demuxer, so it reads as a codec bug — but no amount of work on symphonia fixes a corrupted input.
Demux could not be started until it was fixed.

**The fix was a transport representation, not a parser.** Carry the body as a **binary string** — one
code unit per byte, `charCode & 0xFF` — which is the convention this codebase already uses on the
WebSocket path, and move the UTF-8 decode into `.text()`/`.json()`, where it belongs. That is
correct rather than merely expedient: a `Response` has one body, and *the page* decides whether it is
text or bytes; deciding for it at the boundary is what caused this. It touches `Page::resolve_fetch`,
the shell's `pump_fetches` and the prelude's body accessors together, which is why it is its own
tick.

**What landed (t228).** The body now crosses on **two channels**: the host's charset-decoded text
for `.text()`/`.json()`, and the raw bytes as a one-code-unit-per-byte binary string for
`.arrayBuffer()`/`.bytes()`/`.body` and an `arraybuffer` XHR. Neither derives from the other without
loss — re-encoding the text inflates, and decoding the bytes as UTF-8 in JS would throw away the
charset sniffing that makes a legacy-encoded page readable. `Page::resolve_fetch_bytes` is the entry
point a host with real wire bytes should use; the old `resolve_fetch(&str)` still means "this body IS
text" and remains exactly correct for that.

**The streaming path was never affected**, and that is the tell: `deliver_chunk` already used
`js_bytes_literal`, the one-char-per-byte convention. The buffered path being the odd one out is
precisely how this survived — the fix reuses that same helper rather than inventing a second
encoding.

### What DOES work, and is now pinned

Byte-range requests are real: the page's `Range: bytes=4-11` reaches the wire, the server's `206`
surfaces instead of being flattened to `200`, and the requested bytes come back. Segmented delivery —
the other half of adaptive streaming — is not the problem.

---

## M3 — container demux (tick 234): the engine can open a media file

`engine/media` (`manuk-media`) is the demuxer. It is the first step of the media chain that reads
the bytes rather than moving them.

**Why it is demux and not decode.** The MSE pipe was complete and inert: a page could construct a
`MediaSource`, attach it, fetch a segment byte-exactly (t227/t228) and `appendBuffer` it, and
`sb.buffered.length` was `0` because nothing had ever looked at the bytes. That zero is not
cosmetic — **`buffered` is the variable an adaptive player's fetch loop steers by.** It appends,
reads how far the buffer now reaches, and decides what to request next. A `buffered` that never
advances is a loop that never advances, so a perfect byte pipe still gets no site past its first
segment. Demux is what turns the pipe into a loop, and it needs no codec.

**The borrow.** `re_mp4` (Rerun's fork of `mp4`), per the MEDIA.md trap-list: `symphonia` leaves its
ISO-MP4 video `SampleEntry` commented out (audio only), `mp4parse` is a box parser with no sample
reader, and `re_video` shells out to an ffmpeg *binary*. `re_mp4` walks `moof`/`traf`/`trun`, which
is the fragmented form MSE actually streams.

**What the crate produces:** tracks (kind, RFC 6381 `codecs=` string, dimensions, channels/sample
rate, and the `avcC`/`av1C`/`vpcC`/AAC decoder-configuration record extracted for M4/M5), a sample
table (byte range, decode + presentation timestamps, duration, sync flag), and contiguous
presentation-time ranges. `SourceBuffer.__demux` calls it through `__mseDemux`, a global native that
takes the accumulated stream as a one-char-per-byte string and answers in JSON.

### Three things this cost, each worth keeping

**1. A borrowed parser inverted every fragmented sync flag.** `re_mp4`'s `reader.rs:443` computes
`is_sync: (sample_flags >> 16) & 0x1 != 0`, but bit 16 of a `trun` sample-flags word is
`sample_is_NON_sync_sample` — the negation, and the negation was missing. The progressive path is
fine; it reads the `stss` table, which is a positive list.

It was found by **differential test, not by reading the source** — the source looks right until you
check which flag bit 16 is. Chromium ships three fixtures differing only in their sync flags, and
`re_mp4` returned the exact complement for all three. A seek must land on a sync sample, so inverted,
every seek into a fragmented stream lands on a frame that cannot decode standalone: a garbage frame
or a silent stall, nothing thrown. It would have surfaced much later as "our H.264 decoder is
broken", one layer below where the bug is. Corrected per sample by origin (`stbl` count vs `trun`),
not per file, so a file with both is handled rather than assumed away.

**2. `buffered` does not start at zero, and normalising it would be a bug.** The fixture carries a
two-frame composition offset: its samples decode at 0/1001 and present at 2002/4004. That is
ordinary B-frame reorder delay, and `buffered` is a *presentation* timeline. The gate asserted
`start == 0` first, from assumption rather than measurement, and "fixing" it would have meant
discarding a real timestamp — in MSE that offset is how a segment appended at minute three reports
minute three.

**3. The gap tolerance is not a fudge, it is the difference between a loop and a stall.** Those two
frames present one frame apart, leaving a genuine 33ms interior hole. Reported literally that is two
ranges, and a player reading `buffered.length === 2` across 33ms concludes its download failed and
re-fetches what it already has. Merging under a 100ms tolerance is what every shipping
implementation does, for exactly this reason.

### What is deliberately still missing

- **No decoder. No frame is produced.** `isTypeSupported` still answers from the empty `__mseCodecs`
  registry and still says **no**. Knowing where the H.264 is and being able to decode it are
  different claims, and `g_media_buffered` asserts the honest `false` so this landing cannot start
  over-promising. Advertising MSE we cannot honour turns a working YouTube into a black rectangle.
- ~~**WebM/Matroska is not demuxed.**~~ **Closed at tick 633 — see M3b below.**
- **The demuxer re-parses the accumulated buffer per append**, rather than being incremental. The
  `SourceBuffer` retains every chunk anyway (eviction is its own spec'd algorithm), and an
  incremental parser buys latency there is no decoder downstream to spend yet.

**Gates:** `engine/media/tests/demux.rs` (real fixtures, both container forms, the differential
sync-flag test) and `engine/page/tests/g_media_buffered.rs` (the JS-observable surface: a real fMP4
over a real socket, appended, read back through `sb.buffered` / `sb.videoTracks`).

**Next:** M4 — AAC decode via `symphonia` (audio only, per the trap-list) plus `cpal` for output,
and M5 video decode. Both consume the decoder-configuration record this step already extracts.

## M3b — WebM/Matroska demux (tick 633): the second ladder's missing rung 1

`engine/media/src/webm.rs`. The MP4 ladder went demux → AAC → H.264 → playback, one rung per tick,
and each decoder step could *be* a decoder step because a container step had already produced a
sample table. **WebM had no rung 1 at all**, so a VP9 or Opus decoder would have had nothing to
feed: no tracks, no timestamps, no byte ranges. Everything a page could observe about a WebM —
duration, dimensions, `buffered` — was structurally unavailable however good a decoder turned out
to be. WebM is what YouTube ships and what most non-MP4 `<video>` on the open web is.

**Borrow, do not build.** `matroska-demuxer` 0.8 is the EBML reader the way `re_mp4` is the box
reader, and it is the one dependency here that is **not** feature-gated. That is a cost decision,
not an oversight: `manuk-js → manuk-media` drags this crate's tree into ~25 gate binaries, which is
why symphonia and openh264 are opt-in — and `matroska-demuxer` has **zero transitive dependencies**
(`cargo add` locks exactly one package), so it costs the wall nothing. It was chosen over
symphonia's `mkv` reader (audio-only, and behind the feature that must stay out of that link) and
over `matroska`/`webm-iterable` (metadata/element readers with no frame pass).

### The two places it does real work rather than forwarding

**1. Byte offsets are recovered and VERIFIED — and the obvious check does not see the bug.**
`Sample` carries an offset into the parsed buffer because that is the coordinate space a decoder
reads from; `matroska-demuxer` returns a frame's *copied bytes* and no offset. The natural recovery
is "the reader's position minus the frame length", which is right for a plain `SimpleBlock` and
wrong for **lacing** (several frames read in one pass) and for **`BlockGroup`** (a `BlockDuration`
element read after the data). Measured on `bear-vp9-opus.webm`: 217 of 218 frames land on the fast
path and one does not. So the fast path is a *hint*, every offset is confirmed by comparing
`bytes[offset..offset+size]` against the frame the demuxer returned, and a mismatch triggers a
forward scan bounded by the previous frame's end. **A frame that cannot be located is a hard
`Invalid`**, never a plausible offset — a wrong offset decodes into a green frame, one layer below
where anyone looks.

> **The generalisable finding, and it cost a gate rewrite.** The wrong answer here is not
> out-of-range and it is not overlapping — the bad frame comes out **shifted by six bytes**, inside
> the buffer and disjoint from its neighbours. `byte_range().end <= bytes.len()` passes on it; so
> does a pairwise non-overlap check across the whole file. **Containment and disjointness are
> properties of the sample TABLE, not of the BYTES.** Only a check against the codec's own framing
> sees it — a VP9 frame marker (`10`, a spec constant) and an Opus TOC byte (constant across one
> file because one file has one encoder configuration). The first draft of the gate had only the two
> checks that pass, and **the RED probe is what said so, not review**: a gate written to catch a bug
> can be structurally incapable of catching it while its doc claims otherwise.

**2. Frame durations, which Matroska mostly does not store.** MP4's `stts` gives every sample a
duration; a WebM `SimpleBlock` gives a timestamp and nothing else. Without durations every sample's
presentation span is empty, `Track::buffered` filters them all out, and `buffered.length` is 0 — the
"append loop cannot advance" failure `buffered` exists to prevent. Three sources in order of
authority: the block's own duration, the track's `DefaultDuration`, then the **delta to the next
frame on the same track** (last frame reuses the previous delta). `bear-vp9-opus.webm` needs two of
the three: its video track has a `DefaultDuration` and its Opus track has none, so the audio
timeline exists *only* because of the delta arm.

**Nanosecond timescale, on purpose.** The bear fixtures' `DefaultDuration` is `33_366_666` ns — not
an integer number of milliseconds — so expressing samples in the file's own 1 ms `TimecodeScale`
tick would round every frame and drift ~30 ms over 82 frames. `Track::timescale` is 1,000,000,000
and timestamps are nanoseconds, exact for both quantities and for any `TimecodeScale` a file can
declare. The honest limit that remains: a track with no `DefaultDuration` is timed by the
container's own block timestamps, so an Opus packet comes out 20 **or 21** ms and never finer.

### The line: a container claim is not a decode claim

`isTypeSupported` now answers **true** to the *bare* `video/webm` / `audio/webm` form — which means
for WebM what it has always meant for `video/mp4`: we can open this container. Every `codecs=` form
stays **false**, because there is no VP9 decoder and no Opus decoder in the tree. Two things
deliberately did not move with it:

- **`HTMLMediaElement.canPlayType` still answers `''` for webm.** If it moved, a `<video>` listing a
  `.webm` `<source>` before its `.mp4` one would select the WebM we cannot decode over the MP4 we
  can — a regression traded for a capability, which the ratchet refuses.
- Every real adaptive player (hls.js, dash.js, shaka) probes **with** codecs, so none is steered by
  the bare form. It is feature-detection code that reads it.

Widening the bare form is not cosmetic: `addSourceBuffer` is the **only** door into `__demux`, so
without it the demuxer would be machinery no page could call.

**Codec strings are the container's, not a guess.** `V_VP9` → `vp9`, not `vp09.00.10.08`: the RFC
6381 long form encodes profile/level/depth that a WebM track carries only in a `CodecPrivate`
neither bear fixture has, and a fabricated string is one a player string-compares and branches on.
`V_AV1` is the exception *because* its `CodecPrivate` **is** an `av1C` record — `av01.0.01M.08` comes
out of the bytes.

**Gates:** `engine/media/tests/webm_demux.rs` (the demuxer against two real Chromium fixtures; three
RED mutations run and recorded in its header) and `engine/page/tests/g_media_webm.rs` (the
JS-observable surface: a real VP9/Opus WebM over a real socket, appended, read back through
`sb.buffered` / `sb.videoTracks` / `ms.duration` — and asserting `canPlayType` and the `codecs=`
answers have **not** moved). Note it needs no `__mseCodecs.push` escape hatch, unlike
`g_media_buffered`; that is the difference between a reachable capability and machinery no page can
call.

**Next on this ladder:** a VP9 decoder (libvpx bindings — the same "a working pipeline with zero
system dependencies" trade openh264 already represents) and an Opus decoder, at which point the
`codecs=` answers may move and not before. ⚠ **This paragraph was wrong within one tick — see M3c.**

## M3c — AV1-in-WebM (tick 634): the join was already complete, and both answers said no

M3b's closing sentence above said the `codecs=` answers could not move until a VP9 or Opus decoder
existed. The premise was that WebM means VP9+Opus. **It does not: AV1 is the other codec WebM
carries, `re_rav1d` has decoded AV1 here since t354, and the container was never part of the decode
question.** A probe — not a plan — settled it: demux `bear-av1-480x360.webm` with t633's EBML
reader, feed the samples straight to the existing `Av1Decoder`, and **82 frames come out at
480×360, non-uniform, correctly timestamped.** No new decode code was written in t634. The
capability existed, was reachable, and reported absent.

**The shape of the finding is the reusable part.** t633 wrote an honest negative
(`[[honest-answer-is-not-a-fixed-answer]]`), and it was honest — but it was stated as a property of
*the container* when the true constraint was a property of *the codec set*. A negative scoped one
level too wide reads as settled and rots invisibly, because the sentence stays literally defensible
("no VP9 decoder exists") while the conclusion it supports ("so no `codecs=` answer can move")
quietly stops following.

**What moved, and what deliberately did not:**

| answer | before | after | why |
|---|---|---|---|
| `isTypeSupported('video/webm')` | true | true | bare container — unchanged, t633's contract |
| `isTypeSupported('video/webm; codecs="av01.0.01M.08"')` | false | **true** | decodes end-to-end; the false absence |
| `isTypeSupported('video/webm; codecs="av01.…,opus"')` | false | false | mixed list: we would render video and silently drop audio |
| `isTypeSupported('video/webm; codecs="av01"')` | false | false | matches `av1::can_decode`, which refuses the dotless form |
| `isTypeSupported('video/webm; codecs="vp9"')` | false | false | no VP9 decoder, deliberately (board t235) |
| `canPlayType('video/webm')` | `''` | `''` | bare webm on the open web is overwhelmingly VP9+Opus |
| `canPlayType('video/webm; codecs="av01.0.01M.08"')` | `''` | **`'probably'`** | canPlayType is what picks a `<source>` |

**One rule, one implementation — made falsifiable.** `isTypeSupported` and `canPlayType` live in
different files (`mse_js.rs`, `event_loop.rs`) and both must answer "does this WebM's codec list
name something we decode". Two regexes would drift the first time either was edited — the
one-rule-N-implementations defect this loop caught in eight consecutive ticks. So
`__manukWebmCodecsDecodable` is defined once in `mse.js` and read by both, and the RED probe proves
it: mutating that single function moves **both** `av1:true` and `cpav1:[probably]` red together. A
shared helper that only one caller actually reaches would have shown one red, not two.

**The prefix includes the dot, and that is the t627 rule applied.** `av01\.` matches
`manuk_media::av1::can_decode` character for character, so the JS claim and the Rust capability
compute the *same quantity*. A WebM AV1 track whose `CodecPrivate` is not a readable `av1C` reports
the bare string `av01`, and the Rust side refuses it; the JS side must refuse it too or the claim is
about a different thing than the capability behind it.

**Gates:** `engine/media/tests/webm_av1_decode.rs` (`G_MEDIA_WEBM_AV1` — real EBML samples through
real dav1d, three RED mutations tabulated, each landing on a *different* assertion) and the extended
`engine/page/tests/g_media_webm.rs` (five new claims, two RED mutations). Only the first 8 samples
are decoded: dav1d in a test-profile build costs ~1s/frame, and the picture assertions do not
improve after frame 8 while the wall cost does.

**A RED probe corrected the gate's own documentation.** I wrote that `cpvp9:[]` proves the shared
predicate refuses VP9. It does not — `canPlayType`'s codec refuse-list catches `vp9` several lines
earlier, so mutating the predicate to accept everything leaves that claim green. The honest reading
is *"the refuse-list still runs first"*. This is t633's lesson arriving a second time: **the gate's
doc is written by the same person who wrote the blind spot, so the mutation is the only reader that
is not already convinced.**

**Two paths, and only one of them was proved by the MSE evidence.** `isTypeSupported` answers for
MSE; `canPlayType` is a promise about *the element*, driven by `MediaSet::load` in the shell lane.
The verify wall caught this: t354's `g_mse_join` asserts `canPlayType('video/webm; codecs="av01.…")
=== ''`, went red on the change, and re-pointing it on MSE evidence alone would have been
advertising ahead of the capability. `G_WEBM_AV1_DRIVE` (`shell/src/media.rs`) closes it — an AV1
WebM loads, advances, and **changes what is painted**. The fixture is trimmed to 4 frames
(stream-copied, no re-encode) because `MediaSet::load` decodes the whole timeline eagerly at ~1s a
frame in a test build: the 82-frame original cost 82 wall-seconds for what frame 4 already proves,
and a gate that expensive is a gate that gets deleted rather than kept.

**The near-miss worth recording.** The wall's failure triple (`G_RUNTIME_COUNT` + `G_INTERACT` +
`manuk-shell`) is exactly the known parallel-build false-RED shape, on a box at load 3.3. Invoking
that precedent instead of re-running the crate would have landed a hole. **A remembered false-RED
that matches the symptom is more dangerous than no memory at all** — it is a ready-made reason to
stop measuring, arriving exactly when re-measuring is cheapest.

**Next on this ladder** (replacing the paragraph above it, which was scoped too wide): an **Opus
decoder** is the real remaining blocker for WebM *audio*, and VP9 stays on the floor per the
observer's t235 steer. AV1-in-WebM video is done.

## M3d — `navigator.mediaCapabilities.decodingInfo()` (tick 635): the rendition chooser

`navigator.mediaCapabilities` was `undefined`, so `decodingInfo({…})` **threw a TypeError**. Shaka,
dash.js, hls.js and YouTube's own player all call it on boot, **once per candidate rendition** — a
throw there happens while enumerating renditions, so the player never gets to render any of them.
That is the throw-class that blanks a page, not a missing nicety. The RED probe reproduces it
exactly: delete the install and the gate's record stops **dead** at `mc:undefined`, because the very
next line throws.

**This was the THIRD asker of one question, and that is the design constraint.**
`MediaSource.isTypeSupported`, `HTMLMediaElement.canPlayType` and `decodingInfo().supported` all
answer *"can this tree decode this contentType"*. M3c had just paid to consolidate the first two
after their WebM answers silently drifted; a third regex would have restored the defect at full
size, one tick later. So `canDecode` is published once as `__manukCanDecodeType` and all three read
it.

**The gate asserts AGREEMENT, not answers — and the RED probe is why that distinction is the whole
point.** `G_MEDIA_CAPABILITIES` compares `decodingInfo().supported` against `isTypeSupported()`
**in the page**, across six contentTypes spanning both containers and both sides of every codec line
this tree draws, plus a `mixed:` claim proving the six do not all get the same answer. Giving
`decodingInfo` its own plausible-looking `/mp4/` test turns `agree:` red **and nothing else**:
`sup:true`, `pe:false`, `mixedcfg:false` and `webrtc:false` all stay green. A second implementation
is invisible to every per-answer assertion, which is precisely how the drift M3c cleaned up got in.

**The honest values, which are not the flattering ones:**

| field | answer | why |
|---|---|---|
| `supported` | the shared predicate | the only load-bearing field; players filter on it |
| `powerEfficient` | **always `false`** | factually true: every decoder here is software (openh264, symphonia, re_rav1d) and there is no VA-API/VideoToolbox/DXVA path. A checkable claim — and a lie the day one lands |
| `smooth` | tracks `supported` | we do not model decode throughput, so this cannot discriminate 4K from 360p and does not pretend to. Asserted in the gate so the limitation is executable rather than a comment |
| `type: 'webrtc'` | `supported: false` | a decided non-goal (STATUS.md), which is a different thing from an absence nobody has looked at |
| invalid config | **rejects** with `TypeError` | a player must be able to tell *"you told me no"* from *"you did not understand the question"*; collapsing them hides its own bugs |
| a MIXED config (decodable video + Opus audio) | `false` | pairing a stream we can show with one we cannot hear is not playable — the same trade `av1opus:false` refuses |

## What the real players actually check (tick 640)

Three ticks of the media ladder (M3b/M3c/M3d) were evidenced entirely by fixtures. Constitution check
#46 called that out — PART VII.1 ranks by *real sites moved*, and *"this unblocks YouTube"* was
plausible rather than measured. So the three libraries that actually play adaptive video on the open
web were fetched from jsDelivr and run through their own boot paths: **hls.js 1.5.17, dash.js 4.7.4,
shaka-player 4.11.2 — 1.8MB of production code.**

```text
  hls.js   isSupported():true · new Hls() ok · attachMedia(<video>) ok
  dash.js  MediaPlayer().create() ok · initialize(<video>) ok
  shaka    isBrowserSupported():FALSE
```

**The refusal is one clause of shaka's own minified source, not an inference:**

```js
!(window.MediaKeys && window.navigator && window.navigator.requestMediaKeySystemAccess &&
  window.MediaKeySystemAccess && window.MediaKeySystemAccess.prototype.getConfiguration) ? !1 : …
```

It reads the **EME interface objects as a proxy for "is this a real browser"** and will not run
without them — *even for unencrypted content*. Every MSE predicate it checks was already green:
`MediaSource`, `MediaSource.isTypeSupported`, `SourceBuffer.prototype.appendBuffer` and
`SourceBuffer.prototype.changeType`.

> **Nothing M3b/M3c/M3d built is implicated.** The rungs are real; shaka is blocked one layer up. A
> fixture could never have said so, and 660KB of somebody else's shipped code said it in one run.

**The lesson about support checks generally.** A library's "is this browser supported" predicate is
rarely a list of what it needs — it is a **proxy**, chosen years ago, for a class of browser. Shaka
does not need EME to play clear content; it uses EME's presence to mean *"modern desktop browser"*.
So the cost of omitting an interface is not bounded by the feature that interface names, and cannot
be reasoned about from the spec — it has to be measured against the code that reads it.

`G_PLAYER_BOOT_PREDICATES` pins the measured state without vendoring the 1.8MB. Its second half is
deliberate: the EME triple is asserted **absent**, so the day any of it appears the gate goes red and
forces the shaka question to be answered rather than discovered. (EME *playback* is a permanent
non-goal; whether the *interfaces* should exist and honestly reject every key system — what Chrome
without a CDM does — is a separate, open question.)

## The interfaces exist and grant nothing (tick 641)

t640 measured shaka-player refusing to boot on a clause requiring the **EME interface objects**,
which it reads as a proxy for *"is this a real browser"* and demands **even for unencrypted
content**. The scope question was deliberately left open there; it is settled here, from
`docs/foundation/CONSTITUTION.MD` PART IV's own sentence:

> *"**Widevine/EME HD streaming.** Permanent licensing wall. Documented, **degraded gracefully**,
> never chased."*

The non-goal is **HD streaming** — playback, which needs a proprietary binary CDM and a licensing
relationship and is genuinely unreachable. The constitution does not merely permit graceful
degradation, it **prescribes** it. Omitting the interfaces was not that: it converted *"encrypted
video will not play"* into *"shaka-player will not run at all, including on clear content."*

**What exists now:** `MediaKeys`, `MediaKeySystemAccess` (with `getConfiguration` and
`createMediaKeys` on the prototype), `MediaKeySession`, and
`navigator.requestMediaKeySystemAccess`. All are interface objects — `new MediaKeys()` is an
`Illegal constructor`, as in every real engine.

**What is granted: nothing, ever.** `requestMediaKeySystemAccess` **never resolves**. A resolved
access object sends a site down a decryption path that ends worse than the refusal did — the
advertise-before-it-works failure this document names, wearing DRM's clothes. `NotSupportedError` is
the spec's answer for *"no supported configuration"* and what Chrome without a CDM returns.

**`org.w3.clearkey` is refused too, and it is the interesting one.** Clear Key needs no licence and
is "just AES", which makes it the plausible concession. It still needs a decryptor this tree does not
have, so granting it would be **the same lie in a smaller font**. Its RED probe was run separately
for exactly that reason.

**Measured on the same 660KB library:** `isBrowserSupported(): true`, constructs, and
`probeSupport()` resolves — 44 media types and 8 DRM key systems probed, every key system refused.
hls.js and dash.js unmoved. Netflix, Spotify and Disney+ remain unreachable; they were unreachable
before. What changed is that a clear-content player boots.

**And the process note worth keeping.** t640's gate asserted the EME triple **absent, on purpose**,
so that the day any of it appeared the gate would go red and force this question. It fired one tick
later against my own change. *An absence that is a decision should be as load-bearing as a presence
that is a capability* — otherwise a permanent non-goal erodes not because anyone decided to erode it,
but because nobody was told a decision was being made.

## The chunk size is part of the assertion (tick 646)

`playbackRate` reached the presentation clock at t361 and stopped there. Nothing scaled the audio, so
at 1.5x the timeline and the picture ran half again as fast while the feed consumed at its native
rate — a podcast at 1.5x drifting against its own sound, permanently and increasingly. t646 gave
`AudioFeed` a resampling `fill`: `rate` source frames per output frame, linear interpolation, and the
sub-frame remainder carried in `frac` across buffers.

**Rate 1.0 keeps the original `memcpy` path bit for bit**, and that is not an optimisation. Every
audio gate here — constant-in/constant-out, sample-exact delivery, the mute and gain contracts — was
written against that path; moving unity playback onto an interpolating one would trade fidelity for a
feature. Pitch is not corrected (2x sounds like 2x, as in every engine without `preservesPitch`), and
rate 0/negative/NaN are refused at the device: rate 0 would read one source frame forever, which is a
loud constant tone rather than silence.

**The finding is about the gate, not the feature. The RED probe came back GREEN.** The no-drift claim
compared one 120-frame fill against fifteen 8-frame fills. Deleting `frac` — the exact bug the claim
exists for — passed.

> **`8 × 1.5 = 12`. An integer.** Each chunk consumed a whole number of source frames, so the
> sub-frame remainder was zero at every boundary and rounding it away changed nothing. The fixture
> looked entirely reasonable: chunked, compared against a reference, fractional rate. It was
> **structurally incapable of catching the bug it was written for.**

Five-frame chunks give 7.5, and the probe then names the exact frame. **For any resampling or
streaming test, the chunk size is part of the assertion, not part of the scaffolding** — a chunk
whose product with the rate is an integer silently tests nothing about remainder handling. The same
trap applies to buffer sizes that divide evenly into a period, and to test durations that are whole
multiples of a frame interval.

## M4 — AAC decode (tick 235): sound-shaped numbers, not yet sound

`engine/media/src/audio.rs`. M3 could find the audio and name it (`mp4a.67`, 44100 Hz, stereo) and
could not produce one sample of it. Naming a codec and decoding it are different claims.

**Borrowed:** `symphonia`, pulled in as `default-features = false, features = ["aac"]` — deliberately
narrow. Symphonia ships a dozen demuxers we must not silently acquire, and its ISO-MP4 demuxer is
**audio-only** (MEDIA.md trap #1), so demux stays re_mp4's job and symphonia's role is confined to
turning AAC packets into PCM. Two parsers with overlapping jobs is how they drift.

**The AudioSpecificConfig had to be rebuilt, not sliced.** An AAC decoder cannot interpret a single
packet without it, and `re_mp4` parses the `esds` descriptor into fields without retaining the
original bytes — so there is nothing to slice. It is re-encoded from the parsed values:
five bits of audio object type, four of sampling-frequency index, four of channel configuration,
three zero flag bits (`AAAAA FFFF CCCC 000`). AAC-LC at 44100 stereo is `0x12 0x10`.

**The assertion that makes it a decode gate.** The decoded PCM frame count must equal the track's
declared duration **in its own timescale** — 121856 units at 44100 is 121856 frames, exactly. Those
numbers come from independent places: the duration from the container headers, the frame count from
summing what the decoder emitted packet by packet. A decoder that dropped packets, doubled a buffer,
mis-read the channel count or returned early lands somewhere else. The gate also asserts a non-zero
peak, because correctly-sized **silence** satisfies every length check.

**Codec-string subtlety worth keeping:** this file is `mp4a.67`, not `mp4a.40.2`. Object type
indication 0x67 is MPEG-2 AAC-LC; `0x40` is the MPEG-4 spelling and takes the `.2` audio-object-type
suffix. Players string-compare these, so reporting one for the other is a rejection.

**Still not playback.** There is no audio device — `cpal` is a separate step, deliberately, because a
device is not headlessly gateable and bundling it would mean the decode could only be proven by
listening. `isTypeSupported` is unchanged and still answers `false`: audio decodes, video does not,
and a stream needs both. Non-AAC audio (MP3, Opus, Vorbis, FLAC, AC-3) is refused up front by name
rather than accepted and failed mid-stream.

**Gate:** `engine/media/tests/audio_decode.rs`. **RED, run:** decoding only the first packet yields
1024 frames against 121856.

**Next:** M5 video decode, then `cpal` output and A/V sync (audio device clock is master; wall clock
when there is no audio track — which is the majority of web `<video>`).

## M5 — H.264 decode: the first real frame

`engine/media/src/video.rs`. Demux names the video track; this turns its samples into pixels.

### The trait exists because the backend is known to be temporary

`trait VideoDecoder` is defined with exactly one implementation, deliberately. `openh264` (Cisco,
BSD-2) decodes **Constrained Baseline only** — B-frame reordering is unimplemented — while the open
web's H.264 is overwhelmingly **High** profile, `libx264`'s default. Firefox makes the same call:
OpenH264 for WebRTC, never for `<video>`.

So this backend cannot play most video on the web, and the value of the step is not that it can. It
is that YouTube's no-MSE fallback is `avc1.42001E` (Baseline, 360p), which decodes with `cargo
build` and **zero system dependencies** — and that the VA-API/ffmpeg backend for High profile drops
in behind the same trait later without a caller changing. Retrofitting that boundary after callers
exist costs multiples of writing it on day one.

### The format mismatch that is the actual work

**MP4 does not store H.264 the way a decoder eats it**, and both halves of the mismatch fail
silently:

1. **AVCC vs Annex-B.** In MP4 each NAL unit carries a big-endian *length prefix*; decoders expect
   `00 00 00 01` *start codes*. Hand a decoder the raw sample and the length parses as a garbage NAL
   header — no frame, no useful error. The prefix width is 1, 2 or 4 bytes and is recorded in `avcC`
   (`avcc[4] & 0b11`, plus one); it is **read, never assumed to be 4**, because assuming 4 against a
   2-byte stream desynchronises on the first NAL.
2. **The SPS/PPS are not in the samples.** They live once, out of band, in the `avcC` record. A
   decoder given only coded frames has never been told the resolution, profile or reference layout,
   so it discards everything until it is. They are converted to Annex-B and prepended to the first
   sample.

### `isTypeSupported` stays honest

`can_decode` parses the profile out of the codec string (`avc1.PPCCLL`, `PP` = `profile_idc`) and
accepts **only 66**. Answering `true` for High would be accepted up front and fail mid-stream, which
is strictly worse for a player than an honest `false` — it has a fallback, and a refusal is how it
gets to use it.

### What makes the gate a decode gate rather than a did-it-run gate

`engine/media/tests/video_decode.rs`, and all three failure modes were **executed, not asserted**:

| RED probe | result |
|---|---|
| `parameter_sets: None` (drop SPS/PPS) | first-frame test FAILED |
| feed raw AVCC, skip the Annex-B rewrite | first-frame test FAILED |
| widen `can_decode` to any `avc1.*` | High-profile refusal test FAILED |

The load-bearing assertion is **non-uniformity**. Dimensions come from two independent sources
(container header vs the decoder's own SPS read), but a correctly-sized *flat green field* passes
every size check ever written — and a flat field is exactly what a mis-fed decoder produces. So the
gate asserts the frame is not a single repeated pixel.

### Isolation, proven in both directions

`video` is opt-in (`default = []`) for the reason `audio` is, plus one more: **openh264 compiles C**,
so a default-on decoder would put a `cc` invocation into every configuration that builds this crate
— including all ~25 gate binaries reached via `manuk-js -> manuk-media`. `cargo tree` finds **0**
openh264 in `manuk-shell` (default *and* `--no-default-features`), in `manuk-js`, and in
`manuk-media` default — and **2** under `--features video`, so the probe can see it when present.
A guard that is never observed to detect anything is not a guard.

### Fixture note, and the pin

The Baseline fixture was minted with the **system ffmpeg binary as a dev tool**. That does not
violate the no-ffmpeg rule, which forbids *linking* ffmpeg into the browser, not using it to author
a test file. Both pre-existing video fixtures are High profile, so tick M5 would otherwise have
failed against its own input — a failure that reads exactly like a wiring bug.

`openh264` is pinned to `=0.9.0`: 0.9.1+ pulls `safe_arch 1.0`/`wide 1.5`, which require rustc 1.89
against this workspace's 1.88, and the resolution error names two SIMD crates without ever
mentioning H.264. Unpin when the toolchain moves.

**Residue:** High profile (VA-API/`cros-codecs`); a decode thread + wall clock for actual playback
(M6); A/V sync against the M4 PCM; AV1 via `re_rav1d`; WebM containers.

## The frame reaches the screen by overwriting the poster's map entry (tick 240)

**There is no video path in the painter, and there must not be one.** The chain that displays a
decoded frame is the chain that already displayed the poster:

```
manuk_media::decode_first_frame(track, &bytes) -> video::Frame { width, height, rgba, .. }
                    │  (host-side; openh264 lives ONLY in manuk-media)
                    ▼
Page::set_video_frame(node, w, h, rgba)   ── overwrites Page::images[node]
                    ▼
CpuPainter::with_layers(.., &self.images, ..) -> manuk_paint::blit_image  ── scales into the content box
```

`Page::images` is `HashMap<NodeId, Rc<DecodedImage>>`, and `DecodedImage { width, height, rgba }` is
`video::Frame` minus its presentation time. A `<video>` is a replaced element
(`manuk_layout::is_replaced_element`), so its box already exists and already gets an image blitted
into it — that is how `<video poster>` renders. **Playing a video is swapping the `Rc` in the map the
poster already occupies**, exactly as MEDIA.md predicted, and it is why the whole media track is
sized in days rather than months.

**The seam takes RGBA, not a media type, and this is a load-bearing decision.** Naming
`manuk_media::video::Frame` in `manuk-page`'s signature would pull `manuk-media`'s decoder features
into `manuk-page`; `openh264` compiles C, and ~25 gate binaries link `manuk-page`. Tick 236 spent
real effort proving that isolation both directions with `cargo tree`. Bytes keep the page
decoder-agnostic — openh264 today, `re_rav1d` or a VA-API backend later, same signature. Same
principle as tick 236's `trait VideoDecoder`: **the boundary is the deliverable, not the backend.**

**A frame must never resize its box.** Unlike `<img>`, a `<video>` is sized by attributes/CSS. Deriving
the box from the current frame reflows the page on frame one and again on every resolution switch — and
switching resolution mid-stream is what adaptive streaming *is*. `set_video_frame` therefore does not
call `apply_natural_size` and does not relayout; `g_video_frame` asserts a 5×-wider frame moves the box
by less than half a pixel.

### The drift this exposed: two decode passes, one of them half-blind

`fetch_images_owned` (async) selected `<img src>` **and** `<video poster>`. `decode_inline_images`
(synchronous, pre-first-layout) selected `<img>` only. So an inline `data:` poster never decoded on
`Page::load`, in any gate, or in the WPT runner, while a network poster did — a divergence between two
functions that exist to do the same job on different transports. The fix is for the inline pass to
choose its source attribute exactly as the async pass does.

**It was found by a gate asserting its own BASELINE.** `g_video_frame` checks the poster paints
*before* handing over a frame, because "the poster's red is gone" is vacuous if nothing was ever
painted. That assertion failed first, which is the argument for asserting the ground you are about to
build on instead of assuming it — the same shape as tick 237's four-quadrant fix, where a weaker claim
had passed on a completely broken draw.

## M6 — the presentation clock (tick 249): a still is not playback

M5 ends with `decode_first_frame` — **one picture**. What separates that from a video is an organ
MEDIA.md's trap list (#9) says no crate provides: something that answers *which frame is now*.
`manuk_media::playback` is that organ, and it is the one step in this track with **no dependency** —
deliberately. A container parser and a codec are large, adversarial and specified, so they are always
borrowed. A presentation clock is small and entirely policy, so hand-rolling ~200 lines is correct
here and would be a mistake one layer down.

### HOLD, never ROUND — the whole correctness of the module

A video **holds** each frame until the next is due, so `frame_at(t)` is the **last** frame with
`presentation_time <= t`, never the *nearest*. The distinction is invisible on every frame boundary
and wrong everywhere between: at 30fps a nearest-frame lookup switches to frame N+1 at 16.7ms, so it
shows a picture the author has not reached yet for **the entire back half of every frame interval**.

This is a trap for the test, not just the implementation. Sampling the timeline at frame timestamps —
the obvious way to write it — passes under *both* implementations. `g_playback_clock` therefore
samples deliberately **between** frames (75% through interval 0), and the RED probe confirmed only
that one assertion flips when `partition_point` is swapped for a nearest-by-distance scan.

### Presentation order is written before it can matter

Frames are sorted by presentation time even though openh264 is Constrained Baseline and emits no
B-frames, so the sort is a **no-op on everything currently decodable**. That is the reason to write
it now: the moment a High-profile backend drops in behind `VideoDecoder`, decode order stops being
presentation order and an index built in decode order plays the picture sequence scrambled — a bug
that would present as "the video is glitchy", far from the line that caused it.

### The threshold that was guessed wrong, and what the real numbers were

The load-bearing assertion is that consecutive frames are **different pictures** — a decoder
re-emitting one frame yields a timeline of the right length that plays a still, and passes every
count, duration, ordering and dimension check ever written.

The first bar was invented — *"more than 1% of bytes must differ"* — and it **failed on real, correct
video**. Measured on the fixture: pair 0→1 differs in **60.4%** of bytes, pair 1→2 in **0.86%**. 33ms
apart in a slow-panning scene is genuinely a tiny delta. The failure mode actually being caught
produces **exactly zero** differing bytes (confirmed by RED probe: `0 of 921600`), so the honest bar
is a floor far above zero and far below real motion — 0.1%, which the tighter pair clears 8×.
**A threshold picked from intuition about what "different" means was wrong by an order of magnitude
in the direction that false-fails good work.** Calibrate against the data, then write the measurement
into the gate so the next reader does not re-guess it.

### The clock does not own the frames

`Transport` (position/playing/ended) is separate from `FrameTimeline` because MEDIA.md's A/V-sync
rule is that the **audio device clock is master** — a dropped video frame is invisible, a stretched
audio sample is not. Advancing by a wall-clock delta is the *fallback* for muted/video-only; the
position must remain settable from outside for audio to drive it. Keeping position out of the frame
store is what leaves that door open.

Residue: this is the clock, not the element. `<video>`'s JS surface still answers the **honest NO**
from the pre-decode era — `play()` rejects and `canPlayType` returns `''` even for `avc1.42001E`,
which we can now decode. That NO has become a lie in the other direction, and correcting it (element
→ timeline → `set_video_frame`) is M6b. Audio and video are also not yet sync'd to one clock.

## M6b — audio is master (tick 250), and two numbers that came out of it

Tick 249's clock advances by a wall-clock delta. MEDIA.md (trap #9) names that the **fallback** —
right for the muted/video-only case that is most of the open web's `<video>`, wrong the moment there
is an audio track, where the **audio device clock is master**. The reason is asymmetric cost: a
dropped video frame is invisible, a stretched audio sample is not. (It is also why `cpal` was taken
over `rodio`: `rodio`'s `Sink` hides the clock, and the clock is the thing needed.)

### The master clock holds an integer, and the drift is 0.53s/hour

An audio device reports **a count of sample frames consumed**. Position is that count divided by the
sample rate — an exact rational, one division on read. The naive alternative keeps an `f64 position`
and adds `frames / sample_rate` per callback; `1024/44100` is not representable in binary floating
point, the error is one-directional, and at ~43 callbacks/second it never cancels.

**Measured, by RED probe rather than by argument:** over ~1 hour of callbacks the accumulating clock
lands on 158,696,652 sample frames where the exact one has 158,720,000 — **23,348 frames lost, 0.53
seconds of lip-sync drift.** Every short-horizon assertion stayed green under the broken clock. This
is the archetype of a bug no quick test catches: it is correct for the first minute and the
complaint it eventually generates ("audio drifts out on long videos") is unreproducible by whoever
receives it.

### Sync SNAPS; it does not blend

`sync_to_audio` assigns the audio position. Averaging the two clocks, or taking whichever is further
along, leaves the video clock authoritative *in part* — and any video contribution to the position
eventually has to be paid back by resampling audio, the one correction a listener can hear. The RED
probe (average instead of snap) broke **two independent assertions**, which is the signal that the
claim is load-bearing rather than decorative.

The correction always lands on the video side, and that is enforced by the **type**: `sync_to_audio`
takes the clock by `&`, so the sync path *cannot* write it. Taking it by `&mut` and nudging
`frames_played` toward the transport would compile and would appear to fix drift.

### 44100 and 30000 are incommensurate — an assertion written wrong first

The obvious claim is "submit one frame interval of audio and frame 1 is on screen." **It is false,
and it failed.** One 30000-timescale frame interval is 1471.47 audio samples; a device delivers whole
samples; 1471 samples lands **0.47 samples short** of frame 1's presentation time, so frame 0 is
correctly still held.

The generalisation is worth more than the fix: **an audio clock can never be assumed to land on a
video frame boundary**, so any sync policy phrased as "when the clocks are equal" fires rarely and by
luck. Hold semantics (M6, above) are exactly what make the incommensurability harmless — the two
halves of this step are load-bearing for each other.

### One stream ends before the other

The fixture's audio (0.0929s) is shorter than its video (0.1001s), deliberately. Audio ending is not
the media ending: the transport keeps playing and the wall-clock fallback carries the remaining
video to its end. A player that treats the master clock stopping as the media stopping truncates
every file whose tracks are not exactly equal in length — which is most of them.

Residue: still no device. `AudioClock` is fed by whoever owns the `cpal` stream, and nothing owns one
yet — decoded PCM correctness is gateable headlessly, audible playback is not. And the `<video>`
element's JS surface still answers the pre-decode era's honest NO (M6b-element, unbuilt).

## M6b-element — the JS-visible playback clock (tick 521): `timeupdate`/`ended` fire

The in-crate `Transport` (M6/M6b) tracks position, playing and ended; the element's JS surface did
not see any of it. `play()` flipped `paused` and stopped there, so `currentTime` sat at 0 and the two
most-bound media events on the web — `timeupdate` and `ended` — never fired. A `<video autoplay>`
looked like it was playing and reported a frozen 0:00 timeline; every progress bar, `% watched`
analytics beacon, synchronized transcript, ad-cue point and chapter marker (all bound to
`timeupdate`) was dead, and every playlist / autoplay-next handler (bound to `ended`) was stuck on
track one. This tick wires the JS-visible clock:

- **`el.__advance(delta)`** (in `__manukMedia`, `engine/js/src/event_loop.rs`) advances
  `currentTime` by `delta × playbackRate`, fires `timeupdate`, and re-syncs the caption timeline
  (the same `__syncTextTracks` M7c drives). On reaching a finite `duration` it clamps, sets
  `ended`/`paused` and fires a final `timeupdate` then `ended` — *not* `pause` (the spec routes
  end-of-media to `ended`). A `loop` clip wraps to 0 and keeps running.
- **`play()`/`pause()`** now fire the edge events (`play`→`playing`, `pause`); `play()` after `ended`
  restarts at 0 (HTML "seek to 0 if playback has ended"). The `volume`/`muted`/`playbackRate` live
  setters fire `volumechange`/`ratechange`.
- **The clock is HOST-DRIVEN, not self-pumping.** `__mediaAdvance(nodeId, elapsedSeconds)` is the one
  entry point (mirroring `__msePublish`/`__mediaProp`); the shell's frame loop — which holds the
  `AudioClock`/wall clock and a bounded render budget — calls it each frame. A self-rescheduling
  `setTimeout` pump would spin forever on the muted `autoplay loop` background clip (the commonest
  web video, whose `loop` has no natural stop), which is exactly why the position must come from
  outside. `Transport` (position/playing/ended) is the shell-side source that feeds it; the audio
  device clock stays master per trap #9.

Gated: `g_media_playback_clock` drives that exact entry point (the headless test *is* the host),
asserting the play→playing edge, `currentTime` advancing, the clamp-and-`ended` at duration,
`ended`-not-`pause`, rate-scaling (2× rate ⇒ 2× advance) and replay-from-0. RED: neuter `__advance`
to a no-op and `currentTime` stays 0, `timeupdate`/`ended` never fire.

**Residue:** the shell frame loop does not yet call `__mediaAdvance` (the seam is proven end-to-end;
its GUI driver is the next integration, home = wherever `Transport` ticks per frame).

### M6b-seek — writing `currentTime` is a real seek (tick 522)

The clock could only move forward, host-driven. A `video.currentTime = 30` — the write behind every
scrub-bar drag, chapter jump and "resume where you left off" — stored the number and told no one: no
`seeking`, no `seeked`, no reposition, no clamp. This tick makes the `currentTime` setter the seek
algorithm: a write to a NEW position raises `seeking`, moves the clock, publishes the position to the
host on the **same live-write channel volume/rate use** (`__mediaProp(nodeId,"currentTime",n)` — the
allow-list in `dom_bindings.rs::media_prop` gained `"currentTime"`), re-syncs captions, then fires
`seeked`+`timeupdate`. The position **clamps** into `[0, duration]` (a scrub to 9999 lands on the end,
not on empty media); a write to the *same* position is not a seek (players re-assign every frame — an
event per frame would be a storm over a still clock); a backward seek after `ended` clears `ended`
(the element is playable again from there). `seekable` is now the live `[0, duration]` span a scrub
bar jumps within, and `fastSeek(t)` shares the path (approximate-seek is a decoder optimisation, not a
JS-visible difference). Gated `g_media_seek`: JS-visible events + clamp via `#out`, and the host seam
Rust-side via `take_media_props` (the final backseek to 4 must be in the drained queue). RED: drop the
`seeking`/`seeked` dispatch, or the clamp, or `"currentTime"` from the allow-list.

**Residue:** `seeked` fires synchronously (our host already holds the frames; the spec's async
data-wait is a decoder detail).

### M6b-played — `played` is the union of watched spans (tick 523)

`played` — distinct from `buffered` (fetched) and `seekable` (jump-to-able) — is the union of the
time spans the clock has ACTUALLY advanced through, and it was a frozen empty TimeRanges. That zero is
the ground truth behind watch-progress analytics ("you've watched 80%"), the "continue watching"
resume marker, and per-segment engagement heatmaps. `el.__addPlayed(a, b)` (called from the three
`__advance` branches — normal, loop-wrap tail, end) inserts the just-played `[from, new]` span into a
sorted, non-overlapping list, MERGING any range it touches or overlaps (playing 0→5 is one span, not
five one-second ranges; adjacency counts). A seek does not play, so skipping the middle and playing
elsewhere leaves a genuine hole — `played` is a union, not an envelope — and seeking back into a gap
and playing merges the spans down. Read as a live TimeRanges. Gated `g_media_played` (grow → merge →
gap → merge-down); RED: drop the `__addPlayed` calls and every range collapses to empty.

The JS-visible playback model is now complete: **forward clock (521) + seek (522) + played (523)** —
the trio every video analytics/resume/scrub feature reads. What remains is the shell frame-loop driver
(GUI integration) and codec breadth (the CUT line).

### M6b-durationchange — the element hears its length (tick 524)

A MediaSource-fed `<video>` learns its duration from `mediaSource.duration = N` (the live/DVR API) or
a demuxed `moov` (VOD), and the element's `duration` getter reflected it — but SILENTLY. No
`durationchange` fired, so a player bound to it (to size its scrub bar, compute "% watched", enable
seeking once the length is known) never woke up. `MediaSource.prototype.__fireDurationChange` dispatches
it on the attached element, called from BOTH the `duration` setter (only when the value actually
changes — NaN→N counts, N→N does not) and the demux path (`ms.__duration = info.duration`), so however
the length arrives the page hears it once. Gated `g_media_durationchange`; RED: drop the
`__fireDurationChange()` call and the element never hears the length it now reports.

## M7 — captions (tick 255), and a probe that verified the TEST

`VttTrack::parse` + `active_at(t)`, in `manuk_media::vtt`. **Not feature-gated** — a caption file is
text, so this is the one part of the media stack needing no decoder, which is why it lands while the
`<video>` element wiring does not.

### `active_at` returns a LIST

Cues overlap: two speakers captioned at once, a speaker label held across lines, a translation over
an on-screen sign. So "what is showing at `t`" is a *set*. `Option<&Cue>` compiles, reads as
reasonable, and silently drops the second speaker for the whole overlap — the same shape as tick
254's `selectedOptions`, the plural question answered in the singular, where the wrong answer looks
valid rather than erroring.

### The failure mode of a strict parser is SILENCE, not rejection

Hours are optional (`00:01.500 --> 00:04.000` is the common form). A parser demanding `HH:MM:SS` was
predicted to "reject real files". What it actually does — measured — is return a track with **zero
cues and no error**, because a malformed timestamp skips its own cue rather than failing the file.
The video plays with no captions and nothing is logged. **Leniency is not sloppiness here: strictness
converts a partial success into a silent total failure.**

### The probe that stayed GREEN, and why it is the best result of the tick

Disabling the `NOTE` comment branch **did not fail the gate**. The fixture's NOTE was ordinary prose,
so without the branch it fell through to the generic "neither line is a timing line, skip it" path
and produced the right answer for the wrong reason. Two code paths, one test, and the test could not
distinguish them — the `NOTE` assertion was **vacuous**.

The fix is a fixture whose NOTE body *contains a timestamp line*, the only shape that separates the
paths. It now goes red with 6 cues, printing the translator's private remark over the video.

**This is the argument for process rule 3 in its strongest form.** The RED recipe was written
confidently in the module header and was simply wrong. Running it did not verify the fix — **it
verified the test**, and that direction only ever shows up if you execute the probe instead of
asserting it. A gate can be green, well-commented, and measuring nothing.

Residue: the parser, not the pipeline. Nothing fetches `<track src>`, `textTracks` is still the `[]`
stub, no cue is painted. Cue settings are discarded (no positioning), inline markup (`<v Alice>`,
`<i>`) stays literal, and regions/STYLE/chapters are skipped.

## M7b — the TextTrack API (tick 256), and the track nobody turned on

Tick 255 built the parser. This is the API a page reaches captions through, and it was an inert
object: `addTextTrack()` returned `{cues: [], activeCues: [], mode: 'disabled'}`, accepting every
call, reporting success and holding nothing. A player added 900 cues to it and rendered none.

**Why this surface rather than `<track src>`:** hls.js and dash.js ship their own WebVTT parsers and
call `addTextTrack` + `addCue`, because segmented streams carry captions *inside the media segments*.
On the streaming sites the media track is aimed at, `<track>` is not the path captions take.

### `mode` is how "captions off" is represented

A `TextTrack` defaults to `'disabled'`, and a disabled track has **no `activeCues`**. Every player
sets `mode = 'showing'` as a deliberate separate step for exactly this reason. Serving cues
regardless of mode renders subtitles for a user who turned them off — confirmed by probe
(`mode=disabled active=2`), which is a feature working *too hard* rather than failing, and therefore
the kind of bug that gets reported as "why are there subtitles".

### The same plural lesson, one layer up

`activeCues` is a list for the reason `VttTrack::active_at` is: cues overlap. The singular probe drops
the second speaker for the whole overlap, identically to tick 255. Two implementations of one idea,
in two languages, with the same failure mode available in both — worth noticing that the shape
travels rather than the code.

Residue: **the two halves of captions are built and not connected.** Nothing fetches `<track src>`,
and `TextTrack` does not reach the tick-255 parser — a page must bring its own cues today. No
`cuechange` event, so a listener-based player sees nothing; cue settings are inert; no cue is
painted.

## M7c — the caption timeline fires (tick 257), and the poll nobody was making

Tick 255 built the WebVTT parser; tick 256 built the `TextTrack` that holds cues and answers
`activeCues`. Both were correct, and both were **poll-only**. Nothing polls.

Every caption renderer that exists — the players' own overlays, and the `<track>` UI — is
`track.addEventListener('cuechange', render)`. So a track that computes exactly the right active
cues and never fires is a track whose captions are **computed and never shown**: the same failure
shape as the inert object tick 256 replaced, one layer further along. This is the third time in this
module the bug has been *"the value is right and nobody is told"*, and it is worth naming as a class:
a correct getter is not a capability until something delivers it.

### `currentTime` is not a number, it is the clock

The tick's structural move is that `currentTime` stopped being a plain data property. Storing the
number and telling nobody is precisely what made `cuechange` unreachable — the only thing that knows
a caption boundary was crossed is the write that moved the clock past it. It is now an accessor whose
setter recomputes every track's active set. `mode` became an accessor for the same reason: turning
captions **on** is a state change, and with a long cue already under the playhead the renderer has no
other moment to learn about it.

### The comparison is by IDENTITY, and length is the trap

`cuechange` must fire on *change*, not on every write — a player writes `currentTime` every frame,
and a listener that redraws its caption node each time is a DOM write per frame for a line of text
that did not change. So the sync diffs the new active set against the last one. The tempting diff is
`a.length !== b.length`, and it is wrong in the **most common** case: seeking from one single-cue
line straight to another (a click on the transcript) leaves both sets at length 1, scores as
no-change, and the viewer sits on the previous caption. The diff is element identity, position by
position.

### Three RED probes, three distinct predicted bugs (process rule 3)

The gate was green on the first run, so it was made to fail three ways:

| probe | result | what it is in a real player |
|---|---|---|
| compare by length only | `seek=1:C` (expected `seek=2:A`) | seek lands, the caption never updates |
| fire unconditionally from the setter | `off=3` and `same=7` | fires on a **disabled** track, i.e. renders subtitles the user turned off; and an event storm |
| `mode` back to a data property | `on=0:-` and `offagain=3:A+LIVE` | captions turned on stay blank until the next boundary; captions turned off stay **burned on screen** |

Gate: `engine/page/tests/g_cue_change.rs` (`G_CUE_CHANGE`).

### Residue, named honestly

`<track src>` is still not fetched, so `TextTrack` still does not reach the parser landed at tick 255
— the two halves of captions remain unconnected, and connecting them needs the network path, not
another prelude tick. Cue settings on `VTTCue` are still accepted and inert, so nothing *positions* a
caption, and no cue is painted anywhere: `cuechange` now tells a page's own renderer what to draw,
but the UA draws nothing itself. `enter`/`exit` events on individual cues are absent.

## M7d — the two halves of captions are joined (tick 258b/259), and a limit found by measuring

Ticks 255–257 built three correct pieces and left **no path between them**. The WebVTT parser had no
caller outside its own unit tests. The `TextTrack` API could only ever hold cues the page's own
JavaScript constructed with `new VTTCue`. That covers hls.js and dash.js — and nothing else, while a
news clip, a course video and a documentation screencast all ship
`<track kind=subtitles src="subs.vtt" default>` and expect the *browser* to load it.

`__parseVtt(text)` is the join: a host function in `manuk-js` (which already depends on both
`manuk-media` and the DOM) returning the parsed cues as JSON. It lives there rather than in
`manuk-page` because `manuk-page` does not depend on `manuk-media`, and adding that crate edge to
fetch one file is heavier coupling than the boundary `manuk-js` already owns. The fetch goes through
the page's own `fetch()`, so it inherits base-URL resolution and the host pump rather than growing a
second network path.

### The sweep is document-driven, and that is not a detail

The obvious hook is `__manukMedia`, which installs the media surface when an element is **reflected**
— i.e. when the page's JS touches it. That is exactly backwards for this feature: a page that ships
`<track>` typically never mentions the video again. So the load is swept from the document in
`run_deferred_scripts`, after the scripts run and before the drain, so the fetches it starts are
pumped by the same pass. `__loadTracks` marks each `<track>` `__loading`, so re-sweeping later rounds
picks up tracks added since without re-fetching.

### The limit this tick MEASURED and did not remove

A document with **no `<script>` at all never gets a JS context.** This was measured, not assumed: a
probe page without a script could not evaluate a single expression, and adding one line of JS made
every piece appear at once. So the honest claim is that `<track src>` loads on any page running
*some* JavaScript — essentially every real video page — and does not load on a fully static one.
That is a context-creation policy question, not a caption question, and creating a JS realm for every
static document to service a `<track>` trades a large universal cost for a narrow case. Written down,
not papered over.

### Two RED probes came back GREEN, and the claim was narrowed rather than the probe discarded

Making the parse failure `throw`, and separately deleting the `.catch(fail)`, both left the gate
passing — the paths are equivalent because the throw lands in the same rejection handler. So the gate
does **not** measure "reports rather than throws", however reasonable that sentence sounds. It
measures the ERROR state and the absence of cues, which stayed falsifiable: dropping the `!res.ok`
branch leaves the track in `readyState` 1, LOADING forever, which is what a page's captions button
waits on. This is the second time in this module a probe has stayed green; the rule that catches it is
that a probe which cannot fail measured nothing.

The probes that DID go red: removing the document sweep (nothing is ever fetched), and ignoring
`default` (`mode=disabled`, `fires=0` — every other assertion still passes while the feature renders
nothing).

Gate: `engine/page/tests/g_track_src.rs` (`G_TRACK_SRC`), against a real TCP origin.

### Residue

Nothing PAINTS a cue. `cuechange` hands a page's own renderer what to draw, and every adaptive player
has one — but a plain `<video>` with `<track default>` now holds the right cues, in `showing` mode,
and still shows the viewer nothing, because the UA has no caption overlay of its own. That, plus cue
positioning settings (still parsed and inert), is what stands between this and captions a user can
actually read.

## M7e — cue placement is not decoration (tick 260)

Tick 255 parsed cue timings and text and **discarded the settings** on the timestamp line; ticks 256
and 257 accepted them on `VTTCue` and kept them inert. So every cue in every file arrived at its
renderer bottom-centre, regardless of what the author wrote.

That is not a cosmetic loss. Caption authors use these settings to keep text **off** something:
`line:0` lifts a caption to the top because the bottom of the frame is already occupied — burned-in
subtitles, a scoreboard, a lower-third name card, the speaker's own mouth. `align:start
position:10%` pins a speaker's line to the side of the frame they stand on. Painting everything
bottom-centre lands each cue in the one place the author specifically avoided.

`CueSettings` now carries `vertical` / `line` / `line_is_percent` / `position` / `size` / `align`,
kept in **the spec's own vocabulary rather than resolved to pixels**, because the thing that resolves
them is a renderer that knows the video box — and there are two (the page's own overlay via `VTTCue`,
and eventually ours).

### `auto` is not `0`, and a bare number is not a percentage

Two claims that read as pedantry and are the whole correctness of the module:

- **`None` (auto) must survive as `auto`.** `line:0` is the TOP of the frame; `auto` is the bottom.
  Collapsing auto to 0 moves *every default caption in every file* to the top of the video.
- **A bare `line` number is a LINE COUNT.** Reading `line:0` as "0% down the frame" happens to look
  right, which is what makes the bug survive review — but `line:-1` means the LAST line, i.e. the
  bottom, and as a percentage it is nonsense.

Leniency is preserved: `align:middle` (superseded by `center`) and any unknown setting are skipped
rather than failing the cue, for the same reason a malformed timestamp does not fail the file.

### Probes

RED as predicted: discarding settings (the pre-tick behaviour) → `align/position/size` gone; reading
a bare `line` as a percentage → `line:0` becomes `0%`; emitting `0` for auto → every default cue
moves to the top.

**One probe was a silent no-op and one assertion was vacuous — both caught, both recorded.** The
first `line`-as-percentage probe set the flag at the top of a branch that assigns `false` two lines
later, so it changed nothing and the gate stayed green. The assertion it was aimed at read
`got.contains("line3=0")`, which **also matches `line3=0%`** — the very bug it was meant to catch. It
now asserts `"line3=0 align3=center"`, spanning the field boundary. Substring assertions on a
flat report string are a standing hazard in these gates: assert the delimiter too.

Gate: `engine/page/tests/g_track_src.rs` (`G_TRACK_SRC`), extended with four real-world cue shapes.

### Residue

Unchanged and now the only thing left in the caption arc: **nothing paints a cue.** The placement
data is correct, complete and available to a page's own renderer; a plain `<video>` with
`<track default>` still shows the viewer nothing, because the UA has no caption overlay.

## M7f — the UA paints the caption (tick 261)

Six ticks of caption work (255-260) all ended the same way: *correct data, handed to a renderer that
does not exist.* Parse, hold, time, fire `cuechange`, fetch `<track src>`, preserve placement — each
one hands cues to **a page's own overlay**, and a plain `<video>` with `<track default>` has no page
overlay, because a document with no player library never draws a caption itself. **The browser is
supposed to.** Until this tick a cue that was parsed correctly, timed correctly and placed correctly
reached the viewer as nothing at all, and every one of those six gates was green while it happened.

### The three-crate join

The painter is in Rust and **never sees the DOM** — `LayoutBox.node` is its only link, and no builder
signature takes a `&Dom`. The caption state is in **JavaScript** — `el.__textTracks`,
`el.__currentTime`, `track.mode` — because that is where the `TextTrack` API is. So the wire runs:

```
JS  el.__publishCues()          — the showing tracks' active cues
 ↓  __setActiveCues(nodeId, json)
Rust ACTIVE_CUES  (dom_bindings) — a thread-local, keyed by node
 ↓  manuk_js::active_cues()
     Page::caption_map()        — → manuk_paint::CaptionMap
 ↓
     caption_items(video_rect, cues) → Rect + Text display items
```

The last hop is the sanctioned channel the painter already uses for `images` and `z_index`: **a
NodeId-keyed side map**, resolved by the page layer, which is the layer that can see both sides.

`CueSettings`'s doc comment (tick 260) deferred pixel resolution to "a renderer that knows the video
box". `caption_items` **is** that renderer, and it is where `auto` finally has to mean something.

### Three things that are not details

**`ACTIVE_CUES` is STATE, not a queue.** Every other host bridge here (`PENDING_HISTORY`,
`PENDING_OPENS`) is drained by the host. A caption is on screen until it isn't; a paint that
*consumed* the cue set would show each caption for exactly one frame and then blank the picture.
The page overwrites a node's entry; the host reads without taking.

**An empty array must be sent.** It is how a cue leaves the screen. A bridge that only ever added
cues would burn the last caption of every video permanently into the frame.

**`hidden` is not `disabled`, and this is where it finally bites.** `activeCues` answers for a hidden
track — its cues are live, its `cuechange` still fires, so a page's own renderer keeps working — but
`hidden` means *exactly* "do not display this", and it is the mode a player sets **when it draws
captions itself**. So `__publishCues` filters on `mode === 'showing'`, and the `mode` setter publishes
**unconditionally**: flipping `showing`→`hidden` leaves `activeCues` identical, so the cue-diff
correctly sees no change and fires nothing — and the overlay would keep painting a caption the user
just turned off.

`VTTCue.line` also carries three things in one property — `'auto'`, a bare number (a **line count**,
possibly negative), or a `'%'`-suffixed string. `Number('10%')` is `NaN`; `parseFloat` on a line count
loses the distinction. Neither alone will do, and `line:0` reads correctly under both, which is what
lets the bug survive.

### RED probes — four, and one of them was VACUOUS

| probe | result |
|---|---|
| drop the caption emit from `push_group` | RED — "the active auto-line cue was not painted at all" |
| collapse `auto` to line 0 | RED — auto (21.6) not below `line:0` (21.6) |
| publish `hidden` tracks too | RED — "a `hidden` track still painted" |
| paint cues *before* the video | **GREEN — the assertion could not fail** |

The paint-order check was written against `DisplayItem::Image`, and **a `<video>` with no poster
decodes no bitmap**, so there was no Image item, the `if let Some(img_idx)` skipped the assertion
entirely, and it passed under a probe that painted every caption behind the frame. This is the
[[scripted-edit-silent-noop]] / vacuous-assertion class again, in its third distinct disguise across
three ticks: tick 260 caught a substring assertion that matched the bug it was hunting, and here a
conditional assertion whose condition was never true. **The fix is the same each time: make the thing
you are asserting about exist unconditionally.** The video now carries `background:#123456`, the item
is found by that exact colour (the captions emit `Rect`s too, so "the first Rect" would be wrong
again), and the reversal probe goes RED at "the caption paints at 1, BEHIND the video at 4".

Gate: `engine/page/tests/g_caption_paint.rs` (`G_CAPTION_PAINT`). `g_track_src`, `g_cue_change`,
`g_text_tracks` and `manuk-media`'s `vtt_captions` all still green.

### Residue

The caption arc is closed end-to-end: a `<track default>` on a plain `<video>` is fetched, parsed,
timed, placed and **drawn**. What remains is fidelity, not absence:

- **`vertical: rl/lr` is painted horizontally.** Recorded on `CaptionCue` rather than dropped, so the
  gap is visible; Japanese vertical subtitles are legible but wrongly laid out.
- **Text width is estimated, not shaped** (`chars × font_size × 0.5`) — the display list carries plain
  strings by design and shaping happens at raster time, so `align: end` and `size:` clipping are
  approximate. This is the same stub-metrics problem as [[ch-ex-unit-fontmetrics-lever]].
- **No cue box overlap avoidance** — two simultaneous cues with explicit equal `line` values collide.
- **`DisplayList::damage_since` over-damages `Text`** (a hardcoded 4096px-wide box), so a caption
  change repaints the row rather than the cue.

## Tick 262 — the browser finally asks for the movie, and something owns the clock

Six ticks of captions ended on a real join (261). This one closes the two that were still missing at
the **opposite** ends of the same pipeline, and both are the same shape as the caption bug: work that
was built, gated and correct, with nobody on either side of it.

### The front of the chain: `<video src>` was never requested

`Page::pending_image_urls` reads `<img src>` and — for a `<video>` — its **`poster`**. That is all.
So a plain `<video src="movie.mp4">` on a real page was not undecodable, not unsupported, not stalled:
it was **never fetched**. Every media test in the tree feeds bytes from `include_bytes!`, so demux,
AAC, H.264, the frame timeline and A/V sync were all green against fixtures the loader could never
have produced. `Page::pending_media_urls` is the missing producer.

**It returns `(NodeId, url)` pairs and the pair is the whole design.** Images are legitimately
answered by URL alone — `apply_images_by_url` re-walks the DOM and binds one decoded bitmap to every
node naming it, because a bitmap is immutable and shareable. **A playing video is not.** It carries a
position, so two `<video>` elements on one URL are two independent playbacks that may sit at
different times, which is exactly why `set_video_frame` was keyed by `NodeId` in the first place. The
host therefore has to be told which element it is fetching *for*, at request time, not at delivery.

**Source selection follows the spec's shape, and the asymmetry in `media_type_rejected` is the
point.** Sites list `<source type="video/webm">` before the MP4 and expect an MP4-only UA to walk
past the first one. Taking the first `<source>` unconditionally fetches a file that cannot decode
while a playable one sits two lines below — and the failure then surfaces as *a broken decoder*,
which is the misattribution that costs a tick. But the question the table answers is deliberately
**not** "do we support this type"; it is "are we **certain** we do not". Only a certain no is acted
on; an unknown or absent MIME is **attempted**, because the container sniffer and the decoder
downstream are the honest authorities. A wrong `no` is invisible (the video simply never loads); a
wrong `yes` costs one fetch that fails loudly. The table is kept as string policy in `manuk-page`
because naming `manuk-media`'s types would drag `openh264`'s C toolchain into all ~25 gate binaries
that link this crate — the isolation tick 236 established.

### The back of the chain: three clocks and no player

`FrameTimeline` indexes frames by presentation time (249), `Transport` holds a position, `AudioClock`
is master — and **nothing owned all three at once**. Every gate drove the parts by hand, so the tree
could demonstrate each step of playback and could not play. `VideoPlayer` is the owner a host holds.

Two decisions carry it. **The player picks its clock, not the caller.** MEDIA.md's rule is
audio-is-master, but most `<video>` on the open web is muted or has no audio track, and for those a
master clock that never ticks freezes the picture on frame one. So `tick(dt, Option<&AudioClock>)`
routes to `sync_to_audio` when there is a device and `advance` when there is not — one call that
cannot be got wrong by forgetting which case you are in, which is what happens when the choice is
left at the call site of two similarly-named methods. **And `frame()` answers while paused**, because
a paused video shows a picture; gating it on `is_playing` blanks the element on `pause()` and shows
nothing at all before the first `play()`.

The transport is armed from `FrameTimeline::duration()`, not the container's declared duration: a
partially-buffered stream has fewer frames than the header promises, and a transport that believes
the header runs the position off the end of what can be shown while `ended` never latches.

### RED probes: five, all fired

| probe | result |
|---|---|
| drop the `video`/`audio` arm from `pending_media_urls` | RED — "a `<video src>` must be requested" |
| take the first `<source>` unconditionally | RED — WebM fetched, MP4 below it never seen |
| invert `media_type_rejected` into an allow-list | RED — the unknown MIME silently stops loading |
| `frame()` returns `frames()[0]`, ignoring the transport | RED — "must show a DIFFERENT picture" |
| `tick` treats `None` as "no clock, do not move" | RED — the muted case freezes on frame one |
| `tick` calls `advance` *then* `sync_to_audio` | RED — position 0.1001, not the device's 0.1 |

The last one is the one worth keeping. Advance-then-sync ends up at audio's position on almost any
input, so the obvious assertion passes; it only fails against a `dt` **deliberately an order of
magnitude larger** than the audio advance. Asserting that the wall clock is *discarded* is a
different claim from asserting the result looks right, and only the first one catches a video clock
that stays partly authoritative — the state audio-is-master exists to forbid.

Gates: `engine/page/tests/g_media_urls.rs` (`G_MEDIA_URLS`), `engine/media/tests/g_video_player.rs`
(`G_VIDEO_PLAYER`). All of `manuk-media` (24 tests) and `g_video_frame`/`g_caption_paint` still green.

### Residue — stated plainly, because this is the caption trap again

**This does not yet play a video on screen.** Both ends now exist and meet in the middle, but the
**shell has no media handling at all** — no fetch of the URLs this produces, no per-frame tick, no
call into `set_video_frame` outside its own gate. That is the next tick and it is a shell tick, not
an engine one. Saying so here rather than claiming M6 is done is the direct lesson of the caption arc,
where six green gates shipped and the viewer saw nothing.

Also open: `MediaSource.isTypeSupported` still answers **false for everything** (`__mseCodecs` is
empty) even though MP4 + Constrained-Baseline H.264 + AAC now genuinely decode. That is honest *only*
until the shell can play them — populating the registry before a real `<video>` plays would be the
strictly worse lie the file's own comment warns about. Populate it in the same tick that lands
playback, never before. And `<audio src>` URLs are produced but there is no audio output path
(`cpal` is unbound), so audio elements resolve to a request nothing consumes yet.

## Tick 263 — the last link: a `<video>` on a real page now shows moving pictures

Tick 262 ended by stating its own residue plainly: *"this does not yet play a video on screen — the
shell has zero media handling."* This closes it. `shell/src/media.rs` is the driver, and with it the
chain runs end to end for the first time: `pending_media_urls` → `fetch_media_bytes` → `demux` →
`VideoPlayer` → `set_video_frame` → the painter's existing `blit_image`. Nothing new was invented in
the middle; the whole tick is the *joining*, which is what the previous eight media ticks kept
leaving out.

### The decoder lives in the shell, and only in the shell

`manuk-media` with `features = ["video"]` is a dependency of `manuk-shell` alone. That is the
deliberate consequence of tick 236's isolation and of `set_video_frame` taking raw RGBA rather than a
`manuk_media::video::Frame`: naming the media type in `manuk-page` would compile openh264's C into
all ~25 gate binaries that link that crate. The shell is one binary and the one place a real decode
has to happen. **Measured cost: 13.6s, once, then cached** — no warm-wall tax, which is the only
thing that would have made this trade refusable.

### Why a module and not ten lines in the event loop

Every interesting mistake here is in the joining — which element got which bytes, what happens when a
decode fails, whether the first frame is allowed through. Inline in the winit loop none of it is
reachable by a test, because a test cannot run winit. So the loop keeps only what needs a window (the
wall-clock delta, the repaint) and `MediaSet` holds everything that can be got wrong.

### Three decisions that are not details

**1. `Entry::published` is the frame the PAGE was given, not the player's position — and the gate
caught the bug that proves it matters.** The first implementation compared the player's frame before
and after the tick. That suppresses the **very first publish**: at that moment the player has not
moved (nothing has advanced yet) while the page holds no picture at all, so the driver reported "no
change" and the element stayed blank forever. The question is never *did the player move*; it is
*does the screen differ from what the decoder now says it should be*, and only a record of what was
**sent** answers that. It is also what keeps the driver correct across a re-layout that dropped the
image map, where the player is mid-stream and the screen is blank.

**2. A failed decode is REMEMBERED.** `players` stores `Option<Entry>`, and a `None` means *tried and
failed*, distinct from *never tried*. Leaving the map empty on failure means the fetch side sees no
entry, re-requests the file, fails again, and the browser busy-loops for as long as the page is open
— which from outside is indistinguishable from a slow network. Exactly the storm `image_by_url`'s
own `Option` exists to stop.

**3. `advance_media()` runs BEFORE `needs_paint` is read.** A playing video is what decides whether
the frame owes a paint, so publishing after that check would show every frame one redraw late and
drop the last frame of every video entirely.

Navigation clears the set at both `nav_gen += 1` sites: the players are keyed by `NodeId` into the
outgoing DOM, and kept across a navigation they would hand the next page's nodes the previous page's
video.

### RED probes: three, all fired

| probe | result |
|---|---|
| drop the `set_video_frame` call, keep everything else | RED — "a decoded frame must change what is PAINTED" |
| remove the `published` guard, always report a repaint | RED — a zero delta reported a repaint it did not owe |
| forget failed decodes instead of recording them | RED — `has()` stays false, the fetch side re-asks forever |

**The gate asserts through the PAINT PATH, not the driver's own state.** `painted()` renders the page
and compares canvas bytes, and every claim is *the picture changed* against a `blank` baseline taken
before any frame exists — never *a picture exists*, which is unfalsifiable. Reading the frame back off
the player would assert that the code believes it published something. Six caption ticks were green
on exactly that belief while the viewer saw nothing.

### Residue

- **Whole-file buffering.** `fetch_media_bytes` downloads the entire resource before one frame
  decodes — correct for the short files this can play, an OOM on a feature-length one. Real delivery
  is `Range` requests against a progressive buffer, which is the machinery MSE's `SourceBuffer`
  exists to feed. The demuxer already reports `DemuxError::Incomplete`, so the seam is open.
- **Autoplay, unconditionally.** Nothing routes a click to `play()` yet, so a player that waited
  would be a video that can never start. This becomes conditional on the `autoplay` attribute the
  moment controls (M7) land — one line in `MediaSet::load`.
- **No audio.** `cpal` is unbound, so `advance` passes `None` as the clock and the wall-clock
  fallback is correct rather than a shortcut. `<audio src>` URLs are produced and fetched but nothing
  consumes them.
- **`MediaSource.isTypeSupported` still answers false for everything.** `__mseCodecs` is empty. With
  playback now genuinely working for MP4 + Constrained-Baseline H.264, populating it is finally
  honest — and it is the next media tick rather than this one, because a registry claim should land
  with the gate that proves the claim.

## Tick 264 — the honest "no" that became a lie

`canPlayType` returned `''` for every type and `play()` returned a **rejected** promise. Both were
scrupulously correct when they were written — the prelude's own comment says so: *"`''` is the
spec's 'no'. `'probably'`/`'maybe'` are the only other answers, and both would be lies."*

Tick 263 made them lies in the other direction. A plain `<video src="movie.mp4">` carrying
Constrained-Baseline H.264 now fetches, decodes and plays on screen — and the browser was still
telling every page that asked that it could not. **A site that politely feature-detects was hiding a
player that would have worked** and showing its "your browser cannot play this" fallback instead.
That is the failure mode the original stub existed to prevent, arrived at from the opposite side.

**An honest answer is not a fixed answer.** This is the general lesson and it is worth naming: a
capability stub that hard-codes "no" is honest exactly as long as the capability is absent, and it
is the *only place in the tree that knows the answer changed*. Nothing fails when it goes stale —
no test breaks, no gate reddens, the browser simply under-reports itself forever. The three ticks
before this one all closed a variant of the same shape (built, correct, joined to nothing); this is
its fourth: **built, correct, joined — and still announcing the old state of the world.**

### The three answers, and why the distinction is real

| type | answer | why |
|---|---|---|
| `video/mp4; codecs="avc1.42E01E, mp4a.40.2"` | `probably` | codecs NAMED and we have them |
| `video/mp4` | `maybe` | container we read, codec unstated — cannot be promised |
| `video/mp4; codecs="avc1.640028"` | `''` | High profile; openh264 is Constrained Baseline only |
| `video/webm; codecs="vp9"` | `''` | no demuxer, no decoder |

`'probably'` for a bare `video/mp4` would be the same lie in reverse: that container carries HEVC
and High-profile H.264 too, and neither decodes here. The profile lives in the two hex digits after
`avc1.` — `42` plays, `4d` (Main) and `64` (High) do not, and that is most of the real web.

`play()` now resolves and flips `paused`. Which surfaced a second bug: `paused` was defined with
`ro()` — **getter-only** — so `el.paused = false` is a silent no-op in sloppy mode. Every player
would have painted a play button over a running video. It is now backed by a real flag.

### RED probes: three, all fired

| probe | result |
|---|---|
| answer `probably` for a bare container | RED — `bare:false` |
| drop the `avc1.42` profile check | RED — `nohigh:false` (High profile claimed as playable) |
| restore `ro('paused', true)` | RED — `playing:false` |

Probe 3 is worth keeping. Under the broken getter-only property **`repaused:true` stayed GREEN**,
because a getter that always returns `true` satisfies "pause() left it paused" perfectly. Only the
`playing` assertion catches it. An assertion that a value is what it already was is not an
assertion — the fifth appearance of the vacuous-assertion class in five ticks.

### Residue — one incoherence, deliberately not fixed here

`el.error` is still eagerly `MediaError(4)` (`MEDIA_ERR_SRC_NOT_SUPPORTED`). For a Baseline MP4 that
now plays, that is inconsistent with `canPlayType` saying `probably`, and a player that checks
`error` before anything else will still give up. **It was left alone on purpose, because fixing it
naively trades one honesty for another:** setting `error` to the spec-initial `null` would mean a
bare `<video src="x.webm">` with no `type` attribute reports no error at all and simply hangs, where
today it reports 4 immediately and the site shows its fallback. That is a regression on the
honest-failure axis, and the ratchet does not trade. The real fix is a **shell→JS bridge that reports
the actual decode outcome** — the shell already knows (`MediaSet` records a known-failed decode);
nothing tells the page. That is the next tick, and it makes `error` truthful in both directions
instead of picking which half to be wrong about.

`MediaSource.isTypeSupported` also still answers `false` for everything, and that one is **still
correct**: MSE's `appendBuffer` accepts segments that nothing drives into the decoder, so claiming
support would make every adaptive player append forever against a stall. The distinction is exact —
`canPlayType` answers for `<video src>`, which works; `isTypeSupported` answers for MSE, which does
not yet. Two questions, two different truths, and conflating them is how a player ends up wedged.

## Tick 265 — the outcome bridge: `video.error` stops guessing

Tick 264 closed with a stated incoherence: `canPlayType` answered `'probably'` for Baseline MP4 while
`el.error` was still eagerly `MediaError(4)` on every media element. A player that checks `error`
first — and most do, because it is the cheapest test — gave up on video that was about to play.

**The reason it was left for its own tick is the interesting part: neither fixed value is honest.**

| default | what it gets right | what it breaks |
|---|---|---|
| eager `MediaError(4)` | undecodable media shows a fallback | abandons video that works |
| spec-initial `null` | playable video proceeds | undecodable media shows a **dead player**, forever |

Picking either is choosing which half to be wrong about, and swapping one for the other would have
been a capability bought with an honesty regression — the trade the ratchet refuses. **The only
honest answer is the real one, and the host is the only layer that has it.** The shell fetches the
bytes and knows whether they decoded; `MediaSet` was already recording exactly that. Nothing told
the page. `Page::set_media_outcome(node, ok)` → `el.__setOutcome(ok)` is that report arriving.

So the default *is* now spec-initial `null` — correct in the spec's own terms, because no load has
been **attempted** — and it stops being a guess the moment the host reports. On success: `error`
null, `readyState` HAVE_ENOUGH_DATA, `networkState` IDLE. On failure: `MediaError(4)`, HAVE_NOTHING,
NETWORK_NO_SOURCE. Both fire their events (`loadedmetadata`/`loadeddata`/`canplay`, or `error`),
because a state change no event announces is a state change no player notices — they bind
`onerror`/`oncanplay` rather than polling.

**A failed fetch reports too, and that is not a detail.** The obvious `continue` on a 404 leaves the
element at `error === null` forever, which reads to every player as *still loading* — so a missing
video file hangs the fallback it is supposed to trigger. The fetch failure now travels as empty
bytes, which fail to decode and arrive as a real error.

### RED probes: three, all fired

| probe | result |
|---|---|
| make `set_media_outcome` a no-op | RED — `null` where `4` was owed (the two halves never joined) |
| success path does not clear `err` | RED — a recovered element stays permanently errored |
| restore the eager `MediaError(4)` | RED — `4` before any load was attempted |

Probe 1 is the one the gate exists for. The JS half is gated in the conformance suite and the Rust
half in `g_media_outcome_bridge`; **without a gate that crosses the boundary, both stay green while
no real page ever hears a word** — which is precisely the built-and-never-joined family that ticks
261-264 each closed one variant of.

### Note: the bridge assertion does NOT live in the shell gate

It was written there first and moved. `shell/src/media.rs`'s test is a unit test in a bin crate,
co-running with 58 others in one process, and mozjs's teardown crashes when a leaked runtime is
co-run — the reason `js_conformance_suite` is `#[ignore]`d and launched in isolation. A JS-evaluating
assertion there would have been a SIGSEGV at process exit, taking the whole shell suite (and the
wall) with it. The shell gate stays pure Rust; the JS crossing is gated in
`engine/page/tests/g_media_urls.rs`, which is its own test binary.

### Residue

`isTypeSupported` still answers `false` for everything, still correctly — it answers for MSE, where
`appendBuffer` accepts segments nothing drives into a decoder. Whole-file buffering, unconditional
autoplay and the absent audio device are unchanged from tick 263. `readyState` jumps straight to
HAVE_ENOUGH_DATA rather than climbing through HAVE_METADATA as bytes arrive, which is honest for a
whole-file fetch and becomes wrong the moment ranged fetching lands.

## Tick 349 — the MSE playback JOIN: appended bytes reach the decoder

The adaptive-streaming class had every piece and no path between them: `appendBuffer` accumulated
real bytes (`__bin`), `__mseDemux` populated `buffered` from them, the shell's `MediaSet` could
decode+drive Baseline H.264 — and an MSE-attached `<video>` stayed a dead player forever, because
its `src` is a `blob:` URL that `pending_media_urls`→`fetch_media_bytes` can never serve. The only
copy of the media lives *inside the page*.

### The channel

`SourceBuffer.__demux` (each settled append that demuxed a **video** track) →
`__msePublish(nodeId, __bin)` [one-char-per-byte, same convention as `__mseDemux`] →
`dom_bindings::PENDING_MSE_STREAMS` (thread-local queue, clipboard/postMessage shape) →
`manuk_js::take_mse_streams()` → `Page::take_mse_media()` (coalesces to the NEWEST stream per
node — ten appends between host visits = one decode, not ten) → `gui::advance_media` drains →
`MediaSet::load_mse`.

The FULL stream is published each time, never a delta: an fMP4 decoder needs the init segment plus
every fragment as one contiguous buffer (`FrameTimeline::decode` takes the whole thing).

### `load_mse` is deliberately not `load`

Two of `load`'s assumptions invert for MSE. (1) The stream GROWS — a re-publish must not restart
playback, so transport position + play/pause state carry across the re-decode (seek into the new,
longer timeline). (2) A failed decode is RETRIED, not remembered — an init-segment-only buffer is
the NORMAL first state of every MSE session; the progressive path's "known failure, never
re-requested" rule would kill every real session at its first append. No fetch-storm is possible
in exchange: this path is publish-driven, never poll-driven.

### The registry now tells the truth (and only the truth)

`canDecode` (feeding both `isTypeSupported` and `addSourceBuffer`) gained a built-in matcher for
exactly what the tree genuinely plays end-to-end: MP4 container, `avc1.42xxxx` (Baseline only —
the profile byte, same refusal as `video::can_decode`) and `mp4a.40.*` (AAC). WebM/VP9/AV1 stay
`false` — no demuxer, no decoder, and a YES without one steers a player onto a path that hangs.
The `__mseCodecs` push-registry is untouched (gates use it).

### G_MSE_JOIN (shell suite — which IS in the verify wall, unlike the older media gates)

Drives the full dance in a real scripted page against the real `bear-av-baseline_frag.mp4`:
`isTypeSupported:true` → `addSourceBuffer` → `appendBuffer` → publish → byte-for-byte fidelity
across the JS boundary → decode → `painted()` changes → re-publish resumes (frame equals the
pre-reload frame, not frame 0) → init-only prefix fails then retries. RED-proven both directions:
deleting the `__msePublish` call fails at "exactly one stream" (the silent dead player); reverting
the `canDecode` matcher fails at `its:true` with `THREW-open:NotSupportedError` (today's shipped
behaviour). Restored byte-for-byte after each probe.

**The old note "a JS-evaluating assertion in the shell unit binary would SIGSEGV at exit" no
longer holds** — measured twice this tick: full suite, exit 0, no signal. The clean-exit work
(`G_CLEAN_EXIT`, process-wide `JS_ShutDown` discipline) landed since that note was written.

### Residue, honestly

ABR quality switching (no `SourceBuffer.remove`-driven eviction pressure, no bandwidth estimate),
High/Main-profile H.264 (the codec ladder's M5+ rung: cros-codecs/VAAPI or the ffmpeg-next
feature-gate), audio OUTPUT (decoded PCM exists, `cpal` unbound — gate on PCM, never on a sound
card), and background-tab drains (the harvest rides `advance_media`, which only the foreground
redraw path calls).

## Tick 350 — audio OUTPUT: the device end, and why the gate never listens

The last dead organ in the A/V-file pipeline. AAC decoded to sample-exact PCM since M4 (tick 235)
and the tick-349 join put appended streams through the decoder — but nothing on the box ever
consumed the PCM, so every video played mute. `cpal` (BORROWED, 0.17) is now the device;
`shell/src/audio.rs` is the split that keeps it gateable.

### The pump/device split IS the gate design

`AudioFeed` (the pump) is pure arithmetic: decoded interleaved PCM + a cursor, filled into
whatever chunk sizes the caller asks for. `AudioOut` (the device) is a `cpal` output stream whose
real-time callback locks the shared `Arc<Mutex<AudioFeed>>` and calls `fill`. Everything that can
be got wrong — a sample dropped at a chunk boundary, a cursor that creeps while paused, a restart
on an MSE re-decode — lives in the pump, where `G_AUDIO_PUMP` drives it against the real fixture's
decode with NO device. The observer's standing rule (tick 264) is load-bearing here: **gate on
decoded-PCM correctness, never audible playback** — a gate that needs a working sound card
false-REDs on every headless box. `AudioOut::open` returning `None` (no hardware) is the normal
headless case, probed once per page, and is a silently-playing video rather than an error.

### Three contracts the gates pin

- **Silence is written, not assumed.** Every non-delivering path (paused / exhausted / poisoned
  lock) must `fill(0.0)` the WHOLE buffer — the device plays whatever is in it, and an untouched
  buffer replays the previous callback as a stutter-loop. The gate pre-fouls buffers with NaN and
  asserts they come back zeroed.
- **The cursor lands EXACTLY.** First run of the gate caught its own hole: advancing by
  `out.len()` instead of the copied count corrupts nothing mid-stream (full chunks are equal) and
  only overshoots at the tail — invisible to the byte-exact concatenation check, caught only by
  `cursor == samples.len()` after the drain. A green that could not go red measured nothing.
- **The Arc survives the MSE grow.** The device captured its feed clone at open time. `load_mse`
  therefore mutates the carried feed in place (`replace_pcm`: new PCM, cursor kept, clamped if
  shorter) — a fresh Arc would leave the stream pulling from an orphan and the audio dies on the
  first append. Only `Arc::ptr_eq` can see this; `G_AUDIO_JOIN` asserts it.

### Feature-lane discipline (the wall cares)

`dep:cpal` rides the shell's `gui` feature — the `--no-default-features` headless check never
compiles ALSA bindings. `manuk-media` gains `audio` in the SHELL's dep only (joining `video`
there): the ~25 manuk-page gate binaries build `manuk-media` through `manuk-js` with
`default-features = false`, so symphonia stays out of their link exactly as the M4 isolation
established.

### Residue, honestly

~~A/V sync is still wall-clock~~ — closed by tick 351 (below). No volume/`muted` plumbing into
the feed; one output stream binds the FIRST audio-carrying element (mixing is a mixer's job);
non-AAC audio still refused by name.

## Tick 351 — A/V master-slave sync: the device clock owns time

The wire the tick-350 residue named: `MediaSet::advance` passed `None` for the audio clock, so on
a box with sound the picture ran on the wall clock while the device ran on its own crystal — two
clocks that visibly part company on any long play (the lip-sync class; invisible in every short
test, guaranteed at scale). Every piece already existed: `Transport::sync_to_audio` SNAPS (t250),
`VideoPlayer::tick(dt, Option<&AudioClock>)` routes to it, `AudioFeed::position_seconds()` is the
sample-exact device cursor (t350). Tick 351 is the join plus its two honesty rules.

### Mastery follows the DEVICE, not the existence of a feed

`gui::advance_media` hands `MediaSet::advance` the feed the output stream is actually consuming
(`AudioOut::feed()`, captured at open). Inside `advance`, an entry is slaved **only** when its
own feed is that one by `Arc::ptr_eq` — the same identity discipline `G_AUDIO_JOIN` pins on the
grow cycle, and for the same reason read in the other direction: a feed the device is NOT pulling
from has a motionless cursor, and a motionless master would freeze the picture on frame N
forever. The slave clock is built per frame: `AudioClock::new(rate)` + `seek(position_seconds())`
— exact, since the cursor is frame-integral.

### Two hand-backs to the wall, both load-bearing

- **No device** (`master: None`): headless box, no sound hardware, no audio track — the wall
  clock is the honest fallback and behaviour is byte-for-byte what it was before the device
  existed. This is why the gate runs headless without a special case.
- **Exhausted or paused master**: an audio track shorter than its video would otherwise pin the
  transport to the end of the sound and freeze the picture's tail. When the master stops moving,
  `tick` gets `None` and the wall resumes from wherever the snap left the position.

### G_AV_MASTER (shell suite = IN the verify wall) — each claim RED-proven by edit

1. **audio is master, the wall's lie ignored** — with the device-bound feed consumed to T, an
   absurd wall delta lands the transport exactly on T. RED: pass `None` inside `advance` (the
   pre-351 wire) — every OTHER media gate stays green, which is the point.
2. **identity, not availability** — an imposter feed (same PCM, wrong Arc) does not govern. RED:
   drop the `Arc::ptr_eq` guard.
3. **exhaustion hands back** — truncate the master's PCM at its cursor; the tail still advances
   by dt. RED: drop the `exhausted()` check — the position pins to the audio's end.

## Tick 352 — `muted` reaches the device: silent consumption, never pause

`<video autoplay muted>` is THE autoplay pattern of the real web (Chrome only permits autoplay
WITH sound when muted), so from the moment the device landed, ignoring the attribute meant quiet
pages blast audio here. `MediaSet::advance` re-reads the element's `muted` content attribute
every frame (so `setAttribute`/`removeAttribute` takes effect live) into `AudioFeed::muted`.

The design point: a muted `fill` **consumes at full rate and delivers zeros** — the cursor
advances exactly as if audible. Mute-as-pause fails twice: the feed stops being a valid A/V
master (t351 hands a non-moving master back to the wall), and unmute resumes STALE audio
desynced by the whole muted interval. With silent consumption the clock never stops and unmute
lands on the exact sample the silence reached. G_MUTED_OUT RED-proofs: delete the DOM sync
(both videos play loud), mute-as-pause (the clock freezes), keep the copy under mute (the
pre-fouled buffer catches the leak).

Residue, honestly: `volume` and the live `.muted` IDL property have NO content attribute — they
need a JS live-property channel to the host (follow-on, not smuggled in half-built).

## Tick 353 — AV1 decode: re_rav1d behind the M5 trait

The codec the web is moving to, decoded in memory-safe Rust: `re_rav1d` 0.1.3 through its own
safe `dav1d` module (a fork of dav1d-rs; upstream `rav1d` is a C-ABI drop-in with no Rust API —
MEDIA.md trap #3). `default-features = false` keeps nasm out of the build; `bitdepth_8` only
(what the web serves). The `av1` feature implies `video` and stays out of every js/page gate
lane — the honest-registry rule is enforced at compile time: `can_decode_video` answers yes to
`av01.*` ONLY under the feature, so a lane without the decoder keeps saying no.

Structure: `Av1Decoder` behind `VideoDecoder`; `decoder_for` ladder in playback.rs picks by
codec string (fall-through keeps H264's refusal wording for unknown codecs); the trait gained a
defaulted `finish()` because dav1d is a QUEUE — pictures can arrive after their sample, and the
timestamp rides THROUGH the decoder (microseconds in `send_data`, back out on the picture) so
pts-by-call-order conflation is impossible. Conversion is BT.601 limited I420/I422/I444/I400 →
RGBA.

**The archaeology, one variable at a time** (the first version failed 'no sample produced a
frame' and the obvious fix — rerun's `max_frame_delay(1)` — was NOT the cause): under DEFAULT
settings dav1d delays the picture past the last `decode_sample` drain, and the original
`finish()` called `flush()` first — **dav1d's flush is a seek-reset that DISCARDS pending
pictures**, so the tail (here: the whole 1-frame stream) silently vanished. Reproduced exactly:
default+flush FAILS, default+drain-only PASSES, delay=1 makes pictures synchronous either way.
Shipped: delay=1 (browser latency + the MSE grow cycle wants same-call pictures) AND drain-only
finish — doubly safe, each on its own merits.

RED ledger: U/V swap → yellow decodes as cyan `[47,255,255]`, quadrant assert fails; the
flush-discard pair above; av1C config-send is NOT RED-provable with this fixture (its keyframe
carries its own sequence header) — noted in the module, kept per AV1-ISOBMFF §2.3.

Fixture: `four-colors-av1.mp4` from Chromium test data (BSD-3, provenance in tests/data/README
per the t235 steer: test DATA with attribution, CODE never).

## Tick 354 — AV1 ships: the shell lane and the three registries flip together

The organ (t353) reaches users only when the shell's `manuk-media` features include `av1` — and
the moment it does, three honesty registries that said "AV1: certain no" become lies in the
other direction. All flipped in this tick, per the t349 organ+registry rule: `mse_js`
`canDecode` (isTypeSupported), `canPlayType`'s refuse-list, and `media_type_rejected`'s
certain-no list (`<source type>` selection). WebM/VP9 stay refused — genuinely absent.

Gates: G_AV1_DRIVE (four-colors AV1 through MediaSet CHANGES what is painted; an av01
`<source>` is requested not skipped) + the JS registry claims folded into `g_mse_join`'s page —
ONE JS test per shell binary (two mozjs contexts in one test process abort on thread-local
teardown; the t262 rule re-confirmed live when a second `_sm` test was added and the suite
aborted).

**Two traps caught live, both worth keeping:**
1. **The vacuous substring claim.** The gate asserted `record.contains("av1:true")` — which the
   `cpt-av1:true` entry satisfies as a SUBSTRING, so deleting the MSE arm left the gate green.
   Caught by a tripwire (force-fail with an impossible claim to print the record). Rule: a
   record claim label must never be a substring of another record entry.
2. **Stale-binary false-green during RED runs** was the first suspicion and was WRONG — the
   binary rebuilt fine; the vacuous claim was the whole story. Probe the assertion before
   blaming the toolchain.

## Tick 355 — AVIF stills: the hero-image hole, closed in the shell lane

An AVIF is an AV1 keyframe in a HEIF box; both halves borrowed (`avif-parse` 1.4 walks the
container, the t353 `re_rav1d` instance decodes). The design point is WHERE it lives: the
obvious home — next to `image::load_from_memory` in manuk-page — is exactly forbidden, because
every gate binary links manuk-page and the decoder-isolation rule keeps rav1d out of them. So
the seam is `fetch_image_urls_with_raw` (bytes the page cannot decode come back RAW instead of
dropped) and the SHELL decodes (`decode_raw_images`: sniff ftyp-avif/avis → `decode_avif` →
`DecodedImage`), merging into the same map `apply_images_by_url` already takes — off the UI
thread, in the fetch task.

G_AVIF_PAINT (shell suite = IN the wall): the solid-red Blink 8bpc fixture decodes RED pixels
(a U/V swap paints blue, a range error washes grey) AND changes what a real page paints; the
10bpc twin is refused gracefully by the `bitdepth_8` build (empty map — never a panic, never a
wrong picture); non-AVIF bytes are sniff-skipped. RED-proven: insert-drop (the silent vanish)
and sniff-false, both watched fail.

~~Honest residue: alpha renders opaque~~ — composited by tick 368 (below); 10/12-bit refused;
`data:`-URL AVIF in headless page loads stays undecoded (the isolation rule cuts both ways).

### Tick 368 — alpha composites

The aux item is a MONOCHROME AV1 picture whose Y plane IS the mask — decoded through the same
dav1d path but deliberately NOT through `frame_from`: the YUV color matrix would rescale the very
numbers the mask needs. Straight alpha is delivered (the paint path's src-over expects it;
premultiplied color is un-multiplied per the container flag). Dimension mismatch → opaque
fallback, never a scale and never a crash on hostile input.

**The fixture trap, recorded:** the Blink `alpha-mask-*` fixtures ARE masks — monochrome
primaries with `alpha_item=None` — so a gate on one can never see compositing and reads as "the
code is broken." A 10-line avif-parse probe harness (`primary=49 alpha=None`) named the real
problem in one run; `red-with-alpha-8bpc.avif` is the fixture with an actual aux item. Probe the
FIXTURE before blaming the code — the same discipline as measuring boxes before theorizing.

## Tick 360 — the live media-IDL channel: .muted and .volume reach the device

`v.muted = true` / `v.volume = 0.3` are what a mute button and a volume slider actually execute —
and they wrote a dead data property while the device played on (honest at t264, a lie since t350).
One channel in the proven host-queue shape fixes the class: media-element volume/muted/playbackRate
become publishing ACCESSORS (`__mediaProp(nodeId, name, value)` native → thread-local →
`Page::take_media_props`, coalesced to the last write per (node, prop) — a dragged slider is one
gain change, not ten → `MediaSet::apply_prop` in the gui drain).

Semantics pinned by G_IDL_FEED: the IDL property, once set, IS the live state and the `muted`
attribute is only the default (unmute buttons work on `<video muted>`); `.volume` is a
device-boundary gain (re-clamped there: >1 clips, negative inverts phase) multiplied into
delivered samples only — the mute/pause/exhaustion silence contract is upstream of gain and never
scaled. Props may arrive BEFORE the bytes (players set `.muted` at construction), so overrides
key by node independently of the player entry. `playbackRate` is carried but deliberately NOT
applied — its transport/mastery interplay is its own tick; until then the property stays
stored-inert exactly as before, no new claim.

RED ledger: attribute-always-wins (unmute impossible), gain-multiply dropped (slider moves,
loudness doesn't), publish deleted (`got []` — the stored-but-silent dead property, the exact
pre-tick state).

## Tick 361 — playbackRate applies: scaled time, honest mute, and who owns the clock at 2x

Rung 1 of the surface-audit-#9 ladder. `Transport` carries `rate` (clamped 0..16 — 0 is the
spec's playing-but-frozen, negatives refused, 16x bounds hostile fast-forward); `advance` scales
`dt * rate` on the WALL path only. The t360 channel applies it live per frame.

The two consequences are the tick's substance, both gated in G_RATE:
- **Mastery refusal at rate≠1.** The device consumes at 1x, so slaving would pin the picture to
  1x while claiming 2x. The scaled wall governs; on rate→1 the snap back to the device position
  is CORRECT — the audio is where the sound is.
- **The chipmunk rule.** No time-stretch exists yet, so rate≠1 MUTES regardless of IDL/attribute
  state — pitch-shifted audio is the defect a user hears instantly; silent scaled video is
  degraded and honest. Rung 2 (WSOLA-class time-stretch, the actual audible-podcast case) is the
  named residue.

RED ledger: scaling dropped (2x plays at 1x), chipmunk rule dropped (1x-pitch audio under a 2x
picture), mastery refusal dropped (the device pins a 2x transport to 1x).

## Tick 362 — MP3 stream decode: the podcast organ (join pending)

`<audio src="episode.mp3">` is a RAW STREAM — no MP4 container, no `Track`, so the re_mp4 path
can never reach it. `decode_audio_stream` (engine/media/src/audio.rs) is the stream seam:
symphonia's probe finds the format (mp3+mpa features added — MIT, patents expired), its packet
loop replaces the sample table, the damaged-packet rule matches `decode_track` (drop the frame,
keep the stream). `sniff_mpeg_audio` (ID3v2 tag or MPEG sync word) is the fetcher's cheap
routing question. The same probe seam serves FLAC/Ogg when their features turn on.

Gate `mp3_decode` asserts the CLOCK, not activity: the 10-second Chromium fixture must decode to
~10s of frames (RED: truncating at 40 packets → 1.07s, caught), the ID3v2-with-embedded-PNG
fixture is probed PAST (the tag must never parse as sync), garbage is a named refusal.

~~AV1-style decomposition applies: this is the ORGAN; the shell join + registry flip land next.~~
Joined by tick 363 (below).

## Tick 363 — the MP3 join: `<audio>` plays, audio-only entries exist

`Entry.player` became `Option<VideoPlayer>`: `None` is an AUDIO-ONLY stream, where the feed
itself is the playhead — the device consumes it, `position_seconds` reports it, `exhausted` is
`ended`; there is no transport to slave and no frame to publish (an `<audio>` must not paint —
asserted). `load` falls back `sniff_mpeg_audio` → `decode_audio_stream` when MP4 demux fails.
The entire live-property machinery applies unchanged — IDL mute/volume land on audio-only feeds,
and the chipmunk rule derives from the requested rate (no transport to consult), so 1.5x podcast
without time-stretch mutes honestly. `canPlayType('audio/mpeg'|'audio/mp3')` → 'probably' in the
same tick (mp3 left the refuse regex); MSE's registry stays false for mpeg audio — not an MSE
container claim.

RED ledger: stream fallback deleted (the silent-podcast state — MP4 demux fails, recorded dead,
suite green), canPlayType arm deleted (cpt-mpeg:false).

## Tick 364 — FLAC + Ogg/Vorbis through the seam; Opus refused honestly

Three symphonia features (flac/vorbis/ogg), zero new decode code — the t362 probe seam routes
them. `sniff_audio_stream` widens the shell fallback (fLaC / OggS; the sniff only routes, the
probe is the authority — which is why Opus-in-Ogg SNIFFS yes and then refuses downstream as a
named error). Registry nuance worth keeping: a bare `audio/ogg` answers exactly **'maybe'** —
the container is readable but an Ogg can hold Opus, which has no decoder here; `codecs="vorbis"`
earns 'probably', `codecs="opus"` stays ''. Ogg left `media_type_rejected`'s certain-no list
(only a CERTAIN no is acted on); webm/matroska remain. Gates: stream_audio_formats (engine —
FLAC/Vorbis decode to their own shape on the clock, Opus is a named Err) + FLAC/Vorbis/Opus
load claims in G_MP3_DRIVE + four cpt claims in g_mse_join.

RED ledger: flac canPlayType arm reverted (cpt-flac:false), sniff narrowed to mpeg (FLAC load
dies while the suite stays green — the silent-vanish class again).

### Tick 370 — the mixer: two playing elements, both audible

`mix_into` (pure, device-free — the t350 split lets the gate drive it headlessly): sum every
config-matching feed into the buffer, hard-clamped to ±1. Feeds whose rate/channels mismatch the
stream config are SKIPPED — pulling 48k samples at a 44.1k device is a pitch shift misread as
playback; cross-rate mixing needs a resampler (named residue). Mastery generalized: with a mixer
EVERY contained feed is device-consumed, so `MediaSet::advance`'s master parameter became the
mixer SET and an entry slaves to its own feed iff the set holds it. The GUI adds each new feed via
`AudioOut::add` (identity-deduped, config-checked).

RED ledger: first-feed-wins (the exact pre-tick state), clamp dropped (0.8+0.8 → 1.6 — proven
with SYNTHETIC loud streams after the real fixture proved too quiet to clip; a clamp claim no
input can trigger is a green that cannot go red), mismatch check dropped (the pitch-shift
misread).

### Tick 375 — the mixer resamples

Rate-mismatched feeds now join the mix: linear interpolation between source neighbours, pulling
`ceil(out_frames * src_rate / dev_rate) + 1` source frames per callback. Policy arithmetic (the
presentation-clock precedent), speech/effects-grade — windowed-sinc is the named quality rung if
music artifacts surface. Two contracts gated: a CONSTANT stream resamples to the same constant
(interpolation may not invent wobble), and the source cursor advances at the SOURCE's own rate —
which is what mastery reads, so consuming at the device rate (the pitch shift t370's skip
prevented) now fails the gate rather than shipping. Channel-count mismatch stays skipped.

### Tick 369 — WAV rung

Same seam, two more symphonia features (wav+pcm). The sniff nuance worth keeping: RIFF alone is
NOT audio — AVI and WebP are RIFF too — so the 12-byte check requires the WAVE form type, and the
gate asserts an AVI-shaped RIFF does NOT route to the audio probe. canPlayType audio/wav|x-wav|
wave → 'probably'. RED: wav arm reverted → cpt-wav:false.

## A fragment on an image URL meant NO IMAGE AT ALL (t1061)

`background-image: url("icons.svg#icon-home")` is the SVG sprite idiom — one file, a fragment naming
the piece you want. A fragment identifies a part of a resource **after** it has been retrieved
(RFC 3986 §3.5) and is never handed to the transport. Ours went straight into `std::fs::read` as the
literal filename `icons.svg#icon-home`, which does not exist.

```text
                                             Chrome    before      after
   url(a.svg)                     no fragment  200x200   200x200    200x200   <- CONTROL
   url(a.svg#icon-home)                        200x200   NO IMAGE   200x200
   url(a.svg#xywh=100,100,100,100)             100x100   NO IMAGE   100x100
   url(a.svg#xywh=pixel:100,100,100,100)       100x100   NO IMAGE   100x100
   url(a.svg#xywh=percent:50,50,50,50)         100x100   NO IMAGE   100x100
   url(a.svg#xywh=0,0,400,400)      clamped    200x200   NO IMAGE   200x200
   url(a.svg#xywh=100,100,-100,100) invalid    200x200   NO IMAGE   200x200
```

**Seven of eight rows were NO IMAGE, not a wrong crop**, and the reach is every fragment — not only
the spatial ones. The `http(s)` arm was already correct, because `manuk_net` parses with the `url`
crate whose request target excludes the fragment; this was the `file` arm alone, which is why no page
gate had caught it.

The second half, once the bytes arrive: a spatial media fragment makes **the selected region the
image**, natural size and all. That is what makes a sprite sheet draw one cell 1:1 instead of a
corner of the whole sheet. `pixel:` is the default unit, `percent:` resolves against the natural
size, an overflowing region is **clamped**, a non-positive extent is **discarded**, and `&`-separated
pairs let the last *valid* one win.

### The mutation that came back green

The obvious assertion — *"a negative width yields the whole image"* — does **not** distinguish
discarding an invalid fragment from clamping it: clamping a negative extent also collapses the region
to nothing and falls back to the whole image. Deleting the `w <= 0` guard left the gate GREEN. The
row that separates them is `#xywh=100,100,100,100&xywh=0,0,-50,50`: discard the invalid pair and the
earlier **valid** one wins (100x100); accept it and it collapses (200x200).

### The honest headline: the tests that aimed the tick cannot see the fix

`svg/linking` is **4 passed / 26 failed before and after.** Tracing the URL that reaches the decoder
during a reftest run prints exactly one line — `inline.svg` — because the reftest runner never runs
the background-image subresource pass, so an external `background-image: url(*.svg)` is never fetched
at all.

> **THE TEST THAT POINTS AT A DEFECT IS NOT NECESSARILY A TEST THAT CAN SEE THE FIX.** t1059 was the
> same lesson from the other side: there the instrument was *wrong* where the product was right, here
> it is *blind* to a path the product has. Both times the check that settled it was the same — run
> the fixture through the live path and look at what the code actually receives.

## W7.H5 — the human view never fetched a CSS `url()` background (2026-12-07)

Same shape as `<video src>` above, one more producer missing. The window builds its page with zero
network calls and loads images on a post-paint task: `pending_image_urls` -> `fetch_image_urls_with_raw`
-> `apply_images_by_url`. That worklist reads `<img src>` and `<video poster>` only. The
`background-image` pass (`fetch_and_apply_background_images`) existed, gated and correct, and ran only
on the agent load paths (`finish_loading`, the budgeted load). So in the GUI every hero photo, sprite and
logo drawn as a background stayed blank (usa.gov's flag banner was a white box).

`Page::pending_background_urls` is the producer: the first `url()` layer of each styled non-replaced
element, the same one-bitmap-per-node choice the agent pass makes. `apply_images_by_url` binds
backgrounds AFTER the `<img>` pass and never on `<img>`/`<video>`: the window re-runs its image task as
scripts add nodes, so a background can land before a src, and binding it would take the one per-node
slot that src needs. The gate (`engine/page/tests/w7h5_human_path_backgrounds.rs`) fetches
backgrounds first for exactly that reason; with the exclusion removed, the `<img>` paints green. A
background never changes layout, so no relayout runs for it. `render --gui-path` runs the same calls
(`MANUK_NO_BG_IMAGES=1` turns them off for an A/B). Priced on HUMAN-SCORECARD: 2 corpus sites move up
(usa.gov and bankofamerica, broken -> degraded), 0 down.

## W7.H8.e — the OS decoder rung runs in a confined child (2026-12-09)

`FrameTimeline::decode` has one more rung under feature `osdec` (on in the shell lane): when no
in-process decoder takes the track (`VideoError::Unsupported`: H.264 High/Main, VP8, VP9, HEVC), the
whole container goes to the system `ffmpeg` (`engine/media/src/osdec.rs`) and raw RGBA comes back on a
pipe. Things that are easy to get wrong here, and cost a lot to find again:

- **Page bytes are being parsed by a large C program, so confine it before `execve`.** `pre_exec` installs, in
  this order: rlimits (CPU 60 s, AS 4 GiB, FSIZE 0, NOFILE 64), `NO_NEW_PRIVS`, Landlock (read the system
  libs and the private tmp dir; **execute only the ffmpeg binary and its PT_INTERP loader**, so a re-exec
  can only be ffmpeg again, still confined; write nothing; TCP bind/connect denied on ABI >= 4), then a
  seccomp EPERM denylist (socket/connect/bind/io_uring/ptrace/bpf/mount/...). All of it is inherited
  across exec. The parent builds the BPF program and the ruleset fd **before fork**: the hook may only
  make raw syscalls (it runs after fork in a possibly multi-threaded parent, so no allocation and no locks).
- **A denylist, not an allowlist, on purpose.** ffmpeg's syscall set depends on the distro build. A
  default-KILL filter that is wrong for one build turns into video silently never playing.
  The renderer (W7.S6) can default-KILL because we own its code. Here the network and kernel-attack families are what
  matter, and Landlock covers files whatever syscall asks.
- **The page must not choose the demuxer.** `-f mov` / `-f matroska` comes from *our* `sniff`, and
  `-protocol_whitelist file` is set, so bytes that look like an HLS playlist or ffconcat file are not
  fetched. That is defence in depth. The gate (`tests/osdec_confine.rs`) deliberately passes a *permissive*
  argv (`-f hls`, http whitelisted) so that it tests the confinement and not ffmpeg's options. Each layer
  alone blocks the connection, and an unconfined control run must reach the listener or the test fails as vacuous.
- `MANUK_NO_OS_DECODER=1` turns the rung off (the bench uses it for the in-process-only column), and
  `MANUK_FFMPEG` names the binary. No ffmpeg means `Unsupported`, the same refusal as before.
- `canPlayType`/`isTypeSupported` were **not** flipped: MSE players would then pick a codec that MSE
  cannot append yet. That join is W7.H8.d.
- **Long clips decode a window at a time (W7.H8.a).** Eager RGBA is capped at 192 MB, which cut the 52 s Sintel
  trailer to ~9 s. When a clip's sample count exceeds `osdec::eager_capacity`, `FrameTimeline` keeps the complete
  list of presentation times (`frame_times()`) but only a 48 MB window of frames; `prepare(t)` (called by
  `VideoPlayer::tick`/`seek`) re-spawns the confined child with `-ss` (midpoint between frames `first-1` and
  `first`, so index alignment survives timestamp rounding) and `-frames:v`. Frames are indexed by position in
  the sorted time list, never by ffmpeg's pts. `frame_at` returns `None` outside the window until `prepare`
  runs, so a caller driving `FrameTimeline` directly must call it. Measured: 52.21 s, 1253 frames, peak RSS
  173 MB (`scripts/media-bench.py --long`); without the lazy path the same gate reads 219 frames, seek FAIL, 390 MB.
  Window reload is synchronous (a respawn at each ~2 s boundary); background prefetch is a follow-up.

## W7.H8.b: Opus and WebM-Vorbis audio decode

- `audio::can_decode`/`decode_track` now accept container tracks with codec `opus` and `vorbis` (WebM).
  Opus runs through `opus-pure` (pure Rust, no dependencies, BSD-3, royalty-free; symphonia 0.6 has no
  Opus decoder). Each WebM block is one raw Opus packet; output is always 48 kHz, channels and pre-skip
  come from the `OpusHead` in `CodecPrivate`, and pre-skip is trimmed from the front. Vorbis uses
  symphonia's decoder, which takes the Xiph-laced `CodecPrivate` as extra data directly.
- The damaged-packet rule is the AAC one: drop the packet, keep the stream, error only if nothing decodes.
- Measured in `scripts/media-bench.py` (chrome_ver=145.0.7632.116): `fx-vp9-opus.webm` acodec `opus`,
  max_drift_ms 2.90; `mdn-flower.webm` acodec `vorbis`, max_drift_ms 16.33 (bars: no `(undecodable)`, <= 45).
- Gate: `engine/media/tests/audio_decode.rs` (`a_webm_opus_track_decodes_...`); reverting the `can_decode`
  change turns it red.

## Frame pacing (W7.H8.c)
`VideoPlayer::pace` shows the next due frame instead of the latest when that frame is at most 40 ms late (`PACE_MAX_LATE`), so a jittery vsync that makes two frames due at once no longer drops one; a later short interval absorbs the backlog. Measured: 60 fps fixture dropped band 13-19 -> 0-3 of 300 (docs/sprint/MEDIA-H8.tsv).

## MSE + OS-decoded H.264 High/Main (W7.H8.d)

`MediaSource.isTypeSupported`, `canPlayType` and `mediaCapabilities` read one `canDecode`; it now
answers yes for `avc1.4d…`/`avc1.64…` (Main/High) **only while the shell has bound the confined OS
decoder** (`manuk_page::set_os_video_codecs(true)` → `manuk_js::set_os_video_decoder` → the
`__mseOsDecoder()` native). Without it the answer stays NO and `addSourceBuffer` throws, so a player
takes its fallback instead of appending into a buffer nothing decodes. High-10 (`avc1.6e`) stays NO.
Gate: `g_mse_high` (called from `g_mse_join` — one JS test per binary): an hls.js-style loop appends
an init segment then one `moof+mdat` per `updateend` of a real High fMP4
(`engine/media/tests/data/h264-high-frag.mp4`), and the painted frame changes. Verified RED by
disabling the `4d|64` arm and by forcing `__mseOsDecoder` false.

## Container parsers on hostile input (W7.S5.t, 2026-12-13)

`re_mp4` and `matroska-demuxer` are forks in `third_party/` (root and `fuzz/` workspaces both `[patch]` them).
Rules for anyone touching them or taking a new upstream version:

- **Every size or count in the file is hostile.** Check it against the bytes left in the stream
  (`ensure_available`) *before* allocating, and against `MAX_SAMPLES` before building or looping over a sample table.
  A `trun` with no per-sample fields declares a count that costs the file nothing.
- **A loop must consume input.** Both hangs seen so far (nested MP4 box size < 8, EBML CRC-32 re-seek) were loops that
  re-read the same header. `BudgetReader` backstops MP4; the WebM side has no such backstop.
- **The fuzz workspace has its own lockfile.** It had resolved a newer `matroska-demuxer` than the engine shipped.
  After a dependency change, compare `cargo tree -i <crate>` in both.

`engine/media/tests/hostile.rs` replays one input per crash site (`docs/sprint/w7/fuzz-repros/media_demux/`).
- **No search per item (W7.S5.t.media_demux.20261211.a).** The file chooses both the number of tracks and the number
  of frames or fragments, so a linear `find` inside a loop over either is their product. Map the id to an index once
  (`slot_of` in `webm.rs`, `trex_of` and `Track::trak_index` in the `re_mp4` fork). The same holds for byte search:
  the WebM frame-offset recovery uses `memmem`, not a compare at every start. The fuzzer cannot see any of this
  (inputs <= 4 KiB); `engine/media/tests/linear.rs` builds the large files and budgets each at 2 s in release.

## Decoded audio is bounded by the input (W7.WIP.1.a, 2026-12-13)

A compressed packet of two bytes can stand for 120 ms of stereo (46 KB of `f32`), and a sample table lists packets for
next to nothing, so demux limits do not limit PCM. `engine/media/src/audio.rs` bounds both decode entry points:
`pcm_budget` (256 samples per input byte, at least 2^25, at most 2^28) and `packets` (a track's packets may add up to
twice the buffer, because a table can point every entry at the same bytes). Reaching either **cuts the track**, it does
not fail it: at most about 46 minutes of 48 kHz stereo plays. Lifting that needs windowed audio decode, not a larger
constant. Gates: `engine/media/tests/hostile_audio.rs`, fuzz target `media_audio`.

## Raw audio streams on hostile input (W7.WIP.1.a.a, 2026-12-13)

`decode_audio_stream` hands the whole fetched body to symphonia's probe, so every format reader is reachable from a
page. Fuzz target: `audio_stream`.

- **`symphonia-format-riff` is a fork** (`third_party/`, root and `fuzz/` both `[patch]` it). One change: the WAV PCM
  `fmt ` parser multiplied an unchecked channel count in u16. A new upstream version must keep it or have fixed it.
- **Fuzz seeds must be small.** Whole fixtures as seeds (up to 188 KB) gave 14,239 execs in 600 s and no finding; 4 KiB
  heads of the same files gave 1,354,555 and found the header overflow. A header bug needs header-sized inputs.

## Container audio fuzzing and the Vorbis codebook (W7.WIP.1.a.a.c, 2026-12-13)

- **`symphonia-codec-vorbis` is a fork** (`third_party/`, root and `fuzz/` both `[patch]` it). One change: a
  length-ordered codebook may not count past 32-bit codewords (upstream 0.6.1 panicked, release builds too). A new
  upstream version must keep it or have fixed it.
- **A decoder fuzz harness must bound work per input, not only input size.** Two bytes of Opus are 120 ms of audio, so
  a 4 KiB input still cost seconds. `fuzz/fuzz_targets/media_audio.rs` cuts a track to 16 packets and 60 ms of Opus;
  the engine's PCM bounds are tested by `hostile_audio.rs` instead.
- **A `<video controls>` without `autoplay` starts paused and its click is the play button (FL.H2.c).** The shell used to
  autoplay every video at load, so a 14 s clip had finished before a person (or the H2 harness) clicked it, and the click
  went nowhere: `media_diff=0.000`. `MediaSet::load_with(autoplay)` + `toggle`; bare `<video>` (no controls) still plays,
  because a script-driven player has no other way to start in the shell. An idle window sleeps, so `App::pump_live_page`
  wakes it every 33 ms while a video plays or the page has armed timers; `Page::advance_live_clock` opens the virtual
  clock (it stopped at the 6 s load horizon) so a `setInterval` canvas animation keeps drawing. Gates: `g_media_toggle`,
  `bench/human-tasks/canvas_repaint.py` (red on `fixtures/canvas_static.html`), `run.py --fixtures --only fx-video`.
