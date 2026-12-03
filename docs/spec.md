# fluxo: intended behaviour

How every page and action should behave, across the states a visitor can be in. Each rule has
an ID; the tests that check it name it (`crates/fluxo-web/tests/spec.rs`,
`crates/fluxo-web/tests/security.rs`, `tests/browser/`); `docs/spec-coverage.md` maps every rule
to its tests. Where this document and the code disagree, the code is wrong unless a decision in
`docs/implementation-plan.md` says otherwise.

## 0. States and roles

| State | Meaning |
|---|---|
| **Fresh** | No Administrator yet (setup not done). |
| **Visitor** | Setup done; not signed in (no session, or an anonymous one). |
| **Half-signed-in** | Password accepted, authenticator or recovery code still owed (10-minute limit). |
| **Must reset** | Signed in with an Administrator's recovery code; owes a new password. |
| **Member** | Signed in, not an Administrator. |
| **Administrator** | Signed in, with the Administrator role. |

Every goal and task lives in one **space** (docs/teams.md): a **team**, or one person's
**Personal space**. Nothing is visible outside its space except through a share (§16).

On a goal or task, a signed-in person has one access level: **None** (can't see it),
**Read** (a member of its team with no role, or a member of a team it's shared with), **Watch**,
**Contribute** or **Own**. In a Personal space, its person owns everything and no one else has any
access. Roles flow down from every parent goal, nearest wins (equally near: Contributor beats
Watcher); owning anything above an item makes you an owner of it; roles count only for members of
the item's team. An item is private if it or any goal on its home-parent chain is marked private;
private items are visible only to members with a role on them or above them. Through a share,
people outside the team get at most Read or Watch, never more, whatever else is recorded.
Archived items are visible only to their owners.

Team states: in no team; a team of one; teams with parents, children and siblings; hidden team
names; pending invitation links; pending proposals to move teams; teams with and without managers; items without an
owner. Content states that change what pages show: no goals; goals without steps; steps without
forecasts (nebulous or unsized); work shared with others; private work; archived work;
unattached tasks; pending invitations and transfers; unread updates.

## 1. Everywhere

- **G1** Every response carries a strict Content-Security-Policy (`default-src 'self'`, no
  inline script or style, `frame-ancestors 'none'`, `form-action 'self'`), `X-Content-Type-Options:
  nosniff`, `Referrer-Policy: same-origin`, `X-Frame-Options: DENY`, `Cross-Origin-Opener-Policy`
  and a restrictive `Permissions-Policy`. Pages (not `/static/`) are `Cache-Control: no-store`.
  Over HTTPS, `Strict-Transport-Security` is set.
- **G2** Every page is complete HTML that works without JavaScript; every action is a form POST
  followed by a redirect or a page. JavaScript only enhances (theme toggle, copy buttons, OTP
  boxes, path graph layout, save-on-change, confirmations, keyboard shortcuts).
- **G3** Every state-changing request needs the session's form token (`csrf`). A missing or wrong
  token gets **403** "This form has expired…" and changes nothing.
- **G4** Unknown addresses get a **404** page (wordmark, "Not found", a link to Focus). A goal or task that doesn't
  exist and one the person can't see get the same **404** ("doesn't exist, or you can't see it"),
  so existence of private items isn't revealed.
- **G5** Server errors get a self-contained **500** page; details go only to the server log.
- **G6** `/api/health` answers `ok` (200) when the database answers, in every state, without
  signing in, and reveals nothing else.
- **G7** Static files: only the ten named files are served (the stylesheet, the two scripts, the
  favicon, the logo, the web app manifest and four PNG icons); anything else under `/static/` is
  404.
- **G8** Every signed-in page has the top bar: wordmark (to Focus), **Focus** (with a count badge
  when updates are unread or something waits on the person), **Goals** and **Teams** (links, not
  menus), the theme toggle (shown only with JavaScript), and the account menu (username, Settings, Sign
  out). The page's own nav link is marked `aria-current`. On phone widths (640px and below),
  Focus, Goals and Teams leave the top bar and float at the bottom right instead, as three buttons
  at least 56px tall and 80px wide, high enough to clear the home indicator and Safari's toolbar; pages leave room
  below the footer so the buttons never cover their end.
- **G9** The theme is the account's setting (System, Light, Dark), rendered by the server as
  `data-theme` on `<html>`, so there's no flash. Auth pages use System.
- **G10** User-written text (titles, whys, notes, usernames, display names, risk titles) is always
  escaped. The only unescaped markup is the server-drawn forecast chart, built from numbers.
- **G11** Keyboard shortcuts (signed-in pages, not while typing): `g f` Focus, `g g` Goals,
  `g t` Teams, `g s` Settings.
- **G12** The word "Site Administrator" never appears; the role is "Administrator".
- **G13** Text people type (titles, whys, task texts, risk titles, display names, notes) loses
  control characters and invisible bidirectional overrides before it's saved; single-line fields
  also lose line breaks. Text made only of such characters counts as empty.
- **G14** Goal pickers label each goal with at most the two goals above it ("… › Parent ›
  Goal"), with goals the person can't read as "a private goal". Pickers for links and needs offer
  only items in the same space.
- **G15** Accessibility: every page has no WCAG 2.1 A/AA violations (axe), in light and dark,
  with and without JavaScript: one `<h1>`, labelled fields, visible focus, sufficient contrast,
  `lang` set, and landmarks.
- **G16** Performance: pages are server-rendered with one stylesheet and two small scripts (one
  deferred), no web fonts or third-party requests, and static files are checked on every use (no-cache with an ETag; 304 when unchanged), so a release never mixes old styles with new pages. The
  service worker (G20) is the only other script, and it never runs in a page.
- **G17** Phone widths: from 320px up, no page scrolls sideways and nothing sticks out of the
  screen. Rows wrap; forms stack; tables become one labelled card per row; the path graph keeps
  steps readable and scrolls sideways inside its card, opening on the goal; long titles wrap
  inside their pills. Centred lines balance instead of leaving a lone word; explanations under
  fields are left-aligned. Hover hints are hidden on touch screens.
- **G18** Every page, signed in or out, including the 404 and 500 pages, ends with the same
  footer: "github.com/rri/fluxo" (a link to the source) · "Source code licensed under AGPL-3.0".
  It sits at the bottom of the screen on short pages, and its two parts stack on phones.
- **G19** Installing: fluxo can be added to a phone's home screen and opens as its own app, at
  Focus, without browser controls. Every page links the web app manifest (name "fluxo", standalone,
  starting at `/`) and a 180px home-screen icon: the white flame on indigo, opaque, as PNG. The
  browser's bar matches the page background in the account's theme. The session cookie lasts 30
  days (the signed-in idle limit) instead of ending with the browser session, and every page that
  loads renews it, so closing the app doesn't sign the person out; the server's idle limits still
  decide when a session ends.
- **G20** Reading offline (with JavaScript): a service worker (`/sw.js`) keeps copies of Focus,
  Goals, and goal and task pages; no other page is ever kept. Pages come from the network first,
  and a copy is saved each time; offline, or when the network takes more than 6 seconds, the saved
  copy is shown. Besides pages the person opened in the last 30 days, it keeps (refreshing at most
  every 30 minutes, at most 400 pages) the person's own: `/offline/pages` lists Focus, Goals and
  every goal and task they own, contribute to or watch, including everything beneath those,
  except archived ones and ones they can't read. A page that's gone or unreadable (404, 403) loses
  its copy. A page without a saved copy shows "Not saved on this device" (`/offline`).
  Offline, and on any saved copy, pages are read-only: a bar says "Offline. Saved <time>. Read
  only." (or, back online, "Saved copy from <time>" with a link to refresh), every button that
  would save is disabled, and what was typed stays in its field. Signing in, signing out, or being
  sent to the sign-in page deletes every saved page, so one person's pages are never shown to
  the next.

## 1a. Robustness

- **PF1** One person's work can't make pages slow for others: what each person can access is
  worked out in one pass per request, so a page's cost grows with the number of items, not with
  how deep goals are nested. A page reads only the spaces its viewer can see (IS1), and a
  forecast covers one space (IS2), so other teams' size and activity don't change its cost.
- **PF2** Malformed input never causes a server error: bad numbers, unknown choices, oversized
  bodies (over 2 MB: 413), wrong content types (415) and malformed forms (422) are refused, and
  unknown choices fall back to the default.

## 2. Fresh instance (setup)

- **F1** Every page except `/setup`, `/api/health` and `/static/*` redirects to `/setup`.
- **F2** `/setup` without the one-time token from the server log shows "This fluxo isn't set up
  yet" with where to find the link, and no form.
- **F3** `/setup?token=…` with the right token shows "Set up fluxo": username, password (12+
  characters), confirmation, "Create Administrator account". The form carries the token; a POST
  without it is 403.
- **F4** Creating the account makes it the Administrator, signs it in, marks setup done and goes
  to optional 2FA setup. Only one account can ever be created this way, even if two race.
- **F5** After setup, `/setup` redirects to `/login`.

## 3. Visitor (signed out)

- **V1** Every app page (Focus, Goals, goal and task pages, Settings, export, invitations,
  transfers) redirects to `/login`. App POSTs redirect to `/login` and change nothing. Signed-out
  pages that lead back to `/login` say "Back to sign in".
- **V2** `/login`: "Sign in", username and password, "Locked out?" link, and "Create an
  account" only when sign-up is open.
- **V3** A wrong username or password shows "That username and password don't match." whichever
  was wrong, and takes about as long either way. The username is kept in the field.
- **V4** After 10 failures for a username or 30 from an address (an IPv6 /64 counts as one
  address) within 15 minutes, sign-in is refused with **429** and "Too many unsuccessful
  attempts…", whether or not the password is right. Wrong authenticator codes, recovery codes,
  Administrator recovery codes and passwords typed to confirm Settings actions count toward the
  same limits.
- **V5** Without 2FA, the right password signs in and goes to Focus (or back to a team invitation
  link opened while signed out, TM11). With 2FA, it goes to `/login/2fa` (Half-signed-in), and the
  right code finishes the same way.
- **V6** Every step up (anonymous → half → signed in) issues a new session ID; the old one stops
  working.
- **V7** `/signup`: when sign-up is open, the sign-up form; otherwise "Sign-up isn't open" and
  no form. Usernames: 3–32 of `a–z 0–9 . - _`, case-insensitive, unique, not reserved.
  A taken username shows "That username is taken." At most 5 accounts an hour from one address
  ("Too many accounts were made from this address. Try again in an hour."); a form refused for its
  own mistakes doesn't count.
- **V8** `/join/<token>`: a valid, unexpired, unused invitation (and sign-up not closed) shows the
  sign-up form; otherwise "This link can't be used". Each invitation creates exactly one account.
- **V9** `/locked`: username plus an Administrator's recovery code. The right pair signs the
  person in as Must reset, turns their 2FA off, deletes their own recovery codes, and signs out
  every other session. Five wrong tries end the attempt.
- **V10** Signing out (POST with token) ends the session and goes to `/login`.

## 4. Half-signed-in

- **H1** `/login/2fa` asks for the 6-digit code (six boxes with JavaScript, auto-submitting).
  Codes are valid for the current 30-second step ± one, and each works once.
- **H2** `/login/recovery` accepts one of the person's own recovery codes, once each; success goes
  to Settings with "You signed in with a recovery code".
- **H3** Five wrong codes in one attempt end it ("Too many wrong codes. Sign in again…").
- **H4** The half session can't open any app page (they redirect to `/login`), and expires after
  10 minutes idle.

## 5. Must reset

- **R1** Every app page redirects to `/reset-password`, which asks for a new password twice.
- **R2** Saving it clears the requirement and goes to 2FA setup.

## 6. Signed in: Focus (`/`)

- **FO1** Sections in order: "Waiting on you" (only when something waits), "Updates", "Next up".
- **FO2** Waiting on you lists pending, unexpired invitations (to items not archived) and
  ownership transfers, each with "Review".
- **FO3** Updates: outlook-changing events from the last 90 days on items the person owns,
  contributes to or watches (directly or above), newest first, unread ones marked, with "N unread"
  (or "All read") · "last 90 days" beside the heading. Empty state:
  "Nothing new. Watch a goal…". "Mark all read" appears only when something is
  unread.
- **FO3a** A moved forecast reads "Estimated finish of <goal> moved later/earlier: P85 a → b", with
  P50 beneath. One level down, "Why" lists the recorded changes on the goal, everything beneath it,
  and the work any of that needs, since the last report (newest first, at most 8): steps added,
  archived or restored; status, estimate, days left and clarity; rough size and coverage; risks
  added, raised, lowered or removed; needs and links; achieved and reopened. Titles follow what the
  reader may see. With none, it says time passing moved it. A slipping finish's "Why" is that time
  passed without progress.
- **FO4** Next up: ranked Do / De-risk / Clarify items for work the person can contribute to and
  that feeds a goal, with tabs (All, Do, De-risk, Clarify) and counts. Each item shows why,
  pills, the goals it feeds (never itself; left out on every item when all of them feed the same
  goals, since they'd only repeat), "blocked by" when a need isn't done, "Mark started" for startable
  tasks, and "Snooze until tomorrow". Beside each item, the expected days it would remove from
  the goal's finish ("−2.4d"; "~" when estimated rather than rechecked; "<0.1d" when negligible;
  "?" with "not sized" when it can't be measured). At most 30 items. Snoozing is personal and
  lasts until the next day. Empty state on All: "Nothing to do yet…"; on other tabs:
  "Nothing here right now."
- **FO5** Titles of goals and steps the person can't read never appear (they read "a private
  goal" / "a private step", unlinked).

## 7. Signed in: Goals (`/goals`)

- **GO1** "+ New goal" button. Goals that feed no other goal in fluxo the person can see, theirs first, then ones they
  have a role on, then the rest (within each, goals of their own spaces before ones shared with
  them, then oldest first); each is followed by every goal beneath it in the person's own spaces
  (their Personal space and the teams they're in, not teams beneath those; in a team, every
  member sees every goal that isn't Private), each with a card of its own, however many (once,
  even beneath several; archived ones don't show). Teams aren't meant to hold thousands of active
  goals, so there's no cap. A goal shared from another team is one card showing its status, with
  nothing beneath it: its team owns it, and the person only reads and watches it (T3). Cards run one under
  another in that order, on every screen (higher means first; a later priority builds on this), all
  the same height: the label (role, private, achieved)
  with the space ("Personal", the team's name, or "Shared from <team>"), or for a goal beneath
  another "Part of <that goal>"; the title, then why it matters (or "Why it matters isn’t set
  yet."), each one line on wide screens and up to two on phones, the why right under the title; then, below a rule, the
  facts: "Finish" (P50 · P85 or "nebulous"; none once achieved), "Coverage", and "Critical now"
  with the step most critical now, on one line on wide screens (on phones: Finish, then Coverage
  with Critical now). Longer text
  ends with "…" (the full title is the tooltip). Cards don't count the goals or tasks beneath.
- **GO2** No goals: "No goals yet." with a "+ New goal" button.
- **GO3** Tasks attached to no goal that the person can contribute to are listed under "Tasks not
  attached to any goal", with the note that they can't show up on a critical path.
- **GO4** "Archived" (collapsed) lists archived goals that feed no other goal and unattached tasks the person
  owns. Others never see them.
- **GO5** Private goals of others never appear, nor anything outside the person's spaces that
  isn't shared with one of their teams.
- **GO6** A new goal's parent must be a goal the person can contribute to; any other or
  malformed parent is refused (404 or 403) and nothing is created.
- **GO8** Every goal says why it matters (1–2,000 characters, after G13 cleaning): a new goal, a
  goal added as a step (the field shows when "Goal" is chosen, and is required then), and the
  statement when edited. Without one, the form comes back with "Say why it matters…" and
  nothing is saved. Goals from before keep an empty why until next edited; their owners see "Say why
  this goal matters" (to Goal settings) where it would be.
- **GO7** A new goal with a parent lives in its parent's space. One with no parent goes where the
  person chooses, "Personal" (the default) or one of their teams; a team they're not in is
  refused (403). `/goals/new?team=<id>` preselects that team.

## 8. Signed in: a goal (`/goals/<id>`)

- **GP1** Breadcrumbs follow the home chain; goals above that the person can't read show as
  "Private goal" without a link.
- **GP2** Header: Goal, title, why, its space, owner (for a goal shared from another team: "someone in
  the team that shared it"), coverage, Private, Achieved, step count;
  "Edit goal" for owners, "Add a step" for contributors; and when it was set, with "never changed"
  or when its statement last changed.
- **GP3** Forecast band (when there are steps or a rough size): P50, P85, spread, risk exposure,
  run count, when it was updated, the chart, and whose calendar dates use ("your", "ada's", or the
  default Mon–Fri, UTC when no one owns it). Low coverage shows "nebulous" instead of dates.
  "Top risks on the path" lists the risks on steps of the critical path by expected delay.
- **GP4** The path: steps with kind, estimate or size, status and criticality; the most likely
  critical path (≥50% of runs) highlighted. Without JavaScript it's a list with "Needs: …"; with
  JavaScript a layered graph, where hovering or focusing a step traces what it needs and what it
  leads to. Steps the person can't read show as "Private step" without a
  link or title, and their titles don't leak through "Needs" or "Waiting on".
- **GP5** No steps: "No steps yet." plus, for contributors, the rough-size form.
- **GP6** Contributors see "Add a step" (task or goal, estimate/clarity or coverage/size,
  optional "needs"), risk editing and link editing. Watchers and readers see everything
  read-only.
- **GP7** Owners see Goal settings: statement (title, why), coverage, Private, mark achieved /
  reopen (in its own card), Archive (alone in a red-bordered card), People invitations and ownership transfer. "Suggest achieved" appears when
  every step is done.
- **GP8** Archived goals show "Archived. It will be deleted on <date> unless you restore it."
  with Restore (owners only; nobody else can open them).
- **GP10** "Archived steps" lists this goal's archived steps with Restore, for their owners.
- **GP11** Goal and task pages end with History (collapsed): the item's 30 latest events, each
  with "Why" when a forecast moved.
- **GP9** People: owner, roles held here, and roles inherited from above (with where they come
  from, or "a private goal"). Owners can invite members of the team without a role here
  (Contributor/Watcher, chosen from a list), change roles and remove; readers with no role (team
  members, or members of a team it's shared with) can Watch; people with a direct role can Leave
  / Stop watching. Personal goals have no People to invite. A reader through a share sees none of
  the other team's people, only their own Watch.
- **GP12** Sharing (team goals, members only): the teams it's shared with (each with Stop
  sharing), and a list of teams it can be shared with (SH1). Private
  goals can't be shared ("Only your team can see it" when not shared).
- **GP13** A top-level Personal goal's owner sees "Move into a team" with their teams (or a link to
  Teams when they have none); see TM9.

## 9. Signed in: a task (`/tasks/<id>`)

- **TP1** Breadcrumbs as GP1. Title, status pill, forecast (P50/P85 done, and criticality in each
  goal it feeds).
- **TP2** Definition (what, why), estimate & progress (estimate, clarity, status, remaining when
  in progress): editable for contributors, read-only otherwise.
- **TP3** Connections: what it needs (or "Nothing"), what it unblocks (or "Nothing waits on it"),
  and which goals it feeds, the home one marked (or "No goal yet"). Contributors can add needs (same goal first, then
  elsewhere) and links.
- **TP4** An unattached task shows a notice recommending attaching it to a goal or archiving it,
  with a goal picker for contributors.
- **TP5** Owners see Archive. Archived tasks behave as GP8.

## 10. Links, needs, risks

- **L1** Adding a link (this feeds goal G) needs Contribute on the item and on G, G must be a
  goal and not archived, and it must not create a loop.
- **L2** A Contributor (not an owner) can't make a link change that changes who owns the item or
  whether it's private: adding a link under a goal with different owners, moving its home to a
  goal that changes privacy, or removing the link that makes someone an owner. They get "Only an owner can make that change. Ask the owner." Owners can.
- **L3** Removing an item's last link needs Own; the item becomes a goal feeding no other goal in fluxo, or an
  unattached task.
- **L4** Needs: on any item the person can read, not archived, not itself, no loops.
- **L5** Risks: a title (≤200), likelihood 0–100%, impact days min ≤ max (0–1000). 0% retires a
  risk. Likelihood changes are kept as history.

## 11. Archiving and deleting

- **A1** Archiving and restoring are owner actions. Archived items drop out of forecasts and
  Focus and are visible only to their owners, with the date they'll be deleted.
- **A2** No one deletes items by hand. An archived item is deleted for good once it has been
  archived for the retention period (an Administrator picks 7, 30, 90, 180 or 365 days; 30 by
  default), checked hourly. It takes along everything beneath it that feeds nothing else;
  shared steps move their home to a remaining goal. Restoring before then cancels it.

## 12. Settings (`/settings`)

- **S1** Sections for everyone: Account (username, display name ≤64, role), Password (current
  + new twice; changing it signs out other devices), Two-factor authentication (on: since,
  codes left, new codes with password, turn off with password + code; off: set up), Appearance,
  Working calendar (working days, time zone; days off added and removed one date or range at a
  time, shown as ranges, at most a year per range), Sessions (this device marked; sign out
  others), Access tokens (API8), Export, Delete account.
- **S1a** 2FA setup shows a QR code, the key to type ("Can't scan? Enter this key") and the code
  field; "Skip for now" right after joining, "Back to Settings" otherwise. Turning it on, or
  making new codes, shows "Save your recovery codes" once (eight codes, with Copy and Download);
  reloading doesn't show them again.
- **S2** Notices appear in the section they belong to, from a fixed list (never echoed from the
  address; a notice about a person names them by looking up the id in the address).
- **S2a** Every Settings form posts, then redirects (reloading never resubmits). An invitation
  link or recovery code made by a post is held in memory for the next page (5 minutes at most,
  by session), shown once beside what made it, and focused.
- **S3** Members never see the Administrator section, and every Administrator action answers them
  403.
- **S4** Administrators also see: sign-up mode (invitation only, open, closed), invitations
  (create with a note; the link is shown once; revoke), recovery codes (issue for someone else,
  shown once, 24 hours; cancel), People (role, 2FA, last active; make or remove Administrator;
  the last Administrator can't be removed), and the retention period for archived items. They see
  nothing of teams or anyone's goals and tasks: no team names, members, organizations, titles or
  owners, unless they're members themselves (T17).
- **S5** Export downloads JSON of everything the person can read, nothing more.

## 13. Accounts leaving and changing hands

- **D1** Delete account needs the username typed and the password. The only Administrator can't
  delete their account. The page says which teams they'll leave, which teams end with them (and
  that those teams' goals are deleted), and how many Personal items are deleted.
- **D2** Deleting an account leaves every team as TM5 does (items pass to the nearest owner
  above, or wait to be claimed), ends teams where they're the last member (TM6), and deletes their
  Personal space. A declined ordinary transfer leaves the item with its owner.
- **D3** Pending offers made by or to the person leaving are cancelled.
- **D4** The account can never sign in again; its username stays reserved and in history.
- **T1** Ownership transfers: an owner offers an item to a member of its team (chosen from a
  list; anyone else is refused with "Only members of this goal’s team can be added."); nothing changes until
  they accept, and they must still be a member; the previous owner stays on as a Contributor. Recipients see the item's title, why and
  the goals it feeds (private ones as "a private goal").
- **I1** Invitations go only to members of the item's team. They last 14 days. The review page names who invited, the role and what it allows
  (and how many items beneath it), with Decline and Accept. Accepting gives the role; declining
  removes the invitation.
  Invitations to archived items can't be accepted while archived.

## 14. Sessions and housekeeping

- **SE1** Sessions idle out: anonymous after an hour, half-signed-in after 10 minutes, signed in
  after 30 days. Idle sessions and day-old sign-in failures are purged every 15 minutes.
- **SE2** Session cookies are HttpOnly, SameSite=Lax, Secure over HTTPS, and only their SHA-256 is
  stored.

## 15. Teams (`/teams`, `/teams/<id>`)

- **TM1** `/teams` lists the person's organizations (TM10) with member counts for their own teams, and
  "New team": a name (1–60 characters) and where it sits (no team, or beneath one of their
  teams). In no team: "You’re not in a team yet." The creator is its first member and its first manager (TM12).
  Beneath a team they don't manage, the new team starts with no team above it and asks to move
  beneath it (HI1): "Team created. It moves beneath the team you chose when a manager
  there accepts." (The form says: "Unless you manage that team, a manager there must accept the
  new team first.") Names are
  unique, ignoring case, among siblings, and among the person's own teams with no parent: a clash
  says "A team beside it already has that name."
- **TM2** A team's page is for its members only; for anyone else it's the same 404 as a team that
  doesn't exist. It shows: name and parent, "+ New goal here", Members (with its managers, TM12), Invitation links, Shared goals (with and by this team), Without an owner,
  Organization (HI1), Policy, Name (rename, same uniqueness), and Leave.
- **TM3** Invitation links: any member makes one (optional note ≤200; "Invitees need a fluxo
  account to join the team."). It's shown once, with Copy,
  on the next page only, and only its hash is stored. Each lists who made it, when, and its
  status (open until a date, used by, declined by, revoked, expired); open ones can be revoked.
- **TM4** `/teams/join/<token>`, signed in, shows who invited them, the team, the note and what
  members can do, with Decline and "Join team". The link works once (accepting or declining uses
  it, even if two answers race), for 14 days, unless revoked; otherwise "This link can’t be used".
  A member opening it sees "You’re already in …" and doesn't use it up. A link never creates an
  account. Signed out, it leads to sign-in and, once signed in, back to the link (V5, TM11).
- **TM5** Any member can remove any other member (with a confirmation) or leave, except that only
  a manager of the team can remove one of its managers (T31): for anyone else, Remove is disabled
  beside a manager, with "Only a manager can remove a manager.", and a forged request gets the
  same message. Their items in
  the team stay: each passes to the nearest remaining owner above it, otherwise it's left without
  an owner and listed under "Without an owner", where any member can claim it at once. The item's
  own page says "Owner: no one yet" and offers "Claim it" to members of its team; nobody outside
  the team, Administrators included, can see or claim it. Their roles
  in the team, their Watches on goals shared with it, and offers to or from them there end
  (including offers of the manager role). Someone who goes stops being
  one of its managers (TM12). The team hears of it, and someone removed hears who removed them. The last member can't be removed;
  two members removing each other at once leave one.
- **TM6** The last member leaving must type the team's name: the team ends, its goals and tasks
  are deleted at once, shares to and from it end (the other teams hear), and teams beneath it move
  to its parent (or become roots), renamed "Name (2)" etc. if a name clashes. If someone joins
  meanwhile, the team doesn't end and they simply leave.
- **TM7** Updates (P7) on Focus for members: joined, left, removed, items left without an owner,
  shares received or ended, the team moved or renamed, its policy changed,
  limits above it changed, its parent ended, a team joined or left beneath it (where its name is
  visible to them), someone made a manager, stepping down or taking the role, the team left
  with no manager of its own or none at all, a proposal for it declined or withdrawn. Never their own actions.
- **TM8** Focus "Waiting on you" lists proposals the person can accept for a team still waiting
  (HI1), each leading to the page of their team where they can answer, and offers of a team's
  manager role, leading to the offer. Shares wait for no one (SH2).
- **TM9** Moving a goal into a team: only a top-level goal in the owner's Personal space, only into
  one of their teams, with everything homed beneath it. Refused while anything in it links to, or
  waits on, other Personal work ("Remove its links to your other Personal work first."). Team work never moves out.
- **TM10** Organizations (P3): every organization containing one of the person's teams, indented
  by depth. Teams whose names they can't see are left out entirely; their visible children hang
  from the nearest visible team above. Teams they're not in show as "not a member", without a
  link. Managers also see every team they manage, whatever its policy (principle 5).
- **TM12** managers (T30, T31). A team's own managers are marked "Manager" in Members, and members
  who manage a team above it "Manager via <that team>"; stepping down while managing it through a team above says "Stepped down. You still manage this team through a team above it." A manager through a team above sees "You already manage <team> indirectly through <team above>." with "Become a manager here". A manager sees "Make another member a manager"
  with a member list and "Offer" (disabled, with "There’s no one else to offer it to.", when
  everyone else is a manager or has an offer), "Offered to <name>" with Withdraw, and "Step down
  as manager" (confirmed; the last one is told "No one will manage it."). Under Organization,
  "Teams you manage" lists every team in its organization with its members (marked "(manager)" or
  "(offered the role)"), each with "Make manager" or "Withdraw offer to <name>". The member offered
  it sees it on Focus and at `/teams/manager/<id>` ("You’ll be able to move <team> and the teams
  beneath it, accept teams that want to join, set limits, and add managers."), with Decline and
  "Become a manager"; the page is a 404 for anyone else. It's granted only if the person offering
  still manages the team and the person accepting is still a member. Other members see the
  manager pills, "Managed by the teams above." when only teams above have managers and none is a member, and "Only a
  manager can remove a manager." under the list when Remove is disabled. With no manager at all: "No one manages <team>." with "Become a manager"; two at once:
  the first wins, the other sees "Someone else took the manager role first."
- **TM11** The sign-in return (TM4) is kept in its own HttpOnly cookie for 15 minutes, holds only
  a link token, and is used once after the full sign-in (password, and code with 2FA). Anything
  that isn't a token is ignored.

## 16. Sharing goals between teams

- **SH1** Any member who can read a team goal can share it with a team whose name they can see in
  its organization, if the sharing team's policy allows sharing out to it and the receiving team's
  policy allows sharing in from it, within every limit above both (§17). Never with a team in
  another organization, never a private goal, an archived one, or one already shared with that team.
  Anything else is refused ("That goal can’t be shared with that team.").
- **SH2** A share takes effect at once (T29): there's nothing to accept. The receiving team's
  members hear of it ("<team> shared <goal> with <team>") and find it under "Shared with this
  team". Sharing happens on the goal's page; the team page says so ("Go to the goal page to share
  it").
- **SH3** Members of a receiving team can read the goal and everything beneath it that isn't private
  in its team, with forecasts, and can Watch it (Updates follow). They can't change anything, hold
  a role beyond Watch, receive ownership, or share it onward. They see none of the other team's
  people: owners show as "someone in the team that shared it", history and Updates say "Someone",
  People lists no one, and export leaves owners and history out.
- **SH4** Members of either team can stop a share; access and Watches through it end at once.

## 17. Organizations and policies

- **HI1** Only a manager of a team, its own or one of a team above it (principle 4), proposes a
  new place for it: beneath any team whose name they can see (P26), or with no team above it. In
  the Organization section its managers choose the team to move ("Move": this team or any beneath
  it) and where to ("To"); others see the form disabled, with "Only managers can move <team>."; a
  forged request says "Only managers can move this team." It takes effect once a manager of each of
  these has accepted (T33): the team itself (the proposer), the team it joins, and the largest
  organization it leaves ("Managers of the teams involved must accept. Shares the new place
  doesn’t allow will end."). The proposer sees "Proposed. You’ll get an update when it’s
  decided." Whoever proposes or accepts does so for every one of those teams they
  manage, so it can happen at once (P25). Anyone who can accept for a team still waiting can
  accept or decline; a manager of the moving team can withdraw. The proposal reads "<who> wants to move <team> beneath
  <team>" and "Waiting for <teams>", naming teams the viewer can't see as "a team you can’t see"; people who
  don't know the proposer (principle 9) see "A manager of <team>". Proposals are checked again
  whenever managers or organizations change (P27): withdrawn if the team has moved or the proposer
  no longer manages it, acceptances cleared if their giver no longer manages that team. One
  proposal per team at a time ("A move for <team> is already waiting."). Loops are refused ("A
  team can't sit beneath itself or a team beneath it."); hidden teams and other organizations are
  refused like teams that don't exist; a name clash at the new place cancels it. Teams ending
  (TM6) move the teams beneath them up without anyone accepting: they stay in every organization
  they were in, except the one that ended.
- **HI2** A policy, set by any member, lists for each relation (parent, children, siblings, teams
  further above, teams further below, the rest of the organization) whether those teams may share
  with us, we may share with them, and can see our name. The table is one line per relation
  ("Parent", "Children", "Siblings", "Further above", "Further below", "All others") with the
  columns "Inherit", "Shares in", "Receives" and "Sees name", each read from the other teams' side;
  the full meaning is in each heading's tooltip and each box's accessible label. Phones keep the
  same grid, tightened, without sideways scrolling down to 320px. A new team allows everything within its
  organization (T10).
- **HI3** Limits on a team bind its whole organization: shares in come only from, shares out go
  only to, and names are seen only from inside it. Only its managers change them (T34); for anyone
  else they're disabled, with "Only managers can change limits.", and a forged change is ignored.
  They read "Shares in only from teams in the organization", "Shares out only to teams in the
  organization" and "Names seen only by teams in the organization"; the accessible labels name the
  team ("Can share goals with <team>", "<team> can share goals with them", "Can see <team>’s name").
  Policies in it can't override them. Teams beneath
  hear when limits above them change, and the policy section names the teams above whose limits
  apply.
- **HI5** A team with a team above can inherit its policy whole ("Inherit everything from
  <parent>") or row by row (the Inherit column). A team
  at the top sees these options turned off, with "… has no team above it, so there’s nothing to
  inherit." Rows describe other teams relative to the team the policy applies to (it, or a team
  beneath that inherits it); rows that can't match a team at the top (parent, sibling, further
  above) carry a "*" explained under the table: they still apply to teams that inherit them.
  An inherited row takes the effective value of the same row above, all the way up, and follows
  any change there; the page shows the values that apply. Inherited is the default: every team
  starts with everything inherited (P19), and choosing otherwise means unticking Inherited and
  setting the row. A team at the top uses its own values until it moves beneath a team. Limits are never inherited (those above apply anyway). Inheriting is a
  default, not a limit: members beneath can set a row of their own. Teams beneath hear when a
  change above alters what they inherit. A team that loses its parent keeps the values it had.
  With JavaScript, ticking Inherited sets what it affects to the values from above and locks them;
  "Inherit everything" ticks and locks every row; unticking keeps the values shown and makes them
  editable. Reloading shows what's saved, not unsaved ticks.
- **HI6** Policy changes are saved only by "Save policy" ("Changes apply when you save them.
  Shares that are no longer allowed end immediately."). Before saving, a preview ("If you save")
  lists, for each team the person can see, what it gains or loses ("can share goals with <team>",
  "can receive goals from <team>", "can see <team>’s name": the team is always named, never "it"), teams beneath that inherit the change, and shares that would end (named where the person is in one of the two teams, otherwise
  counted). With JavaScript it updates as the form changes; without, "Preview changes" shows it on
  its own page with "Save policy" and "Back without saving".
- **HI4** Any change to an organization or a policy ends, at once, every share it no longer allows,
  and both teams hear why.

## 18. Isolation

- **IS1** Pages and actions read only the viewer's Personal space, their teams' spaces, and the
  shared parts of teams sharing with them. Other teams' goals never reach the page.
- **IS2** Forecasts, Focus rechecks, the daily slip check and purging run per space; one
  simulation runs at a time, and spaces take turns. An edit in one team never makes another
  team's pages recompute a forecast.
- **IS3** Links, needs and shares stay inside their spaces, enforced by the database as well.
- **IS4** IDs in addresses and forms are random (2³² to 2⁵³), for goals, tasks, risks, people,
  teams, links, shares, proposals, transfers and invitations. Event IDs never appear in pages;
  Updates are marked read up to a time.
- **IS5** The one-time upgrade moves every existing goal into its owner's Personal space (items
  without a living owner or previous owner are deleted), removes links and needs that cross
  spaces (noting each in History), removes roles and pending offers, and renumbers IDs, rewriting
  them in history and sealing authenticator secrets again under the new ones, so everyone signs in
  as before (password, authenticator, recovery code, or the session they were in); it runs once.

## 19. Access for other programs (`/api/v1`, `docs/api.md`)

Scripts, agents and apps act for a person through a JSON API with a bearer token. The developer
guide and every endpoint are in `docs/api.md`.

- **API1** **Tokens** are 32 random bytes with a recognizable prefix (`fluxo_pat_` personal,
  `fluxo_at_` an app's access token, `fluxo_rt_` its refresh token), sent as `Authorization: Bearer
  …`; only their SHA-256 is stored. Cookies are never read on `/api/v1`, and a signed-in browser's
  cookie is no token. A token works while it's unexpired and its account exists and doesn't owe a
  new password; refresh tokens are never bearer tokens. Without a token: 401 `unauthorized`; a
  wrong, expired or revoked one: 401 `invalid_token`; both with `WWW-Authenticate`.
- **API2** **Scopes**, labels in brackets: `profile:read` (Your username); `goals:read`/`:write`
  (Goals, tasks and risks); `sharing:read`/`:write` (Roles, offers and shares); `teams:read`/`:write`
  (Teams); `focus:read`/`:write` (Focus and Updates); `calendar:read`/`:write` (Working calendar).
  Changing something includes seeing it. Without the scope an endpoint needs: 403
  `insufficient_scope`, naming it in the message and in `WWW-Authenticate`.
- **API3** **Parity.** Reads show what the person's pages show them (another team's shared goal
  without its people). Writes run the website's own form handler, in the same process, as the
  person: the same validation, permissions, history, Updates and forecasts. A token can't see or do
  anything its person couldn't on the website; what they can't see answers 404. Every form the
  website posts to has an API endpoint, or is kept to the browser on purpose (account,
  sign-in, Administrator), checked by a test. One-time values the website shows after a post (a
  team invitation link) are in the answer instead.
- **API4** **Conventions.** Every answer is JSON with `Cache-Control: no-store`. Something made
  answers 201 with `Location` naming it in the API. `GET /goals` and `GET /tasks` come in pages
  (`limit` 1–200, 50 by default; `after` is the page before's `next`, null at the end), oldest
  first. `GET /api/v1` (no token needed) names the documentation, the authorization server and the
  scopes. An unknown endpoint answers 404 `not_found`; a method it doesn't take, 405
  `method_not_allowed`; a body that isn't a JSON object, 400 `body`. A body names only the fields
  its endpoint takes, each of its type (a number may be written as a string, an ID too); any other
  field or type answers 400 naming the field and what it takes, and changes nothing. The scope
  (API2) is checked before the body. **Errors** are
  `{"error": code, "message": text}`. A refused
  write answers 400 with the website's own key (`title`, `estimate`, `loop`, `taken`, …) and the
  sentence the website shows; a need or link the website would skip or refuse as a forged form answers 400 saying why; not
  allowed: 403 `forbidden`; not there or not visible: 404 `not_found`.
- **API5** **Sign in with fluxo** (OAuth 2.1, PKCE `S256` only, no client secrets). An app is known
  by its address (`client_id`: `https://` on a domain name, or `http://localhost…` while building);
  nothing is registered, and fluxo never fetches anything from it. It may send people back only to
  its own origin. A bad app address or return address gets fluxo's own error page, never a redirect;
  other problems go back to the app as OAuth errors. The consent page ("Connect an app"):
  "*host* wants to use your fluxo account", a note when the app runs on this computer, "Signed in
  as *name*", what it asks to do as chips under Read and Read and change, that it never gets the
  password, two-factor, sessions or tokens, where they'll go back to, and Settings › Access tokens;
  **Allow** (password, plus an authenticator code when two-factor is on) or **Deny**, all or
  nothing; **Use another account** signs out and comes back after signing in. Signed out, the person
  signs in first and returns. Requests last 10 minutes and are answered once ("This request has
  expired"). Codes work once, for 60 seconds; a code used twice ends the access it gave. Access
  tokens last an hour; refresh tokens 30 days, replaced on every use; an old one used again ends
  the app's access. `/oauth/revoke` ends any token presented (an app's only by that app). Every
  answer carries `iss`.
- **API6** **CORS**: `/api/v1`, `/oauth/token`, `/oauth/revoke` and the discovery document allow any
  origin, without credentials, and answer preflights. No other page sends CORS headers.
- **API7** **Limits**: 120 requests a minute per token; 60 a minute per address on
  `/oauth/authorize`, `/oauth/token` and `/oauth/revoke`; 30 tokens that don't work a minute per
  address, after which that address waits out the minute before any token is looked at; 429 with
  `Retry-After: 60`.
- **API8** **Settings › Access tokens**: connected apps (host, what each may do, connected and last
  used, **Disconnect**) and personal access tokens (name, first characters, what it may do, expiry
  or "Never expires", last used, **Revoke**), or "No apps connected…" and "No tokens yet." **Generate a
  token** (the button: **Generate token**): a name (up to 60 characters), an expiry (30 days, 90 by default, a year, or never),
  scopes as checkboxes under Read and Read and change, and the password (plus an authenticator code
  when two-factor is on). The token is then shown once, with Copy. At most 50 at a time.
- **API9** **When tokens end**: revoking or disconnecting; expiry (expired rows are deleted hourly);
  an Administrator's recovery code being used for the account, and deleting the account (every token
  and connection). Changing the password in Settings keeps them: they're listed and revoked
  separately.
- **API10** **Never reachable with a token**: the account (password, two-factor, recovery codes,
  sessions, profile, appearance, tokens and connected apps, deleting it), signing in and out, and
  every Administrator tool. Those read only the session cookie, and no scope names them.

## 20. Statistics (`/admin/stats`, Administrators only)

Usage metrics for the instance (`docs/statistics.md`).

- **ST1** **Activity**: a user is active in an hour when they view a signed-in page or the API acts
  for them; recorded once an hour per user (`activity_hours`). A team is active in an hour when its
  space is modified (its goals, tasks and risks, its members or settings), copied from its history
  every 10 minutes (`team_activity_hours`) so it outlasts the team. Both are kept 25 months; a
  user's are deleted with their account.
- **ST2** **Team sizes**: each team's members at the end of every UTC day (`team_days`), kept for
  good (no names), so sizes survive teams that end. The first catch-up also fills in the past from
  what's known: changes made, sign-ups, sessions and tokens last used.
- **ST3** **Definitions**, per period (a day, a Monday-to-Sunday week, or a calendar month) against
  the one before: **Sign-ups** began in the period; **Retained** active in both; **Resurrected**
  active in this one, not the one before; **Lapsed** active in the one before, not this one;
  **Churned** reached 28 days without activity during it. **Active** users and teams were active in
  the 28 days to the period's end.
- **ST4** **Who sees it**: Administrators, through **Statistics** in the account menu (below
  Settings). Anyone else gets the not-found page; signed out, sign in first; no token reaches it.
- **ST5** **The page**: "Usage metrics for this instance."; **Daily** (30 days), **Weekly** (26
  weeks) and **Monthly** (24 months) through yesterday, "Through <date>." Figures: Active users,
  Active teams and Median team size; then User growth and Team growth for the latest period
  (Sign-ups, Retained, Resurrected, Lapsed, Churned). Each shows its change on the period before (a
  period still running against the same days of the one before): an arrow for which way, green or
  red for good or bad (more lapsed or churned is bad); no change is "Holding steady", with a blue
  dot. The page is as wide as every other. On phones each figure takes a row: the number on the
  left, its name, change and note beside it.
- **ST6** **Time zone**: **UTC** or **Local (<zone>)**, the viewer's zone from Settings › Working
  calendar. Days are exact for whole-hour zones and within 30–45 minutes for others. The two are
  never confused: UTC is marked in cool blue, local time in warm amber, on the toggle and in a chip
  on "Through <date>, <zone>".
- **ST7** **Charts**, drawn on the server as SVG (no script or inline style needed): Active users
  ("Viewed in the last 28 days") beside Active teams ("Modified in the last 28 days"); Median team
  size beside Changes to team size (Grew, Shrank: only teams there at the start and end of the
  period, not ones made or ended in it); then User growth and Team growth across the page, sign-ups,
  retained and resurrected stacked above the line and lapsed (translucent: they may yet churn) and
  churned below it. Legends under the charts name each series; on the growth charts the
  legend is a checkbox per series, one to a line, choosing which are drawn (with JavaScript the chart
  follows at once; without, **Show** applies it; none ticked shows all). The axis fits what's shown,
  and every other link on the page keeps the choice. **Definitions** at the bottom say what each
  growth series means, for users and for teams. On phones the bars are narrower and the dates fewer. A crosshair and a tooltip
  with every series on hover, and on a focused chart with the arrow keys; each chart's numbers in a
  table for screen readers; a period still running drawn lighter, with a hollow end dot.
