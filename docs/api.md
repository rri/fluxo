# fluxo's API

Programs can read and change what a person can on fluxo through `/api/v1` on any instance (for
example `https://fluxo.dev/api/v1`): goals and tasks, steps, needs, risks, roles and shares, teams,
Focus and Updates, and the working calendar. Every request carries a bearer token:

    Authorization: Bearer fluxo_pat_…

There are two ways to get one:

- **A personal access token**, for your own scripts and agents: Settings › Access tokens › Generate a
  token. Choose what it may do and when it expires; it's shown once.
- **"Sign in with fluxo"** (OAuth 2.1 with PKCE), for an app other people use, or one that
  shouldn't ask anyone to paste a secret. See [below](#sign-in-with-fluxo).

A token acts as its person, within its scopes: it sees exactly what they see on the website, and
every change goes through the website's own rules (who may do what, history, Updates, forecasts).
It can't do anything they couldn't do on the website, and it never reaches the account itself
(password, two-factor, sessions, tokens) or anything an Administrator does.

The API answers JSON. Errors look like `{"error": "title", "message": "Give it a title of up to 200
characters."}`; `message` is what the website would say, and can be shown to people as is. Any
website may call the API from the browser: CORS allows every origin, and no cookies are involved.
Times are Unix seconds (UTC); durations are working days; IDs are numbers (below 2⁵³, so they're
exact in JavaScript). Nothing the API answers is cached (`Cache-Control: no-store`). Something
made answers 201 Created, with `Location` naming it. `GET /api/v1` needs no token and says where
this guide and the authorization server are, and which scopes there are.

## Common tasks

The examples use curl with two variables:

    export FLUXO=https://fluxo.dev
    export TOKEN=fluxo_pat_…

`curl …` below means curl with `-H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json"`.

### Check the token

    curl -H "Authorization: Bearer $TOKEN" $FLUXO/api/v1/profile

    {"id": 4810…, "username": "ada", "display_name": "Ada"}

A 401 means the token is wrong, expired or revoked. A 403 means it lacks a scope; the answer (and
its `WWW-Authenticate` header) names the scope it needs.

### Make a goal and break it down

    curl … $FLUXO/api/v1/goals -d '{"title": "Launch the beta", "why": "Learn what teams need", "team": 7}'

    201 Created
    {"id": 5521…, "kind": "goal", "title": "Launch the beta", "space": {"team": 7, "name": "Product"},
     "access": "owner", "coverage": "low", "steps": [], "forecast": {"nebulous": true}, "risks": [], …}

Leave out `team` for your Personal space. Then add steps: tasks with an estimate (days) and a
clarity, or goals beneath it. A step may need another (`needs`: its ID):

    curl … $FLUXO/api/v1/goals/$GOAL/steps -d '{"title": "Schema", "estimate_days": 3, "clarity": "high"}'
    curl … $FLUXO/api/v1/goals/$GOAL/steps -d '{"title": "API", "estimate_days": 5, "needs": 6012…}'
    curl … $FLUXO/api/v1/goals/$GOAL/steps -d '{"kind": "goal", "title": "Accounts", "why": "…", "coverage": "full", "rough_size_days": [6, 12]}'

Once its steps cover the whole goal, say so, and it gets dates:

    curl … -X PATCH $FLUXO/api/v1/goals/$GOAL -d '{"coverage": "full"}'

    {"forecast": {"p50": "2026-12-29", "p85": "2027-01-05", "p50_days": 11.2, "p85_days": 15.8,
                  "criticality": {"6012…": 1.0, "6013…": 0.42}}, …}

`criticality` is the share of runs in which each step is on the goal's critical path.

### Work on tasks

    curl … -X POST $FLUXO/api/v1/tasks/$TASK/start
    curl … -X PATCH $FLUXO/api/v1/tasks/$TASK -d '{"status": "done"}'
    curl … -X PATCH $FLUXO/api/v1/tasks/$TASK -d '{"remaining_days": 2, "clarity": "medium"}'

A `PATCH` changes only what it names.

### What to do next

    curl -H "Authorization: Bearer $TOKEN" $FLUXO/api/v1/focus

    {"next_up": [{"key": "task:6013…", "kind": "do", "title": "API", "why": "On the critical path of …",
                  "saves_days": 1.4, "can_start": 6013…, "blocked_by": null, …}],
     "waiting": [{"kind": "invitation", "id": 7720…, "from": "kofi", "text": "…"}]}

