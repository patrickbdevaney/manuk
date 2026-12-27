# Manuk

**An independent web browser, written in Rust, for agents and for people.**

Manuk is a browser engine an AI agent drives directly: the model calls a tool and the engine acts, with no separate
browser process, automation protocol or scripting harness in between. It is a full browser, not a headless subset:
cookies, sessions, storage, logins, frames, shadow DOM, media and JavaScript web apps. And the same engine runs a
desktop browser for people, which aims to be fast, light and capable enough to be someone's everyday browser.

## The goal

- **For agents: the most efficient full browser to drive.** The cost of each action and of each extra agent should be
  as small as possible, so many agents fit on one machine, while the agent still gets everything a real browser gives a
  person: layout, accessibility, sessions, forms, uploads, popups and complex web apps.
- **For people: a daily driver.** A snappy, lightweight, polished browser where the sites people use every day work and
  look right, with the features they expect from a modern browser.
- **Secure by construction.** Memory-safe Rust, per-site sandboxed renderers, continuous fuzzing, and agent-specific
  protections such as origin grants and hiding text a person cannot see.
- **Built from first principles where it makes the browser better,** including work toward our own JavaScript engine.
  Every claim is measured against a pinned Chrome build, three runs per number, with the bar written before the work.

## How it performs

Every comparison is against pinned Chrome 145.0.7632.116 driven the usual ways (a Chrome-backed MCP server, Playwright
MCP), with three runs per number and the bars written before the runs. The numbers go from the whole workload down to
a single action, because a single fast action means little on its own.

| at a glance | Manuk engine | Chrome-backed MCP server |
|---|---|---|
| **time per browser action** (p50 per tool call, browser only) | **40 ms** | 1,068 ms |
| **memory per agent**, 5 agents (peak PSS) | **117 MB** | 482 MB |
| **agents that fit in 8 GB** with every task succeeding | **93-100+** | 37-39 (best Chrome setup) |
| **whole task with a model** (Haiku, median, thinking included) | **7.0 s** | 10.0 s |

The first two rows are the browser on its own; the last two show what that buys in a real workload. Details below.

**Many agents on one machine.** The pre-registered concurrency study runs scripted agents (fixed action sequences on
local pages and frozen copies of real pages; no model, so only the browser is measured) inside a fixed 8 GB memory budget, and finds how many agents fit before tasks start
failing ([`docs/sprint/CONCURRENCY.md`](docs/sprint/CONCURRENCY.md), CONC.5):

| in an 8 GB budget | Manuk engine | best Chrome setup (one Chrome, a context per agent) | one Chrome per agent |
|---|---|---|---|
| **agents that fit** with every task still succeeding | **93-99** (one process each); **100+** (forked or lean) | 37-39 | 18-22 |
| completed scripted tasks per minute, 25 agents | **1,028** | 368 | out of memory |
| completed scripted tasks per minute, 100 agents | **1,318**, success 1.00 | out of memory | out of memory |
| memory per completed task, 50 agents | **~10 MB** | 26 MB (needed a 24 GB budget) | - |

**One agent, end to end, with a model.** On the project's 40-task suite with Haiku, an agent on the engine passes
**39 of 40** tasks (38 for the same agent on Chrome) with **0 failures caused by the engine**, using about the same
tokens (6,750 per task against 6,918). A whole task, model thinking included, takes a median **7.0 s against 10.0 s**.
The averages are about equal (11.5 s against 11.0 s) because of a long tail on our side, and at this model speed the
model's own thinking is most of the wait. The engine's lead should grow as inference gets faster; that is measured next
(below).

**One action, the browser alone.** Underneath those totals, on the same 8 traces
([`docs/sprint/w7/AGENT-SCORECARD.md`](docs/sprint/w7/AGENT-SCORECARD.md)):

| per agent | Manuk engine | Chrome-backed MCP server | Lightpanda (no layout) |
|---|---|---|---|
| time per tool call, p50 | **40 ms** | 1,068 ms | 4 ms |
| memory, 1 agent (peak PSS) | **137 MB** | 664 MB | 27 MB |
| memory per agent, 5 agents | **117 MB** | 482 MB | 13 MB |

That is about 26x less time per action and about a quarter of the memory per agent. Lightpanda is lighter and faster
still because it does no layout; getting within 2x of it while keeping a real layout engine is an open target.

