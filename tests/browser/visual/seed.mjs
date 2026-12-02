// Seeds a fresh fluxo instance (BASE) through its own forms, covering as many page states as possible.
// Writes the ids it needs later to $DATA/seed.json.
import { chromium } from 'playwright';
import { createHmac } from 'node:crypto';
import { writeFileSync } from 'node:fs';

const B = process.env.BASE;
const PW = 'a long enough password';
const browser = await chromium.launch();
const ctx = () => browser.newContext({ baseURL: B, javaScriptEnabled: false, viewport: { width: 1280, height: 900 } });
const S = {};

function base32(text) {
  const abc = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567'; let bits = '';
  for (const ch of text.replace(/[\s=]/g, '').toUpperCase()) bits += abc.indexOf(ch).toString(2).padStart(5, '0');
  const out = []; for (let i = 0; i + 8 <= bits.length; i += 8) out.push(parseInt(bits.slice(i, i + 8), 2));
  return Buffer.from(out);
}
function totp(key) {
  const c = Buffer.alloc(8); c.writeBigUInt64BE(BigInt(Math.floor(Date.now() / 30000)));
  const h = createHmac('sha1', key).update(c).digest(); const o = h[h.length - 1] & 15;
  return String((h.readUInt32BE(o) & 0x7fffffff) % 1000000).padStart(6, '0');
}
const idOf = (url, kind) => url.split(`/${kind}/`)[1].split(/[?#/]/)[0];

async function inviteLink(ada, note) {
  await ada.goto('/settings');
  await ada.locator('form[action="/settings/admin/invites"] input[name="note"]').fill(note);
  await ada.locator('form[action="/settings/admin/invites"] button').click();
  return new URL(await ada.locator('#new-link').inputValue()).pathname;
}
async function signup(path, u) {
  const c = await ctx(); const p = await c.newPage();
  await p.goto(path);
  await p.getByLabel('Username').fill(u); await p.getByLabel('Password', { exact: true }).fill(PW);
  await p.getByLabel('Confirm password').fill(PW);
  await p.locator('form button').click();
  return p;
}
async function newTeam(p, name, parent) {
  await p.goto('/teams'); await p.getByLabel('Name').fill(name);
  if (parent) await p.getByLabel('Beneath').selectOption({ label: parent });
  await p.getByRole('button', { name: 'Create team' }).click();
  return idOf(p.url(), 'teams');
}
async function teamLink(p, team, note = '') {
  await p.goto(`/teams/${team}`);
  if (note) await p.locator('#invites input[name="note"]').fill(note);
  await p.getByRole('button', { name: 'Make a link' }).click();
  return new URL(await p.locator('#new-link').inputValue()).pathname;
}
async function join(p, link) { await p.goto(link); await p.getByRole('button', { name: 'Join team' }).click(); }
async function newGoal(p, title, why, space) {
  await p.goto('/goals/new'); await p.getByLabel('Goal headline').fill(title); await p.getByLabel('Why it matters').fill(why);
  if (space) { const sel = p.getByLabel('Where it lives'); const v = await sel.locator('option', { hasText: space }).first().getAttribute('value'); await sel.selectOption(v); }
  await p.getByRole('button', { name: 'Create goal' }).click();
  return idOf(p.url(), 'goals');
}
async function addTask(p, goal, title, est, needs) {
  await p.goto(`/goals/${goal}`);
  const f = p.locator('form[action$="/steps"]');
  await f.locator('input[name="title"]').fill(title);
  await f.locator('input[name="estimate"]').fill(est);
  if (needs) await f.locator('select[name="needs"]').selectOption({ label: needs });
  await f.getByRole('button', { name: 'Add step' }).click();
}
async function addSubgoal(p, goal, title, why) {
  await p.goto(`/goals/${goal}`);
  const f = p.locator('form[action$="/steps"]');
  await f.locator('input[name="title"]').fill(title);
  await f.locator('label[for=\"k-goal\"]').click();
  await f.locator('textarea[name="why"]').fill(why);
  await f.locator('label[for=\"cv-p\"]').click();
  await f.getByRole('button', { name: 'Add step' }).click();
}
async function stepHref(p, goal, title) {
  await p.goto(`/goals/${goal}`);
  return p.locator('.path-list a.node', { hasText: title }).getAttribute('href');
}
async function addRisk(p, path, title, lk, min, max) {
  await p.goto(path);
  const f = p.locator('form[action$="/risks"]');
  await f.locator('[name="title"]').fill(title); await f.locator('[name="likelihood"]').fill(lk);
  await f.locator('[name="min"]').fill(min); await f.locator('[name="max"]').fill(max);
  await f.getByRole('button', { name: 'Add risk' }).click();
}
async function coverage(p, goal, value) {
  await p.goto(`/goals/${goal}#edit`);
  const f = p.locator(`form[action="/goals/${goal}/shape"]`);
  await f.locator(`label[for="gc-${value[0]}"]`).click();
  await f.getByRole('button', { name: 'Save' }).click();
}

// ---- Administrator
const A = await ctx(); const ada = await A.newPage();
await ada.goto('/setup?token=visual');
await ada.getByLabel('Username').fill('ada'); await ada.getByLabel('Password', { exact: true }).fill(PW);
await ada.getByLabel('Confirm password').fill(PW); await ada.locator('form button').click();
const kofi = await signup(await inviteLink(ada, 'kofi'), 'kofi');
const lin = await signup(await inviteLink(ada, 'lin'), 'lin');
const bob = await signup(await inviteLink(ada, 'bob'), 'bob');
// lin turns on 2FA from the first-run setup page she lands on
await lin.goto('/settings/2fa/setup?first=1');
S.linSecret = (await lin.locator('.secret').innerText()).trim();
const secret = base32(S.linSecret);
await lin.locator('#code').fill(totp(secret)); await lin.getByRole('button', { name: 'Turn on 2FA' }).click();
S.signupLink = await inviteLink(ada, 'For Dana in design');

// ---- teams
S.acme = await newTeam(ada, 'Acme');
S.platform = await newTeam(ada, 'Platform', 'Acme');
S.sales = await newTeam(ada, 'Sales', 'Acme');
await join(kofi, await teamLink(ada, S.acme));
await join(kofi, await teamLink(ada, S.platform));
await join(bob, await teamLink(ada, S.platform));
await join(lin, await teamLink(ada, S.sales));
await ada.goto(`/teams/${S.sales}`); await ada.locator('#leave').getByRole('button', { name: 'Leave team' }).click();
S.web = await newTeam(kofi, 'Web');
await kofi.goto(`/teams/${S.web}`);
await kofi.getByLabel(/Propose a new place/).selectOption({ label: 'Beneath Acme' });
await kofi.getByRole('button', { name: 'Propose' }).click();
S.teamLink = await teamLink(ada, S.acme, 'Welcome aboard');

// ---- goals
S.launch = await newGoal(ada, 'Launch the beta', 'Invite the first 50 teams and learn what they need.', 'Acme › Platform');
await addTask(ada, S.launch, 'Schema', '3');
await addTask(ada, S.launch, 'API skeleton', '5', 'Schema');
await addTask(ada, S.launch, 'Invite flow', '2', 'API skeleton');
await addSubgoal(ada, S.launch, 'Payments', 'Charge for the beta from day one.');
await coverage(ada, S.launch, 'full');
await addRisk(ada, `/goals/${S.launch}`, 'Vendor API changes', '30', '2', '5');
S.task = await stepHref(ada, S.launch, 'API skeleton');
await addRisk(ada, S.task, 'Rate limits unknown', '50', '1', '3');
S.payments = idOf(await stepHref(ada, S.launch, 'Payments'), 'goals');
await addTask(ada, S.payments, 'Pick a provider', '2');
// kofi: invited to contribute, and asked to take over another goal
S.uptime = await newGoal(ada, 'Improve uptime', 'Customers notice every outage.', 'Acme › Platform');
await ada.goto(`/goals/${S.launch}`);
await ada.getByLabel('Team member to invite').selectOption({ label: 'kofi' });
await ada.locator('#people form[action$="/people"] select[name="role"]').last().selectOption('contributor');
await ada.locator('#people').getByRole('button', { name: 'Invite' }).click();
await ada.goto(`/goals/${S.uptime}`);
await ada.getByLabel('Transfer to').selectOption({ label: 'kofi' });
await ada.getByLabel('Note for them').fill('You know this system best.');
await ada.getByRole('button', { name: 'Request' }).click();
// shares: one waiting (Launch → Sales), one accepted (Uptime → Sales)
for (const g of [S.launch, S.uptime]) {
  await ada.goto(`/goals/${g}`);
  await ada.getByLabel('Team to share with').selectOption({ label: 'Acme › Sales' });
  await ada.getByRole('button', { name: 'Share' }).click();
}
await lin.goto(`/teams/${S.sales}`);
await lin.locator('li', { hasText: 'Improve uptime' }).getByRole('button', { name: 'Accept' }).click();
// bob makes a goal in Platform, then is removed
S.billing = await newGoal(bob, 'Migrate billing', 'The old system is end-of-life in March.', 'Acme › Platform');
await kofi.goto(`/teams/${S.platform}`);
await kofi.locator('#members li', { hasText: 'bob' }).getByRole('button', { name: 'Remove' }).click();
// Personal goals in different states
S.books = await newGoal(ada, 'Read more books', 'Two a month keeps ideas fresh.');
await addTask(ada, S.books, 'Make a list', '1');
S.empty = await newGoal(ada, 'Hire a designer', 'Design debt is slowing every release.');
S.long = await newGoal(ada, 'A very long goal headline that keeps going well past what fits on one line of the card at all',
  'And a why that is also long enough to wrap onto a second line on a phone and be cut off on wider screens, because it keeps going and going.');
S.post = await newGoal(ada, 'Write the launch post', 'People need to hear about it.');
await addTask(ada, S.post, 'Draft', '1');
const draft = await stepHref(ada, S.post, 'Draft');
await ada.goto(draft); await ada.locator('label[for=\"s-d\"]').click(); await ada.getByRole('button', { name: 'Save' }).first().click();
S.named = await newGoal(ada, 'Pick a name', 'Everything else needs one.');
await ada.goto(`/goals/${S.named}#edit`); await ada.getByRole('button', { name: 'Mark achieved' }).last().click();
S.old = await newGoal(ada, 'Old idea', 'Seemed good at the time.');
await ada.goto(`/goals/${S.old}`); await ada.getByRole('button', { name: 'Archive goal' }).click();
// an unattached task
S.tidy = await newGoal(ada, 'Tidy up', 'A clear desk, a clear mind.');
await addTask(ada, S.tidy, 'Clean desk', '1');
S.loose = await stepHref(ada, S.tidy, 'Clean desk');
await ada.goto(S.loose); await ada.getByLabel('Stop feeding Tidy up').click();
// a started task
await ada.goto(S.task); await ada.locator('label[for=\"s-p\"]').click(); await ada.getByRole('button', { name: 'Save' }).first().click();
// calendar and days off
await ada.goto('/settings'); await ada.locator('#off-from').fill('2026-12-24'); await ada.locator('#off-to').fill('2026-12-31');
await ada.locator('form[action="/settings/calendar/days-off"]').getByRole('button', { name: 'Add' }).click();
// kofi watches billing
await kofi.goto(`/goals/${S.billing}`);
if (await kofi.getByRole('button', { name: 'Watch' }).count()) await kofi.getByRole('button', { name: 'Watch' }).click();

writeFileSync(`${process.env.DATA}/seed.json`, JSON.stringify(S, null, 2));
console.log(JSON.stringify(S, null, 2));
await browser.close();
