# fluxo threat model

Written 2026-11-16 for the launch on fluxo.dev, re-assessed on 2026-11-17 after a penetration
test (§7), and on 2026-11-30 for teams (§8: multi-tenant isolation). It covers what's worth protecting, who might attack
it and how, what stops each attack, and what's knowingly left open. Tests for these are in
`crates/fluxo-web/tests/security.rs` and `spec.rs` (rule IDs refer to `docs/spec.md`).

## 1. What's worth protecting

| Asset | Why it matters |
|---|---|
| Each team's space, and each Personal space | Everything in it is for its members (or its person) alone: titles, whys, steps, risks, people, history, forecasts, and how busy it is. |
| Private goals and everything homed under them | Plans people chose not to share even within their team. |
| Team membership, organizations and names | Who works with whom, and which teams exist, are visible only where policies allow. |
| Accounts | An account can change or archive everything its owner owns, and see their private work. |
| Administrator accounts | Can issue recovery codes (take over any account), change sign-up, make Administrators, delete archived work for good. |
| Integrity of plans and forecasts | People decide what to work on from Focus and forecasts. Quiet edits mislead them. |
| Access tokens and connected apps | Whoever holds a token acts as its person, within its scopes, without a password or two-factor (§9). |
| `secret.key` | Decrypts every authenticator secret. |
| The database and its backups | All of the above, at rest (nightly snapshots and pre-deploy copies on the server). |
| Availability | One small server, shared with other sites. |
| The deploy pipeline | Whatever CI ships runs on the server as `fluxo`. |

## 2. Who might attack

1. **Anyone on the internet**: no account; fluxo.dev is public and its source is open (AGPL).
2. **A signed-in person in another team** (or in none): wants to see, infer or change a team's
   work, learn its members or names, or slow fluxo down for everyone.
2a. **A member of a team**: equal to every other member by design (T13); may want more than a
   share gives another team, or to take a team's work out of it.
3. **A Contributor or Watcher on someone's goal**: has some legitimate access and wants more.
4. **Someone holding a stolen password, stolen session cookie, or unlocked laptop.**
5. **A malicious or compromised Administrator.** Trusted by design; see accepted risks.
6. **Supply chain**: a compromised crate, GitHub Action or CI secret.
7. **Someone with access to the server or a backup.**
8. **Any website or program using the API**: can send people to `/oauth/authorize` naming any
   address as its own, exchange codes, and call `/api/v1` from any origin; and **whoever holds a
   token** (a script, an agent, an app, or whoever copied it) (§9).

## 3. Trust boundaries and entry points

```
Browser ──HTTPS──▶ Caddy (TLS, :443) ──HTTP 127.0.0.1:8371──▶ fluxo ──▶ SQLite (/mnt/data/fluxo)
                                                                 └──▶ secret.key (outside the database)
GitHub Actions ──Tailscale (tag:ci)──▶ ssh deploy@server ──sudo──▶ fluxo-deploy (only)
```

Entry points: about 70 routes (all of them in `crates/fluxo-web/src/lib.rs`): the pages, as form
POSTs or GETs, and for other programs `/api/v1/*` (bearer tokens, JSON) and the OAuth endpoints
(§9). Also the server log (it holds the setup link), the deploy SSH key and the CI secrets.

## 4. Threats, and what stops them

Status: **Mitigated** (it was already in place), **Fixed** (fixed in this review),
**Accepted** (left open on purpose, with the reason).

### Spoofing: getting in as someone else

| # | Threat | Status | How |
|---|---|---|---|
| S1 | Guessing passwords online | Mitigated | argon2id; refused after 10 failures per username or 30 per address in 15 minutes (V4); usernames normalised so case changes don't reset the count; the same timing for unknown usernames. |
| S2 | Guessing authenticator codes by restarting sign-in (5 tries each, unlimited restarts) | **Fixed** | Wrong codes now count toward the account's and the address's sign-in limits, and a half-signed-in attempt stops once the limit is reached. About 10 guesses per 15 minutes, against a one-in-a-million code. |
| S3 | Guessing someone's recovery codes or an Administrator's recovery code | **Fixed** / Mitigated | Recovery-code guesses now count the same way. Administrator codes: 12 characters from 31 (≈59 bits), 24 hours, already counted. |
| S4 | A stolen session guessing the password in Settings, to escalate to a password change or account deletion | **Fixed** | Password confirmations (change password, new recovery codes, turn off 2FA, delete account) count toward the same limits and run off the async threads. |
| S5 | IPv6 attackers rotating addresses within their /64 | **Fixed** | Addresses are counted per /64 for IPv6. |
| S6 | Session fixation or a leaked session ID | Mitigated | New random 256-bit ID at each sign-in step (V6). Only its SHA-256 is stored. HttpOnly, Secure, SameSite=Lax. Idle limits of 1 hour, 10 minutes and 30 days. The cookie itself lasts 30 days and is renewed by each page that loads (G19), so it survives closing the browser or the home-screen app; the server's idle limits still end the session, and ending it in Settings revokes it at once. "Sign out everywhere else"; a password change signs out other devices. |
| S7 | Claiming Administrator on a fresh public server before its owner does | Mitigated | `/setup` needs the one-time token printed only in the server log (F2, F3). |
| S8 | Reusing a TOTP code | Mitigated | Each 30-second step is claimed atomically once. |
| S9 | Faking the client address with `X-Forwarded-For` to dodge limits | Mitigated | The header is used only when the connection comes from a trusted proxy (127.0.0.1 = Caddy), and only its last entry. |

