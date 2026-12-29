# A1 — the full-browser agent suite (finish-line row A1)

60 flows a real browser must handle, run on two arms, 3 runs each: `python3 -I bench/agent-tasks/full-browser/run.py`.
The flows, their verify conditions and these rules were written **before the first measured run** and are not tuned to results.
Bar (docs/research/FINISH-LINE.md A1): **>= Chrome-driven agents, 0 engine-attributed failures outside the band.**

## What it is (and is not)
* **Scripted, model-free.** Each flow is a short list of semantic steps (`goto`, `click NAME`, `type NAME TEXT`, `upload`, `download`, `tab N`,
  `dialog`, `restart`, ...). Both arms resolve NAME against their own accessibility tree (case-insensitive, exact > prefix > substring,
  passive roles such as headings never win a click). So the number is the BROWSER's capability, not a model's skill. Token cost and
  model-driven pass rates stay in the 40-task suite.
* **Verified by what the server saw** (`verify.py`): every flow lives under `/f/<ID>/` on a local fixture server that logs method, path, query,
  cookies, form fields, multipart file names + sha256, and page beacons. The agent's own words are never read. Files the browser saved are
  compared by sha256. Text the agent read is checked only where reading IS the task (SPA, PDF, redirects, encodings).
* **A flow passes iff every step completes AND its condition holds** (a step error is a fail even if the server happened to see the effect).
* Two hosts, `127.0.0.1` and `localhost`, are two sites (cross-origin iframe, cookie separation, CORS, SameSite).

## Arms
| arm | what runs |
|---|---|
| manuk | `manuk-mcp --backend engine --profile DIR --download-dir DIR` (the default agent backend) |
| playwright | `@playwright/mcp@0.0.83` on Chrome for Testing at `docs/sprint/CHROME_PIN` (145.0.7632.116), headless, `--user-data-dir DIR` |
Each flow gets a fresh profile directory. `restart` closes the browser and reopens the **same** profile (that is "persisted profile reused across runs").
Uploads are read from `target/fb-up/` (inside the repo: Playwright MCP only reads uploads from its allowed roots; manuk gets `confirm=true`).

## Families (60)
profile persistence A01-A06 · login/session B01-B04,B06,B07 · forms C01-C07 · upload/download D01-D06 · popups/tabs/dialogs E01-E06 ·
iframes F01-F07 · shadow DOM G01-G05 · SPAs H01-H06 · PDF I01-I04 · other browser behaviour J01-J04,J05,J06,J08.
(Ids keep gaps where a flow was cut from 69 to 60 before any measured run.)

## Frozen expectations worth stating
* B04 (changed 2026-12-29, FL.A5.e, after the first measured runs): it now starts with `goto logout`, so that it begins logged out
  on a profile shared between flows (`soak.py`). Its verify condition is unchanged. A1 gives every flow a fresh profile, where
  there is no session to drop; earlier A1 results were taken without this step.
* A02: a session cookie (no Max-Age) must NOT survive a restart (browser semantics); the check is "cookie dropped".
* I01/I02/I04 read PDF text. Headless Chrome shows no PDF viewer, so the Chrome arm cannot read them: that is the ceiling, reported as is.
  I03 (PDF as an attachment) is a download flow both arms can pass.
* Playwright MCP is the Chrome-driven agent arm; `manuk-mcp --backend chrome` (the CDP layer) is not scored here.

## Controls (the gate can go red)
`--mutate skip_click` makes the click step a no-op: every flow that contains a click must fail on the manuk arm (checked in `report.py`).
`--mutate no_restart` keeps the browser alive across `restart`: A02 (session cookie dropped) must turn red.

## Limits (said once)
Logged-in third-party sites need test accounts (none supplied): login flows use a local fixture. WebSocket, WebAuthn, camera, print, and
extensions are not covered. One Chrome version; one viewport.
