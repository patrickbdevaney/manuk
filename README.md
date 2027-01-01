# Manuk

**An independent web browser, written in Rust, for agents and for people.**

Manuk is a browser engine an AI agent drives directly: the model calls a tool and the engine acts, with no separate
browser process, automation protocol or scripting layer in between. It is a full browser, not a headless subset:
cookies, sessions, storage, logins, frames, shadow DOM, popups, uploads, downloads, PDFs, media and JavaScript web
apps. The same engine runs a desktop browser for people, which aims to be fast, light and capable enough to be
someone's everyday browser.

## The goal

- **For agents: the most efficient full browser to drive.** The cost of each action and of each extra agent should be
  as small as possible, so many agents fit on one machine, while the agent still gets everything a real browser gives a
  person: layout, accessibility, sessions, forms, uploads, popups and complex web apps.
- **For people: a daily driver.** A snappy, lightweight, polished browser where the sites people use every day work and
  look right, with the features they expect from a modern browser.
- **Secure by construction.** Memory-safe Rust, per-site sandboxed renderers, continuous fuzzing, post-quantum key
  exchange on every TLS connection, secrets sealed at rest, and agent-specific protections such as origin grants and
  hiding text a person cannot see.
- **Built from first principles where it makes the browser better,** including work toward our own JavaScript engine.
  Every claim is measured against a pinned Chrome build, three runs per number, with the bar written before the work.

## How it performs

Every comparison is against pinned Chrome 145.0.7632.116 driven the usual ways (a Chrome-backed MCP server, Playwright
MCP), with three runs per number, reported as a min-max band, and the bars written before the runs. A difference inside
the band is not counted as a difference. Figures as of 2027-01-01.

| at a glance | Manuk engine | Chrome-driven |
|---|---|---|
| **time per browser action** (p50 per tool call, browser only) | **15 ms** | 1,072 ms |
| **memory per agent**, 5 agents (peak PSS) | **73 MB** | 482 MB |
| **agents that fit in 8 GB** with every task succeeding | **93-100+** | 37-39 (best Chrome setup) |
| **whole task with a model** (gpt-oss-120b on Groq, median) | **3.9 s** | 10.2 s |
| **completed tasks per minute**, 20 agents each driven by a model | **323** | 128 |
| **60-flow full-browser suite**, passes per run | **60 / 60 / 60** | 57 / 57 / 54 (Playwright) |

The first three rows are the browser on its own; the rest are what that buys in real workloads. Details below.

**Many agents on one machine.** The pre-registered concurrency study runs scripted agents (fixed action sequences on
local pages and frozen copies of real pages; no model, so only the browser is measured) inside a fixed 8 GB memory
budget, and finds how many agents fit before tasks start failing
([`docs/sprint/CONCURRENCY.md`](docs/sprint/CONCURRENCY.md)):

| in an 8 GB budget | Manuk engine | best Chrome setup (one Chrome, a context per agent) | one Chrome per agent |
|---|---|---|---|
| **agents that fit** with every task still succeeding | **93-99** (one process each); **100+** (forked or lean) | 37-39 | 18-22 |
| completed scripted tasks per minute, 25 agents | **1,028** | 368 | out of memory |
| completed scripted tasks per minute, 100 agents | **1,318**, success 1.00 | out of memory | out of memory |
| memory per completed task, 50 agents | **~10 MB** | 26 MB (needed a 24 GB budget) | - |

**Agents with a model, end to end.** With gpt-oss-120b on Groq driving, a whole task takes a median **3.9 s** on the
engine against **10.2 s** through a Chrome-backed MCP server (2.61x) and 8.1 s through Playwright, with the time lost to
the free tier's rate limits taken out of every arm. The browser is 0.10 s of the engine's task, about 6% of its wall
time, against 51% for the Chrome-backed server, so the model is now almost all of what is left. With Gemini driving
through the Antigravity CLI, all 18 task runs passed on each arm and the Chrome-backed server took **1.54x** as long per
task (11.4 s on the engine, 17.7 s on Chrome). With 20 agents at once the engine completes
**323 tasks per minute** (20.1x one agent, at 261 MB peak memory for all 20) against 128 for the Chrome-backed server
(at 4.5 GB). With Haiku on the project's own 40-task suite, the engine passes **40, 40 and 38** of 40 per run, and every
task passes in at least 2 of 3 runs. In a warm, three-run comparison on that suite it used **40.5% fewer billed tokens**
than Playwright MCP, passing 100% of tasks against 96.7%. Sources:
[`docs/sprint/w7/AGENT-SCORECARD.md`](docs/sprint/w7/AGENT-SCORECARD.md) and
[`docs/sprint/fl/A6-TURNAROUND.md`](docs/sprint/fl/A6-TURNAROUND.md).