### Tampering: changing what you shouldn't

| # | Threat | Status | How |
|---|---|---|---|
| T1 | Cross-site request forgery | Mitigated | Every POST checks the session's form token in constant time (G3; tested on every route). SameSite=Lax. `form-action 'self'`. |
| T2 | **A Contributor making themselves an owner by linking someone's item under a goal they own**, since owners above own everything below; or making private work public by moving its home | **Fixed** | A non-owner's link changes (add, change home, remove) are refused when they'd change who owns the item or whether it's private (L2). See decision 1. |
| T3 | Raising your own role, or acting on items you can't see | Mitigated | Every item action loads access from the database and checks the needed level; Administrator actions check the role on the server (S3). |
| T4 | Two Administrators removing each other at once, leaving none | **Fixed** | Removal is now a single conditional update. Deleting your account re-checks inside its transaction. |
| T5 | Leftover ownership offers after an account is deleted (two pending offers on one item) | **Fixed** | The handover cancels the person's pending offers and any on the items it hands over (D3). |
| T6 | Joining an archived item through an old invitation | **Fixed** | It can't be accepted while the item is archived (I1). |
| T7 | SQL injection | Mitigated | Every query is a compile-time-checked `sqlx` query with bound parameters. |
| T8 | Loops in links that break forecasts | Mitigated | Checked with the simulation engine's own validation. |
| T9 | Titles that display as something else: invisible bidirectional overrides (U+202E…) or control characters pasted into a title, name or note | **Fixed** | Removed from all typed text before saving; single-line fields also lose line breaks (G13). |
| T10 | A malformed parent ID on "New goal" silently making a top-level goal | **Fixed** | Refused with 404, and nothing is created (GO6). Not exploitable, but a silent wrong result. |
| T11 | Mass assignment or unexpected fields (`owner_id`, `role=owner`, extra form fields) | Mitigated | Forms deserialize into fixed structs; unknown fields are ignored and owner/role changes go through their own checked actions (tested). |

### Repudiation: denying what you did

| # | Threat | Status | How |
|---|---|---|---|
| R1 | "I didn't change that goal" | Mitigated | Every change to goals and tasks is an event with the actor and time, shown in History and exported. |
| R2 | Administrator actions leaving no trace | **Fixed** | Role changes, recovery codes issued and used, offers of unowned work, deletes for good and account deletions are now all logged in the server journal. |

### Information disclosure

