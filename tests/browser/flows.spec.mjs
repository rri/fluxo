// End-to-end account flows in a real browser, with and without JavaScript.
// Tests run in order against one fresh server per project; later tests build on earlier ones.

import { test, expect } from '@playwright/test';
import { createHmac } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';

test.describe.configure({ mode: 'serial' });

const PASSWORD = 'a long enough password';
const state = { secret: null, codes: [], invitee: 'kofi.m', lastStep: null, adaCookies: null };

// ---------------------------------------------------------------- helpers

function base32(text) {
  const abc = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';
  let bits = '';
  for (const ch of text.replace(/[\s=]/g, '').toUpperCase()) bits += abc.indexOf(ch).toString(2).padStart(5, '0');
  const out = [];
  for (let i = 0; i + 8 <= bits.length; i += 8) out.push(parseInt(bits.slice(i, i + 8), 2));
  return Buffer.from(out);
}

function totp(key, t = Date.now()) {
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(Math.floor(t / 1000 / 30)));
  const h = createHmac('sha1', key).update(counter).digest();
  const o = h[h.length - 1] & 15;
  return String(((h.readUInt32BE(o) & 0x7fffffff) % 1_000_000)).padStart(6, '0');
}

/**
 * A code the server hasn't seen: codes can't be replayed, so each must come from a later 30-second
 * step than the last one used. The server also accepts the next step (H1), so this only waits when
 * that one is used up too.
 */
async function freshCode(key) {
  const now = () => Math.floor(Date.now() / 30_000);
  let step = state.lastStep === null ? now() : Math.max(now(), state.lastStep + 1);
  if (step > now() + 1) {
    await new Promise((r) => setTimeout(r, (step - 1) * 30_000 - Date.now() + 500));
    step = Math.max(now(), state.lastStep + 1);
  }
  state.lastStep = step;
  return totp(key, step * 30_000);
}

/** Type a code into the code field: six boxes with JavaScript, one field without. */
async function enterCode(page, code, js, submitName) {
  if (js) {
    const boxes = page.locator('.otp input');
    await expect(boxes).toHaveCount(6);
    await boxes.first().click();
    await page.keyboard.type(code); // the last digit submits the form by itself
  } else {
    await page.locator('#code').fill(code);
    await page.getByRole('button', { name: submitName }).click();
  }
}

async function signOut(page) {
  await page.locator('summary', { hasText: 'Account' }).click();
  await page.getByRole('button', { name: 'Sign out' }).click();
  await expect(page).toHaveURL(/\/login$/);
}

const js = (testInfo) => testInfo.project.use.javaScriptEnabled !== false;

// ---------------------------------------------------------------- tests

test('first person sets up fluxo and turns on 2FA', async ({ page }, info) => {
  await page.goto('/');
  await expect(page).toHaveURL(/\/setup$/);
  // Without the link from the server's log, setup stays closed.
  await expect(page.getByText('Open the setup link from the server’s log')).toBeVisible();
  await page.goto('/setup?token=browser-test-setup');
  await expect(page.getByRole('heading', { name: 'Set up fluxo' })).toBeVisible();
  await page.getByLabel('Username').fill('Ada');
  await page.getByLabel('Password', { exact: true }).fill(PASSWORD);
  await page.getByLabel('Confirm password').fill(PASSWORD);
  await page.getByRole('button', { name: 'Create Administrator account' }).click();

  await expect(page).toHaveURL(/\/settings\/2fa\/setup\?first=1$/);
  await expect(page.getByAltText(/QR code/)).toBeVisible();
  await page.getByText('Can’t scan? Enter this key').click();
  state.secret = base32(await page.locator('.secret').textContent());
  await enterCode(page, await freshCode(state.secret), js(info), 'Turn on 2FA');

  await expect(page.getByRole('heading', { name: 'Save your recovery codes' })).toBeVisible();
  state.codes = await page.locator('#codes span').allTextContents();
  expect(state.codes).toHaveLength(8);
  await page.getByLabel('I’ve saved these somewhere safe').check();
  await page.getByRole('button', { name: 'Continue' }).click();
  await expect(page.getByRole('heading', { name: 'Focus' })).toBeVisible();
  await expect(page.locator('.menu-pop .menu-item b')).toHaveText('ada');
});

