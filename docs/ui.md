# fluxo: the interface

What every page looks like and does, in each state, and how its markup and styles are built.
`spec.md` says what the app does; this says how that's shown. The two share rule ids where they
overlap (G8, G20 …).

## 1. Everywhere

**Frame.** Every page has the footer (source link · licence; stacked under 430px). Signed-in pages
have the top bar: wordmark (to Focus), Focus (with a count of new items), Goals, Teams, a theme
button (JavaScript only) and the account menu (name, Settings, Sign out). Signed-out pages instead
put a small centred card under a large wordmark.

**Widths.** One column, 880px wide (680px for single-purpose pages: new goal, invitations, team
links, account deletion, policy preview). Two breakpoints:

| Width | What changes |
|---|---|
| ≤ 640px (phone) | Focus, Goals and Teams float as large buttons at the bottom right (G8), and the page leaves room under the footer for them · key–value forms and tables become one block per row, each value labelled · a row's description takes its own line, its controls wrap beneath · forecast figures go two to a row (three-figure bands one to a row) · a goal card's why gets two lines · empty states align left · goal headlines shrink to 24px · fixed-width fields in a cluster share the line |
| ≤ 430px (narrow) | the top bar tightens so it fits 320px · the footer stacks · the six code boxes shrink to fit |

**Theme.** Light or dark follows the device unless the account picks one (Settings › Appearance,
or the top-bar button, which cycles System → Light → Dark and saves). The server renders the chosen
theme, so there's no flash. Dark is flat: no card shadows.

**Without JavaScript** every page works as plain forms: Save buttons appear where JavaScript would
save on change (`.no-js`), copy buttons are hidden (`.js-only`), the path is an ordered list, the
code field is one input, a policy change is previewed on its own page.

**With JavaScript:** the theme button, copy buttons, menus that close on Escape or an outside
click, the path drawn as a graph (hover or focus a step to trace it), live risk sliders, six code
boxes that submit themselves, a password strength bar, save-on-change for role, theme, retention and
risk likelihood, the "Add a step" form showing only the chosen kind's fields, confirmations before
removing people or leaving a team, team policy inheritance locking what it covers, the live policy
preview, the offline bar (G20), and `g f`/`g g`/`g t`/`g s` shortcuts.

**Messages** sit above what they're about: an error (red), something that worked (green), something
worth knowing (amber), a hint (accent).

## 2. Pages and their states

Signed out ("auth" card):

| Page | States |
|---|---|
| Set up fluxo (`/setup`) | closed without the setup link · the first account (three-step bar, "You'll be the Administrator") |
| Sign in | plain · wrong password · sign-up link only when sign-up is open |
| Create an account (`/signup`, `/join/<link>`) | open · from an invitation link · link unusable (message) |
| Two-factor code, recovery code | six boxes (JS) or one field · wrong code |
| Locked out, new password | plain · error · 2FA was switched off (amber) |
| Turn on 2FA, recovery codes | first run (step bar, "Skip for now") · replacing an authenticator |
| Messages: not found, offline, something went wrong, link can't be used | heading, a line, a way back |

Signed in:

