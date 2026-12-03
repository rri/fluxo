// Screenshots every page and state of a seeded instance (BASE, seed ids from SEED) into OUT.
// Run through visual.sh. BASE=… SEED=…/seed.json OUT=dir [ONLY=regex] node capture.mjs
import { chromium } from 'playwright';
import { createHmac } from 'node:crypto';
import { readFileSync, mkdirSync, writeFileSync } from 'node:fs';

const B = process.env.BASE, OUT = process.env.OUT, ONLY = process.env.ONLY ? new RegExp(process.env.ONLY) : null;
const S = JSON.parse(readFileSync(process.env.SEED, 'utf8'));
const PW = 'a long enough password';
mkdirSync(OUT, { recursive: true });
const browser = await chromium.launch();

function base32(text) {
  const abc = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567'; let bits = '';
  for (const ch of text.replace(/[\s=]/g, '').toUpperCase()) bits += abc.indexOf(ch).toString(2).padStart(5, '0');
  const out = []; for (let i = 0; i + 8 <= bits.length; i += 8) out.push(parseInt(bits.slice(i, i + 8), 2));
  return Buffer.from(out);
}
function totp(key, step) {
  const c = Buffer.alloc(8); c.writeBigUInt64BE(BigInt(step));
  const h = createHmac('sha1', key).update(c).digest(); const o = h[h.length - 1] & 15;
  return String((h.readUInt32BE(o) & 0x7fffffff) % 1000000).padStart(6, '0');
}

// Sign each person in once, without JavaScript, and reuse the session everywhere.
const states = {};
for (const u of ['ada', 'kofi', 'lin', 'bob']) {
  const c = await browser.newContext({ baseURL: B, javaScriptEnabled: false }); const p = await c.newPage();
  await p.goto('/login'); await p.getByLabel('Username').fill(u); await p.getByLabel('Password').fill(PW);
  await p.getByRole('button', { name: 'Sign in' }).click();
  if (p.url().includes('/login/2fa')) {
    await p.locator('#code').fill(totp(base32(S.linSecret), Math.floor(Date.now() / 30000) + 1));
    await p.getByRole('button', { name: 'Verify' }).click();
  }
  if (!/\/$|\/\?/.test(p.url()) && !p.url().endsWith('/')) throw new Error(`${u} sign-in ended at ${p.url()}`);
  states[u] = await c.storageState(); await c.close();
}