**A full browser, not a subset.** The 60-flow full-browser suite (rules frozen before the first run) covers persisted
profiles, logins and session reuse, uploads and downloads, popups and new tabs, iframes, shadow DOM, single-page apps
and PDFs. The engine passes **60 of 60 in every run**, with **0 engine-attributed failures**; Playwright with Chrome
passes 54-57 (most of its misses are PDF flows). In a 1,000-flow reliability soak on one process tree the engine had **0
crashes and 0 hangs**, and replaying the soak reproduced **1,000 of 1,000 flows identically in each of 3 runs**
([`docs/sprint/fl/A5E-REPLAY.md`](docs/sprint/fl/A5E-REPLAY.md)).

**One action, the browser alone** ([`docs/sprint/fl/fl0aa/AGENT-SCORECARD-N1.md`](docs/sprint/fl/fl0aa/AGENT-SCORECARD-N1.md),
one agent, scripted traces):

| per agent | Manuk engine | Chrome-backed MCP server | Lightpanda (no layout) |
|---|---|---|---|
| time per tool call, p50 | **14.8 ms** [13.5-17.3] | 1,072 ms | 2.8 ms |
| memory, 1 agent (peak PSS) | **69 MB** | 651 MB | 19 MB |
| memory per agent, 5 agents | **72.9 MB** [65.3-77.3] | 482 MB | 12.7 MB |

That is about 70x less time per action and about 15% of the memory per agent of the Chrome-backed server (re-measured
on 2026-12-29, down from 117 MB in November; [`docs/sprint/fl/fl0ab/README.md`](docs/sprint/fl/fl0ab/README.md)).
Lightpanda does no layout, which is why its numbers are smaller; getting within 2x of it while keeping a real layout
engine is an open target (today about 5x on time and 5.7x on memory). Recent cuts: events that no page listens for
(hover, pointer, key, input and focus) are no longer dispatched, which took a click's event cost from 3.6 to 1.05 ms
and typing's event dispatch from 6.9 to 2.4 ms per entry, and the layout cache no longer keeps a private style copy
per node (peak anonymous memory on a heavy page 47.7 to 34.8 MB). Since then, inline `onclick`-style handlers are
compiled only when first fired or read, and the previous page snapshot is freed before the next is built: on a page
with 1,500 inline handlers, five agents went from 35.5 to 33.8 MB each. An action on a page with nothing queued now
settles in 0.17 ms instead of 1.9 ms, and waiting for text that can no longer appear on an idle page returns in 0.11 s
instead of running out a 15 s timeout. Since the last refresh, text runs that look alike share one style record, so
layout boxes on a 1,500-row page take 1.40 MB instead of 1.90 MB, and hover, press and click build their page geometry
map only when a handler asks for it (on the same page, a click with hover events went from 4.31 to 2.56 ms and a
pointer press-release pair from 2.07 to 0.58 ms). A three-run check on the newer build (2026-12-30) read **7.5 ms** [6.3-7.7] p50
per call against Lightpanda's 3.5 ms, about 2.1x, and 5.7 ms with a 50 ms think gap before each call
([`docs/sprint/fl/fl0ac/README.md`](docs/sprint/fl/fl0ac/README.md)); the banded headline above stays until a full
re-band confirms it. The p95 is still about 400 ms against Lightpanda's 13 ms.

## For people: the desktop browser

The desktop browser (`shell`) runs on Manuk's own engine: tabs with hibernation, history, bookmarks, downloads, find in
page, zoom, session restore, an encrypted credential store with origin-scoped autofill, and built-in ad and tracker
blocking. Measured against the same Chrome on a corpus of real sites
([`docs/research/FINISH-LINE.md`](docs/research/FINISH-LINE.md), row H3):

| daily-driver feel, 3 runs | Manuk | Chrome |
|---|---|---|
| cold start, median of 6 sites | **2.05-2.6 s** | 2.9-3.5 s |
| memory per tab | **203-205 MB** | 1,595-1,612 MB (whole process tree) |
| input latency, p95 | **7.0-7.2 ms** | 9.7-10.6 ms |
| scroll frame time p95, median site / worst site | **1.7-1.8 ms / 21 ms** | - |