| Page | Who sees what |
|---|---|
| Focus | Waiting on you (invitations, transfers, offers of a team's manager role, and, for managers, proposals they can accept and requests for the role from teams beneath) · Updates (unread dots, "Mark all read", why a finish moved) · Next up with Do / De-risk / Clarify tabs, each item ranked, with its pills, "Mark started" when it can start, and the expected time saved · empty states for each |
| Goals | goal cards, one under another in order, all the same height: kind · role · private · achieved and its space or "Part of <goal>"; title and why (one line each, two on phones); Finish · Coverage · Critical now on one line (two on phones) · every goal of yours or your teams beneath another gets its own card, however many; a goal shared from another team is one card, with nothing beneath it · empty state · tasks not attached · archived |
| New goal | the plaque as a form: headline, why, feeds, where it lives |
| A goal | plaque (space, owner, coverage, private, achieved, steps; Edit and Add a step for those who may) · archived banner · "every step is done" prompt · forecast figures and distribution, or the nebulous band · the path (legend, graph or list, empty state with rough size) · Add a step (task or goal fields) · top risks · risks · people (roles, invitations, transfer) · sharing (owner's team only) · feeds · "Claim it" beside "Owner: no one yet" for members of its team when it has no owner · goal settings (owner: statement, coverage and privacy, achieved, move into a team, archive) · archived steps · history. A goal shared from another team is read-only: no editing, people hidden |
| A task | title (a field when editable) · pills ("Claim it" when it has no owner) · criticality and P50 · definition · estimate and progress · connections (needs, unblocks, feeds goals) · risks · people · archive · history · "not part of a goal" banner. Read-only fields for watchers |
| Teams | your organizations, indented (managers also see teams they manage whose names are hidden), with teams you're not in greyed · empty state · New team |
| A team | members, managers marked ("Manager", or "Manager via <team above>"; Remove disabled beside a manager for anyone who isn't one) and the manager card (a manager: "Make another member a manager"; a manager through a team above: "Become a manager here"; withdraw offers, "Step down as manager"; others: who the managers are; none at all: "Become a manager") · invitation links (new link shown once) · shared goals in and out · without an owner · organization (for its managers: "Teams you manage", with members and "Make manager"; proposals, "Waiting for …", Accept/Decline for anyone who can accept for a team still waiting, Withdraw for the moving team's managers; managers pick the team to move, this one or any beneath it, and the new place; others see the form disabled with why) · policy (one line per relation: Inherit, Shares in, Receives, Sees name; inherited by default; limits, disabled for anyone who isn't a manager; live preview) · name · leave (typing the name when you're the last member) |
| Policy preview (no JS) | what saving would change, then Save or Back |
| Invitation, ownership transfer, manager role, join a team | who offers what, what it means, Decline / Accept; expired or unusable variants |
| Connect an app (`/authorize/<request>`) | the app's host and what it asks to do (Read, Read and change), a note for apps on this computer, the account with Use another account beside it, password (and code), Deny / Allow; signed out: sign in first; expired: "This request has expired". A bad app or return address gets the plain error page |
| Settings | account · password · 2FA (on: replace, new codes, turn off; off: set up) · appearance · working calendar and days off · sessions · access tokens (connected apps with Disconnect, personal access tokens with Revoke, each with what it may do on a Read line and a Read and change line, empty states, Generate a token folded away: name, expiry, scopes under Read and Read and change, password and code; the new token shown once with Copy) · export · delete account. Administrators also: recovery codes (the new one shown once), Administrators, archive retention, who can sign up, invitation links |
| Delete account | what happens to each team and the Personal space, then confirm; blocked for the only Administrator |
| Statistics (`/admin/stats`, Administrators; "Statistics" in the account menu, below Settings) | Daily · Weekly · Monthly tabs, UTC (blue) · Local (zone, amber) toggle, and the same colour on "Through <date>, <zone>" · figures: Active users, Active teams, Median team size, then User growth and Team growth (five each), changes with an arrow, green or red, or "Holding steady" with a blue dot · charts two across (Active users, Active teams; Median team size, Changes to team size), then User growth and Team growth across the page, legends below; on the growth charts a checkbox per series, one to a line, choosing which are drawn (Lapsed translucent) · Definitions of the growth series at the bottom · on phones one figure a row (number left) and narrower bars · a running period drawn lighter |

## 3. How it's built

### Styles: one file, six layers (`static/styles.css`)

Each layer uses only those before it, and CSS cascade layers make the order, not specificity,
decide what wins.

1. **tokens.** Every colour, size, space, radius and shadow. Colours are written once as
   `light-dark(light, dark)`, so dark mode is a `color-scheme`, not a second palette. Browsers without `light-dark()`
   (before Chrome 123, Firefox 120, Safari 17.5) get the same values from a fallback block under
   `@supports not`, which must be kept in step with the tokens. Space is one
   scale (`--s-1` 4px … `--s-8` 64px). `--inset` is the horizontal padding inside every card, row and
   table; `--gap-section` is the space between sections.
2. **base.** Plain elements: body, headings, links (underlined inside running text), focus rings,
   form controls, disabled buttons.
3. **layout.** The page column (`main`, `main.narrow`), crumbs, page head, section head, and the
   primitives: `.cluster` (side by side, wrapping), `.row` (one line of
   a card), `.list` (rows divided by lines), `.grow`, `.desc` (a name over a help line, beside
   controls).
4. **components.** Card (`.card`, `.pad`, `.danger`, `.empty`), buttons (`.btn` with `primary`,
   `ghost`, `danger`, `sm`, `block`; `.iconbtn`, `.x`), `.actions` (a form's buttons), fields (`.field`,
   `.label`, `.help`, `.input` with `sm`/`lg`/`num`/`grow`/widths, `.check`, `.choice`, `.seg`,
   `.strength`), small labels (`.pill`, `.dot`, `.count`, `.eyebrow`, `.avatar`, `.chip`, `.grants`: kinds of access with their pills, one line each), callouts
   (`.callout` plain/`info`/`ok`/`error`), `.issued`, `.quote`, `.points`, `.preview`, `.tabs`,
   `.menu`, `.kv`, `table.data` (`.stack` on phones), `.figures`.
5. **features.** Pieces of one area, built from the components: top bar, footer, sign-in card and
   codes, Focus items and updates, the goal plaque and cards, the path graph, risks, connections,
   the organization outline and policy table.
6. **utilities.** Text colour and size, monospace, margins on the space scale, `.line`, `.nowrap`,
   `.sr-only`, `.js-only`/`.no-js`, `[hidden]`. They win over everything.

Where shared and separate pull apart: things that look alike but mean different things in
different areas (a Focus item, an update, a risk) stay separate features built on shared tokens,
so changing one can't move another. Things that mean the same everywhere (a card, a row, a
callout, a section head) are one component.

### Markup: shared templates

- `base.html` → `app.html` (signed in) or `auth.html` (signed out); `decision.html` for pages that
  ask you to accept or decline (invitation, transfer, the manager role, joining a team, connecting
  an app).
- `_ui.html` macros, imported as `ui`: `csrf()`, `error(e)`, `done(d)`, `head(id, title, hint)`,
  `desc(name, help)`, `empty(title, text)`, `save(label)`, `answer(action, accept)`.
- Partials: `_node_top.html` (crumbs, error, archived banner on goals and tasks), `_risks.html`,
  `_people.html`, `_history.html`, `_policy_impact.html`, `_footer.html`, `mark.html`.

### Adding something

Reach for a layout primitive and existing components first. A new component goes in its layer with
a line saying what it's for; values come from tokens, never literals; a phone variant goes in the
same rule block under `@media (max-width: 640px)`. JavaScript hooks on classes `app.js` uses
(`.graph`, `.node`, `.risk`, `.menu`, `.kind-fields`, `.topbar`, `.offline-bar`) or on
`data-` attributes.

### Checking nothing moved

`tests/browser/visual` seeds an instance through its own forms and screenshots every page above, for
four people (an Administrator, members, someone with 2FA, someone in no team), signed out, at
1280px, 390px and 320px, light and dark, with and without JavaScript, and compares two builds pixel
by pixel. See its README.