test('sign out, then back in with the authenticator', async ({ page }, info) => {
  await page.goto('/login');
  await page.getByLabel('Username').fill('ada');
  await page.getByLabel('Password').fill('wrong password!');
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('alert')).toContainText('don’t match');
  await page.getByLabel('Password').fill(PASSWORD);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page).toHaveURL(/\/login\/2fa$/);
  await enterCode(page, await freshCode(state.secret), js(info), 'Verify');
  await expect(page.getByRole('heading', { name: 'Focus' })).toBeVisible();
  await signOut(page);
});

test('a recovery code signs in once', async ({ page }) => {
  await page.goto('/login');
  await page.getByLabel('Username').fill('ada');
  await page.getByLabel('Password').fill(PASSWORD);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await page.getByRole('link', { name: 'Use a recovery code instead' }).click();
  await page.getByLabel('Recovery code').fill(state.codes[0].toUpperCase());
  await page.getByRole('button', { name: 'Verify' }).click();
  await expect(page).toHaveURL(/\/settings/);
  await expect(page.getByText('7 of 8 left')).toBeVisible();
  state.adaCookies = await page.context().cookies(); // later tests carry on from this session
});

test('theme is saved to the account', async ({ page }, info) => {
  await signInAsAda(page, info);
  await page.goto('/settings');
  if (js(info)) {
    const saved = page.waitForResponse((r) => r.url().endsWith('/settings/theme'));
    await page.getByRole('button', { name: 'Toggle theme' }).click(); // system → light
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
    await saved;
  } else {
    await page.locator('label[for="t-l"]').click();
    await page.locator('#app-h').locator('xpath=../..').getByRole('button', { name: 'Save' }).click();
  }
  await page.goto('/');
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
});

test('an invitation link brings in one new person', async ({ page, browser }, info) => {
  await signInAsAda(page, info);
  await page.goto('/settings');
  await page.getByPlaceholder(/Who is it for/).fill('For Kofi');
  await page.getByRole('button', { name: 'Create invitation link' }).click();
  await expect(page).toHaveURL(/\/settings$/); // a redirect: reloading can't resubmit
  await expect(page.locator('#new-link')).toBeFocused();
  const link = await page.locator('#new-link').inputValue();
  expect(link).toContain('/join/');
  await page.reload();
  await expect(page.locator('#new-link')).toHaveCount(0); // shown once

  const other = await browser.newContext({ javaScriptEnabled: js(info) });
  const guest = await other.newPage();
  await guest.goto(link);
  await guest.getByLabel('Username').fill(state.invitee);
  await guest.getByLabel('Password', { exact: true }).fill(PASSWORD);
  await guest.getByLabel('Confirm password').fill(PASSWORD);
  await guest.getByRole('button', { name: 'Create account' }).click();
  await expect(guest).toHaveURL(/\/settings\/2fa\/setup\?first=1$/);
  await guest.getByRole('link', { name: 'Skip for now' }).click();
  await expect(guest.locator('.menu-pop .menu-item b')).toHaveText(state.invitee);
  await expect(guest.locator('#adm-h')).toHaveCount(0);
  await guest.goto(link);
  await expect(guest.getByRole('heading', { name: 'This link can’t be used' })).toBeVisible();
  await other.close();
});

test('a locked-out person gets back in with an Administrator’s code', async ({ page, browser }, info) => {
  await signInAsAda(page, info);
  await page.goto('/settings');
  await page.locator('#rec-user').fill(state.invitee);
  await page.getByRole('button', { name: 'Generate a recovery code' }).click();
  await expect(page.locator('#issued-code')).toBeFocused();
  const code = await page.locator('#issued-code').inputValue();
  expect(code).toMatch(/^[A-Z2-9]{4}-[A-Z2-9]{4}-[A-Z2-9]{4}$/);

  const other = await browser.newContext({ javaScriptEnabled: js(info) });
  const them = await other.newPage();
  await them.goto('/login');
  await them.getByRole('link', { name: 'Locked out?' }).click();
  await them.getByLabel('Username').fill(state.invitee);
  await them.getByLabel(/Recovery code/).fill(code.toLowerCase());
  await them.getByRole('button', { name: 'Continue' }).click();
  await expect(them).toHaveURL(/\/reset-password$/);
  await them.goto('/settings');
  await expect(them).toHaveURL(/\/reset-password$/); // nothing else until a new password is set
  await them.getByLabel('New password', { exact: true }).fill('a completely new password');
  await them.getByLabel('Confirm new password').fill('a completely new password');
  await them.getByRole('button', { name: 'Save and continue' }).click();
  await expect(them).toHaveURL(/\/settings\/2fa\/setup\?first=1$/);
  await other.close();
});