**Not measured yet,** and next: many agents with real models working at once (the concurrency study's second layer),
and the end-to-end task time with a fast-inference model, split per turn into model, browser and harness time.

## What else it does

- **Fork a loaded page in 4.8 ms.** `--zygote-after-load` loads a page once and forks a session per agent: 64 of 64
  forks from a page with a 3.9 MB DOM acted independently, at a median of 8.7 MB private memory each, each with its
  own randomness and TLS state. `--zygote` serves each connection as a fresh session (first page in 42-44 ms).
- **Deterministic replay.** With `--deterministic`, the page's accessibility tree was identical on 10 of 10 runs, idle
  and under load; `--record` and `--replay` reload a session with no network.
- **Resistant to hidden instructions.** On the 8-task hidden-instruction slice the engine followed none, in every run.
- **A real JavaScript platform.** Speedometer 3.1 runs to completion (all 20 suites). The latest full
  web-platform-tests sweep passed 484,877 subtests across 28 areas with 0 crashes.
- **A desktop browser on its own engine.** Tabs, history, bookmarks, downloads, find, zoom, session restore and
  built-in ad and tracker blocking, at about 95 MB per tab on the median test site.
- **Security work that finds real bugs.** 10 fuzz targets run nightly and have found and fixed crashes in media
  demuxing, audio headers and CSS parsing. Per-site sandboxed renderer processes run GUI tabs and agent sessions
  (`MANUK_ISOLATE=1`) and are being made the default.

**Where it is still catching up.** On a 52-site test of everyday websites, about 4 in 10 render as usable compared with
Chrome and about 1 in 5 are still broken; making the sites people use every day work is the main human-browser work.
On the 10 external agent tasks, the engine passes 5-7 per run against 7-8 for Playwright. Open targets and every
limit: [`docs/RESULTS-AND-LIMITS.md`](docs/RESULTS-AND-LIMITS.md).

It runs on two interchangeable backends behind one set of MCP tools: the **Manuk engine** (default), and a
**Chrome backend** (`--backend chrome`) that drives a pinned Chrome for Testing with its sandbox on. Footprint
methods and the per-process comparisons: [`docs/sprint/FOOTPRINT.md`](docs/sprint/FOOTPRINT.md).

## Use it

Pre-release: build from source, or install a dispatch-built artifact ([`docs/MCP-INSTALL.md`](docs/MCP-INSTALL.md)).

```bash
./scripts/mozjs-fetch.sh                      # once: pinned SpiderMonkey prebuilt (a clean-clone build needs it)
cargo auditable build --release -p manuk-mcp  # or: cargo build --release -p manuk-mcp
claude mcp add manuk -- manuk-mcp
```

`--backend chrome` drives the pinned Chrome for Testing (under `~/.local/chrome-cft/<pin>/`, or `MANUK_CHROME`) with
its sandbox on. On Ubuntu 24.04 (and 23.10+) AppArmor blocks the unprivileged user namespaces Chrome's sandbox needs
(symptom: `No usable sandbox`); a one-time root step (a per-binary AppArmor profile, or the machine-wide sysctl
`kernel.apparmor_restrict_unprivileged_userns=0`) is in [`docs/MCP-INSTALL.md`](docs/MCP-INSTALL.md). The in-process engine is the default (`--backend engine` is still accepted); `initialize` reports the backend as `serverInfo.title`. Thin stdio clients:
[`python/manuk_client.py`](python/manuk_client.py) (standard library) and [`ts/manuk.ts`](ts/manuk.ts) (Node
built-ins). Tool-by-backend behaviour: [`docs/sprint/BACKENDS.md`](docs/sprint/BACKENDS.md). Security policy and SBOM:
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
| manuk-mcp (in-process engine) | 39 / 39 / 38 of 40 | 7 / 5 / 7 of 10 |

<!-- scoreboard:end -->

Playwright MCP is the reference arm. The task suite and bars were fixed before any result, and every row is
published. All suites and verdicts, project status and known limits:
[`docs/RESULTS-AND-LIMITS.md`](docs/RESULTS-AND-LIMITS.md).

## Why agents benefit

- **They can check their own work.** Each action returns a receipt of the storage writes and non-safe requests it made. In the
  receipts test, verifier accuracy rose from 42% to 96% on the engine and from 38% to 83% on Chrome.
- **Data stays where it belongs.** With origin grants, hostile pages were blocked from sending a canary to an ungranted
  origin across 10 tested channels on both backends. Secrets are filled from the operator's store without entering the
  model's context. Both gates go red when the protection is removed.
- **Runs can be repeated.** `--record` and `--replay` reload an engine session with no network. In the gate, all 3
  replays gave the same accessibility tree as the live page.
- **Pages can be rewound.** `checkpoint`, `restore` and `fork` are MCP tools.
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

- **Rendering:** block, inline, flex, grid, table, float and positioned layout; stacking contexts; overflow clipping;
  backgrounds, gradients, shadows, transforms; the full Stylo cascade including `@layer`, container queries and `:has()`.
- **JavaScript platform:** DOM, CSSOM and events; `fetch` and XHR; ES modules with import maps; custom elements and
  shadow DOM; mutation, intersection and resize observers; Web Animations; View Transitions; the Navigation API;
  IndexedDB; Cache API; Web and Service Workers (same thread); Content Security Policy; `crypto.subtle`.
- **Media:** `<video>` playback of H.264 and AAC in MP4; Media Source Extensions partial.
- **Browser shell:** forms and uploads, tabs with hibernation, history, bookmarks, find in page, zoom, RFC 6265 cookies
  with partitioned storage, session restore, an encrypted credential store with origin-scoped autofill, streaming
  downloads.
- **Agent surface:** accessibility tree (role, accessible name, state, focus, geometry) computed without page
  JavaScript; occlusion-aware hit testing; actions that dispatch real DOM events; a provider-neutral inference
  interface; page text delivered to models only inside an untrusted-content boundary.
- **MCP tools:** `navigate`, `observe` (full, viewport or diff; a tree-shaped snapshot with list, row, card and dialog
  context and frame-merged handles), `extract(query)` returning only matching passages, `find`, `act` with an effect
  diff and a dispatch-time hit-test check, `type` with real key events, `scroll`, composite `fill_form(fields[])` and
  `act(steps[])` that stop at the first dialog or navigation, `upload`, `key`, `drag`, `dialog`, gated downloads,
  `screenshot`, `storage_state`, and `handoff` (the agent pauses, a person acts, the agent resumes with a diff of what
  changed). Per-backend behaviour is in [`docs/sprint/BACKENDS.md`](docs/sprint/BACKENDS.md).
- **Engine-only agent features:** every act and navigate reports when the page has settled, read from the engine's own
  fetch and timer queues rather than a network-idle guess; `checkpoint`, `restore` and `fork` (replay-based, including
  a cookie and storage snapshot); action receipts listing the storage writes each act made; `--zygote-after-load`
  forks sessions from an already-loaded page (64-way fork verified on a page with a 3.9 MB DOM); `--deterministic`
  runs with a logical clock and seeded randomness.
- **Security defaults (agent mode):** an ephemeral in-memory cookie and storage partition unless `--profile` is
  given; no `file:` loads from a web document; loopback, RFC 1918 and link-local addresses refused after DNS
  resolution, on fetch, WebSocket and proxy dials; a per-task origin allowlist enforced on every network channel; values
  read on one origin refused toward another (including encoded copies); secrets typed from the OS keyring through
  named handles and redacted from results; text a person cannot see is withheld from the model; SpiderMonkey's
  optimizing JIT tiers off (baseline tiers kept) and a Landlock filesystem ruleset on the headless binaries. The Chrome
  backend runs with Chrome's sandbox on; `--unsafe-no-sandbox` is the only way to turn it off. Each layer is pinned
  by a gate shown to fail without it ([`SECURITY.md`](SECURITY.md)).
- **Agent grants:** `manuk-mcp` takes `--read-origins` and `--write-origins` (origin sets for navigation, reads, typing
  and POSTs), and `--confirm=submit,download,navigate-new-origin` (actions that need `confirm=true`). Credential and
  payment fields are never typed by the agent (HANDOFF), and out-of-set origins are REFUSED on both the in-process and
  Chrome backends (the Chrome blocked-iframe socket residual is listed in the gaps). Flags, verdicts and open gaps: [docs/sprint/BACKENDS.md](docs/sprint/BACKENDS.md#grants-w39b).

## Architecture

| component | crate | implementation | upstream (license) |
|---|---|---|---|
| Networking | `engine/net` | reused | hyper, rustls, tokio (MIT / Apache-2.0) |
| HTML parsing | `engine/html` | reused | [html5ever](https://github.com/servo/html5ever) (MIT / Apache-2.0) |
| DOM | `engine/dom` | own | — |
| Style | `engine/css` | reused, embedded unmodified | [Stylo](https://github.com/servo/stylo), the cascade used by Servo and Firefox (MPL-2.0) |
| Layout | `engine/layout` | own (block, inline, float, table, positioning); flexbox and grid via Taffy | [Taffy](https://github.com/DioxusLabs/taffy) (MIT) |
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
upstream code. Per-site sandboxed renderer processes (a broker owns fetch, cookies and cache) run GUI tabs and agent
sessions with `MANUK_ISOLATE=1`, and are being made the default. The breakdown of each crate, and the boundary with upstream code, is in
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

## Getting started

Requirements: a Rust toolchain; SpiderMonkey's build prerequisites for the `spidermonkey` feature. Linux x86_64 is the
supported platform. macOS and Windows builds are tracked in CI as a known gap and do not build yet.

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
(about 550), box-geometry probes within ±3 px of headless Chromium, real-site fidelity, JavaScript conformance and
performance floors. A capability counts only once a gate has been shown to fail without it, and any measured
regression is reverted. The loop works through a dependency graph of tasks (`docs/sprint/GRAPH.tsv`) aimed at
pre-registered targets for both the agent browser and the human browser; each task must name the target it moves and
show the before and after over three runs. A differential oracle renders a corpus of real sites in Manuk and Chromium
and clusters divergences by root cause, so work goes to the causes that break the most sites. The method is documented in [`docs/loop/`](docs/loop/) and
[`docs/foundation/CONSTITUTION.MD`](docs/foundation/CONSTITUTION.MD). Responsibility for every change rests with the repository owner.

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
