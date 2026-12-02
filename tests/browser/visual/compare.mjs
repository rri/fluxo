// Compares two screenshot folders pixel by pixel in a browser canvas.
// Usage: A=dir B=dir DIFF=dir node compare.mjs  → prints names sorted by changed share, writes diff PNGs.
import { chromium } from 'playwright';
import { readdirSync, readFileSync, writeFileSync, mkdirSync, existsSync } from 'node:fs';

const { A, B, DIFF } = process.env;
mkdirSync(DIFF, { recursive: true });
const browser = await chromium.launch();
const page = await browser.newPage();
await page.setContent('<canvas id=a></canvas><canvas id=b></canvas>');
const rows = [];
for (const f of readdirSync(A).filter((f) => f.endsWith('.png')).sort()) {
  if (process.env.ONLY && !new RegExp(process.env.ONLY).test(f)) continue;
  if (!existsSync(`${B}/${f}`)) { rows.push([f, 'missing', 1]); continue; }
  const a = readFileSync(`${A}/${f}`).toString('base64'), b = readFileSync(`${B}/${f}`).toString('base64');
  const r = await page.evaluate(async ([a, b]) => {
    const load = (s) => new Promise((ok) => { const i = new Image(); i.onload = () => ok(i); i.src = 'data:image/png;base64,' + s; });
    const [ia, ib] = await Promise.all([load(a), load(b)]);
    const w = Math.max(ia.width, ib.width), h = Math.max(ia.height, ib.height);
    const get = (img) => { const c = document.createElement('canvas'); c.width = w; c.height = h; const x = c.getContext('2d'); x.fillStyle = '#ff00ff'; x.fillRect(0, 0, w, h); x.drawImage(img, 0, 0); return x.getImageData(0, 0, w, h); };
    const da = get(ia), db = get(ib);
    const out = new ImageData(w, h); let n = 0;
    for (let i = 0; i < da.data.length; i += 4) {
      const d = Math.abs(da.data[i] - db.data[i]) + Math.abs(da.data[i + 1] - db.data[i + 1]) + Math.abs(da.data[i + 2] - db.data[i + 2]);
      const g = (da.data[i] + da.data[i + 1] + da.data[i + 2]) / 12 + 170;
      if (d > 40) { n++; out.data[i] = 255; out.data[i + 1] = 0; out.data[i + 2] = 0; } else { out.data[i] = out.data[i + 1] = out.data[i + 2] = g; }
      out.data[i + 3] = 255;
    }
    const c = document.createElement('canvas'); c.width = w; c.height = h; c.getContext('2d').putImageData(out, 0, 0);
    return { n, share: n / (w * h), size: `${ia.width}x${ia.height}→${ib.width}x${ib.height}`, png: n ? c.toDataURL().split(',')[1] : null };
  }, [a, b]);
  if (r.png) writeFileSync(`${DIFF}/${f}`, Buffer.from(r.png, 'base64'));
  rows.push([f, r.size, r.share]);
}
rows.sort((x, y) => y[2] - x[2]);
const lines = rows.filter((r) => r[2] > 0).map((r) => `${(r[2] * 100).toFixed(2).padStart(6)}%  ${r[1].padEnd(22)} ${r[0]}`);
writeFileSync(`${DIFF}/report.txt`, lines.join('\n'));
console.log(lines.join('\n') || 'identical');
await browser.close();