test('pages send a strict content security policy and break nothing under it', async ({ page }) => {
  const problems = [];
  page.on('console', (m) => { if (m.type() === 'error') problems.push(m.text()); });
  const res = await page.goto('/login');
  expect(res.headers()['content-security-policy']).toContain("script-src 'self'");
  await page.goto('/setup');
  expect(problems).toEqual([]);
});

// ada has 2FA on, so signing in uses a fresh authenticator code. Signing in is tested above; here
// later tests reuse ada's session, and sign in afresh only if it has ended.
async function signInAsAda(page, info) {
  if (state.adaCookies) await page.context().addCookies(state.adaCookies);
  await page.goto('/login');
  if (!page.url().endsWith('/login')) return; // already signed in
  await page.getByLabel('Username').fill('ada');
  await page.getByLabel('Password').fill(PASSWORD);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await enterCode(page, await freshCode(state.secret), js(info), 'Verify');
  await expect(page.getByRole('heading', { name: 'Focus' })).toBeVisible();
  state.adaCookies = await page.context().cookies();
}

test('break a goal down and track a task', async ({ page }, info) => {
  await signInAsAda(page, info);
  await page.goto('/goals');
  await page.getByRole('link', { name: '+ New goal' }).first().click();
  await page.getByLabel('Goal headline').fill('Launch the beta');
  await page.getByLabel('Why it matters').fill('Real teams, real goals.');
  await page.getByRole('button', { name: 'Create goal' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Launch the beta' })).toBeVisible();

  const addStep = async (title, days, needs) => {
    await page.getByLabel('Title', { exact: true }).fill(title);
    await page.getByLabel('Likely duration').fill(days);
    if (needs) await page.getByLabel('It needs (optional)').selectOption({ label: needs });
    await page.getByRole('button', { name: 'Add step' }).click();
  };
  await addStep('Schema', '3');
  await addStep('API', '5', 'Schema');
  // A goal beneath: with JavaScript the task-only fields hide themselves.
  await page.getByLabel('Title', { exact: true }).fill('Accounts');
  await page.locator('label[for="k-goal"]').click();
  if (js(info)) await expect(page.getByLabel('Likely duration')).toBeHidden();
  // A goal needs its why: without one it isn't added.
  if (js(info)) {
    await page.getByRole('button', { name: 'Add step' }).click();
    await expect(page.locator('#st-w')).toBeFocused(); // the browser asks for it
  }
  await page.locator('#st-w').fill('People need accounts to sign in.');
  await page.getByRole('button', { name: 'Add step' }).click();

  const graph = page.locator('.graph');
  await expect(graph.getByText('API')).toBeVisible();
  if (js(info)) {
    await expect(graph).toHaveClass(/enhanced/); // laid out as a graph
  } else {
    await expect(page.getByText('Needs: Schema')).toBeVisible(); // plain list
  }

  await graph.getByRole('link', { name: /API/ }).click();
  await page.locator('label[for="s-p"]').click(); // In progress
  await page.getByLabel('Remaining').fill('2');
  await page.locator('#top').getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('In progress', { exact: true }).first()).toBeVisible();

  await page.getByPlaceholder('New risk…').fill('Vendor API changes');
  await page.getByLabel('Likelihood %').fill('30');
  await page.getByLabel('Impact at least, days').fill('2');
  await page.getByLabel('Impact at most, days').fill('4');
  await page.getByRole('button', { name: 'Add risk' }).click();
  await expect(page.locator('.risk .lk')).toHaveText('30%');
  const slider = page.getByLabel('Likelihood of Vendor API changes');
  if (js(info)) {
    const saved = page.waitForResponse((r) => /\/risks\/\d+$/.test(r.url()) && r.request().method() === 'POST');
    await slider.fill('10'); // saves on change
    await saved;
    await page.waitForLoadState();
    await expect(page.locator('.risk .lk')).toHaveText('10%');
  } else {
    await slider.fill('10');
    await page.locator('.risk form[data-autosave]').getByRole('button', { name: 'Save' }).click();
    await expect(page.locator('.risk .lk')).toHaveText('10%');
  }
  await page.reload();
  await expect(page.getByRole('img', { name: /30% → 10%/ })).toBeAttached();
});

test('a goal shows its forecast', async ({ page }, info) => {
  await signInAsAda(page, info);
  await page.goto('/goals');
  await page.locator('a.goal-card', { has: page.getByRole('heading', { name: 'Launch the beta', exact: true }) }).click();
  await expect(page.getByRole('heading', { name: 'Forecast' })).toBeVisible();
  // New goals start with low coverage, so the finish can't be dated yet.
  await expect(page.locator('.figures .v').first()).toHaveText('nebulous');
  await page.locator('label[for="gc-f"]').click(); // Goal settings: coverage full
  await page.locator('#edit-h').locator('xpath=../..').locator('form[action$="/shape"]').getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('P50 finish')).toBeVisible();
  await expect(page.locator('svg.dist-svg')).toBeVisible();
  await expect(page.locator('.graph [data-path="1"]').first()).toBeAttached();
  if (js(info)) {
    // Hovering a step traces what it needs and what it leads to (GP4).
    await page.locator('.graph .node:not(.anchor)').first().hover();
    await expect(page.locator('.graph')).toHaveClass(/focusing/);
    await expect(page.locator('.graph .node.hl').first()).toBeVisible();
  }
});

