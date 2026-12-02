// Side-by-side: A | B for the given names (crop optional). Usage: A=.. B=.. OUT=dir node sbs.mjs name.png [y0 y1]
import { chromium } from 'playwright';
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
const [name, y0 = '0', y1 = '99999'] = process.argv.slice(2);
const { A, B, OUT } = process.env; mkdirSync(OUT, { recursive: true });
const browser = await chromium.launch(); const page = await browser.newPage();
const a = readFileSync(`${A}/${name}`).toString('base64'), b = readFileSync(`${B}/${name}`).toString('base64');
const png = await page.evaluate(async ([a, b, y0, y1]) => {
  const load = (s) => new Promise((ok) => { const i = new Image(); i.onload = () => ok(i); i.src = 'data:image/png;base64,' + s; });
  const [ia, ib] = await Promise.all([load(a), load(b)]);
  const h = Math.min(Math.max(ia.height, ib.height), y1) - y0, w = ia.width;
  const c = document.createElement('canvas'); c.width = w * 2 + 10; c.height = h; const x = c.getContext('2d');
  x.fillStyle = '#f0f'; x.fillRect(0, 0, c.width, h);
  x.drawImage(ia, 0, -y0); x.drawImage(ib, w + 10, -y0);
  return c.toDataURL().split(',')[1];
}, [a, b, +y0, +y1]);
writeFileSync(`${OUT}/${name.replace('.png', '')}-${y0}.png`, Buffer.from(png, 'base64'));
await browser.close();