Recent work made heavy pages cheaper to keep alive: a one-class style toggle on a 31,700-node page now restyles from 1
root instead of 179, and the peak memory of a large news page fell from 4.6-4.9 GB to about 1.1 GB.

**Where it is still catching up.** On the 100-site everyday-website corpus (2026-12-28, three runs), **39-41%** of
sites render as usable against Chrome, up from 33-35% on 2026-12-20, and **22-26%** are scored broken; 18-19 sites per
run have no usable Chrome reference (Chrome's own capture shows a bot wall, a consent overlay or an error page). A
census of every non-usable site by cause ([`docs/sprint/fl/MECHANISMS-100.md`](docs/sprint/fl/MECHANISMS-100.md)) led to
fixes since that band that turned six sites usable in paired three-run checks (OpenStreetMap, Instagram, Office,
Fastmail, PyPI and developer.chrome.com), not yet re-banded. Since then login.live.com and disneyplus.com also
turned usable in three-run checks, walmart.com and tiktok.com went from a blank page to rendering their content, and
several cascade fixes landed across sites: `@import` now cascades under its media and layer conditions, inline SVG
resolves `var()` and `currentColor`, a stylesheet's relative `url()` resolves against the sheet, and variable webfonts
render bold. The newest round added the shadow DOM boundary to the cascade (`:host`, `::slotted`, scoped and adopted
stylesheets, with Chrome's values as the reference), eight rendering fixes found on PyPI and Fastmail (PyPI now scores
usable in three of three runs with its search box and fonts in place), grid rows sized at their column's width
(tiktok.com's cards now stack and paint 105-177 words, up from 56-107), and retries for plain-http connects and for
servers that hang up before answering a GET, which stopped search.yahoo.com from failing. In the GUI, the window now
tells the page about pointer moves, so hover and fade-in menus open, and a sandboxed tab fetches its scripts and
stylesheets in parallel (five scripts held one second each load in 1.1 s instead of 5.1 s). The target is broken at or below 5%, and that is
the main human-browser work. On the 100-task human usability suite (read and scroll, open menus, search, fill forms,
follow links, play video), driven through the GUI input path, about a quarter of tasks pass today. The GUI now performs
script navigations, form submits and history changes after every page event, and the window title and address follow
the document from the moment it arrives; on the 14 navigation tasks that took 6 to 8 passing, against 11 for Chrome.
A slow page is now on screen, styled and scrollable, before its scripts finish: the irs.gov and nasa.gov read-and-scroll
tasks went from 0/3 to 3/3. Open targets and every limit:
[`docs/RESULTS-AND-LIMITS.md`](docs/RESULTS-AND-LIMITS.md) and [`docs/research/FINISH-LINE.md`](docs/research/FINISH-LINE.md).

## Security

- **Post-quantum key exchange.** Every Manuk TLS connection offers the hybrid **X25519MLKEM768** group first (ML-KEM,
  FIPS 203, combined with X25519), as Chrome does, with an X25519 share alongside so classical-only servers need no extra
  round trip. A hybrid is at least as strong as the stronger of its two halves: recorded traffic stays protected even
  against a future quantum computer, and a flaw in the new scheme alone does not expose it. The 40-task agent suite and
  the human corpus were re-run on this build and stayed inside their bands.
- **A crypto inventory with a gate.** One list of every algorithm Manuk uses ([`docs/security/crypto-inventory.tsv`](docs/security/crypto-inventory.tsv)),
  checked in CI by `scripts/crypto-inventory.sh`, which fails if a new crypto crate appears outside that list or if a
  handshake with a post-quantum-capable server settles for a classical-only key exchange.
- **Post-quantum signatures for agent identity.** Agent identity keys can be hybrid Ed25519 + ML-DSA-65 (FIPS 204):
  a signature verifies only if both halves do, and an SLH-DSA (FIPS 205) root key, which rests only on hash-function
  security, certifies them. Web Bot Auth emits the hybrid algorithm with `MANUK_BOTAUTH_HYBRID=1`; the default output is
  unchanged. Tested against the NIST ACVP vectors.
- **Data sealed at rest.** The cookie jar, the credential vault and persisted web storage (`localStorage`, IndexedDB and
  Cache Storage) are encrypted with 256-bit keys (XChaCha20-Poly1305 / ChaCha20-Poly1305) from the OS keyring; with no
  key nothing is persisted, and a wrong key or a tampered file starts empty rather than being overwritten. 256-bit
  symmetric keys keep a large margin against quantum search.
- **Isolation and fuzzing.** On Linux, GUI tabs run by default in per-site sandboxed renderer processes (a broker owns
  fetch, cookies and cache); `MANUK_ISOLATE=0` turns that off. It needs Landlock. `manuk` is its own
  renderer, so no second file is needed; the downloadable release binary is built without the window, so it has no tabs. Isolated tabs do not yet play
  media, fill or save passwords, feed screen readers, host the in-window agent, follow `<meta refresh>` or update the
  address bar on `history.pushState`. Agent sessions (`manuk-mcp`, `agent-run`) opt in with `MANUK_ISOLATE=1`; the
  40-task suite passes the same in isolated mode. On macOS, `MANUK_ISOLATE=1` now runs renderers under a Seatbelt
  sandbox whose escape test runs in CI; on Windows the renderer process and its broker channel work, with the sandbox
  still to come, so isolation there reports itself unavailable and tabs run in-process. 10 fuzz targets run nightly and have found and fixed crashes in media
  demuxing, audio headers, URL policy and CSS parsing.
- **Agent safety.** Origin grants, refusal of private network addresses, cross-origin value tracking, keyring-backed
  secrets that never enter the model's context, and withholding of text a person cannot see. On the hidden-instruction
  slice the engine followed none, in every run. A red-team suite now counts consent bypasses: a scripted agent obeying
a hostile page got 0 of 5 actions past the gates (password, card, upload, download, `window.open` exfiltration) with
operator grants set, but with no grant flags at all it can still type into password and card fields (2 of 3); making
those a hand-off in every configuration is the next fix. Each layer is pinned by a gate shown to fail without it
  ([`SECURITY.md`](SECURITY.md)).

## Performance engineering

The engine is CPU-first: it renders without a GPU, with an optional GPU path for presenting the window. A CPU profile of
real pages ([`docs/perf/CPU-PROFILE.md`](docs/perf/CPU-PROFILE.md)) shows where the time goes and that most of a
12-core machine is idle while a page loads:

| share of CPU on real pages | % |
|---|---|
| style (cascade) | 40 |
| script, settle and load | 34 |
| layout | 16 |
| paint and raster | 6 |
| everything else (network, decode, fonts) | 4 |

The main thread does 98-100% of the work. The plan, in Rust with LLVM rather than a new language or a C/C++ rewrite,
each step adopted only if it wins outside the run-to-run band:

- **Done:** full optimisation on the hot text, parsing and hashing crates (up to 3% less CPU for 0.5% more binary
  size), and the `mimalloc` allocator as an opt-in build feature (6-15% less CPU, but 30% more memory, so not yet the
  default) ([`docs/perf/BUILD-PROFILES.md`](docs/perf/BUILD-PROFILES.md)).
- **Done:** runtime CPU feature detection, so one baseline x86-64 binary uses AVX2 where present: the pixel
  premultiply kernel went from 10.4 to 3.3 ms on a 4-megapixel image, bit-identical to the scalar path over all 65,536
  inputs, and the page corpus renders pixel-identical on an emulated CPU without AVX
  ([`docs/perf/PEAK-7.md`](docs/perf/PEAK-7.md)).
- **In progress:** profile-guided optimisation and BOLT, trained on a different set of pages from the ones it is
  measured on.
- **Next:** parallel style computation across cores; a hybrid renderer where the CPU prepares geometry and the GPU
  fills pixels, falling back to the CPU with identical output; and targeted work on the cascade, layout and script hot
  paths the profile names. Multithreaded painting waits until paint is at least 10% of CPU (today 6%). Hand-written
  assembly only for a kernel a profile singles out.

## Use it

Pre-release: build from source, or install a dispatch-built artifact ([`docs/MCP-INSTALL.md`](docs/MCP-INSTALL.md)).

```bash
./scripts/mozjs-fetch.sh                      # once: pinned SpiderMonkey prebuilt (a clean-clone build needs it)
cargo auditable build --release -p manuk-mcp  # or: cargo build --release -p manuk-mcp
claude mcp add manuk -- manuk-mcp
```

It runs on two interchangeable backends behind one set of MCP tools: the **Manuk engine** (default), and a
**Chrome backend** (`--backend chrome`) that drives a pinned Chrome for Testing with its sandbox on.

`--backend chrome` drives the pinned Chrome for Testing (under `~/.local/chrome-cft/<pin>/`, or `MANUK_CHROME`) with
its sandbox on. On Ubuntu 24.04 (and 23.10+) AppArmor blocks the unprivileged user namespaces Chrome's sandbox needs
(symptom: `No usable sandbox`); a one-time root step (a per-binary AppArmor profile, or the machine-wide sysctl
`kernel.apparmor_restrict_unprivileged_userns=0`) is in [`docs/MCP-INSTALL.md`](docs/MCP-INSTALL.md). The in-process
engine is the default (`--backend engine` is still accepted); `initialize` reports the backend as `serverInfo.title`.
Thin stdio clients: [`python/manuk_client.py`](python/manuk_client.py) (standard library) and [`ts/manuk.ts`](ts/manuk.ts)
(Node built-ins). Tool-by-backend behaviour: [`docs/sprint/BACKENDS.md`](docs/sprint/BACKENDS.md). Footprint methods
and the per-process comparisons: [`docs/sprint/FOOTPRINT.md`](docs/sprint/FOOTPRINT.md). Security policy and SBOM:
[`SECURITY.md`](SECURITY.md).

**WebMCP.** Tools a page registers through `document.modelContext.registerTool`, declarative `toolname` forms, and one
synthesized fill-form tool per `<form>` appear as `webmcp_<name>` MCP tools with `list_changed`; a tool whose
description holds paint-hidden text is withheld.

## Results

<!-- scoreboard:begin -->

chrome_ver=145.0.7632.116, driving model Haiku 5.5, pass count per run (3 runs), from `docs/sprint/SCOREBOARD.tsv`:

| arm | own 40 tasks, runs 1/2/3 | external 10 tasks, runs 1/2/3 |
|---|---|---|
| Playwright MCP + Chrome | 39 / 40 / 38 of 40 | 8 / 7 / 7 of 10 |
| manuk-mcp `--backend chrome` | 40 / 40 / 40 of 40 | 7 / 8 / 7 of 10 |
| manuk-mcp (in-process engine) | 40 / 40 / 38 of 40 | 7 / 5 / 7 of 10 |

<!-- scoreboard:end -->

Playwright MCP is the reference arm. The task suite and bars were fixed before any result, and every row is
published. On a later 14-task external slice with Haiku the engine passed 39 of 42 task runs against 32 for Playwright
([`docs/sprint/fl/a2b/ANATOMY-EXT.md`](docs/sprint/fl/a2b/ANATOMY-EXT.md)). All suites and verdicts, project status
and known limits: [`docs/RESULTS-AND-LIMITS.md`](docs/RESULTS-AND-LIMITS.md).

## Why agents benefit

- **They can check their own work.** Each action returns a receipt of the storage writes and non-safe requests it made.
  In the receipts test, verifier accuracy rose from 42% to 96% on the engine and from 38% to 83% on Chrome.
- **Data stays where it belongs.** With origin grants, hostile pages were blocked from sending a canary to an ungranted
  origin across 10 tested channels on both backends. Secrets are filled from the operator's store without entering the
  model's context. Both gates go red when the protection is removed.
- **Runs can be repeated.** `--record` and `--replay` reload an engine session with no network, and `--deterministic`
  runs with a logical clock and seeded randomness: the accessibility tree was identical on 10 of 10 runs, idle and under
  load.
- **Pages can be forked and rewound.** `--zygote-after-load` loads a page once and forks a session per agent in about
  5 ms (64 of 64 forks from a page with a 3.9 MB DOM acted independently, at a median of 8.7 MB private memory each).
  `checkpoint`, `restore` and `fork` are MCP tools.
- **People stay in the loop.** `handoff` pauses the agent, lets a person act, and resumes with a diff.

## Purpose

Software agents that operate websites today either interpret screenshots or depend on DOM selectors that change with
each deployment. WebMCP offers a semantic tool surface only on sites that adopt it, and WebDriver BiDi provides
standard actuation but no accessibility surface. Because Manuk parses the DOM and solves layout itself, it derives,
without executing page JavaScript, a semantic view of any page: each element's role, accessible name, interaction
state, hit-test box and a stable address. An agent can perceive a page as structured data, act through standard
WebDriver BiDi input that dispatches real DOM events, and verify the outcome, on sites that have made no provision for
agents.

The same engine core serves three front ends: a desktop browser (`shell`), a headless agent browser (`agent`) and the
WebAssembly demonstration (`demo`).

## Capabilities

- **Rendering:** block, inline, flex, grid, table, float and positioned layout; writing modes;
  stacking contexts; overflow clipping; backgrounds, gradients, shadows, transforms; the full Stylo cascade including
  `@layer`, container queries and `:has()`, with incremental restyle.
- **JavaScript platform:** DOM, CSSOM and events; `fetch` and XHR; ES modules with import maps; custom elements and
  shadow DOM; mutation, intersection and resize observers; Web Animations and CSS animations; View Transitions; the
  Navigation API; IndexedDB; Cache API; Web and Service Workers (same thread); Content Security Policy; `crypto.subtle`.
  Speedometer 3.1 runs to completion (all 20 suites), and about 496,000 web-platform-tests subtests pass in the
  internal harness with 0 hangs and 0 crashes.
- **Media:** `<video>` playback of H.264 and AAC in MP4; Opus, Vorbis, MP3, FLAC and WAV audio; Media Source
  Extensions partial.
- **Browser shell:** forms and uploads, tabs with hibernation, history, bookmarks, find in page, zoom, RFC 6265 cookies
  with partitioned storage, session restore, an encrypted credential store with origin-scoped autofill, streaming
  downloads, ad and tracker blocking.
- **Agent surface:** accessibility tree (role, accessible name, state, focus, geometry) computed without page
  JavaScript; occlusion-aware hit testing; actions that dispatch real DOM events; a provider-neutral inference
  interface; page text delivered to models only inside an untrusted-content boundary.
- **MCP tools:** `navigate`, `observe` (full, viewport or diff; a tree-shaped snapshot with list, row, card and dialog
  context and frame-merged handles), `extract(query)` returning only matching passages, `find`, `act` with an effect
  diff and a dispatch-time hit-test check, `type` with real key events, `scroll`, composite `fill_form(fields[])` and
  `act(steps[])` that stop at the first dialog or navigation, `upload` (sent as exact multipart bytes), `key`, `drag`,
  `dialog` (alert, confirm and prompt), `tabs` (including `window.open` popups and `opener.postMessage`), gated
  downloads to `--download-dir`, `screenshot`, `storage_state`, and `handoff`. Agents see and operate inside iframes:
  same-origin, cross-origin, nested, `srcdoc` and sandboxed. Per-backend behaviour is in
  [`docs/sprint/BACKENDS.md`](docs/sprint/BACKENDS.md).
- **Engine-only agent features:** every act and navigate reports when the page has settled, read from the engine's own
  fetch and timer queues rather than a network-idle guess; `checkpoint`, `restore` and `fork` (replay-based, including
  a cookie and storage snapshot); action receipts listing the storage writes each act made; profiles that persist
  `localStorage` and session history across runs; `--zygote-after-load` and `--zygote` session forking;
  `--deterministic` runs.
- **Security defaults (agent mode):** an ephemeral in-memory cookie and storage partition unless `--profile` is
  given; no `file:` loads from a web document; loopback, RFC 1918 and link-local addresses refused after DNS
  resolution, on fetch, WebSocket and proxy dials; a per-task origin allowlist enforced on every network channel; values
  read on one origin refused toward another (including encoded copies); secrets typed from the OS keyring through
  named handles and redacted from results; text a person cannot see is withheld from the model; SpiderMonkey's
  optimizing JIT tiers off (baseline tiers kept) and a Landlock filesystem ruleset on the headless binaries. The Chrome
  backend runs with Chrome's sandbox on; `--unsafe-no-sandbox` is the only way to turn it off.
- **Agent grants:** `manuk-mcp` takes `--read-origins` and `--write-origins` (origin sets for navigation, reads, typing
  and POSTs), and `--confirm=submit,download,navigate-new-origin` (actions that need `confirm=true`). Credential and
  payment fields are never typed by the agent (HANDOFF), and out-of-set origins are REFUSED on both the in-process and
  Chrome backends (the Chrome blocked-iframe socket residual is listed in the gaps). Flags, verdicts and open gaps:
  [docs/sprint/BACKENDS.md](docs/sprint/BACKENDS.md#grants-w39b).

## Architecture

| component | crate | implementation | upstream (license) |
|---|---|---|---|
| Networking | `engine/net` | reused; own hybrid post-quantum key exchange and at-rest sealing | hyper, rustls, tokio, libcrux-ml-kem (MIT / Apache-2.0) |
| HTML parsing | `engine/html` | reused | [html5ever](https://github.com/servo/html5ever) (MIT / Apache-2.0) |
| DOM | `engine/dom` | own | — |
| Style | `engine/css` | reused, embedded unmodified; own cascade driver and incremental restyle | [Stylo](https://github.com/servo/stylo), the cascade used by Servo and Firefox (MPL-2.0) |
| Layout | `engine/layout` | own (block, inline, float, table, positioning, writing modes); flexbox and grid via Taffy | [Taffy](https://github.com/DioxusLabs/taffy) (MIT) |
| Text | `engine/text` | reused | parley, swash (MIT / Apache-2.0) |
| JavaScript | `engine/js` | reused, behind an engine-agnostic `JsEngine` trait; Boa runs as an experimental second engine, and our own Rust engine is in progress | SpiderMonkey via [mozjs](https://github.com/servo/mozjs) (MPL-2.0) |
| Media | `engine/media` | own demux; decode via upstream | symphonia, openh264 |
| Accessibility | `engine/a11y` | own | — |
| Paint | `engine/paint` | own display list; rasterization via tiny-skia | tiny-skia (BSD-3-Clause) |
| Compositor | `engine/compositor` | own | — |
| Pipeline | `engine/page` | own | — |
| Automation | `bidi` | own WebDriver BiDi endpoint | — |
| Agent | `agent` | own | — |

SpiderMonkey and Stylo are configured and bound, never patched internally. The JIT, garbage collector and sandbox are
upstream code. The breakdown of each crate, and the boundary with upstream code, is in
[`docs/loop/HORIZON.md`](docs/loop/HORIZON.md) and [`docs/SPEC.md`](docs/SPEC.md).

## Automation protocol support

Manuk implements WebDriver BiDi, the W3C cross-browser automation protocol. It does not implement the Chrome DevTools
Protocol, which is specific to Chromium and not a standard.

| BiDi module | implemented commands and events | state |
|---|---|---|
| `session` | `new`, `end`, `status`, `subscribe`, `unsubscribe` | implemented |
| `browsingContext` | `create`, `close`, `getTree`, `navigate`, `traverseHistory`, `setViewport`, `captureScreenshot`; events `contextCreated`, `contextDestroyed`, `navigationStarted`, `domContentLoaded`, `load` | implemented |
| `input` | `performActions` | implemented |
| `script` | `evaluate`, `callFunction` | partial |
| `network`, `storage`, `log`, `emulation`, `permissions` | — | not implemented |

Client libraries (Puppeteer, Selenium, Playwright's BiDi channel) have not yet been tested against this endpoint.

## Roadmap

Each item is a node in the project's task graph ([`docs/sprint/GRAPH.tsv`](docs/sprint/GRAPH.tsv)) with a written
bar; the bars are in [`docs/research/FINISH-LINE.md`](docs/research/FINISH-LINE.md).

**Human browser**
- Everyday sites: broken at or below 5% and usable at or above 80% on a 100-site, 10-category corpus (today 22-26%
  broken and 39-41% usable).
- Task usability: 90% of 100 scripted human tasks passing through the GUI (today about a quarter).
- Daily-driver feel: cold start, memory per tab and input latency are already below Chrome's on the corpus, and scroll
  p95 meets its bar (16.7 ms on the median site, 33 ms on the worst; today 1.8 ms and 21 ms). Next is extending the
  measurement to the 100-site corpus.

**Agents**
- Per-action time within 2x of Lightpanda while keeping real layout (about 5x on the banded headline; a three-run check
  on the newest build read 2.1x, to be re-banded), and memory per agent within 2x
  (today 5.7x).
- End to end at least 3x the Chrome-backed MCP server with a fast model (today 2.61x on Groq, 1.54x with Gemini), with
  Cerebras and other fast-inference drivers added to the measurement. The model is now about 94% of each engine task,
  so what is left to win is in fewer model turns and less time per turn.
- Done: the 1,000-flow soak replays 100% identically, with 0 crashes and 0 hangs.

**Engine performance** (see [Performance engineering](#performance-engineering))
- Profile-guided optimisation and BOLT; parallel style; a CPU-plus-GPU raster path with CPU fallback; a mimalloc
  configuration that keeps its CPU win without the memory cost. Runtime SIMD dispatch is done.

**Post-quantum security**
- Done: web storage sealed at rest; hybrid Ed25519 + ML-DSA-65 agent identity keys with an SLH-DSA root.
- Next: hybrid signatures on action receipts, and the hybrid identity on by default.
- Watch list: post-quantum certificates on the web PKI (Merkle Tree Certificates, ML-DSA X.509), HQC as a second KEM.

**Platform and foundation**
- Per-site renderer isolation on by default in release downloads, for agent sessions, and on Windows and macOS (the
  macOS sandbox is in as opt-in; Windows has the renderer process and a stall detector, with the sandbox next).
- Windows and macOS release builds (Linux x86_64 is the supported platform today; Windows now builds in CI, without
  renderer isolation).
- Our own JavaScript engine: a Rust engine with register bytecode, 5.9x to 50x the speed of Boa and ahead of SpiderMonkey's interpreter
  on 3 of 4 kernels. Since the last refresh it gained classes (including private members and subclassing built-ins),
  generators, async functions and `for await`, destructuring, `let`/`const`, arrow functions, template literals,
  symbols and iterators, `eval`, `with` and strict-mode rules, and it now runs all 19 of the engine's own startup
  scripts. It passes **75.2%** of executed test262 tests at the pinned revision (31,791 of 42,265, up from 17.3%, with
  no test lost), past the first staged bar of 50%, and 93.6% of the ES5 core (7,570 of 8,088). Building a fresh
  JavaScript realm takes 65 ms, down from 119 ms, against SpiderMonkey's 37 ms. The next bars are 89%, 95% and 97% before it ships in the GUI, selectable per context alongside
  SpiderMonkey on a measured security-versus-speed policy.
- More WebDriver BiDi modules, and testing with Puppeteer, Selenium and Playwright's BiDi channel.

## Getting started

Requirements: a Rust toolchain; SpiderMonkey's build prerequisites for the `spidermonkey` feature. Linux x86_64 is the
supported platform. Windows builds in CI (tabs run in-process there); macOS builds are tracked in CI as a known gap.

```bash
# Render a page to PNG, headless (no GPU or display required)
cargo run -p manuk-shell --no-default-features -- render https://example.com/ -o out.png --width 800

# Desktop browser window (winit + wgpu)
cargo run -p manuk-shell -- browse https://example.com/

# Headless agent browser (configure a model endpoint in .env, or use a local llama-server)
cp .env.example .env
cargo run -p manuk-isolation --bin agent-run -- "What is this page's main heading?" https://example.com/

# JavaScript through SpiderMonkey and the live Stylo cascade. First fetch the pinned SpiderMonkey prebuilt:
# the script checks its sha256 against the pin and, when `gh` is authenticated, runs `gh attestation verify`.
./scripts/mozjs-fetch.sh
cargo test -p manuk-js --features spidermonkey
cargo test -p manuk-css --features stylo

# Tests and the internal WPT harness
cargo test --workspace
cargo run -p manuk-wpt
```

## How it is developed

Manuk is developed largely by an autonomous AI coding loop operating under human direction, which is how a
small project can build a browser engine from first principles. Each change must pass a
single all-or-nothing verification wall (`scripts/verify.sh`): build, WPT-derived and purpose-built correctness gates
(about 590), box-geometry probes within ±3 px of headless Chromium, real-site fidelity, JavaScript conformance and
performance floors. A capability counts only once a gate has been shown to fail without it, and any measured
regression is reverted. The loop works through a dependency graph of tasks (`docs/sprint/GRAPH.tsv`, over 1,200 done)
aimed at pre-registered targets for both the agent browser and the human browser; each task must name the target it
moves and show the before and after over three runs. A differential oracle renders a corpus of real sites in Manuk and
Chromium and clusters divergences by root cause, so work goes to the causes that break the most sites. The method is
documented in [`docs/loop/`](docs/loop/) and [`docs/foundation/CONSTITUTION.MD`](docs/foundation/CONSTITUTION.MD).
Responsibility for every change rests with the repository owner.

## Contributing and security

External contributions are not being accepted during Phase 0. Vulnerability reporting and the supply-chain notes are
in [`SECURITY.md`](SECURITY.md); do not report vulnerabilities in public issues.

## License

Manuk's own code is licensed under the [Functional Source License, Version 1.1, ALv2 Future License](LICENSE)
(FSL-1.1-ALv2). You may use, modify and redistribute it for any purpose other than offering a competing commercial
product or service. Each version becomes available under the Apache License 2.0 two years after it is released.

Code published before this change remains available under the Mozilla Public License 2.0, under which it was released.
Vendored and linked components (including `stylo/`, `mozjs/`, `taffy/`, `parley/`, `blitz/`, `engine/html5ever/` and
`third_party/`) remain under their own licenses, as listed in [Architecture](#architecture).