test('make a team, bring someone in with a link, move a goal in and invite them to it', async ({ page, browser }, info) => {
  await signInAsAda(page, info);
  await page.goto('/teams');
  await expect(page.getByText('You’re not in a team yet.')).toBeVisible();
  await page.getByLabel('Name').fill('Core');
  await page.getByRole('button', { name: 'Create team' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Core' })).toBeVisible();
  await page.getByRole('button', { name: 'Make a link' }).click();
  const link = await page.locator('#new-link').inputValue();
  expect(link).toContain('/teams/join/');

  const other = await browser.newContext({ javaScriptEnabled: js(info) });
  const them = await other.newPage();
  await them.goto('/login');
  await them.getByLabel('Username').fill(state.invitee);
  await them.getByLabel('Password').fill('a completely new password'); // set in the locked-out test
  await them.getByRole('button', { name: 'Sign in' }).click();
  await them.goto(new URL(link).pathname);
  await them.getByRole('button', { name: 'Join team' }).click();
  await expect(them.getByRole('heading', { level: 1, name: 'Core' })).toBeVisible();
  // Personal goals stay out of view.
  await them.goto('/goals');
  await expect(them.locator('a.goal-card', { has: them.getByRole('heading', { name: 'Launch the beta', exact: true }) })).toHaveCount(0);

  await page.goto('/goals');
  await page.locator('a.goal-card', { has: page.getByRole('heading', { name: 'Launch the beta', exact: true }) }).click();
  await page.getByLabel('Team', { exact: true }).selectOption({ label: 'Core' });
  await page.getByRole('button', { name: 'Move' }).click();
  await expect(page.locator('.space-pill')).toHaveText('Core');
  await page.getByLabel('Team member to invite').selectOption({ label: state.invitee });
  await page.locator('#people').getByRole('button', { name: 'Invite' }).click();
  await expect(page.getByText('Invitation sent.')).toBeVisible();
  await expect(page.getByText('Invited · Contributor')).toBeVisible();

  await them.goto('/');
  await expect(them.locator('.navlink .count')).toHaveText('1');
  await expect(them.getByRole('heading', { name: 'Waiting on you' })).toBeVisible();
  await them.getByRole('link', { name: 'Review' }).click();
  await them.getByRole('button', { name: 'Accept invitation' }).click();
  await expect(them.getByRole('heading', { level: 1, name: 'Launch the beta' })).toBeVisible();
  await expect(them.getByRole('link', { name: '+ Add a step' })).toBeVisible();
  await other.close();

  await page.goto('/');
  await expect(page.getByText(`${state.invitee} joined`).first()).toBeVisible();
});

test('Focus ranks next steps and can start one', async ({ page }, info) => {
  await signInAsAda(page, info);
  await page.goto('/');
  await expect(page.getByRole('heading', { name: 'Next up' })).toBeVisible();
  const items = page.locator('.focus-item');
  await expect(items.first()).toBeVisible();
  await expect(items.first().locator('.gain .v')).toHaveText(/^−\d+\.\dd$/);
  await page.getByRole('link', { name: /^De-risk/ }).click();
  await expect(page.locator('.focus-item .pill.amber').first()).toBeVisible();
  await page.getByRole('link', { name: /^Do/ }).click();
  const start = page.getByRole('button', { name: 'Mark started' }).first();
  if (await start.count()) {
    await start.click();
    await expect(page.getByRole('heading', { name: 'Next up' })).toBeVisible();
  }
});

test('keyboard shortcuts go to real pages (G11)', async ({ page }, info) => {
  test.skip(!js(info), 'shortcuts need JavaScript');
  await signInAsAda(page, info);
  // Each shortcut is pressed only once the page it's on has loaded its script: a key pressed while
  // the next page is still loading reaches no listener (a race seen on Firefox in CI).
  const go = async (key, url) => {
    await page.waitForLoadState('load');
    await page.keyboard.press('g');
    await page.keyboard.press(key);
    await expect(page).toHaveURL(url);
  };
  await page.goto('/');
  await go('g', /\/goals$/);
  await expect(page.getByRole('heading', { name: 'Goals', level: 1 })).toBeVisible();
  await go('t', /\/teams$/);
  await go('s', /\/settings$/);
  await go('f', /\/$/);
  await expect(page.getByRole('heading', { name: 'Focus', level: 1 })).toBeVisible();
  // Typing in a field doesn't navigate.
  await page.goto('/settings');
  await page.locator('#dn').focus();
  await page.keyboard.type('gg');
  await expect(page).toHaveURL(/\/settings$/);
});

/** WCAG 2.1 A/AA violations on the current page, in both colour schemes (G15). */
const AXE = readFileSync(createRequire(import.meta.url).resolve('axe-core/axe.min.js'), 'utf8');
async function accessibilityProblems(page) {
  const found = [];
  for (const colorScheme of ['light', 'dark']) {
    await page.emulateMedia({ colorScheme });
    const violations = await page.evaluate(async (src) => {
      if (!window.axe) (0, eval)(src);
      const r = await window.axe.run(document, { runOnly: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'] });
      return r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`);
    }, AXE);
    found.push(...violations.map((v) => `${colorScheme} ${new URL(page.url()).pathname}: ${v}`));
  }
  return found;
}

test('every page meets WCAG 2.1 AA in light and dark (G15)', async ({ browser }, info) => {
  // Injecting axe needs eval, which fluxo's CSP rightly forbids; this context alone bypasses it.
  // axe itself needs JavaScript, so the no-JavaScript project blocks fluxo's own scripts instead:
  // the page is then exactly the server's HTML.
  const context = await browser.newContext({ bypassCSP: true, javaScriptEnabled: true, baseURL: info.project.use.baseURL });
  if (!js(info)) await context.route('**/static/*.js', (r) => r.abort());
  const page = await context.newPage();
  const problems = [];
  for (const path of ['/login', '/signup', '/locked', '/join/not-a-real-link', '/nope']) {
    await page.goto(path);
    problems.push(...(await accessibilityProblems(page)));
  }
  await signInAsAda(page, info);
  // The account's own theme would override the emulated one; System lets both be checked.
  await page.goto('/settings');
  if (js(info)) {
    const saved = page.waitForResponse((r) => r.url().endsWith('/settings/theme'));
    await page.locator('label[for="t-s"]').click();
    await saved;
  } else {
    await page.locator('label[for="t-s"]').click();
    await page.locator('#app-h').locator('xpath=../..').getByRole('button', { name: 'Save' }).click();
  }
  await page.goto('/goals');
  const goal = await page.locator('a.goal-card', { has: page.getByRole('heading', { name: 'Launch the beta', exact: true }) }).getAttribute('href');
  await page.goto(goal);
  const task = await page.locator('a[href^="/tasks/"]').first().getAttribute('href');
  await page.goto('/teams');
  const team = await page.locator('.team-tree a').first().getAttribute('href');
  for (const path of ['/', '/goals', goal, task, '/goals/new', '/teams', team, '/teams/join/not-a-real-link', '/settings', '/settings/2fa/setup', '/settings/delete', '/admin/stats', '/goals/999999']) {
    await page.goto(path);
    problems.push(...(await accessibilityProblems(page)));
  }
  await context.close();
  expect(problems).toEqual([]);
});

/** Places where the page is wider than the screen: sideways scrolling, or something sticking out of it. */
async function overflow(page) {
  return page.evaluate(() => {
    const W = document.documentElement.clientWidth, out = [];
    if (document.documentElement.scrollWidth > W + 1) out.push(`page is ${document.documentElement.scrollWidth}px wide`);
    const scrolls = (e) => { for (let a = e.parentElement; a && a !== document.body; a = a.parentElement) if (/auto|scroll|hidden/.test(getComputedStyle(a).overflowX)) return true; return false; };
    for (const e of document.querySelectorAll('body *')) {
      const r = e.getBoundingClientRect();
      if (!r.width || !r.height || e.closest('[hidden], .sr-only')) continue;
      if ((r.right > W + 1 || r.left < -1) && !scrolls(e)) out.push(`${e.tagName.toLowerCase()}.${e.className} «${(e.innerText || '').trim().slice(0, 30)}»`);
    }
    return out.slice(0, 5);
  });
}

test('every page fits a phone screen (G17)', async ({ browser }, info) => {
  const context = await browser.newContext({ ...info.project.use, viewport: { width: 320, height: 720 } });
  const page = await context.newPage();
  const problems = [];
  const check = async (path) => {
    for (const width of [320, 390]) {
      await page.setViewportSize({ width, height: 720 });
      await page.goto(path);
      for (const p of await overflow(page)) problems.push(`${width}px ${path}: ${p}`);
    }
  };
  for (const path of ['/login', '/signup', '/locked', '/join/not-a-real-link', '/nope']) await check(path);
  await signInAsAda(page, info);
  await page.goto('/goals');
  const goal = await page.locator('a.goal-card', { has: page.getByRole('heading', { name: 'Launch the beta', exact: true }) }).getAttribute('href');
  await page.goto(goal);
  const task = await page.locator('a[href^="/tasks/"]').first().getAttribute('href');
  await page.goto('/teams');
  const team = await page.locator('.team-tree a').first().getAttribute('href');
  for (const path of ['/', '/goals', goal, task, '/goals/new', '/teams', team, '/teams/join/not-a-real-link', '/settings', '/settings/2fa/setup', '/settings/delete', '/admin/stats', '/goals/999999']) await check(path);
  await context.close();
  expect(problems).toEqual([]);
});

test('on phones, Focus, Goals and Teams float at the bottom right (G8)', async ({ browser }, info) => {
  const context = await browser.newContext({ ...info.project.use, viewport: { width: 390, height: 800 } });
  const page = await context.newPage();
  await signInAsAda(page, info);
  await page.goto('/');
  const nav = page.getByRole('navigation', { name: 'Main' });
  const box = await nav.boundingBox();
  expect(box.y + box.height).toBeLessThanOrEqual(800 - 24); // clear of the bottom edge
  expect(390 - (box.x + box.width)).toBeLessThanOrEqual(24); // at the right
  for (const name of [/^Focus/, 'Goals', 'Teams']) {
    const b = await nav.getByRole('link', { name }).boundingBox();
    expect(b.height).toBeGreaterThanOrEqual(56);
    expect(b.width).toBeGreaterThanOrEqual(80);
  }
  // Only there: nothing in the top bar, and the end of the page isn't covered.
  await expect(page.locator('.topbar-inner > a.navlink')).toHaveCount(0);
  await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight));
  const footer = await page.locator('.site-footer').boundingBox();
  expect(footer.y + footer.height).toBeLessThanOrEqual((await nav.boundingBox()).y + 1);
  await nav.getByRole('link', { name: 'Goals' }).click();
  await expect(page).toHaveURL(/\/goals$/);
  // Wider screens keep them in the top bar.
  await page.setViewportSize({ width: 1024, height: 800 });
  expect((await nav.boundingBox()).y).toBeLessThan(52);
  await context.close();
});

test('pages stay readable offline, read-only, and leave with the person (G20)', async ({ browser }, info) => {
  test.skip(info.project.name !== 'chromium-js', 'service workers: Chromium with JavaScript');
  const context = await browser.newContext({ ...info.project.use });
  const page = await context.newPage();
  await signInAsAda(page, info);
  await page.goto('/goals');
  const goal = await page.locator('a.goal-card', { has: page.getByRole('heading', { name: 'Launch the beta', exact: true }) }).getAttribute('href');
  await page.goto(goal);
  // The worker saves ada's own pages in the background.
  await expect.poll(async () => page.evaluate(async (g) => {
    const keys = await (await caches.open('fluxo-pages')).keys();
    return ['/', '/goals', g].every((p) => keys.some((k) => new URL(k.url).pathname === p));
  }, goal), { timeout: 20_000 }).toBe(true);

  await context.setOffline(true);
  await page.goto(goal);
  await expect(page.getByRole('heading', { level: 1, name: 'Launch the beta' })).toBeVisible();
  await expect(page.locator('.offline-bar')).toContainText(/Offline\. Saved .*\. Read only\./);
  const save = page.locator('form button').first();
  await expect(save).toBeDisabled();
  await page.goto('/');
  await expect(page.getByRole('heading', { name: 'Focus' })).toBeVisible();
  // Pages that are never kept say so.
  await page.goto('/settings');
  await expect(page.getByRole('heading', { name: 'Not saved on this device' })).toBeVisible();

  // Back online: live pages, nothing disabled.
  await context.setOffline(false);
  await page.goto(goal);
  await expect(page.locator('.offline-bar')).toBeHidden();
  await expect(save).toBeEnabled();

  // Signing out deletes every saved page.
  await signOut(page);
  await context.setOffline(true);
  await page.goto(goal);
  await expect(page.getByRole('heading', { name: 'Not saved on this device' })).toBeVisible();
  await context.close();
});

test('inheriting a policy locks what it affects; unticking keeps the values (HI5)', async ({ page }, info) => {
  test.skip(!js(info), 'the locking is a JavaScript enhancement; without it the server ignores inherited values');
  await signInAsAda(page, info);
  await page.goto('/teams');
  await page.getByLabel('Name').fill('Apps');
  await page.getByLabel('Beneath').selectOption({ label: 'Core' });
  await page.getByRole('button', { name: 'Create team' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Apps' })).toBeVisible();
  const all = page.locator('[data-inherit-all]');
  const rowInherit = page.locator('[name="inherit_siblings"]');
  const value = page.locator('[name="in_siblings"]');
  // Starts inheriting everything: every row's Inherited is ticked and locked, and so are its values.
  await expect(all).toBeChecked();
  await expect(rowInherit).toBeChecked();
  await expect(rowInherit).toBeDisabled();
  await expect(value).toBeDisabled();
  await expect(page.locator('[name="accept"]')).toHaveCount(0); // shares aren't accepted (T29)
  // Unticking everything keeps the values, now editable.
  await all.uncheck();
  await expect(rowInherit).not.toBeChecked();
  await expect(value).toBeEnabled();
  await expect(value).toBeChecked();
  // One row: change it, then inherit it again (the value from Core comes back, locked) and let go.
  await value.uncheck();
  await rowInherit.check();
  await expect(value).toBeChecked();
  await expect(value).toBeDisabled();
  await rowInherit.uncheck();
  await expect(value).toBeChecked();
  await expect(value).toBeEnabled();
  // A live preview says what saving would do; nothing is saved until "Save policy" (HI6).
  await expect(page.getByRole('button', { name: 'Preview changes' })).toBeHidden(); // the no-JavaScript route
  await page.locator('[name="name_parent"]').uncheck();
  await expect(page.locator('#policy-preview')).toContainText('If you save');
  await expect(page.locator('#policy-preview')).toContainText('can no longer see Apps’ name');
  await page.reload();
  await expect(page.locator('[name="name_parent"]')).toBeChecked();
  // A team at the top shows the options, turned off.
  await page.goto('/teams');
  await page.locator('.team-tree a', { hasText: 'Core' }).click();
  await expect(page.locator('[data-inherit-all]')).toBeDisabled();
  await expect(page.locator('[name="inherit_siblings"]')).toBeDisabled();
  await expect(page.locator('[name="inherit_siblings"]')).not.toBeChecked(); // its own values apply
  await expect(page.locator('[name="in_siblings"]')).toBeEnabled();
  await expect(page.getByText('Core has no team above it, so there’s nothing to inherit.')).toBeVisible();
});