| # | Threat | Status | How |
|---|---|---|---|
| I1 | Seeing a private item by address | Mitigated | Missing and private items get the same 404 (G4). |
| I2 | **Titles of private goals leaking through labels**: goal pickers ("Private › Launch"), Focus ("On the critical path of …", the goals pills, "blocked by"), Updates ("In …"), "Needs: …" on a goal's path, and the goals an offered item feeds | **Fixed** | Every place that names another item now uses the title only if the person can read it, else "a private goal" / "a private step" without a link (FO5, GP4, T1). |
| I3 | Signed-out visitors learning whether a risk exists | **Fixed** | `/risks/<id>` checks sign-in first (V1). |
| I4 | Cross-site scripting | Mitigated | askama escapes everything. The one raw value is the server-drawn chart, built from numbers (G10, tested with hostile input everywhere). Strict CSP with no inline script or style. |
| I5 | Clickjacking | Mitigated | `frame-ancestors 'none'`, plus `X-Frame-Options: DENY` (**added**). |
| I6 | Downgrade to HTTP, or cookie theft over HTTP | Mitigated / **Fixed** | `.dev` is HSTS-preloaded; Caddy redirects to HTTPS; Secure cookies; HSTS header **added**. |
| I7 | Export or backups exposing others' private work | Mitigated | Export holds only what the person can read. Backups stay on the server's volume (mode 600, owned by `fluxo`). |
| I8 | Reading TOTP secrets from a stolen database or backup | Mitigated | Sealed with XChaCha20-Poly1305 under `secret.key`, which isn't in the database or the backups; each is bound to its user. |
| I9 | Server details in errors | Mitigated | Generic 500 page; details only in the journal. Deploy output in the public CI log prints only the deploy script's own steps. |
| I10 | Username enumeration | Accepted / **Reduced** | Sign-up (when open) says a username is taken. Nothing else does any more: team invitations are links (T15), and roles and ownership go to team members chosen from a list (T16). Sign-in itself doesn't reveal it. |
| I11 | Watchers seeing an item's title after it's archived ("X archived") | Accepted | They could already see it; the update tells them where it went. |
| I12 | Deploy details in the public repository: the server's Tailscale address and its SSH host key | Accepted | The address is reachable only inside the tailnet, and a host key is public by nature. Neither grants access; the deploy key and Tailscale credentials are only in GitHub's encrypted secrets. |
| I13 | Secrets committed to the repository | Mitigated | Checked across every commit and branch: no private keys, tokens, passwords or `.env` files. `secret.key`, the database and backups live only on the server; `.gitignore` covers build output and test artifacts. |
| I14 | Invitation links and recovery codes held between a post and the page after it | Mitigated | Kept in process memory only (never the database or logs), keyed by the session that made them, taken on first read and dropped after 5 minutes or a restart. Only that Administrator's next Settings page shows them. |
| I15 | Archived work kept indefinitely | Mitigated | Archived items are deleted for good after the retention period an Administrator sets (7–365 days). Backups still hold them for up to 7 nights. |
| I16 | **Pages saved on the device for reading offline** (G20), including private goals: anyone who unlocks the device can read them, without signing in, until they're deleted | Accepted / Mitigated | Only Focus, Goals, goal and task pages are kept: never Settings, sign-in, invitations, recovery or 2FA codes, or exports. They're deleted when anyone signs in or out on the device, or is sent to sign in, and a page that becomes unreadable (404, 403) loses its copy when next fetched. A copy of an item the person loses access to stays until then, or for 30 days. Pages carry `no-store`, which keeps them out of the browser's HTTP cache; the service worker's copies are deliberate. |

### Denial of service

| # | Threat | Status | How |
|---|---|---|---|
| D1 | Filling the database with anonymous sessions (each visit to /login makes one) | **Fixed** | Idle sessions and old sign-in failures are purged every 15 minutes (SE1). |
| D2 | Tying up the server with argon2 (about 20–50 ms each) | **Fixed** / Mitigated | Password checks now run on the blocking pool, not the async threads, so other requests keep flowing. Failures are limited per username and address. |
| D3 | Huge form bodies | Mitigated | axum's 2 MB limit; titles ≤200, whys ≤2,000, task texts ≤5,000, notes ≤500. |
| D4 | A member creating tens of thousands of items, so forecasts slow down for everyone | **Mitigated** / Accepted | Forecasts now run per space (D10), so a large team slows its own pages; others wait for at most one of its runs in the shared queue. Still no cap (decision 3, kept for teams, T22). |
| D5 | Locking someone out by failing sign-in with their username | Accepted | The price of S1: 15 minutes at a time; an Administrator's recovery code still works. |
| D6 | Open sign-up used to create many accounts (each also costs a password hash) | **Mitigated** | Invitation-only by default; open sign-up is an Administrator's choice and can be closed at any time. At most 5 accounts an hour from one address (V7, added 2026-12-03). |
| D8 | **One member nesting goals thousands deep, making every person's pages slow**: access checks walked everything above each item, so cost grew with depth squared, on the request threads (2,000 levels: 0.5 s per page for everyone; 20,000: about 50 s) | **Fixed** | Access is worked out once per request in one pass over the tree (linear in items and links), and checked against the item-by-item rules on random graphs (PF1). Other people's pages went from 0.49 s to 0.12 s at 2,000 levels. |
| D9 | Goal pickers growing with depth squared ("A › B › … › Z" for every goal): an 18 MB "New goal" page at 2,000 levels | **Fixed** | Labels show at most the two goals above (G14): 126 KB at the same depth. |
| D7 | Losing the server or its data volume | Accepted | Backups are on the same volume, with no off-site copy (decided 2026-11-16). Copy a snapshot off the server by hand when it matters. |

### Elevation of privilege