Items are ranked by the expected days they save, as on Focus. `waiting` is what waits on the person
(invitations, ownership transfers, offers of a team's manager role, team moves to approve).

### Read every goal

Lists come in pages: pass each answer's `next` as `after` until it's `null`.

```js
const headers = { Authorization: `Bearer ${token}` };
let goals = [], after = '';
do {
  const page = await (await fetch(
    `${fluxo}/api/v1/goals?limit=200${after && `&after=${after}`}`, { headers })).json();
  goals.push(...page.goals);
  after = page.next;
} while (after);
```

### Errors and limits

| Status | `error` | What to do |
|---|---|---|
| 400 | the field or rule at fault (`title`, `estimate_days`, `loop`, `body`, …) | Fix the request; `message` says how. A field the endpoint doesn't take, or of the wrong type, is refused this way too, so a typo never passes for a change |
| 401 | `unauthorized`, `invalid_token` | Get a new token |
| 403 | `insufficient_scope`, `forbidden` | Ask for the scope in `WWW-Authenticate`; or it's not yours to change |
| 404 | `not_found` | It isn't there, or the person can't see it (the two look the same) |
| 405 | `method_not_allowed` | That endpoint doesn't take that method |
| 429 | `rate_limited` | Wait a minute (`Retry-After: 60`) |

Each token may make 120 requests a minute. An address that sends 30 tokens that don't work in a minute waits out the minute.

## Scopes

| Scope | Allows |
|---|---|
| `profile:read` | The person's ID, username and display name |
| `goals:read`, `goals:write` | Goals, tasks, steps, needs, links, risks, forecasts and history; archiving, starting and claiming |
| `sharing:read`, `sharing:write` | Who has a role on what, invitations and ownership transfers (and answering them), sharing goals with teams, moving Personal goals into a team |
| `teams:read`, `teams:write` | Teams, members, invitation links and joining, leaving, managers, policies, moves in an organization |
| `focus:read`, `focus:write` | Next up and Updates; snoozing, marking read |
| `calendar:read`, `calendar:write` | Working days, time zone and days off |

A `:write` scope includes its `:read`. Nothing else is reachable with a token: not the account
(password, two-factor, sessions, recovery codes, tokens, connected apps, deleting it), nor the
Administrator's tools.

## Endpoints

All under `/api/v1`. Bodies are JSON objects; IDs may be sent as numbers or strings.

### Goals and tasks (`goals:read`, `goals:write`)

An **Item** (goal or task):

    {"id", "kind": "goal" | "task", "title", "what", "why",
     "space": {"personal": true} | {"team": 7, "name": "Product"} | {"shared_from": "Product"},
     "access": "owner" | "contributor" | "watcher" | "reader",
     "owner": "ada" | null,          // null for another team's shared goal
     "home_goal", "feeds": [ids], "needs": [ids], "steps": [ids],   // only ones the person can see
     "coverage": "low" | "partial" | "full", "rough_size_days": [min, max] | null,
     "clarity", "estimate_days", "remaining_days", "status": "todo" | "doing" | "done" | null,
     "started_at", "achieved_at", "private", "archived_at", "created_at"}

Single items also have `forecast` (`{"p50", "p85", "p50_days", "p85_days", "criticality"}`, or
`{"nebulous": true}` while coverage is low, or null without steps) and `risks`.

| Request | Does |
|---|---|
| `GET /goals`, `GET /tasks` | The goals (with forecasts) or tasks the person can see, oldest first, in pages: `{"goals": [Item, …], "next": "…" \| null}`. `limit` 1–200 (50); `after`: the `next` of the page before; `archived=true` to include archived ones |
| `GET /goals/{id}`, `GET /tasks/{id}` | One, in full |
| `POST /goals` | `{"title", "why", "team": id \| null, "parent": goal id \| null}` → 201 |
| `PATCH /goals/{id}` | Any of `title`, `why`; `coverage`, `private`; `achieved` (true/false); `rough_size_days` `[min, max]`. Each group is its own change, in that order |
| `POST /goals/{id}/steps` | A task `{"title", "estimate_days", "clarity", "needs"}` or a goal `{"kind": "goal", "title", "why", "coverage", "needs", "rough_size_days"}` → 201 |
| `PATCH /tasks/{id}` | Any of `title`, `what`, `why`, `estimate_days`, `clarity`, `status`, `remaining_days` |
| `POST /tasks/{id}/start` | Marks it started |
| `PUT`, `DELETE /items/{id}/feeds/{goal}`; `POST /items/{id}/feeds/{goal}/home` | Feed another goal (or stop); make one its home |
| `PUT`, `DELETE /items/{id}/needs/{other}` | Need another step (or stop); a loop is refused (`loop`) |
| `GET`, `POST /items/{id}/risks` | `{"title", "likelihood_pct", "impact_days": [min, max]}` → 201 |
| `PATCH`, `DELETE /risks/{id}` | `{"likelihood_pct"}`; remove |
| `POST /items/{id}/archive`, `/restore` | Archive (with everything homed beneath) or restore |
| `POST /items/{id}/claim` | Claim a team's goal or task that has no owner |
| `GET /items/{id}/history` | What happened to it, oldest first |

### People, offers and shares (`sharing:read`, `sharing:write`)

| Request | Does |
|---|---|
| `GET /items/{id}/people` | `{"people": [{"user", "username", "role", "from", "pending"}], "shares": [{"id", "team"}]}` |
| `POST /items/{id}/people` | `{"user", "role": "contributor" \| "watcher"}`: offer a member of its team a role |
| `PATCH`, `DELETE /items/{id}/people/{user}` | Change (`{"role"}`) or remove a role (owners) |
| `POST /items/{id}/watch`, `/leave` | Watch it; give up your own role |
| `POST`, `DELETE /items/{id}/transfer` | `{"user", "note"}`: offer ownership to a teammate; cancel the offer |
| `GET /invitations`, `GET /transfers` | What waits on the person: `{"waiting": [{"kind", "id", "from", "text", "subject"}]}` |
| `POST /invitations/{id}`, `/transfers/{id}` | `{"answer": "accept" \| "decline"}` |
| `POST /goals/{id}/shares` | `{"team"}`: share with a team in its organization (read and Watch only) |
| `DELETE /shares/{id}` | Stop a share (either team) |
| `POST /goals/{id}/move` | `{"team"}`: move a Personal goal, whole, into one of the person's teams |

### Teams (`teams:read`, `teams:write`)

| Request | Does |
|---|---|
| `GET /teams` | The person's organizations as on the Teams page: `{"teams": [{"id", "name", "parent", "depth", "member", "manager"}]}` |
| `GET /teams/{id}` | `{"id", "name", "parent", "member", "manager", "members": [{"id", "username", "manager"}], "policy"}` (members, and managers of teams above) |
| `POST /teams` | `{"name", "parent": team id \| null}` → 201 |
| `PATCH /teams/{id}` | `{"name"}` |
| `POST /teams/{id}/links` | `{"note"}` → 201 `{"id", "link"}`: a single-use invitation link, shown this once |
| `DELETE /teams/{id}/links/{invite}` | Revoke a link |
| `POST /team-links/{token}` | `{"answer": "accept" \| "decline"}`, where `token` is the link's last part |
| `DELETE /teams/{id}/members/{user}` | Remove a member |
| `POST /teams/{id}/leave` | `{"confirm": "<team name>"}` when the person is its last member (the team then ends) |
| `POST /teams/{id}/managers` | `{"user"}`: offer a member the manager role |
| `DELETE /teams/{id}/managers/offers/{user}` | Withdraw that offer |
| `POST /teams/{id}/managers/step-down`, `/managers/claim` | Step down; become a manager here (a manager of a team above) |
| `POST /manager-offers/{id}` | `{"answer": "accept" \| "decline"}` |
| `PUT /teams/{id}/policy` | The `policy` object as `GET` shows it; rows and limits left out stay |
| `POST /teams/{id}/moves` | `{"moving": team id (this one if left out), "target": new parent \| "none"}` (managers) |
| `POST /moves/{id}` | `{"answer": "approve" \| "decline" \| "cancel", "team": the team answering for}` |

A **policy**: `{"rows": {"parent" | "children" | "siblings" | "ancestors" | "descendants" | "rest":
{"inherit", "shares_in", "receives", "sees_name"}}, "limits": {"shares_in", "shares_out", "names"}}`,
all true or false.

### Focus and Updates (`focus:read`, `focus:write`)

| Request | Does |
|---|---|
| `GET /focus` | `{"next_up": [{"key", "kind": "do" \| "derisk" \| "clarify", "title", "why", "facts", "goals", "saves_days", "blocked_by", "can_start"}], "waiting": […]}` |
| `GET /updates` | `{"updates": [{"at", "text", "context", "why", "unread"}], "read_up_to"}`, newest first |
| `POST /updates/read` | `{"up_to": time}` (now if left out) |
| `POST /focus/snooze` | `{"key"}`: hide a Next up item until tomorrow |

### Working calendar (`calendar:read`, `calendar:write`)

| Request | Does |
|---|---|
| `GET /calendar` | `{"working_days": [0…6], "time_zone", "days_off": ["YYYY-MM-DD"]}` (0 is Monday) |
| `PUT /calendar` | Any of `working_days`, `time_zone` |
| `POST`, `DELETE /calendar/days-off` | `{"from", "to"}` (`to` defaults to `from`) |

## Sign in with fluxo

Discovery: `GET /.well-known/oauth-authorization-server`.

An app is known by its address, its `client_id`: an `https://` URL on a domain name (or
`http://localhost:<port>/…` while building it). There's nothing to register. People see the app's
host on the consent page, so the token always goes where they were told. An app may send people
back only to its own origin (scheme, host and port). fluxo never fetches anything from an app's
address, so there are no metadata documents: a program on someone's computer (a command-line tool,
a desktop app) uses a personal access token instead.

