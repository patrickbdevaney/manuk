#!/usr/bin/env node
// W7.H4: Speedometer 3.1 (WebKit release/3.1) on the Chrome pin; manuk arm = load the same page in `manuk render`
// and report whether the runner ever completes. Usage: node scripts/speedometer-bench.mjs [runs=3] [--iters=N]
//   env: SPD_DIR (checkout of WebKit/Speedometer release/3.1), SPD_PORT
// Chrome arm: headless pin, ?startAutomatically&iterationCount=N, score read from window result (runs/min).
import { createRequire } from 'node:module';
import { readFileSync, appendFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
const require = createRequire(import.meta.url);
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const { chromium } = require(process.env.PLAYWRIGHT_CORE || '/home/patrickd/.npm/_npx/381cec31605a419a/node_modules/playwright-core');
const CHROME = process.env.MANUK_CHROME_BIN || '/home/patrickd/.local/chrome-cft/bin/chromium';
const PIN = process.env.MANUK_CHROME_PIN || readFileSync(path.join(ROOT, 'docs/sprint/CHROME_PIN'), 'utf8').trim();
const RUNS = Number(process.argv.find((a) => /^\d+$/.test(a)) || 3);
const ITERS = Number((process.argv.find((a) => a.startsWith('--iters=')) || '--iters=3').slice(8));
const PORT = process.env.SPD_PORT || 8731;
const browser = await chromium.launch({ executablePath: CHROME, args: ['--no-sandbox'] });
for (let run = 1; run <= RUNS; run++) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  await page.goto(`http://localhost:${PORT}/index.html?startAutomatically&iterationCount=${ITERS}`, { timeout: 60000 });
  const t0 = Date.now();
  await page.waitForFunction(() => document.querySelector('#result-number')?.textContent?.trim(), null, { timeout: 600000, polling: 1000 }).catch(() => {});
  const score = await page.evaluate(() => document.querySelector('#result-number')?.textContent?.trim());
  const row = `chrome\trun${run}\titers=${ITERS}\tscore=${score}\twall_s=${((Date.now() - t0) / 1000).toFixed(0)}\tchrome_ver=${PIN}`;
  console.log(row); appendFileSync(path.join(ROOT, 'docs/sprint/w7/SPEEDOMETER.tsv'), row + '\n');
  await page.close();
}
await browser.close();