| # | Threat | Status | How |
|---|---|---|---|
| E1 | Member → Administrator | Mitigated | Only Administrators change roles (tested). |
| E2 | Contributor → owner | **Fixed** | See T2. |
| E3 | Administrator taking over any account with a recovery code | Accepted (by design) | That is the recovery mechanism. It's now logged; the person gets their 2FA turned off and must set a new password, so it can't be done silently. |
| E4 | Code execution on the server from a deploy | Mitigated | The deploy key can run only `fluxo-deploy`. It checks the checksum, runs the new binary as `fluxo` before installing it, and rolls back if it's unhealthy. CI runs only on `main` in the `production` environment; actions are pinned to commits; `cargo audit` runs on every build. fluxo runs as an unprivileged user under systemd hardening. |
| E6 | A workflow on another branch using the deploy secrets | Mitigated / **Action** | The deploy job runs only for `main`. Restricting the `production` environment to `main` in GitHub makes the secrets unavailable to any other branch as well (see `deploy/README.md`). |
| E5 | Supply-chain compromise of a crate | Partly mitigated | `Cargo.lock`, `--locked`, `cargo audit`, few dependencies. Three advisories are waived, each with no fix fluxo can take yet: RUSTSEC-2026-0459 (SQLite; sqlx doesn't allow the fixed version yet), RUSTSEC-2023-0071 (rsa; only in `Cargo.lock` through sqlx's MySQL driver, never compiled) and RUSTSEC-2026-0374 (basic-toml unmaintained; askama uses it at compile time). |

## 5. Server and operations

- **secret.key**: mode 600, owned by `fluxo`. Copy it off the server once; without it 2FA must be
  set up again (recovery is still possible).
- **The setup link** is in the journal until setup is done. Anyone who can read the journal
  (`adm` or `systemd-journal` group, root) could claim the instance first, so do setup right
  after the first deploy.
- **Backups**: snapshots and pre-deploy copies are mode 600 in `/mnt/data/fluxo/backups`, on
  the same volume as the database. There is no off-site copy (decided 2026-11-16): losing the volume
  or the server loses the data, up to whatever is copied off by hand (see D7).
- **Shared server**: fluxo runs as its own user, separate from the other sites on the server. fluxo's unit can write only to its data
  directory, has no capabilities, and is limited to `@system-service` system calls and IP and
  Unix sockets (**added**; tested locally under the same settings).

## 6. Decisions (confirmed 2026-11-16)

1. **Relinking (T2)**: Contributors keep the freedom to link work wherever it serves, except
   where that would change who owns it or who can see it. Those changes need an owner.
   Alternatives: only owners can change links at all (simpler, more friction), or allow it and
   accept the escalation.
2. **One failure counter (S2–S4)**: wrong codes and wrong confirmation passwords share sign-in's
   limit of 10 per username in 15 minutes. That makes the counter simple and closes every guessing
   path. The cost is that a burst of wrong codes also pauses password sign-in for that account.
3. **Item volume (D4)**: no cap for now. If it's ever needed, a generous per-person creation rate
   (for example 500 items an hour) would stop abuse without affecting real use.

## 7. Penetration test (2026-11-17)

Run against a local release build with three accounts (an Administrator, a Contributor on a
shared goal, a member with no roles), a private goal with a task and a risk, and demo data.

| Area | What was tried | Result |
|---|---|---|
| Access control | The two other accounts, against the private goal, its task and risk: every GET, and all 28 kinds of POST (steps, statement, coverage, achieved, size, task edits, start, every link and need direction, risks, archive/restore/delete, people, transfers, invitations, snooze, every Administrator action) | All refused (404/403/redirect); the database was unchanged except harmless no-ops. No private title on any page or in the export. |
| CSRF | Missing token, another session's token, foreign `Origin` | Refused (403/422), nothing changed. |
| Session | Reuse after sign-out; IDs at each sign-in step | Old sessions dead (also V6, SE2 tests). |
| Input | 46 hostile forms: 100 KB titles, NUL/control/bidi characters, non-numeric and overflowing IDs, `NaN`, `inf`, `1e308`, negatives, inverted ranges, unknown choices, path-like time zones, 5,000-line day-off lists, `role=owner`, self-transfers | No server errors; numbers bounded; **found T9, T10** (fixed). |
| Transport and parsing | 3 MB body, duplicate fields, JSON, invalid encoding; PUT/DELETE/PATCH/TRACE/OPTIONS | 413, 422, 415, 422; 405. |
| Static files | `..`, `%2e%2e`, `%2f`, NUL, case tricks | Only the five named files are served. |
| Headers | Every kind of response (page, 404, static, health, export) | CSP, nosniff, frame and referrer headers everywhere; `no-store` on pages (the service worker keeps its own copies of a few, G20); no server banner. |
| Host header | Forged `Host` for invitation links and redirects | Production sets `public_url`, so links never use the request's host; redirects are relative. |
| Enumeration | Sign-in timing, known vs unknown username | 20 ms vs 20 ms. Random invitation tokens: "This link can't be used". |
| Denial of service | 2,000 nested goals; then pages for the owner and for others | **Found D8, D9** (fixed). |
| Races | 20 parallel acceptances of one ownership transfer | Exactly one took effect. |