### From a static website

```js
const fluxo = 'https://fluxo.dev';
const b64 = (bytes) => btoa(String.fromCharCode(...bytes))
  .replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');

// 1. Sign in: send the browser to fluxo.
const verifier = b64(crypto.getRandomValues(new Uint8Array(32)));
const challenge = b64(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(verifier))));
const state = b64(crypto.getRandomValues(new Uint8Array(16)));
sessionStorage.setItem('fluxo', JSON.stringify({ verifier, state }));
location.assign(`${fluxo}/oauth/authorize?` + new URLSearchParams({
  response_type: 'code', client_id: 'https://report.example.com/',
  redirect_uri: 'https://report.example.com/callback.html',
  scope: 'goals:read focus:read', state,
  code_challenge: challenge, code_challenge_method: 'S256',
}));

// 2. On callback.html: check state and iss, then exchange the code.
const p = new URLSearchParams(location.search);
const saved = JSON.parse(sessionStorage.getItem('fluxo'));
if (p.get('state') !== saved.state || p.get('iss') !== fluxo) throw new Error('not from fluxo');
history.replaceState(null, '', location.pathname);
const tokens = await (await fetch(`${fluxo}/oauth/token`, {
  method: 'POST',
  body: new URLSearchParams({
    grant_type: 'authorization_code', code: p.get('code'),
    redirect_uri: 'https://report.example.com/callback.html',
    client_id: 'https://report.example.com/', code_verifier: saved.verifier,
  }),
})).json();
// { access_token, token_type: "Bearer", expires_in: 3600, refresh_token, scope }
```

