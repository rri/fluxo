// Screenshots for the README: seeds a fresh fluxo instance (BASE) through its own forms with a
// small, realistic plan, then captures a few pages into OUT (docs/screenshots).
// Run through ./visual.sh readme BIN.
import { chromium } from 'playwright';
import { mkdirSync } from 'node:fs';

const B = process.env.BASE;
const OUT = process.env.OUT;
const PW = 'a long enough password';
const browser = await chromium.launch();
const ctx = (opts = {}) => browser.newContext({ baseURL: B, viewport: { width: 1280, height: 900 }, ...opts });
const idOf = (url, kind) => url.split(`/${kind}/`)[1].split(/[?#/]/)[0];

async function inviteLink(p) {
  await p.goto('/settings');
  await p.locator('form[action="/settings/admin/invites"] button').click();
  return new URL(await p.locator('#new-link').inputValue()).pathname;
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
async function join(p, by, team) {
  await by.goto(`/teams/${team}`);
  await by.getByRole('button', { name: 'Make a link' }).click();
  const link = new URL(await by.locator('#new-link').inputValue()).pathname;
  await p.goto(link); await p.getByRole('button', { name: 'Join team' }).click();
}
async function newGoal(p, title, why, space) {
  await p.goto('/goals/new'); await p.getByLabel('Goal headline').fill(title); await p.getByLabel('Why it matters').fill(why);
  if (space) { const sel = p.getByLabel('Where it lives'); const v = await sel.locator('option', { hasText: space }).first().getAttribute('value'); await sel.selectOption(v); }
  await p.getByRole('button', { name: 'Create goal' }).click();
  return idOf(p.url(), 'goals');
}
async function addTask(p, goal, title, est, needs, clarity) {
  await p.goto(`/goals/${goal}`);
  const f = p.locator('form[action$="/steps"]');
  await f.locator('input[name="title"]').fill(title);
  await f.locator('input[name="estimate"]').fill(est);
  if (clarity) await f.locator(`label[for="c-${clarity[0]}"]`).click();
  if (needs) await f.locator('select[name="needs"]').selectOption({ label: needs });
  await f.getByRole('button', { name: 'Add step' }).click();
}
async function addSubgoal(p, goal, title, why) {
  await p.goto(`/goals/${goal}`);
  const f = p.locator('form[action$="/steps"]');
  await f.locator('input[name="title"]').fill(title);
  await f.locator('label[for="k-goal"]').click();
  await f.locator('textarea[name="why"]').fill(why);
  await f.locator('label[for="cv-f"]').click();
  await f.getByRole('button', { name: 'Add step' }).click();
}
async function stepHref(p, goal, title) {
  await p.goto(`/goals/${goal}`);
  return p.locator('.path-list a.node', { hasText: title }).first().getAttribute('href');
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
async function status(p, href, s) {
  await p.goto(href); await p.locator(`label[for="s-${s[0]}"]`).click();
  await p.getByRole('button', { name: 'Save' }).first().click();
}

// ---- people and teams
const A = await ctx(); const ada = await A.newPage();
await ada.goto('/setup?token=visual');
await ada.getByLabel('Username').fill('ada'); await ada.getByLabel('Password', { exact: true }).fill(PW);
await ada.getByLabel('Confirm password').fill(PW); await ada.locator('form button').click();
const kofi = await signup(await inviteLink(ada), 'kofi');
const lin = await signup(await inviteLink(ada), 'lin');
const sam = await signup(await inviteLink(ada), 'sam');
const orbit = await newTeam(ada, 'Orbit');
const product = await newTeam(ada, 'Product', 'Orbit');
await newTeam(ada, 'Infrastructure', 'Orbit');
for (const p of [kofi, lin, sam]) await join(p, ada, product);
await join(kofi, ada, orbit);

// ---- the plan
const launch = await newGoal(ada, 'Launch the public beta',
  'Open the doors to the first 50 teams and learn what they need most.', 'Orbit › Product');
await addTask(ada, launch, 'Database schema', '3', null, 'high');
await addTask(ada, launch, 'API skeleton', '5', 'Database schema', 'medium');
await addTask(ada, launch, 'Simulation engine', '8', 'Database schema', 'medium');
await addTask(ada, launch, 'Path view', '6', 'Simulation engine', 'medium');
await addTask(ada, launch, 'Invite flow', '3', 'API skeleton', 'high');
await addTask(ada, launch, 'Hosting & deploy', '2', null, 'high');
await addSubgoal(ada, launch, 'Accounts & sign-in', 'Every team needs its own space from the first day.');
const accounts = idOf(await stepHref(ada, launch, 'Accounts & sign-in'), 'goals');
await addTask(ada, accounts, 'Password sign-in', '3', null, 'high');
await addTask(ada, accounts, 'Two-factor authentication', '2', 'Password sign-in', 'medium');
await coverage(ada, launch, 'full');
await addRisk(ada, await stepHref(ada, launch, 'Simulation engine'), 'Too slow above 500 steps', '40', '3', '8');
await addRisk(ada, `/goals/${launch}`, 'Payment provider review drags on', '25', '2', '5');
await status(ada, await stepHref(ada, launch, 'Database schema'), 'done');
await status(ada, await stepHref(ada, launch, 'API skeleton'), 'progress');

const community = await newGoal(kofi, 'Grow the community',
  'Teams that learn from each other stay longer.', 'Orbit › Product');
await addTask(kofi, community, 'Write the launch post', '2', null, 'high');
await addTask(kofi, community, 'Open a forum', '1', null, 'medium');
await coverage(kofi, community, 'partial');

const run = await newGoal(ada, 'Run a half marathon', 'Something that’s just mine.');
await addTask(ada, run, 'Build up to 15 km', '20', null, 'medium');
await coverage(ada, run, 'full');

// ---- screenshots
mkdirSync(OUT, { recursive: true });
const state = await A.storageState();
async function shot(name, path, { w = 1280, h = 860, scheme = 'light', scale = 2, upTo, scrollTo } = {}) {
  const c = await browser.newContext({ baseURL: B, viewport: { width: w, height: h }, deviceScaleFactor: scale,
    colorScheme: scheme, storageState: state, reducedMotion: 'reduce' });
  const p = await c.newPage();
  await p.goto(path); await p.waitForLoadState('networkidle');
  if (scrollTo) {
    // Bring a section up under the top bar (it stays pinned).
    const y = (await p.locator(scrollTo).first().boundingBox()).y;
    await p.evaluate((top) => window.scrollTo(0, top), y - 88);
  }
  if (upTo) {
    // From the top of the page to just below the last element matching `upTo`.
    const box = await p.locator(upTo).last().boundingBox();
    await p.screenshot({ path: `${OUT}/${name}.png`, fullPage: true, clip: { x: 0, y: 0, width: w, height: Math.ceil(box.y + box.height + 40) } });
  } else {
    await p.screenshot({ path: `${OUT}/${name}.png` });
  }
  await c.close();
}
// Updates from seeding would fill Focus: read them first, so Next up leads.
await ada.goto('/'); await ada.getByRole('button', { name: 'Mark all read' }).click();
await shot('goal', `/goals/${launch}`, { upTo: '.graph-card' });
await shot('focus', '/', { h: 900, scrollTo: 'text=Next up' });
await shot('goals', '/goals', { upTo: 'a.goal-card' });
await shot('team', `/teams/${product}`, { scheme: 'dark', upTo: '#members' });
await shot('phone', `/goals/${launch}`, { w: 390, h: 844, scheme: 'dark', scale: 3 });
await browser.close();
console.log(`screenshots in ${OUT}`);