## 8. Teams and organizations: isolation between tenants

Teams make fluxo multi-tenant (`docs/teams.md`, whose §1 states the principles these threats are
grouped by). Every goal and task lives in one space, a team or one person's Personal space, and
nothing crosses spaces except through a share, which gives Read or Watch only. Tests:
`crates/fluxo-web/tests/teams.rs` (grouped the same way), the isolation checks in
`fluxo-core/src/access.rs`, the organization rules in `fluxo-core/src/teams.rs`, and the rules TM,
SH, HI and IS in `docs/spec.md`.

### Principle 1: a team's work is its own

| # | Threat | Status | How |
|---|---|---|---|
| X1 | Reading another team's goals by address, export, Updates, offline lists, pickers or labels | Mitigated | Pages load only the viewer's spaces (IS1). A goal in another space is simply absent: the same 404, by the same code path, as one that doesn't exist. Core access returns None outside the space unless a share reaches the item, checked against the item-by-item rules on random graphs with teams and shares. |
| X2 | A forged role row, ownership or form giving an outsider access | Mitigated | Roles count only for members of the item's space; outside it, the most anything gives is Watch through a share (core rule, tested). Invitations and transfers check team membership; leaving a team removes roles, invitations and offers there. |
| X3 | Linking work across spaces (forged parent or need), coupling forecasts or leaking titles | Mitigated | Refused by the handlers and, independently, by database triggers on `node_parents`, `dependencies` and `shares`. |
| X4 | A shared goal leaking its team's people or private steps | Mitigated | Shared readers see nothing private in the owning team, and no names: owner, history actors, People and export are withheld (SH3). |
| X5 | Sharing onward, or a receiving team changing a shared goal | Mitigated | Clamped to Watch in the core; sharing needs membership of the goal's own team. |
| X10 | A receiving team's pages costing in proportion to the sharing team's size | Accepted | The sharing space is read whole to work out what's private, then pruned before the page sees it. Only teams a goal is shared with are affected, which their own policy allows (SH1), and either team can stop a share. |
| X23 | Goals pushed into a team that didn't want them (noise, or content it would rather not hold) | Accepted / Mitigated | Shares take effect at once (T29): accepting them protected nothing, since any member could accept. The receiving team's policy decides which teams may share with it at all, limits above can close a subtree, every share is an Update for its members, and any of them can stop one. |

### Principle 2: members are equal

| # | Threat | Status | How |
|---|---|---|---|
| X16 | A hostile member: removing others, claiming items without an owner (including private ones), ending shares, changing the policy | Accepted (by design) | Members are equal (principle 2) except that only a manager can remove a manager (T31). Every such action is a team Update for the others, and removal tells the removed person who did it. |
| X18 | Ending a team (deleting its goals) while someone joins | **Fixed** | Ending re-checks, inside the deleting transaction, that the person leaving is still the only member. |
| X13 | Usernames probed through team invitations | Mitigated | Invitations are bearer links; no username is typed (T15). |
| X14 | Forwarded or leaked invitation links | Accepted / Mitigated | Whoever holds a link can join, by design. Links work once (claimed atomically), for 14 days, can be revoked, and every member sees each link's status and who used it. Only the SHA-256 is stored; the link is shown once. |
| X15 | Open redirect through the sign-in return | Mitigated | The return cookie holds only a link token (letters, digits, `-`, `_`), is HttpOnly and short-lived, and the path is rebuilt server-side. |

### Principles 3 to 7: Managers and organizations

