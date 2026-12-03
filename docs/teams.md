# fluxo: teams and organizations (design)

Status: **built** and merged into `main` (2026-12-02), not yet deployed. The owner reviews the
proposals (P) before deploying. The rules are in `docs/spec.md` §15–18 (TM, SH, HI, IS), the
threats in `docs/threat-model.md` §8, the decisions summarised in `docs/implementation-plan.md` §13.

## 1. Principles

Everything else in this document, the spec and the threat model follows from these. Every team
heads an **organization**: the team and every team beneath it.

1. **A team's work is its own.** Goals and tasks in a team are visible only to its members, unless
   the team shares one with another team, which can then only read and Watch it.
2. **A team gives no rank.** Every member has the same powers in it. Differences come only from
   goal roles (owner, Contributor, Watcher, Private), which work inside a team as they do anywhere.
3. **Managers shape organizations.** A team may have managers. Only they change where teams sit
   and the limits of an organization. Policies stay with members.
4. **Management flows down.** A manager of a team is a manager of every team in its organization.
5. **Managers see what they manage**: the teams in their organization, and their members.
6. **Membership never flows.** Being in a team, or managing it, gives no access to the work of the
   teams above or beneath it.
7. **A change needs the consent of those it affects, and of no one else.** A goal: its owner. A
   share: both teams (the sharer acts; the receiving team agreed in advance through its policy). A
   team's place: a manager of the team, of the team it joins, and of the largest organization it
   leaves. The manager role: the person given it.
8. **Open inside an organization, closed outside it.** New teams may share with, and see the names
   of, every team in their organization and none outside it. Work never moves between teams.
9. **People are known to their teammates and to the managers above them.** Everyone else sees a
   role ("a manager of Web", "someone in the team that shared it").
10. **The Administrator runs the instance, not its organizations**, and sees nothing of them.

## 2. Decisions

