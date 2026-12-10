#!/usr/bin/env node
// W7.H6.4 Chrome arm of the HUMAN-UX input-latency and warm-start rows (read by scripts/human-ux.py).
//   node scripts/ux-probe-chrome.mjs [runs=3] [presses=60]
// input: the same keyecho fixture as `manuk input-bench`. Each keydown's timeStamp is paired with the first
//        requestAnimationFrame timestamp at or after it. That is the frame that carries the key's effect to the
//        screen's update cycle; Chrome's rAF stamp is the frame START, so this is a proxy for presentation, and
//        manuk's number (dispatch + CPU raster) is a different unit. Stated, not hidden.
// warm:  one browser per run: tab 1 loads heavy.html (cold, timed), then tab 2 loads the SAME page (warm, timed) in the
//        already-running browser. Same page both times, so warm/cold is like-for-like. Same as `manuk warm-bench`.
// Output: one JSON object on stdout. Exit 1 if Chrome never produces a keydown frame (probe cannot be trusted).
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
const require = createRequire(import.meta.url);
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const { chromium } = require(process.env.PLAYWRIGHT_CORE || '/home/patrickd/.npm/_npx/381cec31605a419a/node_modules/playwright-core');
const CHROME = process.env.MANUK_CHROME_BIN || '/home/patrickd/.local/chrome-cft/bin/chromium';
const PIN = process.env.MANUK_CHROME_PIN || readFileSync(path.join(ROOT, 'docs/sprint/CHROME_PIN'), 'utf8').trim();
const RUNS = Number(process.argv[2] || 3);
const PRESSES = Number(process.argv[3] || 60);
const url = (rel) => 'file://' + path.join(ROOT, rel);
const KEY = url('tests/fixtures/human/keyecho.html');
const HEAVY = url('tests/fixtures/scroll/heavy.html');
const pct = (a, p) => { const s = [...a].sort((x, y) => x - y); return s[Math.round((s.length - 1) * p)]; };

const out = { chrome_ver: PIN, runs: RUNS, presses: PRESSES, input_p95_ms: [], input_p50_ms: [], first_tab_ms: [], second_tab_ms: [] };
for (let run = 0; run < RUNS; run++) {
  const browser = await chromium.launch({ executablePath: CHROME, args: ['--no-sandbox', '--disable-frame-rate-limit'] });
  // input latency
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  await page.goto(KEY, { waitUntil: 'load' });
  // Endpoint = the first screencast frame (CDP Page.screencastFrame, emitted only on a damaged, composited frame)
  // whose wall-clock stamp is at or after the keydown's wall-clock time. That is the first screen update for the key,
  // pixels included, with no rAF/vsync proxy. Both arms now stop at "first changed frame for this keypress".
  // Bias is against Chrome: the screencast path adds a JPEG encode that manuk's raster-only arm does not pay.
  const cdp = await page.context().newCDPSession(page);
  const frames = [];
  cdp.on('Page.screencastFrame', (fr) => { frames.push(fr.metadata.timestamp * 1000); cdp.send('Page.screencastFrameAck', { sessionId: fr.sessionId }).catch(() => {}); });
  await page.evaluate(() => {
    window.__k = [];
    document.getElementById('i').addEventListener('keydown', (e) => window.__k.push(performance.timeOrigin + e.timeStamp));
  });
  await page.focus('#i');
  await cdp.send('Page.startScreencast', { format: 'jpeg', quality: 20, everyNthFrame: 1 });
  await page.waitForTimeout(200); frames.length = 0;
  for (let i = 0; i < PRESSES; i++) { await page.keyboard.press('a'); await page.waitForTimeout(60); }
  await page.waitForTimeout(150);
  const k = await page.evaluate(() => window.__k);
  await cdp.send('Page.stopScreencast');
  const f = frames;
  await page.close();
  if (k.length !== PRESSES) { console.error(`chrome saw ${k.length}/${PRESSES} keydowns`); process.exit(1); }
  const lat = k.map((t) => { const fr = f.find((x) => x >= t); return fr === undefined ? NaN : fr - t; }).filter((x) => Number.isFinite(x));
  if (lat.length !== k.length) { console.error('a keydown never reached a screen update'); process.exit(1); }
  out.input_p95_ms.push(pct(lat, 0.95)); out.input_p50_ms.push(pct(lat, 0.5));
  // warm start: second tab in an already-running browser
  const t1 = await browser.newPage();
  const c0 = Date.now();
  await t1.goto(HEAVY, { waitUntil: 'load' });
  out.first_tab_ms.push(Date.now() - c0);
  const t2 = await browser.newPage();
  const t = Date.now();
  await t2.goto(HEAVY, { waitUntil: 'load' });
  out.second_tab_ms.push(Date.now() - t);
  await t1.close(); await t2.close();
  await browser.close();
}
console.log(JSON.stringify(out));