| # | Threat | Status | How |
|---|---|---|---|
| X17 | Attaching a team to an organization, moving it, or taking it out of one, to gain visibility or to carry its work beyond the organization's limits | Mitigated | A manager of the moving team proposes, and a manager of the team it joins and of the largest organization it leaves must accept (T33): no organization gains or loses a team without its managers, so its limits can't be escaped by moving. Targets are limited to teams the proposer can already see (P26); a hidden team, or one in another organization, is refused like one that doesn't exist. Every proposal is re-checked against organizations and managers as they are when it's applied (P27). Accepted: members can always read their team's work, and so can copy it out by hand or by export; limits govern sharing and names, not what members do with what they can read. |
| X24 | A member taking control of where a team sits: removing its managers, then taking the empty role | **Fixed** | Only a manager can remove a manager, and a member can take the role only when no one manages the team at all, its own managers or those above (T31). Accepted: managers can add managers (themselves too, on teams they manage from above and belong to) and remove each other, so a team's managers must trust one another; managers above can remove a team's own managers if they're members of it. Every such change is an Update for the team. |
| X25 | A manager offer or acceptance going stale: given by someone no longer a manager, accepted by someone no longer a member, or two members taking an empty role at once | **Fixed** | Offers are granted only if the offerer still manages the team and the recipient is still a member; taking the role is one conditional insert that fails if anyone in the chain is a manager. Proposal acceptances count only while their giver still manages the team they accepted for (P27). Leaving cancels offers to and from the person. |
| X27 | A limit's guarantee bypassed by switching it off | **Fixed** | Only managers change limits (T34); a member's policy save keeps them as they are, and the page shows them disabled with the reason. Moving out of an organization needs its managers whether or not it has limits (T33). |
| X28 | Managers who stop responding: a team's place, and moves out of an organization they manage, can't change | Accepted / Mitigated | Managers above act for every team in their organization (principle 4) and can make more managers; any manager can add more. An organization at the top with an unresponsive sole manager stays as it is until they act, hand over, leave or delete their account. Administrators can't intervene (principle 10), except through account recovery (E3). |
| X29 | Managers above seeing a team's name, place and members, even where its policy hides its name | Accepted (by design) | Principle 5: they manage it, so they see who is in it. They see none of its work: membership never flows (principle 6). |

### Principle 8: open inside an organization, closed outside it

| # | Threat | Status | How |
|---|---|---|---|
| X12 | Team names learned outside an organization, or hidden names inside one | Mitigated | Organizations never see each other. Inside one, names follow policies and limits (P3); a hidden team is left out of the outline entirely. Names are unique only beside each other, so creating a team can't probe for others. Accepted: a share shows the receiving team the sharing team's name, and a share made while a name was visible keeps showing it. |
| X21 | An inherited policy being loosened beneath, or a change above silently changing what a team beneath allows | Accepted / Mitigated | Inheriting is a default: members of a team beneath can set a row of their own (principle 2). What must hold across an organization is a limit, which only its managers set (T34) and policies can't loosen. When a change above alters what a team inherits, its members get an Update, and shares that are no longer allowed end. A team losing its parent keeps the values it had. |
| X22 | A policy preview revealing other teams' shares | Accepted / Mitigated | The preview names shares only where the person is in one of the two teams, and teams only if their names are visible to them; shares between other teams beneath that a change would end are given as a count, so whoever changes a policy can see its reach. |

### Principle 9: people are known to their teammates and the managers above them

| # | Threat | Status | How |
|---|---|---|---|
| X26 | A proposal revealing people or teams across organizations | Mitigated | The teams that must accept see the moving team's name (the proposer chose to show it). People are named only to their teammates and to managers above them (principle 9); others see "A manager of <team>". A destination the viewer can't see is "a team you can’t see". |

### Principle 10: the Administrator runs the instance, not its organizations

| # | Threat | Status | How |
|---|---|---|---|
| X19 | Administrators reading team content | Mitigated / Accepted | The Administrator views of unowned and archived items are gone; Administrators see no team names, members or goals. Still accepted (E3): a recovery code lets an Administrator take over an account, and with it that person's teams. It's logged and visible to the person. |

### One instance shared by many teams

| # | Threat | Status | How |
|---|---|---|---|
| X6 | Sequential IDs in addresses revealing how much other teams create | **Fixed** | Random IDs (2³²–2⁵³) for every addressable row; existing ones renumbered by the upgrade, with history rewritten. Event IDs never appear in pages (IS4). |
| X7 | Page timing revealing other teams' activity (a forecast recomputed because someone else edited) | **Fixed** | Forecasts and their caches are per space (IS2): another team's edits never change your page's work. |
| X8 | Noisy neighbours: a large or busy team using every core | Mitigated | One simulation runs at a time, waiters served first come, first served, at most one waiting per space, so each space waits for at most one run of each other. |
| X9 | Shared database write lock: a burst of writes from one team delays another's by milliseconds | Accepted | Inherent in one SQLite database (T20, chosen over a database per team). |
| X11 | Lookup timing telling a missing share or proposal ID from one in another team | Accepted | The difference is one membership query; IDs are random 53-bit numbers, so there's nothing to probe. Risk IDs take the same path either way. |

### The one-time upgrade