`response_mode=fragment` puts the answer after `#` instead of `?`, so it never reaches the site's
server logs.

### The rules

- `/oauth/authorize` needs `response_type=code`, `client_id`, `redirect_uri` (exactly as it will be
  sent to `/oauth/token`), `scope`, `state` (up to 500 characters) and PKCE with
  `code_challenge_method=S256`. A bad `client_id` or `redirect_uri` gets an error page at fluxo;
  other problems come back to the app as `error` (`invalid_scope`, `invalid_request`,
  `unsupported_response_type`).
- The person sees the app's host, their account, and what it asks for; they allow all of it (with
  their password, and an authenticator code when two-factor is on) or none (`error=access_denied`).
  Every answer carries `iss`, the instance's address: check it. Requests last 10 minutes.
- Codes work once, for 60 seconds. Using one twice ends the access it gave.
- Access tokens (`fluxo_at_…`) last an hour. Refresh with `grant_type=refresh_token`,
  `refresh_token`, `client_id` (and optionally a narrower `scope`). Each refresh token works once:
  using an old one ends the app's access for that person, so keep only the newest.
- There are no client secrets; `/oauth/token` refuses one.
- `POST /oauth/revoke` with `token` and `client_id`: a refresh token ends the app's access for that
  person; an access token ends only itself. A personal token sent here is revoked too, so whoever
  finds a leaked one can end it.
- `/oauth/authorize`, `/oauth/token` and `/oauth/revoke` allow 60 requests a minute per address.

People see connected apps in Settings › Access tokens and can disconnect them. An Administrator's
recovery code (which signs someone in to set a new password) and deleting the account end every
token and connection.
