// FL.P1.8.b: what pinned Chrome answers on the four gates' own fixtures.
// Run from the repo root:  NODE_PATH=<dir holding playwright-core> node docs/sprint/fl/p1-8b/chrome_oracle.js
const fs = require('fs'), os = require('os');
const { chromium } = require('playwright-core');
const pin = process.env.MANUK_CHROME_PIN;
const fixture = (f, n) => fs.readFileSync('engine/page/tests/' + f, 'utf8').match(new RegExp(`const ${n}: &str = r##?"([\\s\\S]*?)"##?;`))[1];
(async () => {
  const b = await chromium.launch({ executablePath: os.homedir() + '/.local/chrome-cft/bin/chromium' });
  if (!pin || b.version() !== pin) throw new Error(`chrome ${b.version()} != pin ${pin}`);
  console.log('chrome_ver=' + pin);
  const p = await b.newPage({ viewport: { width: 800, height: 900 } });
  const load = (f, n) => p.setContent(fixture(f, n), { waitUntil: 'load' });
  await load('g_keyframe_interpolation.rs', 'HTML');
  console.log('keyframe:', await p.textContent('#out'));
  await load('g_a_banner_wins_the_click.rs', 'HTML');
  console.log('banner:', await p.evaluate(() => ['l1','l2','l3','l4','l6','l5'].map(i => { const r = document.getElementById(i).getBoundingClientRect(); return i + '=' + document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2).id; }).join(' ')));
  await load('g_animation_events.rs', 'HTML');
  const w = () => p.evaluate(() => document.getElementById('a').getBoundingClientRect().width.toFixed(1));
  const w0 = await w(); await p.waitForTimeout(500); const wm = await w(); await p.waitForTimeout(2500);
  console.log('events:', `w0=${w0} w500ms=${wm}`, await p.evaluate(() => LOG.join('|')));
  for (const [n, text] of [['PREFILLED', '16'], ['HTML', '11/']]) {
    await load('g_type_text_inputevent.rs', n);
    await p.focus('#d');
    if (n === 'PREFILLED') await p.$eval('#d', e => e.select());
    await p.keyboard.type(text);
    await p.evaluate(() => __report());
    console.log('type ' + n + ':', await p.textContent('#log'));
  }
  await b.close();
})();