| # | Threat | Status | How |
|---|---|---|---|
| X20 | The upgrade exposing or losing data | Mitigated | Everything moves into its owner's Personal space (nothing becomes more visible); it runs in one transaction with deferred foreign keys, once. Run it on a copy of production before deploying, to count what it removes. **Found in production (2026-12-02):** renumbering people left authenticator secrets sealed under their old IDs, so anyone with 2FA was locked out at their next sign-in (only a recovery code got them back in). Fixed: the upgrade seals them again and refuses to commit if any sealed value would stop opening; tests sign in every way across the upgrade, and check that every sealed column is known. |

## 9. Access for other programs: tokens, apps and `/api/v1`

Scripts, agents and apps act for a person through `/api/v1` with a bearer token: a personal access
token made in Settings, or an app's access token from "Sign in with fluxo" (OAuth 2.1 with PKCE).
Rules API1–API10 in `docs/spec.md`; tests in `crates/fluxo-web/tests/api.rs` and the `api` module's
unit tests.

**What's newly worth protecting:** tokens (whoever holds one acts as its person within its scopes,
without a password or two-factor), app connections, and OAuth requests and codes (server memory).
**Who's new:** any website or program, which can send people to `/oauth/authorize` with any address
as its `client_id`, exchange codes, and call `/api/v1` from any origin; and whoever holds a token.
**New boundary:** other programs ↔ fluxo. They reach only `/api/v1` and the OAuth token and revoke
endpoints, which never read cookies; the pages send no CORS headers. What an app says about itself
is untrusted: only its address identifies it, and fluxo never fetches anything from that address.

