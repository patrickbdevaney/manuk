#!/usr/bin/env node
// W7.H9.d Chrome arm of the HUMAN-UX text-edit + clipboard rows (read by scripts/human-ux.py).
//   node scripts/ux-probe-textedit-chrome.mjs
// Runs the same keystroke script as `manuk textedit-probe` (shell/src/text_probe.rs) on the same fixture and prints
// one JSON line of the same shape: {edit_value, edit_sel, paste_value, copy_writes}. Exit 1 if the script cannot run.
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
const require = createRequire(import.meta.url);
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const { chromium } = require(process.env.PLAYWRIGHT_CORE || '/home/patrickd/.npm/_npx/381cec31605a419a/node_modules/playwright-core');
const CHROME = process.env.MANUK_CHROME_BIN || '/home/patrickd/.local/chrome-cft/bin/chromium';
const FIXTURE = 'file://' + path.join(ROOT, 'tests/fixtures/human/textedit.html');
const PIN = process.env.MANUK_CHROME_PIN || readFileSync(path.join(ROOT, 'docs/sprint/CHROME_PIN'), 'utf8').trim();

const browser = await chromium.launch({ executablePath: CHROME, args: ['--no-sandbox'] });
const ctx = await browser.newContext();
// file:// has no origin to grant to; clipboard reads are checked, not assumed
const page = await ctx.newPage();
await page.goto(FIXTURE, { waitUntil: 'load' });

// edit: select-all + type "hello world again" on #i, then Backspace x3
await page.focus('#i');
await page.keyboard.press('Control+a');
await page.keyboard.type('hello world again');
for (let k = 0; k < 3; k++) await page.keyboard.press('Backspace');
const edit = await page.evaluate(() => {
  const f = document.getElementById('i');
  return { v: f.value, s: f.selectionStart, e: f.selectionEnd };
});

// paste: #c = "XY", caret after "X", Ctrl+V. The clipboard is seeded by Chrome's own copy of #seed
// ("PASTED"), the same content manuk's probe seeds with set_host_clipboard (file:// has no origin to
// grant clipboard permissions to, so readText/writeText are unavailable here).
await page.evaluate(() => { const r = document.createRange(); r.selectNodeContents(document.getElementById('seed')); const s = window.getSelection(); s.removeAllRanges(); s.addRange(r); });
await page.keyboard.press('Control+c');
await page.focus('#c');
await page.keyboard.press('End');
await page.keyboard.press('ArrowLeft');
await page.keyboard.press('Control+v');
const paste = await page.evaluate(() => document.getElementById('c').value);

// copy: select "Hello" in #ce, Ctrl+C. The copy event carries what the browser put on the clipboard.
await page.evaluate(() => {
  window.__copied = [];
  document.addEventListener('copy', () => window.__copied.push(window.getSelection().toString()));
  const t = document.getElementById('ce').firstChild;
  window.getSelection().setBaseAndExtent(t, 0, t, 5);
});
await page.focus('#ce');
await page.evaluate(() => {
  const t = document.getElementById('ce').firstChild;
  window.getSelection().setBaseAndExtent(t, 0, t, 5);
});
await page.keyboard.press('Control+c');
const copied = await page.evaluate(() => window.__copied);

await browser.close();
console.log(JSON.stringify({
  chrome_ver: PIN,
  edit_value: edit.v,
  edit_sel: [edit.s, edit.e],
  paste_value: paste,
  copy_writes: copied,
}));
