# fluxo: teams (design)

Status: **built** on branch `teams` (2026-11-30), not merged. The owner reviews the decisions,
including the proposals P1–P29, before merging. The rules are in `docs/spec.md` §15–18 (TM, SH,
HI, IS), the threats in `docs/threat-model.md` §8. When it is, the rules
move into `docs/spec.md` (with tests named after their IDs) and the decisions into
`docs/implementation-plan.md` §13.

## 1. What changes, in one paragraph

Today every goal is public to the whole instance unless it's marked private. With teams,
**nothing is visible beyond a team**. Every goal and task lives in exactly one **space**: a
**team** or its owner's **Personal space**. Spaces are **sealed**: no link or need crosses them, so
each space is read, checked and forecast on its own. A team member can **share** a goal with
another team in the same **hierarchy**, within both teams' **policies**. The receiving team can
read and watch it, nothing more. The Administrator stays an instance role and sees nothing of
teams.

## 2. Decisions (confirmed by the owner, 2026-11-29/30)

| # | Decision |
|---|---|
| T1 | Each top-level goal lives in a team its owner belongs to, or in the owner's Personal space. Everything beneath it inherits the space of its home chain. Inside a team, **Private** still hides a goal (and what's beneath it) from members without a role. |
| T2 | **Sealed spaces:** parent links and needs never cross spaces. |
| T3 | A team that receives a shared goal can **read and Watch** it (with everything beneath it, except steps that are Private in the owning team). It can't edit, hold roles, or share it onward. |
| T4 | Any member who can read a goal can share it with **any team in the hierarchy**, subject to both teams' policies. |
| T5 | **Hierarchy:** there is one kind of team. Any team *may* have a parent, children and siblings. A member can create a team with their team as its parent (becoming its first member), or with no parent. A team can **join** under another team, **move** to another parent, or **leave** its parent to become a root. Who decides is T30–T33. |
| T6 | ~~Joining or moving: a person who is a member of both teams proposes it, then one other member of each team must accept.~~ Replaced by T30 (2026-12-02). |
| T7 | Membership **never flows** up or down the hierarchy. The hierarchy only decides who can discover and share with whom. |
| T8 | Team names are discoverable across the **whole tree** they belong to (unless a policy hides them), and never outside it. |
| T9 | A team's **policy** sets: who may share with us; whom our members may share out to; who can see our name. |
| T10 | A new team starts **open to its tree**: name visible to the whole tree; anyone in the tree may share in; members may share out to anyone in the tree. A team beneath another gets this by inheriting (T28). |
| T11 | **Ancestors set ceilings** for their whole subtree. A team beneath can tighten its own policy but never loosen it past an ancestor's ceiling. Ceilings grant no access to content. |
| T12 | When a move, leave or policy change means an existing share is no longer allowed, the share **ends at once**, and both teams get an Update. |
| T13 | When a member leaves or is removed, their team items **stay in the team**. Each passes to the nearest remaining owner above it; if there's none, it becomes "without an owner" and any member can claim it. Their roles on that team's goals end at once. |
| T14 | When the last member leaves, the team ends and **its goals are deleted at once** (after a typed confirmation). Its children **move up to its parent**, or become roots, and are re-checked against their new ceilings. |
| T15 | Team invitations are **single-use links** (valid 14 days) that a member creates and sends themselves. The signed-in recipient accepts or declines. No usernames are typed or revealed. |
| T16 | Contributor and Watcher roles, and ownership transfers, go **only to members of the goal's team**, chosen from a list. Personal goals are solo: no roles, and no transfers. |
| T17 | **Administrators see nothing of teams**: no names, members, hierarchies or goal titles, unless they're members themselves. Their "Goals and tasks without an owner" list goes away (members handle it, per T13). |
| T18 | **Deleting an account**: team items are handed over as in T13. Personal items are deleted at once. Teams where the person was the last member end (T14). |
| T19 | **Migration**: every existing top-level goal moves to its owner's Personal space, and existing Contributor and Watcher roles are removed. |
| T20 | **One database, scoped loads**: every goal and task row carries its space, and each request loads only the spaces the person can see. |
| T21 | **Forecasts per space, fairly queued**: each space is simulated and cached on its own, with at most one simulation per space at a time and a small global limit, taken in turn. |
| T22 | **No size or rate limits** (threat-model decision 3 stands). |
| T23 | **Random IDs** for every row people can address, and **existing rows are renumbered** in the migration (old links stop working). Event IDs never appear in pages. |
| T24 | **Teams** joins the top bar (and the floating phone buttons). `/teams` lists your teams as trees, and `/teams/<id>` is the team page. The shortcut is `g t`. |
| T25 | The Goals page stays **one list**, with a pill on each card naming its space: "Personal", the team's name, or "Shared from <team>". |
| T26 | Team names are unique **among siblings** (and among one person's root teams), and are shown with their path where needed ("Acme › Platform › Infra"). |
| T28 | (2026-12-01) A team's policy can be **inherited**, whole or row by row, from the team above. **Inherited is the default** for every team: to choose otherwise, its members untick Inherited and set the row. |
| T29 | (2026-12-01) **Shares take effect at once.** There's no step where the receiving team accepts a share: any of its members could accept, so the step protected nothing. The receiving team's policy decides who may share with it, and any member of either team can stop a share. |
| T30 | (2026-12-02) Every team has at most one **Manager**, and the hierarchy changes **only through Managers**: a team's Manager proposes where it sits (beneath another team, or with no team above it), and the **Manager of the team it would sit beneath accepts**. It's built in, not a policy. Managers have **no other powers**: inviting, removing, leaving, sharing, policies, limits and renaming stay with every member. |
| T31 | (2026-12-02) Whoever **creates a team becomes its Manager**. The role is **handed over like a goal's ownership**: the Manager offers it to another member, who accepts or declines, and the Manager can withdraw the offer. |
| T32 | (2026-12-02) **Creating a team beneath another is a request**, like any join: the creator is the new team's Manager, and the team above's Manager accepts. Until then the new team has no team above it. |
| T33 | (2026-12-02) When the Manager leaves, is removed or deletes their account, the team **has no Manager until a member claims the role** (at once, first come). Without one, where the team sits can't change, and proposals waiting for its answer wait. |
| T27 | Goals move **only from Personal into a team**; team work never leaves its team (it can be shared). The owner of a top-level goal moves it, with everything homed beneath it. |

## 3. Proposed details (for review; each marked P)

These fill gaps between the decisions. Each needs a yes, or a change.

- **P1 Policy vocabulary.** Each of "may share with us", "we may share to" and "can see our name"
  is a set of relations: **parent, children, siblings, other ancestors, other descendants, rest
  of the tree**. "Nobody" is the empty set, and "whole tree" is all six. A relation is worked out
  from the hierarchy at the moment of the check, so it never goes stale.
- **P2 Ceilings.** A team has three switches, each covering its whole subtree: "shares stay
  inside our subtree" (in and out) and "names stay inside our subtree". A team's effective
  policy is its own policy, intersected with every ancestor's ceiling.
- **P3 Hidden names.** A team I may not see is left out of my view of the tree entirely. Its
  visible descendants show under the nearest ancestor I can see, so I don't even learn that a
  hidden team exists. I can't share with a team I can't see.
- **P4 Arriving shares** (changed 2026-12-01, T29). A share takes effect when it's made. The
  receiving team's members get an Update ("<team> shared <goal> with <team>") and see it under
  "Shared with this team" on the team page, where any of them can stop it. Shares that were
  waiting to be accepted took effect, as their sharers asked.
- **P5 What a share covers.** Any goal, not only top-level ones. Goals above a shared goal show to
  the receiving team as "a goal in <team>", without a link.
- **P6 Leaving a hierarchy** (changed 2026-12-02, T30). The team's Manager decides alone, and it
  happens at once: no team receives it, so there's no one else to accept. The team above isn't
  asked (it only loses a team beneath it) but hears of it. A team above can't push out a team
  beneath it. Its options are to tighten its limits, or for its members to leave that team.
- **P7 Team Updates.** Members get Updates on Focus when someone joins, leaves or is removed; when
  a share arrives or ends; when the team joins, moves or leaves a
  hierarchy; and when the policy or a ceiling above it changes. A person who is removed gets one
  last Update: "<who> removed you from <team>".
- **P8 Watchers on shared goals.** Members of the receiving team can Watch a shared goal. Ending
  the share, or leaving that team, ends their Watch.
- **P9 Team invitation links.** Any member can create one, with an optional note, and every member
  sees the open links (who made them, when they expire) and can revoke them. A link never creates
  an account: the recipient must already have one and be signed in. Signing up stays the
  Administrator's business, as today.
- **P10 Removing a member** asks for confirmation. Two members removing each other at the same
  moment can't both succeed in a way that leaves zero members; the team-ending path (T14) only
  runs for someone leaving on their own.
- **P11 The forecast queue.** Each simulation already uses every core. So at most **one** runs at
  a time instance-wide, and waiting spaces take turns (round-robin). Small spaces finish in
  milliseconds, so a big space never makes a small one wait more than one run.
- **P12 Claiming an item without an owner** (T13) is immediate, with no acceptance needed: the
  person chose it.

Added while building:

- **P13 Renaming.** Any member can rename the team, with the same uniqueness as creating one.
- **P14 A team of one** (replaced 2026-12-02 by P25). Approvals now come from Managers, not from
  other members, so a team of one is simply managed by its one member.
- **P15 Private items without an owner.** Any member can claim one (T13 says any member); its
  title is shown only to those who can already read it ("A private goal" otherwise).
- **P16 Name clashes when a team ends.** Its children move up beside their new siblings; a clashing
  name gets " (2)", " (3)"… rather than blocking the end.
- **P17 Returning to an invitation link.** Opened while signed out, the link leads to sign-in and
  back to the link afterwards (a 15-minute cookie holding only the token).
- **P19 Inheriting starts on, for every team** (changed 2026-12-01, T28). Every new team inherits
  its whole policy. A team with no parent uses its own values (it shows the Inherited boxes turned
  off, with the reason), and starts inheriting if it moves beneath a team. Existing teams switched
  to inheriting everything; shares their new policies didn't allow ended (T12).
- **P20 Inheriting is a default, not a limit.** Members beneath can set a row of their own. Rules
  that must hold everywhere beneath are limits (ceilings), which can't be loosened.
- **P21 Losing a parent keeps the policy.** A team that leaves its parent, or whose parent ends at
  the top, keeps the values it was inheriting, as its own, so nothing changes by surprise. Which
  rows it inherits stays as it was, for when it moves beneath another team.
- **P22 Limits aren't inherited.** They already bind everything beneath, so inheriting them would
  change nothing.
- **P23 Managers for existing teams** (T30). The upgrade makes each team's creator its Manager if
  they're still a member; otherwise the team starts with none, and any member can claim the role.
  Production has no teams yet (the feature isn't deployed), so this only affects teams made before
  deploying. Proposals still waiting under the old rule are withdrawn, and their teams hear why.
- **P24 A new team beneath another, declined** (T32). It carries on with no team above it, its
  creator still its Manager. Its name must be free both among its creator's teams with no parent
  and beside the team it asked to sit beneath, so accepting can't clash.
- **P25 One Manager of both teams.** When the proposer also manages the team it would sit beneath,
  their proposal counts as that team's acceptance and takes effect at once. This covers a Manager
  creating a team beneath their own team.
- **P26 Where a Manager can propose.** Beneath any team whose name they can see: one of their own
  teams, or one their trees show them by name (TM10). Hidden teams and other trees can't be
  proposed (the same refusal as a team that doesn't exist). Someone who shares no team with the
  proposer sees them only as "<team>’s Manager" (P18); teammates see their name, as they would
  anyway.
- **P27 Proposals and a change of Manager.** A proposal stands while its team has a Manager: it
  survives a hand-over (the new Manager can withdraw it) and is withdrawn, with an Update, when the
  team loses its Manager. Proposals waiting for a team's acceptance wait for whoever holds its role
  next. Accepting re-checks that both Managers are still who they were, so a stale acceptance never
  takes effect. The proposer hears when it's accepted or declined; the team above, and the one
  left, hear of a team joining or leaving where that team's name is visible to them. Only the
  Manager is asked on Focus; other members see the proposal on the team page.
- **P28 Taking the role by removing the Manager.** Any member can remove any other (T13), so a
  member could remove the Manager and claim the role. Kept, because Managers have no special
  standing in membership (T30). Both steps are Updates for every member, and the removed person is
  told who removed them. What the role then allows alone is limited: joining a team needs that
  team's Manager, so only leaving the team above happens without anyone else (threat model X24).
- **P29 No stepping down.** A Manager hands the role over or leaves the team; there's no way to drop
  it and leave the team without one while staying a member. A team with one member always has
  that member as its Manager.
- **P18 What a shared reader sees of the other team.** No names at all: the owner is "someone in
  the team that shared it", history and Updates say "Someone", and export leaves them out.

## 4. How it's built

### 4.1 Data model (migrations `0011_teams.sql`, `0012_inherited_policies.sql`, `0013_shares_without_acceptance.sql`, `0014_team_managers.sql`)

```
teams          id, name, parent_id → teams, created_at,
               share_in (relation bits), share_out (bits), name_visible (bits),
               ceil_share_in, ceil_share_out, ceil_names,         -- P1, P2
               inherit_rows (relation bits taken from the team above) -- T28, P19
               manager_id → users (NULL = no Manager)              -- T30, T33
team_members   team_id, user_id, joined_at, invited_by            -- PK (team_id, user_id)
team_invites   id, team_id, token_hash, note, created_by, created_at, expires_at, used_by, used_at, revoked_at
team_moves     id, team_id, new_parent_id (NULL = leave hierarchy), proposed_by, created_at,
               team_ok_by (the proposing Manager), parent_ok_by (the accepting Manager), status -- T30, P27
manager_offers id, team_id, from_user, to_user, created_at, status, resolved_at  -- T31
shares         id, node_id, from_team, to_team, shared_by, created_at   -- T29
team_events    id, team_id, actor_id, kind, detail, at            -- P7
nodes          + team_id → teams, + space_user_id → users         -- exactly one is set (CHECK)
```

Every query that reads goals, tasks, links, needs, risks, events, memberships or transfers goes
through one scoped loader. `store::World::load(db, scope)` takes a `Scope`, which is the set of
spaces a person can see: their Personal space, their teams, and the spaces of goals shared with
their teams. The loader adds `WHERE team_id IN (…) OR space_user_id = ?` to every query. There
is no unscoped loader left. Background jobs (purge, slip check) loop over spaces one at a time.

### 4.2 Access

`fluxo-core::access::Graph` gains a space per node, and the person's teams. Reading changes from
"not private ⇒ Read" to:

- **Personal:** only the space's person.
- **Team:** members of the team, unless the item is Private (in which case only those with a role).
- **Shared:** members of a receiving team with an active share on the item or a goal above it
  (Read; Watch if they watch it). Private steps inside it stay hidden.
- Archived: owners only, as today.

Links and needs are refused unless both ends are in the same space (T2). The existing random-graph
test is extended with spaces and shares, to check that the one-pass and item-by-item rules still
agree. A new test also checks that no access ever crosses spaces without a share.

### 4.3 Forecasts

`AppState.forecasts` becomes a map keyed by space, each entry with its own fingerprint (T21). A
per-space mutex plus a global one-slot semaphore with a round-robin queue (P11) runs them. A
team's edit therefore only ever triggers its own space's simulation. Shared goals use the owning
space's cached forecast, so viewing one never re-simulates another team's plan unless that plan
changed.

### 4.4 IDs (T23)

New rows in `users`, `nodes`, `risks`, `teams`, `team_invites`, `team_moves`, `shares`,
`memberships`-invitations and `transfers` get a random ID in 1…2⁵³−1, retried on collision.
The migration renumbers existing rows. It builds an old→new map per table, rewrites every
foreign key (the complete list is in the migration), and uses SQLite's JSON functions to rewrite
the IDs inside event details (`parent`, `goal`, `needs`, `risk`, `user`, `from`, `to`). It runs
with `defer_foreign_keys` so the result is checked once at the end. Mark-as-read on Focus posts
an opaque cursor, not an event ID. The service worker's cache name changes, so stale offline
copies with old addresses are dropped.

### 4.5 Migration of existing data (T19)

1. Each top-level goal, and each unattached task, gets `space_user_id` = its owner. Items
   without an owner go to their previous owner if that account still exists; otherwise they're
   deleted (they had no one).
2. Items beneath take the space of their home chain. Links that now cross spaces (because their
   ends belong to different owners' Personal spaces) are removed, and a note is recorded in each
   item's History. Needs that cross are removed the same way.
3. All Contributor and Watcher roles, pending invitations and pending transfers are removed.
4. The IDs are renumbered (§4.4).

Before deploying, the migration is run against a copy of the production database, and the
removed links and needs are counted so you see the impact first.

### 4.6 Pages

- **Top bar:** Focus, Goals, **Teams** (T24).
- **/teams:** each of your hierarchies as a tree (P3). "+ New team"; "Join a team" explains links.
- **/teams/<id>:** name and path; Members (Remove, with confirmation; Leave; the Manager marked,
  with "Offer the role" for the Manager, "Become the Manager" when there's none, and otherwise who
  holds it); Invitation links
  (create, list, revoke); Children (+ New team here); Shares: incoming and outgoing (Stop); Hierarchy (the Manager proposes a join, move or leave; other members see
  the form disabled, with who can; proposals, with Accept and Decline for the other team's Manager
  and Withdraw for the moving team's); Policy and ceilings; Items without an owner (Claim). The item's own page offers the
  same Claim next to "Owner: no one yet".
- **/teams/manager/<id>:** the offer of a team's Manager role: what it means, Decline / Accept.
- **/teams/join/<token>:** the review page for an invitation link: the team's name, who made
  the link, its note, and Decline / Accept.
- **Goal page:** space pill; "Move to a team" (Personal top-level goals, owner); "Share with
  another team" (team goals); People uses a member picker instead of a username field.
- **Goals page:** space pills (T25).
- **Settings → Administrator:** "Goals and tasks without an owner" is removed. "Archived goals
  and tasks" keeps only the retention setting, since titles and owners would reveal team content
  (T17).
- **Delete account:** lists the teams that will end, and Personal items that will be deleted.

### 4.7 Side channels considered

| Channel | Closed by |
|---|---|
| Sequential IDs revealing others' activity | Random IDs, existing ones renumbered (T23) |
| Page time growing with others' data | Scoped loads (T20) |
| Page time spiking after others' edits (forecast recompute) | Per-space forecasts (T21) |
| CPU contention from a large space | One-slot round-robin queue (P11) |
| "Not found" vs "not yours" | Same 404, same code path (another space's item is simply absent) |
| Usernames probed through invitations | Team invites are links (T15); roles pick from members (T16) |
| Team names probed at creation | Uniqueness only among siblings (T26), within your own view |
| Hidden team existence via tree shape | Hidden teams are collapsed out (P3) |
| A Manager's name reaching another team through a proposal | Shown as "<team>’s Manager" outside the moving team (P26) |
| Probing hidden or other-tree teams as proposal targets | Refused like a team that doesn't exist (P26) |
| Administrators reading team content | No team views for Administrators (T17) |
| Updates naming things after access ends | Updates are filtered by access when shown, as today |

Knowingly left open: the SQLite write lock is shared, so a burst of writes from one team can
delay another's writes by milliseconds. Account-level data (sessions, sign-in throttle) is
instance-wide, as before.

## 5. Build order (one branch, `teams`, small commits)

1. Migration: teams tables, node spaces, existing data moved (T19), IDs renumbered (T23).
2. Core access: spaces, shares and teams in `Graph`, with property tests.
3. Scoped `World::load` everywhere; cross-space links refused; per-space forecasts and the queue.
4. Teams pages: create, invitation links, join, leave, remove, teams with parents, end of team.
5. Ownership on leave and removal (T13), claiming, account deletion (T18), member pickers (T16).
6. Sharing, policies, ceilings, hierarchy proposals (join, move, leave).
7. Goals page pills, move to a team, Administrator changes, Updates (P7).
8. Spec, threat model and spec-coverage; Rust and browser tests; seed script.