| # | Threat | Status | How |
|---|---|---|---|
| P1 | A stolen or leaked token | Mitigated / Accepted | 256-bit random, only its SHA-256 stored, recognizable prefixes (`fluxo_pat_`, `fluxo_at_`, `fluxo_rt_`) for secret scanning, shown once; access tokens last an hour; refresh tokens work once and a reused one ends the app's access; anyone can revoke a found token at `/oauth/revoke`; Settings lists each with its last use. Personal tokens may never expire (the person's choice) and survive a password change in Settings (they're listed and revoked separately) ⚠️. |
| P2 | A token reaching the account, the Administrator's tools, or making more tokens | Mitigated | The account, sign-in and Administrator routes read only the session cookie; no scope names them; making tokens and allowing apps are browser-only. Tested by calling them with an all-scopes token (API10). |
| P3 | A token doing more than its person could, or reaching another person's or team's data | Mitigated | Writes run the website's own form handler as the person, so every permission and isolation rule (§8) applies unchanged; reads use the same per-person loading and access checks as the pages; what they can't see answers 404. Scopes are checked per endpoint. Every website form is either in the API or listed as browser-only, by test (API3). |
| P4 | The in-process "acting" session being used outside its request | Mitigated | It's a task-local value set only by the API around the one form post it runs, after the bearer token and scope are checked; it's never stored, never in a cookie, and its random CSRF token and reference exist only for that request. |
| P5 | Passing a password or two-factor check with a token | Mitigated | Every form that asks for the password or a code is browser-only (P2); making a token and allowing an app need the password, plus an authenticator code when two-factor is on, because both outlive the session and act without two-factor. |
| P6 | Cross-site requests riding a signed-in browser to allow an app or make a token | Mitigated | Both are form POSTs with the session's CSRF token (G3), need the password (and code), and the consent page can't be framed (`frame-ancestors 'none'`, `X-Frame-Options: DENY`). |
| P7 | Open redirect through `/oauth/authorize` | Mitigated | The app's address must be https on a domain name (or this computer while building); a return address must be on that same origin, without fragments, user names, backslashes or spaces (parsers disagree about those); a bad one gets fluxo's own page, never a redirect. Only the consent page widens `form-action`, and only to that origin. |
| P8 | A look-alike app address on the consent page | Mitigated | The host is shown as the URL parser normalizes it (Unicode as punycode), in monospace; an app has no name of its own to show. |
| P9 | Stolen authorization codes | Mitigated | PKCE (`S256`) is required, codes last 60 seconds and work once (a second use ends the access), and must come with the same `client_id` and `redirect_uri`; every answer carries `iss` against mix-ups. |
| P10 | Cross-origin reads of cookie-authenticated pages | Mitigated | CORS headers only on the bearer-only paths, never `Access-Control-Allow-Credentials`; the pages send none (tested, API6). |
| P11 | Server-side request forgery through an app's address | Mitigated | fluxo never fetches anything from an app's address (no metadata documents), so a program on someone's computer uses a personal token instead. |
| P12 | Flooding memory with authorization requests, or the API with requests | Mitigated / Accepted | Requests last 10 minutes, at most 10,000 kept (oldest dropped); 60 a minute per address on the OAuth endpoints; 120 requests a minute per token. A flood from many addresses can push out a person's pending request; they start again ⚠️. |
| P13 | An app piling up token rows | Mitigated | At most 20 live access tokens and 50 spent refresh tokens per person and app; expired tokens deleted hourly; 50 personal tokens per person. |
| P14 | An account taken over keeping access through its tokens | Mitigated | An Administrator's recovery code being used for the account ends every token and connection, and tokens stop working while a new password is owed; deleting the account ends them too (API9). |
| P16 | The website's throttles counting every API request as one visitor | Accepted | Requests the API runs in-process have no address of their own, so they share one throttle key; no form the API can reach is throttled (password and code checks are browser-only, P5), and each token has its own limit (P12). |
| P17 | A token's answers cached by a browser or proxy | Mitigated | Every `/api/v1` answer is `Cache-Control: no-store`, and so are the OAuth endpoints' (the API's tested). |
| P15 | A person not noticing what has access | Accepted | Settings lists every connected app and token with what it may do and when it was last used, with Disconnect and Revoke. No Update is sent when a token is made ⚠️. |
| P18 | Guessing tokens | Mitigated | 256 bits make guessing hopeless; still, 30 tokens that don't work in a minute make an address wait out the minute, checked before any lookup (API7, added 2026-12-03), so guessing can't load the database either. A real token from that address waits too. |
| P19 | A typo or wrong type in a request passing for a change that never happened | **Fixed** | Bodies name only their endpoint's fields, of their types; anything else is a 400 naming the field (API4, added 2026-12-03). |
| P20 | Links and the OAuth issuer naming a forged `Host` | Mitigated | Production sets `public_url`, so neither uses the request's host; without it, fluxo warns at every start (added 2026-12-03). |

## 10. Security suite and penetration test (2026-12-03)

`tests/security/run.sh` starts a throwaway instance and runs `tests/security/security.py`, a
black-box penetration test of about 150 checks, as several people from several addresses: headers;
sign-in (enumeration, timing, lockouts, login CSRF, fixation, sign-out); two-factor (guess limits
across sign-ins, replay); CSRF; every website and API route of one person's goal, task, risk and
team tried by another; token handling and every scope; OAuth (redirect addresses, PKCE, code and
refresh-token reuse, concurrent exchanges, revocation, the issuer); injection (stored XSS, SQL,
paths, huge, deep or mistyped bodies); and the account's end (deletion, Administrator recovery). It
exits 1 if any check fails; run it before a release.

Its first run found nothing above low severity and five gaps, all fixed: mistyped or unknown fields
quietly ignored (P19); 7 endpoints reading the body before checking the scope (API4); no limit on
open sign-up (D6); no limit on wrong tokens (P18); and no warning when `public_url` isn't set (P20).
Accepted as they are: bearer is case-insensitive; JSON sent as `text/plain` is taken (harmless: no
cookies, and `Authorization` forces a preflight); a pending app request is answered by whoever opens
it (it's the person's own browser); tokens outlive a password change (an open decision).

## 11. Statistics (2026-12-03)

`/admin/stats` (ST1–ST7). **Newly worth protecting:** the hours each user used fluxo
(`activity_hours`), a record of behaviour the instance didn't keep before. **Who's new:** none; only
Administrators see the page.

| # | Threat | Status | How |
|---|---|---|---|
| ST-1 | Someone other than an Administrator seeing the statistics | Mitigated | The page checks the Administrator flag and answers the plain not-found page otherwise; the menu item shows only to Administrators; no token reaches it (tested, and in the security suite). |
| ST-2 | An Administrator watching one user's habits | Mitigated / Accepted | The page shows only instance-wide counts; nothing names a user or a team. The hourly rows are in the database, which an Administrator with server access can read anyway. On a very small instance a count can point at someone ⚠️. |
| ST-3 | Keeping a user's activity longer than needed | Mitigated | Kept 25 months (the Monthly view's 24, and the month before), then deleted; deleting the account deletes it. The data export doesn't include it yet ⚠️. |
| ST-4 | Slowing the server | Mitigated | Recording is one insert per user per hour (repeats skipped in memory). The page counts from the hourly rows on each load (about 0.1 s for 300 users over 25 months in a debug build); one catch-up runs at a time. Large instances will want the counts cached ⚠️. |
| ST-5 | Page content run as script | Mitigated | Charts are server-drawn SVG with escaped text; the tooltip writes text only (`textContent`); no inline style or script, so the CSP stays as everywhere else (tested). |