| # | Decision |
|---|---|
| T1 | Each top-level goal lives in a team its owner belongs to, or in the owner's Personal space. Everything beneath it inherits the space of its home chain. Inside a team, **Private** still hides a goal (and what's beneath it) from members without a role. |
| T2 | **Sealed spaces:** parent links and needs never cross spaces. |
| T3 | A team that receives a shared goal can **read and Watch** it (with everything beneath it, except steps that are Private in the owning team). It can't edit, hold roles, or share it onward. |
| T4 | Any member who can read a goal can share it with **any team in its organization**, subject to both teams' policies. |
| T5 | There is one kind of team. Any team *may* have a parent, children and siblings, and heads its own organization. A member can create a team with no team above it, or ask for it to sit beneath one of theirs (T32). |
| T7 | Membership **never flows** up or down an organization (principle 6). |
| T8 | Team names are seen across the **whole organization** they belong to (unless a policy hides them), and never outside it. |
| T9 | A team's **policy**, set by its members, says: who may share with us; whom our members may share out to; who can see our name. |
| T10 | A new team starts **open to its organization** (principle 8). A team beneath another gets this by inheriting (T28). |
| T11 | **Limits**: the managers of a team can keep its whole organization's shares and names inside it (T34). Policies in it can't loosen a limit. Limits grant no access to content. |
| T12 | When a move or a policy change means an existing share is no longer allowed, the share **ends at once**, and both teams get an Update. |
| T13 | When a member leaves or is removed, their team items **stay in the team**. Each passes to the nearest remaining owner above it; if there's none, it becomes "without an owner" and any member can claim it. Their roles on that team's goals end at once. |
| T14 | When the last member leaves, the team ends and **its goals are deleted at once** (after a typed confirmation). Its children **move up to its parent**, or become teams with none, and are re-checked against their new limits. |
| T15 | Team invitations are **single-use links** (valid 14 days) that a member creates and sends themselves. The signed-in recipient accepts or declines. No usernames are typed or revealed. |
| T16 | Contributor and Watcher roles, and ownership transfers, go **only to members of the goal's team**, chosen from a list. Personal goals are solo: no roles, and no transfers. |
| T17 | **Administrators see nothing of teams** (principle 10) unless they're members themselves. Their "Goals and tasks without an owner" list goes away (members handle it, per T13). |
| T18 | **Deleting an account**: team items are handed over as in T13. Personal items are deleted at once. Teams where the person was the last member end (T14). |
| T19 | **Upgrade**: every existing top-level goal moves to its owner's Personal space, and existing Contributor and Watcher roles are removed. |
| T20 | **One database, scoped loads**: every goal and task row carries its space, and each request loads only the spaces the person can see. |
| T21 | **Forecasts per space, fairly queued**: each space is simulated and cached on its own, one simulation at a time instance-wide, spaces taking turns. |
| T22 | **No size or rate limits** (threat-model decision 3 stands). |
| T23 | **Random IDs** for every row people can address, and **existing rows are renumbered** by the upgrade (old links stop working). Event IDs never appear in pages. |
| T24 | **Teams** joins the top bar (and the floating phone buttons). `/teams` lists your organizations, and `/teams/<id>` is the team page. The shortcut is `g t`. |
| T25 | The Goals page stays **one list**, with a pill on each card naming its space: "Personal", the team's name, or "Shared from <team>". It lists every goal in the person's Personal space and teams; a goal shared from another team is one card, without what's beneath it. |
| T26 | Team names are unique **among siblings** (and among one person's teams with no team above), and are shown with their path where needed ("Acme › Platform › Infra"). |
| T27 | Goals move **only from Personal into a team**; team work never leaves its team (it can be shared). The owner of a top-level goal moves it, with everything homed beneath it. |
| T28 | A team's policy can be **inherited**, whole or row by row, from the team above. **Inherited is the default**: to choose otherwise, members untick Inherited and set the row. |
| T29 | **Shares take effect at once**: the receiving team agreed in advance through its policy (principle 7), and any member of either team can stop a share. |
| T30 | **Managers** (principles 3–5). A team has any number of managers of its own, all members of it; its creator is the first. A manager of the team, its own or from above, offers the role to a member of it, who accepts or declines. Any manager can step down. Managers act for every team in their organization from their own team's page, without joining them, and see those teams' names and members. |
| T31 | Leaving a team, being removed or deleting the account ends someone's managership there. **Only a manager can remove a manager.** A manager through a team above who is a member becomes one of its own managers directly. Any other member takes the role only when **no one manages the team at all**, neither its own managers nor those above. |
| T32 | **Creating a team beneath another is a request**, like any move (T33): the creator manages the new team, which has no team above it until the other team's manager accepts. |
| T33 | **Moving a team** (into an organization, within one, or out of it) needs a manager of: the team, the team it joins, and the largest organization it leaves (principle 7). One person accepts for every one of these they manage. |
| T34 | **Only managers set limits**; members set the rest of the policy (principle 3). |

## 3. Proposed details (for review; each marked P)

These fill gaps between the decisions. Each needs a yes, or a change. Numbers that are missing were
replaced by the principles.

- **P1 Policy vocabulary.** Each of "may share with us", "we may share to" and "can see our name"
  is a set of relations: **parent, children, siblings, other teams above, other teams beneath,
  the rest of the organization**. "Nobody" is the empty set, and "the whole organization" is all
  six. A relation is worked out at the moment of the check, so it never goes stale.
- **P2 Limits.** A team has three switches, each covering its organization: shares in stay inside
  it, shares out stay inside it, names stay inside it. A team's effective policy is its own,
  within every limit above it.
- **P3 Hidden names.** A team I may not see is left out of my view of the organization entirely.
  Its visible descendants show under the nearest team above them that I can see, so I don't learn
  that a hidden team exists. I can't share with a team I can't see. Managers see every team they
  manage (principle 5).
- **P4 Arriving shares.** A share takes effect when it's made. The receiving team's members get an
  Update ("<team> shared <goal> with <team>") and see it under "Shared with this team", where any
  of them can stop it.
- **P5 What a share covers.** Any goal, not only top-level ones. Goals above a shared goal show to
  the receiving team as "a goal in <team>", without a link.
- **P6 Leaving an organization** is a move like any other (T33).
- **P7 Team Updates.** Members get Updates on Focus when someone joins, leaves or is removed; when
  a share arrives or ends; when the team moves; when a team joins or leaves beneath it; when
  managers change; and when the policy or a limit above it changes. A person who is removed gets
  one last Update: "<who> removed you from <team>".
- **P8 Watchers on shared goals.** Members of the receiving team can Watch a shared goal. Ending
  the share, or leaving that team, ends their Watch.
- **P9 Team invitation links.** Any member can create one, with an optional note, and every member
  sees the open links and can revoke them. A link never creates an account.
- **P10 Removing a member** asks for confirmation. Two members removing each other at once can't
  leave zero members; the team-ending path (T14) only runs for someone leaving on their own.
- **P11 The forecast queue.** At most one simulation runs at a time instance-wide, and waiting
  spaces take turns, so a big space never makes a small one wait more than one run.
- **P12 Claiming an item without an owner** (T13) is immediate: the person chose it.
- **P13 Renaming.** Any member can rename the team, with the same uniqueness as creating one.
- **P15 Private items without an owner.** Any member can claim one; its title is shown only to
  those who can already read it ("A private goal" otherwise).
- **P16 Name clashes when a team ends.** Its children move up beside their new siblings; a
  clashing name gets " (2)", " (3)"… rather than blocking the end.
- **P17 Returning to an invitation link.** Opened while signed out, the link leads to sign-in and
  back afterwards (a 15-minute cookie holding only the token).
- **P18 What a shared reader sees of the other team.** No names (principle 9): the owner is
  "someone in the team that shared it", history and Updates say "Someone", and export leaves them
  out.
- **P19 Inheriting starts on.** Every new team inherits its whole policy. A team with no team above
  uses its own values (it shows the Inherited boxes turned off, with the reason), and starts
  inheriting if it moves beneath one.
- **P20 Inheriting is a default, not a limit.** Members can set a row of their own. What must hold
  across an organization is a limit, which managers set (T34).
- **P21 Losing a parent keeps the policy.** A team that leaves its parent, or whose parent ends at
  the top, keeps the values it was inheriting, as its own, so nothing changes by surprise.
- **P22 Limits aren't inherited.** They already bind the whole organization.
- **P24 A new team beneath another, declined** (T32). It carries on with no team above it, its
  creator still its manager. Its name must be free both among its creator's teams with no team
  above and beside the team it asked to join, so accepting can't clash.
- **P25 One person, several approvals.** Whoever proposes or accepts does so for every team in T33
  they manage, so one person who manages all of them moves a team at once.
- **P26 Where a manager can propose.** Beneath any team whose name they can see. Hidden teams and
  other organizations are refused like teams that don't exist. The moving team's name is shown to
  the teams that must accept (proposing chooses to show it); the proposer's name follows principle
  9; a team the viewer can't see is "a team you can’t see".
- **P27 Proposals stay current.** A proposal stands while its proposer still manages the team, and
  each acceptance counts while its giver still manages the team they accepted for. Whenever
  managers or organizations change, waiting proposals are checked again: one whose team has moved,
  or whose proposer no longer manages it, is withdrawn with an Update. One proposal per team at a
  time. Only those who can accept are asked on Focus.
- **P28 managers and removal** (T31). A team's own manager can remove a member who manages it from
  above: both are its managers. That ends only their membership; they still manage it from above.
- **P29 Stepping down.** Any manager can step down, even the last one; the team then follows T31.

## 4. How it's built

### 4.1 Data model (migration `0011_teams.sql`)

```
teams          id, name, parent_id → teams, created_by, created_at,
               share_in, share_out, name_visible (relation bits; members, P1),
               ceil_share_in, ceil_share_out, ceil_names (limits; managers, P2, T34),
               inherit_rows (relation bits taken from the team above, T28)
team_members   team_id, user_id, joined_at, invited_by
team_managers  team_id, user_id, since                         -- a team's own managers (T30)
manager_offers id, team_id, from_user, to_user, created_at, status, resolved_at
team_invites   id, team_id, token_hash, note, created_by, created_at, expires_at, used_by, …
team_moves     id, team_id, old_parent_id, new_parent_id (NULL = none), proposed_by, created_at, status
team_move_oks  move_id, team_id, ok_by (NULL until one of its managers accepts)    -- T33
shares         id, node_id, from_team, to_team, shared_by, created_at             -- T29
team_events    id, team_id, actor_id, about_user, kind, detail, at                -- P7
nodes          + team_id → teams, + space_user_id → users       -- exactly one is set
```

Every query that reads goals, tasks, links, needs, risks, events, memberships or transfers goes
through one scoped loader, `store::World::load`, which loads only the spaces a person can see:
their Personal space, their teams, and the spaces of goals shared with their teams. Background
jobs (purge, slip check) loop over spaces one at a time.

Organizations are loaded whole (`teams::forest`), and the rules about them are pure functions in
`fluxo-core::teams`: relations, effective policies and limits, who manages a team
(`Forest::managers`), who must agree to a move (`Forest::consents`), and what someone sees
(`Forest::seen`, `outline_for`).

### 4.2 Access

`fluxo-core::access::Graph` knows each item's space and the person's teams:

- **Personal:** only the space's person.
- **Team:** members of the team, unless the item is Private (then only those with a role).
- **Shared:** members of a receiving team with a share on the item or a goal above it (Read;
  Watch if they watch it). Private steps inside it stay hidden.
- Archived: owners only.

Links and needs are refused unless both ends are in the same space (T2), by the handlers and by
database triggers. A random-graph test checks that no access crosses spaces without a share.

### 4.3 Forecasts

Forecasts are cached per space, each with its own fingerprint (T21), and run one at a time
instance-wide, spaces taking turns (P11). A team's edit only ever recomputes its own space.

### 4.4 IDs (T23)

New rows people can address get a random ID in 1…2⁵³−1. The upgrade renumbers existing rows,
rewrites every reference to them (including IDs inside event details) and checks foreign keys once
at the end. Authenticator secrets are sealed under a label that names the person's ID
(`SEALED_USER_COLUMNS`), which no foreign key covers, so the upgrade seals each again under the new
ID, then checks that every sealed value that opened before still opens, or changes nothing. Mark-as-read on Focus posts a time, not an event ID. The offline cache's name changes,
so stale copies with old addresses are dropped.

### 4.5 The upgrade (T19, `fluxo_web::upgrade`)

Runs once, in one transaction, right after the migration:

1. Each top-level goal, and each unattached task, moves to its owner's Personal space. Items
   without an owner go to their previous owner if that account still exists; otherwise they're
   deleted (they had no one).
2. Items beneath take the space of their home chain. Links and needs that now cross spaces are
   removed, with a note in each item's History.
3. Contributor and Watcher roles, pending invitations and pending transfers are removed.
4. IDs are renumbered (§4.4).

Run it against a copy of production first, to count what it removes.

### 4.6 Pages

- **Top bar:** Focus, Goals, **Teams** (T24).
- **/teams:** your organizations, indented (P3; managers also see teams they manage whose names
  are hidden). "+ New team".
- **/teams/<id>:** name and path; **Members** (Remove, disabled beside a manager for anyone who
  isn't one; Leave; managers marked "Manager", or "Manager via <team above>"; for managers: offer the
  role, withdraw offers, step down, and "Become a manager here" for one managing it through a team
  above; for others: "Become a manager" when no one manages the team); **Invitation links**; **Shared goals** in and out (Stop); **Without an
  owner** (Claim); **Organization** (where it sits and what's beneath it; for its managers, every
  team in its organization with its members and "Make manager"; proposals to move teams, with
  Accept, Decline and Withdraw; "Propose a new place" for this team or any team beneath it, disabled
  with the reason for anyone else); **Policy** (one line per relation with Inherit, Shares in, Receives, Sees name; inherited rows; limits, disabled for anyone who
  isn't a manager; live preview); **Name**; **Leave**.
- **/teams/manager/<id>:** an offer of a team's manager role: what it means, Decline / Accept.
- **/teams/join/<token>:** an invitation link: the team, who made the link, its note, Decline /
  Accept.
- **Goal page:** space pill; "Move to a team" (Personal top-level goals, owner); sharing (team
  goals); People uses a member picker; "Claim it" beside "Owner: no one yet".
- **Goals page:** space pills (T25).
- **Settings → Administrator:** "Goals and tasks without an owner" is removed; "Archived goals and
  tasks" keeps only the retention setting (T17).
- **Delete account:** lists the teams that will end, the managerships that end, and Personal items
  that will be deleted.

### 4.7 Side channels considered

| Channel | Closed by |
|---|---|
| Sequential IDs revealing others' activity | Random IDs, existing ones renumbered (T23) |
| Page time growing with others' data | Scoped loads (T20) |
| Page time spiking after others' edits (forecast recompute) | Per-space forecasts (T21) |
| CPU contention from a large space | One-at-a-time queue, spaces taking turns (P11) |
| "Not found" vs "not yours" | Same 404, same code path (another space's item is simply absent) |
| Usernames probed through invitations | Team invites are links (T15); roles pick from members (T16) |
| Team names probed at creation | Uniqueness only among siblings (T26), within your own view |
| Hidden team existence via the organization's shape | Hidden teams are left out (P3) |
| People's names reaching other teams through proposals | Principle 9: "A manager of <team>" unless the viewer knows them |
| A destination in another organization reaching the teams that must accept | Shown as "a team you can’t see" (P26) |
| Probing hidden or other teams as proposal targets | Refused like a team that doesn't exist (P26) |
| Administrators reading team content | No team views for Administrators (T17) |
| Updates naming things after access ends | Updates are filtered by access when shown |

Knowingly left open: the SQLite write lock is shared, so a burst of writes from one team can
delay another's writes by milliseconds. Account-level data (sessions, sign-in throttle) is
instance-wide, as before.
