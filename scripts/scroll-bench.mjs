#!/usr/bin/env node
// W7.H7 gate: scroll smoothness, manuk vs the Chrome pin, same box, same local fixtures.
//   node scripts/scroll-bench.mjs [runs=3]        env: STALL_MS (mutation: add a per-frame stall to BOTH arms' verdict input)
// Chrome arm: headless pin, wheel-scrolls the page in 60 steps while a requestAnimationFrame loop records
// frame intervals; frame time = interval, dropped = interval > 16.7*1.5 ms. manuk arm: `manuk frame-bench`
// (CPU raster of one scrolled viewport per step; p95 and dropped% = frames > 16.7 ms). Different units of "frame"
// (Chrome presents, manuk paints) -- stated, not hidden. Output rows carry chrome_ver. Exit 1 if any fixture
// is outside the pre-registered bar: manuk p95 <= 16.7 ms and <= max(chrome p95, 16.7) (HUMAN-UX scroll-smooth).
import { createRequire } from 'node:module';
import { execFileSync } from 'node:child_process';
import { appendFileSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
const require = createRequire(import.meta.url);
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const { chromium } = require(process.env.PLAYWRIGHT_CORE || '/home/patrickd/.npm/_npx/381cec31605a419a/node_modules/playwright-core');
const CHROME = process.env.MANUK_CHROME_BIN || '/home/patrickd/.local/chrome-cft/bin/chromium';
const PIN = process.env.MANUK_CHROME_PIN || readFileSync(path.join(ROOT, 'docs/sprint/CHROME_PIN'), 'utf8').trim();
const RUNS = Number(process.argv.find((a) => /^\d+$/.test(a)) || 3);
const STALL = Number(process.env.STALL_MS || 0);
const FIX = ['light', 'heavy', 'fixedhdr', 'busy'];
const q = (a, p) => { const s = [...a].sort((x, y) => x - y); return s[Math.round((s.length - 1) * p)]; };
const browser = await chromium.launch({ executablePath: CHROME, args: ['--no-sandbox'] });
const rows = [];
let red = 0;
for (const f of FIX) {
  const url = 'file://' + path.join(ROOT, `tests/fixtures/scroll/${f}.html`);
  for (let run = 1; run <= RUNS; run++) {
    const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
    await page.goto(url);
    await page.evaluate(() => { window.__t = []; const l = (t) => { window.__t.push(t); requestAnimationFrame(l); }; requestAnimationFrame(l); });
    await page.mouse.move(600, 400);
    for (let i = 0; i < 60; i++) { await page.mouse.wheel(0, 300); await page.waitForTimeout(16); }
    const t = await page.evaluate(() => window.__t); await page.close();
    const d = t.slice(1).map((x, i) => x - t[i] + STALL);
    const c = { p95: q(d, 0.95), drop: 100 * d.filter((x) => x > 25).length / d.length };
    let m = { p95: NaN, drop: NaN };
    const out = execFileSync(path.join(ROOT, 'target/release/manuk'), ['frame-bench', url, '--frames', '60'], { encoding: 'utf8' });
    const g = (k) => Number((out.match(new RegExp(k + '=([\\d.]+)')) || [])[1]);
    m = { p95: g('p95_ms') + STALL, drop: g('dropped_pct') };
    if (STALL && !Number.isFinite(m.drop)) m.drop = 100;
    const ok = m.p95 <= 16.7 && m.p95 <= Math.max(c.p95, 16.7);
    if (!ok) red++;
    rows.push(`${f}\trun${run}\tmanuk_p95=${m.p95.toFixed(2)}\tmanuk_drop%=${m.drop.toFixed(1)}\tchrome_p95=${c.p95.toFixed(2)}\tchrome_drop%=${c.drop.toFixed(1)}\t${ok ? 'ok' : 'OVER'}\tchrome_ver=${PIN}`);
    console.log(rows[rows.length - 1]);
  }
}
await browser.close();
console.log(`rows over bar: ${red}/${rows.length}`);
process.exit(red ? 1 : 0);