// [name, who, path or fn, {js: only with/without JS}]
const shots = [
  ['anon-login', null, '/login'],
  ['anon-login-error', null, async (p) => { await p.goto('/login'); await p.getByLabel('Username').fill('ada'); await p.getByLabel('Password').fill('wrong password here'); await p.getByRole('button', { name: 'Sign in' }).click(); }],
  ['anon-signup', null, '/signup'],
  ['anon-signup-invite', null, S.signupLink],
  ['anon-join-bad', null, '/join/not-a-real-token'],
  ['anon-locked', null, '/locked'],
  ['anon-notfound', null, '/no/such/page'],
  ['anon-offline', null, '/offline'],
  ['anon-teamjoin', null, S.teamLink],
  ['anon-2fa', null, async (p) => { await p.goto('/login'); await p.getByLabel('Username').fill('lin'); await p.getByLabel('Password').fill(PW); await p.getByRole('button', { name: 'Sign in' }).click(); }],
  ['anon-recovery', null, async (p) => { await p.goto('/login'); await p.getByLabel('Username').fill('lin'); await p.getByLabel('Password').fill(PW); await p.getByRole('button', { name: 'Sign in' }).click(); await p.goto('/login/recovery'); }],

  ['ada-focus', 'ada', '/'],
  ['ada-focus-derisk', 'ada', '/?show=derisk'],
  ['ada-menu', 'ada', async (p) => { await p.goto('/goals'); await p.locator('summary', { hasText: 'Account' }).click(); }],
  ['ada-goals', 'ada', '/goals'],
  ['ada-goal-new', 'ada', '/goals/new'],
  ['ada-goal-launch', 'ada', `/goals/${S.launch}`],
  ['ada-goal-launch-hover', 'ada', async (p) => { await p.goto(`/goals/${S.launch}`); await p.locator('.node', { hasText: 'API skeleton' }).hover(); }, { js: true }],
  ['ada-goal-addgoal', 'ada', async (p) => { await p.goto(`/goals/${S.launch}#add`); await p.locator('label[for="k-goal"]').click(); }],
  ['ada-goal-payments', 'ada', `/goals/${S.payments}`],
  ['ada-goal-books', 'ada', `/goals/${S.books}`],
  ['ada-goal-empty', 'ada', `/goals/${S.empty}`],
  ['ada-goal-long', 'ada', `/goals/${S.long}`],
  ['ada-goal-post', 'ada', `/goals/${S.post}`],
  ['ada-goal-named', 'ada', `/goals/${S.named}`],
  ['ada-goal-old', 'ada', `/goals/${S.old}`],
  ['ada-goal-history', 'ada', async (p) => { await p.goto(`/goals/${S.launch}`); await p.locator('#hist-h').click(); }],
  ['ada-task', 'ada', S.task],
  ['ada-task-loose', 'ada', S.loose],
  ['ada-teams', 'ada', '/teams'],
  ['ada-team-acme', 'ada', `/teams/${S.acme}`],
  ['ada-team-platform', 'ada', `/teams/${S.platform}`],
  ['ada-team-link', 'ada', async (p) => { await p.goto(`/teams/${S.platform}`); await p.getByRole('button', { name: 'Make a link' }).click(); }],
  ['ada-policy-live', 'ada', async (p) => { await p.goto(`/teams/${S.acme}#policy`); await p.locator('input[name="name_children"]').click(); await p.waitForSelector('#policy-preview:not([hidden])'); }, { js: true }],
  ['ada-policy-inherit', 'ada', async (p) => { await p.goto(`/teams/${S.platform}#policy`); await p.locator('input[data-inherit-all]').uncheck(); await p.locator('input[data-inherit-row="siblings"]').uncheck(); }, { js: true }],
  ['ada-policy-preview', 'ada', async (p) => { await p.goto(`/teams/${S.acme}#policy`); await p.locator('input[name="name_children"]').click(); await p.getByRole('button', { name: 'Preview changes' }).click(); }, { js: false }],
  ['ada-settings', 'ada', '/settings'],
  ['ada-settings-issued', 'ada', async (p) => { await p.goto('/settings'); await p.locator('#rec-user').fill('bob'); await p.getByRole('button', { name: 'Generate a recovery code' }).click(); }],
  ['ada-settings-saved', 'ada', async (p) => { await p.goto('/settings'); await p.locator('form[action="/settings/profile"]').getByRole('button', { name: 'Save' }).click(); }],
  ['ada-delete', 'ada', '/settings/delete'],
  // Access for other programs (API5, API8): a token just made, and an app asking to connect.
  ['ada-settings-token', 'ada', async (p) => { await p.goto('/settings#tok-h'); await p.locator('summary', { hasText: 'Generate a token' }).click(); await p.locator('#tok-name').fill('Weekly report script'); await p.locator('input[name="goals:read"]').check(); await p.locator('input[name="focus:write"]').check(); await p.locator('#tok-pw').fill(PW); await p.getByRole('button', { name: 'Generate token' }).click(); }],
  ['ada-consent', 'ada', '/oauth/authorize?response_type=code&client_id=https%3A%2F%2Freport.example.com%2F&redirect_uri=https%3A%2F%2Freport.example.com%2Fcb&scope=goals%3Aread+focus%3Awrite+teams%3Aread&state=s&code_challenge=' + 'A'.repeat(43) + '&code_challenge_method=S256'],
  ['ada-consent-bad', 'ada', '/oauth/authorize?client_id=https%3A%2F%2Freport.example.com%2F&redirect_uri=https%3A%2F%2Fevil.example%2Fcb'],
  ['lin-consent', 'lin', '/oauth/authorize?response_type=code&client_id=http%3A%2F%2Flocalhost%3A5173%2F&redirect_uri=http%3A%2F%2Flocalhost%3A5173%2Fcb&scope=goals%3Awrite&state=s&code_challenge=' + 'A'.repeat(43) + '&code_challenge_method=S256'],
  ['ada-2fa-setup', 'ada', '/settings/2fa/setup'],

  ['kofi-focus', 'kofi', '/'],
  ['kofi-invitation', 'kofi', `/invitations/${S.launch}`],
  ['kofi-transfer', 'kofi', async (p) => { await p.goto('/'); await p.goto(await p.locator('a[href^="/transfers/"]').first().getAttribute('href')); }],
  ['kofi-goals', 'kofi', '/goals'],
  ['kofi-task-readonly', 'kofi', S.task],
  ['kofi-goal-billing', 'kofi', `/goals/${S.billing}`],
  ['kofi-team-web', 'kofi', `/teams/${S.web}`],
  ['kofi-teams', 'kofi', '/teams'],
  ['kofi-settings', 'kofi', '/settings'],

  ['lin-focus', 'lin', '/'],
  ['lin-goal-shared', 'lin', `/goals/${S.uptime}`],
  ['lin-team-sales', 'lin', `/teams/${S.sales}`],
  ['lin-teams', 'lin', '/teams'],
  ['lin-settings', 'lin', '/settings'],
  ['lin-teamjoin', 'lin', S.teamLink],
  ['lin-delete', 'lin', '/settings/delete'],

  ['bob-focus', 'bob', '/'],
  ['bob-goals', 'bob', '/goals'],
  ['bob-teams', 'bob', '/teams'],
];

const variants = [
  ['desk-light', 1280, 900, 'light', true],
  ['desk-dark', 1280, 900, 'dark', true],
  ['phone-light', 390, 844, 'light', true],
  ['phone-dark', 390, 844, 'dark', true],
  ['desk-nojs', 1280, 900, 'light', false],
  ['phone-nojs', 390, 844, 'light', false],
  ['narrow-light', 320, 640, 'light', true],
];

const failures = [];
for (const [tag, w, h, scheme, js] of variants) {
  const ctxs = {};
  for (const [name, who, what, opt = {}] of shots) {
    if (ONLY && !ONLY.test(`${name}__${tag}`)) continue;
    if (opt.js !== undefined && opt.js !== js) continue;
    const key = who || name;
    if (!ctxs[key]) ctxs[key] = await browser.newContext({ baseURL: B, javaScriptEnabled: js, viewport: { width: w, height: h }, colorScheme: scheme, storageState: who ? states[who] : undefined, reducedMotion: 'reduce' });
    const p = await ctxs[key].newPage();
    try {
      if (typeof what === 'string') await p.goto(what); else await what(p);
      await p.waitForLoadState('networkidle');
      await p.evaluate(() => document.fonts && document.fonts.ready);
      await p.screenshot({ path: `${OUT}/${name}__${tag}.png`, fullPage: true, animations: 'disabled' });
    } catch (e) { failures.push(`${name}__${tag}: ${e.message.split('\n')[0]}`); }
    await p.close();
  }
  for (const c of Object.values(ctxs)) await c.close();
}
writeFileSync(`${OUT}/failures.txt`, failures.join('\n'));
console.log(failures.length ? failures.join('\n') : 'all captured');
await browser.close();
