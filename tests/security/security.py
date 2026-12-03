#!/usr/bin/env python3
"""fluxo's security suite: a black-box penetration test of a running instance.

Run it with ./tests/security/run.sh, which starts a throwaway instance and stops it afterwards.
Directly: security.py BASE_URL SETUP_TOKEN [RESULTS.json]

The instance must be fresh (no Administrator yet), have FLUXO_PUBLIC_URL set to BASE_URL, and trust
127.0.0.1 as a proxy (the default), so each simulated visitor can have its own address through
X-Forwarded-For. Every check prints PASS, FAIL or INFO with an id; INFO marks accepted behaviour
worth seeing. The exit status is 1 when any check fails.
"""
import base64, hashlib, hmac, json, re, secrets, struct, sys, time, threading
import requests
from urllib.parse import urlparse, parse_qs, urlencode

BASE = sys.argv[1].rstrip("/")
SETUP = sys.argv[2]
PW = "a long enough password"
results = []
_ip = [10]


def fresh_ip():
    _ip[0] += 1
    return f"198.51.100.{_ip[0]}"


def check(cid, desc, ok, detail="", info=False):
    tag = "INFO" if info else ("PASS" if ok else "FAIL")
    results.append((tag, cid, desc, detail))
    print(f"[{tag}] {cid} {desc}" + (f" — {detail}" if detail and (not ok or info) else ""), flush=True)


def csrf_of(html):
    m = re.search(r'name="csrf" value="([^"]+)"', html)
    return m.group(1) if m else None


def totp(secret_b32, step_offset=0, t=None):
    key = base64.b32decode(secret_b32.replace(" ", "").upper() + "=" * (-len(secret_b32.replace(" ", "")) % 8))
    counter = int((t or time.time()) // 30) + step_offset
    h = hmac.new(key, struct.pack(">Q", counter), hashlib.sha1).digest()
    o = h[-1] & 15
    return "%06d" % ((struct.unpack(">I", h[o:o + 4])[0] & 0x7FFFFFFF) % 1_000_000)


class Browser:
    def __init__(self, ip=None):
        self.s = requests.Session()
        self.ip = ip or fresh_ip()
        self.s.headers["X-Forwarded-For"] = self.ip

    def get(self, path, **kw):
        kw.setdefault("allow_redirects", False)
        return self.s.get(BASE + path, **kw)

    def post(self, path, data=None, **kw):
        kw.setdefault("allow_redirects", False)
        return self.s.post(BASE + path, data=data, **kw)

    def csrf(self, path="/settings"):
        r = self.get(path, allow_redirects=True)
        return csrf_of(r.text)

    def form(self, path, data, page="/settings"):
        d = dict(data)
        d["csrf"] = self.csrf(page)
        return self.post(path, d)

    def login(self, user, pw=PW, code_secret=None):
        c = csrf_of(self.get("/login", allow_redirects=True).text)
        r = self.post("/login", {"csrf": c, "username": user, "password": pw})
        if r.status_code in (302, 303) and r.headers.get("location", "").startswith("/login/2fa") and code_secret:
            c = csrf_of(self.get("/login/2fa").text)
            r = self.post("/login/2fa", {"csrf": c, "code": totp(code_secret)})
        return r

    def cookie(self):
        return self.s.cookies.get("fluxo_session")


def api(tok, method, path, body=None, **kw):
    h = kw.pop("headers", {})
    if tok is not None:
        h.setdefault("Authorization", f"Bearer {tok}")
    if body is not None and not isinstance(body, (str, bytes)):
        body = json.dumps(body)
        h.setdefault("Content-Type", "application/json")
    return requests.request(method, BASE + "/api/v1" + path, data=body, headers=h, allow_redirects=False, **kw)


def make_token(b, scopes, name="pentest", expires="90", code_secret=None):
    data = {"name": name, "expires": expires, "password": PW}
    if code_secret:
        data["code"] = totp(code_secret)
    for s in scopes:
        data[s] = "1"
    b.form("/settings/tokens", data)
    page = b.get("/settings", allow_redirects=True).text
    m = re.search(r"fluxo_pat_[A-Za-z0-9_-]{43}", page)
    return m.group(0) if m else None


ALL = ["profile:read", "goals:write", "sharing:write", "teams:write", "focus:write", "calendar:write"]

# ------------------------------------------------------------------ setup
print("== setup")
admin = Browser()
r = admin.get(f"/setup?token={SETUP}")
c = csrf_of(r.text)
r = admin.post("/setup", {"csrf": c, "setup_token": SETUP, "username": "boss", "password": PW, "confirm": PW})
assert r.status_code in (302, 303), r.status_code
admin.form("/settings/admin/signup", {"mode": "open"})


def signup(name):
    b = Browser()
    c = csrf_of(b.get("/signup", allow_redirects=True).text)
    r = b.post("/signup", {"csrf": c, "username": name, "password": PW, "confirm": PW})
    assert r.status_code in (302, 303), (name, r.status_code, r.text[:300])
    return b


alice, bob, carol, dave = signup("alice"), signup("bob"), signup("carol"), signup("dave")
A = make_token(alice, ALL, "alice-all")
B = make_token(bob, ALL, "bob-all")
BOBID = api(B, "GET", "/profile").json()["id"] if B else None
assert A and B, "token creation failed"

ag = api(A, "POST", "/goals", {"title": "Alice secret goal", "why": "private plans"}).json()
AG = ag["id"]
at = api(A, "POST", f"/goals/{AG}/steps", {"title": "Alice step", "estimate_days": 2, "clarity": "high"}).json()
AT = at["id"]
ar = api(A, "POST", f"/items/{AT}/risks", {"title": "Alice risk", "likelihood_pct": 30, "impact_days": [1, 3]}).json()
ARISK = ar.get("id")
team = api(A, "POST", "/teams", {"name": "Alice team"}).json()
ATEAM = team["id"]
bg = api(B, "POST", "/goals", {"title": "Bob goal", "why": "bob"}).json()
BG = bg["id"]

# ------------------------------------------------------------------ A. headers and transport
print("== A. headers")
r = alice.get("/")
h = r.headers
csp = h.get("content-security-policy", "")
check("A1", "CSP on pages: no unsafe-inline/eval, frame-ancestors none, object-src none",
      "unsafe" not in csp and "frame-ancestors 'none'" in csp and "object-src 'none'" in csp, csp)
check("A2", "X-Content-Type-Options nosniff", h.get("x-content-type-options") == "nosniff", str(h.get("x-content-type-options")))
check("A3", "Referrer-Policy set", bool(h.get("referrer-policy")), str(h.get("referrer-policy")))
check("A4", "Server header doesn't leak version", "server" not in h or not re.search(r"\d", h["server"]), str(h.get("server")))
check("A5", "Signed-in pages not cacheable", "no-store" in h.get("cache-control", "") or "private" in h.get("cache-control", ""),
      str(h.get("cache-control")))
sc = [x for x in r.raw.headers.getlist("set-cookie")] if hasattr(r.raw.headers, "getlist") else []
login_resp = Browser().get("/login")
setc = login_resp.headers.get("set-cookie", "")
check("A6", "Session cookie HttpOnly + SameSite", "httponly" in setc.lower() and "samesite" in setc.lower(), setc)
for p in ["/api/v1/profile", "/oauth/token", "/static/app.js", "/login"]:
    rr = requests.get(BASE + p, allow_redirects=False)
    if not rr.headers.get("content-security-policy"):
        check("A7", f"CSP present on {p}", False, "missing")
        break
else:
    check("A7", "CSP present on API, OAuth, static and auth pages", True)
r = requests.get(BASE + "/api/v1/profile", headers={"Authorization": f"Bearer {A}"})
check("A8", "API answers are no-store", "no-store" in r.headers.get("cache-control", ""), r.headers.get("cache-control"))

# ------------------------------------------------------------------ B. authentication
print("== B. authentication")
b = Browser()
r1 = b.login("alice", "wrong password 123")
b2 = Browser()
r2 = b2.login("nobody-here-xyz", "wrong password 123")
strip = lambda t: re.sub(r'value="[^"]+"', "", t)
check("B1", "Login doesn't reveal whether a username exists (same answer)",
      r1.status_code == r2.status_code and strip(r1.text) == strip(r2.text), f"{r1.status_code} vs {r2.status_code}")
# timing
def timed(user):
    t = []
    for _ in range(3):
        bb = Browser()
        c = csrf_of(bb.get("/login").text)
        s = time.perf_counter()
        bb.post("/login", {"csrf": c, "username": user, "password": "wrong password 456"})
        t.append(time.perf_counter() - s)
    return sorted(t)[1]
tu, tn = timed("bob"), timed("nonexistent-user-q")
check("B2", "Login timing similar for real and unknown users", abs(tu - tn) < max(tu, tn) * 0.5,
      f"known {tu*1000:.0f} ms, unknown {tn*1000:.0f} ms")
# brute force per username (from many addresses)
blocked = False
for i in range(14):
    bb = Browser()  # new address each time
    r = bb.login("dave", f"guess-{i}-xxxxxxxx")
    if "Too many" in r.text:
        blocked = True
        n = i
        break
check("B3", "Per-username lockout despite rotating addresses", blocked, f"blocked after {n if blocked else '>14'} tries")
r = Browser().login("dave")
check("B4", "Locked username refuses even the right password during lockout", "Too many" in r.text,
      f"status {r.status_code}")
# per-ip
ip = fresh_ip()
blocked = False
for i in range(35):
    bb = Browser(ip)
    r = bb.login(f"user{i}", "wrong-password-xxxx")
    if "Too many" in r.text:
        blocked = True; n = i; break
check("B5", "Per-address lockout across usernames", blocked, f"after {n if blocked else '>35'}")
# login CSRF
bb = Browser()
bb.get("/login")
r = bb.post("/login", {"csrf": "x" * 43, "username": "alice", "password": PW})
check("B6", "Login refuses a wrong CSRF token (login CSRF)", r.status_code == 403 or "/login" in r.headers.get("location", "")
      and not bb.get("/settings").status_code == 200, f"status {r.status_code}")
bb = Browser()
r = bb.post("/login", {"csrf": "", "username": "alice", "password": PW})
check("B7", "Login without any pre-session refused", bb.get("/settings").status_code != 200, f"status {r.status_code}")
# session fixation
bb = Browser()
bb.get("/login")
before = bb.cookie()
bb.login("alice")
after = bb.cookie()
check("B8", "Session ID changes at sign-in (no fixation)", before != after and after is not None, f"{before} -> {after}")
# logout invalidates server-side
bb = Browser(); bb.login("bob"); cookie = bb.cookie()
c = bb.csrf("/settings")
bb.post("/logout", {"csrf": c})
r = requests.get(BASE + "/settings", cookies={"fluxo_session": cookie}, allow_redirects=False)
check("B9", "Logged-out cookie no longer works", r.status_code in (302, 303), f"status {r.status_code}")
r = admin.get(f"/setup?token={SETUP}")
check("B10", "Setup closed after first Administrator", r.status_code in (302, 303), f"status {r.status_code}")
r = requests.post(BASE + "/setup", data={"csrf": "", "setup_token": SETUP, "username": "evil", "password": PW, "confirm": PW},
                  allow_redirects=False)
check("B11", "Setup POST after setup can't make an account",
      Browser().login("evil").headers.get("location") in (None, "/login"), f"status {r.status_code}")
# password policy
bb = Browser()
c = csrf_of(bb.get("/signup").text)
r = bb.post("/signup", {"csrf": c, "username": "weak", "password": "short", "confirm": "short"})
check("B12", "Short passwords refused at sign-up", r.status_code == 200 and "role=\"alert\"" in r.text, f"status {r.status_code}")
# username confusables / case
bb = Browser()
c = csrf_of(bb.get("/signup").text)
r = bb.post("/signup", {"csrf": c, "username": "ALICE", "password": PW, "confirm": PW})
check("B13", "Usernames unique ignoring case", not (r.status_code in (302, 303)), f"status {r.status_code}")
bb = Browser()
c = csrf_of(bb.get("/signup").text)
r = bb.post("/signup", {"csrf": c, "username": "аlice", "password": PW, "confirm": PW})  # Cyrillic а
check("B14", "Look-alike (non-ASCII) usernames refused", not (r.status_code in (302, 303)), f"status {r.status_code}")
# mass signup: no throttle?
made = 0
ip = fresh_ip()
for i in range(12):
    bb = Browser(ip)
    c = csrf_of(bb.get("/signup").text)
    r = bb.post("/signup", {"csrf": c, "username": f"bulk{i}x", "password": PW, "confirm": PW})
    made += r.status_code in (302, 303)
check("B15", "Open sign-up limits accounts per address (5 an hour)", made <= 5, f"{made}/12 accounts made from one address")

# ------------------------------------------------------------------ C. 2FA
print("== C. 2FA")
r = carol.get("/settings/2fa/setup?first=1", allow_redirects=True)
m = re.search(r'<p class="secret">([^<]+)</p>', r.text)
secret = m.group(1).replace(" ", "") if m else None
c = csrf_of(r.text)
r = carol.post("/settings/2fa/setup", {"csrf": c, "code": totp(secret), "first": "1"})
cb = Browser()
r = cb.login("carol")
loc = r.headers.get("location", "")
check("C1", "Password alone leads to the code step", loc.startswith("/login/2fa"), loc)
r = cb.get("/settings")
check("C2", "Half-signed-in session can't open pages", r.status_code in (302, 303) and "/settings" not in r.headers.get("location", ""),
      f"{r.status_code} {r.headers.get('location')}")
# can the half session use the API token creation?
r = cb.post("/settings/tokens", {"csrf": csrf_of(cb.get("/login/2fa").text) or "", "name": "x", "expires": "30",
                                 "password": PW, "goals:read": "1"})
check("C3", "Half-signed-in session can't make tokens", r.headers.get("location", "").startswith("/login"),
      f"{r.status_code} {r.headers.get('location')}")
# replay
time.sleep(31 - time.time() % 30)
cb = Browser()
cb.login("carol")
code = totp(secret)
c = csrf_of(cb.get("/login/2fa").text)
r = cb.post("/login/2fa", {"csrf": c, "code": code})
ok1 = r.headers.get("location", "") not in ("", "/login") and "/login/2fa" not in r.headers.get("location", "")
cb2 = Browser()
cb2.login("carol")
c = csrf_of(cb2.get("/login/2fa").text)
r = cb2.post("/login/2fa", {"csrf": c, "code": code})
ok2 = cb2.get("/settings").status_code == 200
check("C5", "A TOTP code can't be replayed", ok1 and not ok2, f"first {ok1}, replay {ok2}")
# Token creation with 2FA needs the code
r = carol.get("/settings", allow_redirects=True)
csrf_c = csrf_of(r.text)
carol.post("/settings/tokens", {"csrf": csrf_c, "name": "nocode", "expires": "30", "password": PW, "goals:read": "1"})
page = carol.get("/settings", allow_redirects=True).text
check("C6", "With 2FA on, a token needs the code too", not re.search(r"fluxo_pat_[A-Za-z0-9_-]{43}", page))

# code guessing: its own account, counted across fresh sign-ins
v = signup("ivy")
r = v.get("/settings/2fa/setup?first=1", allow_redirects=True)
sec = re.search(r'<p class="secret">([^<]+)</p>', r.text).group(1).replace(" ", "")
v.post("/settings/2fa/setup", {"csrf": csrf_of(r.text), "code": totp(sec), "first": "1"})
total = rounds = 0
for rnd in range(4):
    z = Browser()
    if z.login("ivy").headers.get("location") != "/login/2fa":
        break
    rounds += 1
    for i in range(10):
        c = csrf_of(z.get("/login/2fa").text)
        if not c:
            break
        r = z.post("/login/2fa", {"csrf": c, "code": "%06d" % (total + 1)})
        total += 1
        if r.headers.get("location", "").startswith("/login"):
            break
check("C4", "2FA guesses capped per account across fresh sign-ins (10 in 15 minutes)", total <= 12,
      f"{total} guesses over {rounds} sign-ins")
# ------------------------------------------------------------------ D. CSRF
print("== D. CSRF")
r = alice.post(f"/goals/{AG}/statement", {"title": "csrf-pwned", "why": "x"})
check("D1", "Form post without CSRF token refused", r.status_code in (403, 422), f"status {r.status_code}")
bob_csrf = bob.csrf()
r = alice.post(f"/goals/{AG}/statement", {"csrf": bob_csrf, "title": "csrf-pwned", "why": "x"})
check("D2", "Another session's CSRF token refused", r.status_code == 403, f"status {r.status_code}")
r = alice.post("/settings/tokens", {"name": "x", "expires": "30", "password": PW, "goals:read": "1"})
check("D3", "Token creation without CSRF refused", r.status_code == 403, f"status {r.status_code}")
title = api(A, "GET", f"/goals/{AG}").json()["title"]
check("D4", "Goal unchanged after CSRF attempts", title == "Alice secret goal", title)
# GET with side effects?
r = alice.get("/logout")
check("D5", "Logout isn't a GET (no CSRF via link)", alice.get("/settings").status_code == 200, f"GET /logout {r.status_code}")

# ------------------------------------------------------------------ E. access control on the website
print("== E. website access control")
for p in [f"/goals/{AG}", f"/tasks/{AT}", f"/teams/{ATEAM}"]:
    r = bob.get(p)
    leaked = "Alice secret" in r.text or "Alice step" in r.text or ("Alice team" in r.text and r.status_code == 200)
    check("E1", f"Bob can't read Alice's {p.split('/')[1]}", not leaked and r.status_code in (403, 404),
          f"status {r.status_code}")
posts = [
    (f"/goals/{AG}/statement", {"title": "bob-was-here", "why": "x"}),
    (f"/goals/{AG}/achieved", {"achieved": "1"}),
    (f"/goals/{AG}/steps", {"title": "bob-step", "kind": "task", "estimate": "1"}),
    (f"/nodes/{AG}/archive", {}),
    (f"/nodes/{AG}/people", {"action": "invite", "username": "bob", "role": "editor"}),
    (f"/nodes/{AG}/transfer", {"action": "offer", "to": "bob"}),
    (f"/nodes/{AG}/share", {"to": str(ATEAM)}),
    (f"/goals/{AG}/move", {"team": str(ATEAM)}),
    (f"/tasks/{AT}", {"title": "bob-task", "estimate": "1", "clarity": "high", "status": "done"}),
    (f"/tasks/{AT}/start", {}),
    (f"/teams/{ATEAM}", {"action": "rename", "name": "bob-team"}),
    (f"/teams/{ATEAM}/policy", {}),
]
if ARISK:
    posts.append((f"/risks/{ARISK}", {"action": "remove", "likelihood": ""}))
bc = bob.csrf()
bad = []
for p, d in posts:
    d = dict(d); d["csrf"] = bc
    r = bob.post(p, d)
    if r.status_code not in (403, 404) and not (r.status_code in (302, 303) and "error" in r.headers.get("location", "")):
        bad.append(f"{p} → {r.status_code} {r.headers.get('location','')}")
g = api(A, "GET", f"/goals/{AG}").json()
t = api(A, "GET", f"/tasks/{AT}").json()
tm = api(A, "GET", f"/teams/{ATEAM}").json()
people = api(A, "GET", f"/items/{AG}/people").json()
changed = (g["title"] != "Alice secret goal" or g.get("achieved") or g.get("archived") or t["title"] != "Alice step"
           or tm["name"] != "Alice team" or "bob" in json.dumps(people))
check("E2", "Bob's posts to Alice's goal, task, risk and team are refused and change nothing", not changed and not bad,
      "; ".join(bad) + (f" CHANGED: {g['title']} / {t['title']} / {tm['name']}" if changed else ""))
r = bob.get("/settings/export")
check("E3", "Export only has the person's own content", "Alice secret" not in r.text, f"status {r.status_code}")
r = bob.get("/offline/pages")
check("E4", "Offline page bundle doesn't leak others' content", "Alice secret" not in r.text, f"status {r.status_code}")
r = Browser().get("/offline/pages")
check("E5", "Offline bundle needs sign-in", r.status_code in (302, 303, 401, 403) or len(r.text) < 200,
      f"status {r.status_code} len {len(r.text)}")
for p in ["/settings/admin/signup", "/settings/admin/invites", "/settings/admin/role", "/settings/admin/recovery",
          "/settings/admin/retention"]:
    r = bob.form(p, {"mode": "closed", "user": "1", "admin": "1", "username": "alice", "days": "1", "note": "x", "id": "1"})
    if r.status_code not in (403, 422):
        check("E6", f"Non-Administrator refused at {p}", False, f"status {r.status_code} {r.headers.get('location')}")
        break
else:
    check("E6", "Non-Administrator refused at every Administrator action", True)
# bob making himself admin via role
r = bob.get("/settings", allow_redirects=True)
check("E7", "Bob didn't become Administrator", "admin/signup" not in r.text)
r = bob.get("/admin/stats")
check("E8", "Statistics are for Administrators only", r.status_code == 404 and "Active people" not in r.text, str(r.status_code))
r = Browser().get("/admin/stats")
check("E9", "Statistics need sign-in", r.status_code in (302, 303) and r.headers.get("location") == "/login", str(r.status_code))
r = admin.get("/admin/stats")
check("E10", "An Administrator sees Statistics", r.status_code == 200 and "<h1>Statistics</h1>" in r.text, str(r.status_code))

# ------------------------------------------------------------------ F. API authentication
print("== F. API token handling")
r = api(None, "GET", "/profile")
check("F1", "No token → 401 with WWW-Authenticate", r.status_code == 401 and "Bearer" in r.headers.get("www-authenticate", ""),
      str(r.status_code))
r = requests.get(BASE + "/api/v1/profile", cookies=alice.s.cookies, allow_redirects=False)
check("F2", "Session cookie alone doesn't authenticate the API", r.status_code == 401, str(r.status_code))
for bad in [A[:-1] + ("A" if A[-1] != "A" else "B"), "fluxo_pat_", A + "x", "fluxo_rt_" + A[10:], " " * 3, A.upper()]:
    r = api(bad, "GET", "/profile")
    if r.status_code != 401:
        check("F3", "Malformed and altered tokens refused", False, f"{bad[:16]}… → {r.status_code}"); break
else:
    check("F3", "Malformed and altered tokens refused", True)
r = requests.get(BASE + "/api/v1/profile", headers={"Authorization": f"bearer   {A}  "})
check("F4", "Bearer scheme case-insensitive, whitespace tolerated", r.status_code == 200, str(r.status_code), info=True)
r = requests.get(BASE + f"/api/v1/profile?access_token={A}")
check("F5", "Token in query string not accepted (no leaks via logs/Referer)", r.status_code == 401, str(r.status_code))
r = requests.get(BASE + "/api/v1/profile", headers={"Authorization": f"Basic {base64.b64encode(('x:'+A).encode()).decode()}"})
check("F6", "Basic auth with the token not accepted", r.status_code == 401, str(r.status_code))
# CORS
r = requests.options(BASE + "/api/v1/goals", headers={"Origin": "https://evil.example", "Access-Control-Request-Method": "POST"})
check("F7", "API CORS: any origin, never credentials",
      r.headers.get("access-control-allow-origin") == "*" and "access-control-allow-credentials" not in r.headers,
      str(dict((k, v) for k, v in r.headers.items() if k.lower().startswith("access"))))
r = requests.options(BASE + "/settings/tokens", headers={"Origin": "https://evil.example", "Access-Control-Request-Method": "POST"})
check("F8", "No CORS on cookie pages", "access-control-allow-origin" not in r.headers, str(r.status_code))
r = requests.get(BASE + "/settings", headers={"Origin": "https://evil.example"})
check("F9", "No CORS on /settings GET", "access-control-allow-origin" not in r.headers)
# rate limit
lim = make_token(alice, ["profile:read"], "ratelimit")
codes = []
def hammer():
    for _ in range(45):
        codes.append(api(lim, "GET", "/profile").status_code)
ths = [threading.Thread(target=hammer) for _ in range(3)]
[t.start() for t in ths]; [t.join() for t in ths]
r = api(lim, "GET", "/profile")
check("F10", "Per-token rate limit (120/min) answers 429 with Retry-After",
      429 in codes + [r.status_code] and (r.status_code != 429 or r.headers.get("retry-after")),
      f"{codes.count(200)} ok, {codes.count(429)} limited")
# invalid tokens: unlimited guessing?
guesser = {"X-Forwarded-For": fresh_ip()}
codes = [api("fluxo_pat_" + secrets.token_urlsafe(32), "GET", "/profile", headers=dict(guesser)).status_code for _ in range(150)]
r = api(A, "GET", "/profile", headers=dict(guesser))
check("F12", "Past the limit, the address waits even with a real token (checked before any lookup)", r.status_code == 429,
      str(r.status_code))
r = api(A, "GET", "/profile")
check("F13", "Other addresses aren't affected", r.status_code == 200, str(r.status_code))
check("F11", "Guessing tokens is throttled per address", 429 in codes, f"{codes.count(401)} × 401, {codes.count(429)} × 429")

# ------------------------------------------------------------------ G. scopes
print("== G. scopes")
RO = make_token(alice, ["goals:read"], "readonly")
r = api(RO, "PATCH", f"/goals/{AG}", {"title": "scope-escalated"})
check("G1", "goals:read token can't change a goal", r.status_code == 403, str(r.status_code))
r = api(RO, "POST", "/goals", {"title": "ro-made", "why": "x"})
check("G2", "goals:read token can't make a goal", r.status_code == 403, str(r.status_code))
r = api(RO, "GET", "/teams")
check("G3", "goals:read token can't read teams", r.status_code == 403, str(r.status_code))
r = api(RO, "GET", "/profile")
check("G4", "goals:read token can't read profile", r.status_code == 403, str(r.status_code))
r = api(RO, "GET", "/calendar")
check("G5", "goals:read token can't read calendar", r.status_code == 403, str(r.status_code))
r = api(RO, "POST", f"/goals/{AG}/shares", {"team": ATEAM})
check("G6", "goals:read can't share", r.status_code == 403, str(r.status_code))
r = api(RO, "POST", f"/items/{AG}/people", {"user": BOBID, "role": "editor"})
check("G7", "goals:read can't invite people", r.status_code == 403, str(r.status_code))
GW = make_token(alice, ["goals:write"], "goalswrite")
r = api(GW, "POST", f"/items/{AG}/people", {"user": BOBID, "role": "editor"})
check("G8", "goals:write alone can't invite people (sharing scope)", r.status_code == 403, str(r.status_code))
r = api(RO, "POST", f"/items/{AG}/people", {"nonsense": []})
check("G7b", "Scope is checked before the body", r.status_code == 403, f"{r.status_code} {r.text[:80]}")
for p in [f"/teams/{ATEAM}/links", f"/teams/{ATEAM}/leave", f"/teams/{ATEAM}/managers", f"/teams/{ATEAM}/moves"]:
    r = api(GW, "POST", p, {"nonsense": []})
    if r.status_code != 403:
        check("G7c", "Scope checked before the body on team endpoints", False, f"{p} → {r.status_code}")
        break
else:
    check("G7c", "Scope checked before the body on team endpoints", True)
r = api(GW, "POST", f"/items/{AG}/transfer", {"user": BOBID})
check("G9", "goals:write alone can't transfer ownership", r.status_code == 403, str(r.status_code))
r = api(GW, "POST", f"/goals/{AG}/move", {"team": ATEAM})
check("G10", "goals:write alone can't move a goal into a team", r.status_code == 403, str(r.status_code))
# write endpoints refused for every non-matching scope
check("G11", "Token can't reach token/admin/settings management through the API",
      all(api(A, m, p).status_code in (404, 405) for m, p in
          [("POST", "/tokens"), ("GET", "/tokens"), ("POST", "/settings/password"), ("DELETE", "/profile"),
           ("POST", "/admin/role"), ("GET", "/sessions")]))

# ------------------------------------------------------------------ H. API cross-user access
print("== H. API cross-user access")
def refused(r): return r.status_code in (403, 404)
probes = [
    ("GET", f"/goals/{AG}", None), ("GET", f"/tasks/{AT}", None), ("GET", f"/items/{AG}/risks", None),
    ("GET", f"/items/{AG}/history", None), ("GET", f"/items/{AG}/people", None), ("GET", f"/teams/{ATEAM}", None),
    ("PATCH", f"/goals/{AG}", {"title": "pwned"}), ("PATCH", f"/tasks/{AT}", {"title": "pwned"}),
    ("POST", f"/goals/{AG}/steps", {"title": "pwned", "estimate_days": 1}),
    ("POST", f"/items/{AG}/archive", {}), ("POST", f"/items/{AG}/claim", {}), ("POST", f"/items/{AG}/watch", {}),
    ("POST", f"/items/{AG}/people", {"username": "bob", "role": "owner"}),
    ("POST", f"/items/{AG}/transfer", {"username": "bob"}),
    ("PUT", f"/items/{BG}/feeds/{AG}", None), ("PUT", f"/items/{AT}/needs/{BG}", None),
    ("POST", f"/goals/{AG}/shares", {"team": ATEAM}), ("POST", f"/goals/{AG}/move", {"team": ATEAM}),
    ("PATCH", f"/teams/{ATEAM}", {"name": "pwned"}), ("POST", f"/teams/{ATEAM}/links", {}),
    ("PUT", f"/teams/{ATEAM}/policy", {}), ("POST", f"/teams/{ATEAM}/managers/claim", {}),
    ("POST", f"/goals", {"title": "in alice team", "why": "x", "team": ATEAM}),
    ("POST", f"/goals", {"title": "under alice goal", "why": "x", "parent": AG}),
    ("POST", f"/teams", {"name": "child of alice", "parent": ATEAM}),
]
if ARISK:
    probes += [("PATCH", f"/risks/{ARISK}", {"likelihood_pct": 99}), ("DELETE", f"/risks/{ARISK}", None)]
leaks = []
for m, p, body in probes:
    r = api(B, m, p, body)
    if not (refused(r) or (r.status_code == 400)):
        leaks.append(f"{m} {p} → {r.status_code} {r.text[:80]}")
    elif "Alice secret" in r.text or "Alice step" in r.text or "private plans" in r.text:
        leaks.append(f"{m} {p} leaked content in error")
g = api(A, "GET", f"/goals/{AG}").json()
t = api(A, "GET", f"/tasks/{AT}").json()
check("H1", f"Bob's token refused on all {len(probes)} probes of Alice's items", not leaks, "; ".join(leaks))
check("H2", "Alice's items unchanged after Bob's probes", g["title"] == "Alice secret goal" and t["title"] == "Alice step"
      and not g.get("archived"), f"{g['title']} / {t['title']}")
lst = api(B, "GET", "/goals").text + api(B, "GET", "/tasks").text + api(B, "GET", "/focus").text + api(B, "GET", "/updates").text
check("H3", "Bob's lists don't contain Alice's items", "Alice" not in lst)
# 400 vs 404 oracle: do refusals reveal existence?
r1 = api(B, "GET", f"/goals/{AG}")
r2 = api(B, "GET", f"/goals/{AG + 7}")
check("H4", "Someone else's item and a missing item answer the same", r1.status_code == r2.status_code and r1.json() == r2.json(),
      f"{r1.status_code} vs {r2.status_code}")
r1 = api(B, "PUT", f"/items/{BG}/feeds/{AG}")
r2 = api(B, "PUT", f"/items/{BG}/feeds/{AG + 7}")
check("H5", "Feeding into someone else's vs a missing goal answer the same", r1.status_code == r2.status_code and r1.text == r2.text,
      f"{r1.status_code} {r1.text[:90]} vs {r2.status_code} {r2.text[:90]}")

# ------------------------------------------------------------------ I. OAuth
print("== I. OAuth")
CID, RED = "https://app.example/", "https://app.example/cb"


def pkce():
    v = secrets.token_urlsafe(48)[:64]
    ch = base64.urlsafe_b64encode(hashlib.sha256(v.encode()).digest()).rstrip(b"=").decode()
    return v, ch


def authorize(params, b=None):
    return (b.s if b else requests).get(BASE + "/oauth/authorize?" + urlencode(params), allow_redirects=False,
                                        headers={"X-Forwarded-For": fresh_ip()})


def base_params(ch, **kw):
    p = dict(response_type="code", client_id=CID, redirect_uri=RED, scope="goals:read", state="st8",
             code_challenge=ch, code_challenge_method="S256")
    p.update(kw)
    return p


def full_flow(b, scope="goals:read", client=CID, redirect=RED, verifier=None):
    v, ch = pkce()
    r = authorize(base_params(ch, scope=scope, client_id=client, redirect_uri=redirect))
    loc = r.headers.get("location", "")
    if not loc.startswith("/authorize/"):
        return None, None, r
    rid = loc.split("/")[-1]
    page = b.get(loc)
    c = csrf_of(page.text)
    r = b.post(loc, {"csrf": c, "answer": "allow", "password": PW})
    to = r.headers.get("location", "")
    q = parse_qs(urlparse(to).query)
    return (q.get("code", [None])[0], v, r)


v, ch = pkce()
bad_redirects = ["https://evil.example/cb", "https://app.example.evil.example/cb", "http://app.example/cb",
                 "https://app.example:8443/cb", "https://app.example/cb#x", "https://u@app.example/cb",
                 "https://app.example\\@evil.example/", "//evil.example/cb", "javascript:alert(1)",
                 "https://APP.example/cb/../../", "https://app.example%2eevil.example/"]
opened = []
for red in bad_redirects:
    r = authorize(base_params(ch, redirect_uri=red))
    loc = r.headers.get("location", "")
    if r.status_code in (301, 302, 303, 307, 308) and not loc.startswith("/authorize/") and "app.example/cb" not in loc[:30]:
        opened.append(f"{red} → {loc[:60]}")
    if loc.startswith("/authorize/") and urlparse(red).hostname not in ("app.example",):
        opened.append(f"{red} accepted")
check("I1", "Redirect URIs off the app's origin never redirect (no open redirect)", not opened, "; ".join(opened))
r = authorize(base_params(ch, redirect_uri="https://APP.EXAMPLE/cb"))
check("I2", "Upper-case host of the same origin", r.headers.get("location", "").startswith("/authorize/"), str(r.status_code))
for cid in ["http://app.example/", "https://10.0.0.1/", "https://evil.localhost/", "data:text/html,x", "https://a.example/#f",
            "https://user:pw@app.example/", "file:///etc/passwd", "https://app.example/" + "a" * 400]:
    r = authorize(base_params(ch, client_id=cid, redirect_uri=cid))
    if r.status_code != 400:
        check("I3", "Bad client_id refused with an error page", False, f"{cid[:40]} → {r.status_code}"); break
else:
    check("I3", "Bad client_ids refused on fluxo's own page", True)
r = authorize(base_params(ch, code_challenge_method="plain"))
check("I4", "PKCE plain refused", "error=invalid_request" in r.headers.get("location", ""), r.headers.get("location", "")[:80])
r = authorize({k: v for k, v in base_params(ch).items() if k not in ("code_challenge", "code_challenge_method")})
check("I5", "PKCE required", "error=invalid_request" in r.headers.get("location", ""))
r = authorize(base_params(ch, scope="goals:read admin:write"))
check("I6", "Unknown scope refused", "invalid_scope" in r.headers.get("location", ""))
r = authorize(base_params(ch, state=""))
check("I7", "state required", "error=" in r.headers.get("location", ""), info=False)
r = authorize(base_params(ch, response_type="token"))
check("I8", "Implicit flow refused", "unsupported_response_type" in r.headers.get("location", ""))
r = authorize(base_params(ch, client_id="https://x.example/<script>alert(1)</script>", redirect_uri="https://evil.example/"))
check("I9", "Error page escapes the app address", "<script>alert(1)" not in r.text, str(r.status_code))
# consent page
r = authorize(base_params(ch))
consent = r.headers["location"]
r = Browser().get(consent)
check("I10", "Signed-out consent goes to sign-in", r.headers.get("location") == "/login")
r = alice.get(consent)
check("I11", "Consent page: no-store, framing blocked, form-action widened only to the app origin",
      "no-store" in r.headers.get("cache-control", "") and "frame-ancestors 'none'" in r.headers.get("content-security-policy", "")
      and "form-action 'self' https://app.example" in r.headers.get("content-security-policy", ""),
      r.headers.get("content-security-policy"))
c = csrf_of(r.text)
r = alice.post(consent, {"csrf": c, "answer": "allow", "password": ""})
check("I12", "Allow without password refused", "code=" not in r.headers.get("location", ""), str(r.status_code))
r = alice.post(consent, {"answer": "allow", "password": PW})
check("I13", "Allow without CSRF refused", r.status_code in (403, 422), str(r.status_code))
r = bob.post(consent, {"csrf": bob.csrf(), "answer": "allow", "password": "wrong-password-x"})
check("I14", "Another user can't approve with a wrong password", "code=" not in r.headers.get("location", ""))
# guessing request ids
r = alice.get("/authorize/" + secrets.token_urlsafe(32))
check("I15", "Unknown request id → expired page", r.status_code == 404)
# code flow
code, ver, r = full_flow(alice)
check("I16", "Full flow returns code, state and iss", code and "state=st8" in r.headers.get("location", "") and "iss=" in
      r.headers.get("location", ""), r.headers.get("location", "")[:120])
def tok(data):
    data = dict(data)
    return requests.post(BASE + "/oauth/token", data=data, headers={"X-Forwarded-For": fresh_ip()})
r = tok(dict(grant_type="authorization_code", code=code, redirect_uri=RED, client_id=CID, code_verifier="x" * 50))
check("I17", "Wrong verifier refused", r.status_code == 400)
r = tok(dict(grant_type="authorization_code", code=code, redirect_uri=RED, client_id=CID, code_verifier=ver))
check("I18", "A code tried with a wrong verifier can't be used after", r.status_code == 400, f"{r.status_code} {r.text[:80]}")
# fresh code for proper tests
code, ver, _ = full_flow(alice)
r = tok(dict(grant_type="authorization_code", code=code, redirect_uri=RED, client_id="https://other.example/", code_verifier=ver))
check("I19", "Code bound to client_id", r.status_code == 400)
code, ver, _ = full_flow(alice)
r = tok(dict(grant_type="authorization_code", code=code, redirect_uri=RED + "x", client_id=CID, code_verifier=ver))
check("I20", "Code bound to redirect_uri", r.status_code == 400)
code, ver, _ = full_flow(alice)
r = tok(dict(grant_type="authorization_code", code=code, redirect_uri=RED, client_id=CID, code_verifier=ver))
toks = r.json()
check("I21", "Exchange gives access + refresh, no-store", r.status_code == 200 and "no-store" in r.headers.get("cache-control", ""),
      r.text[:80])
AT1, RT1 = toks.get("access_token"), toks.get("refresh_token")
r = api(AT1, "GET", "/goals")
check("I22", "Access token works within scope", r.status_code == 200)
r = api(AT1, "POST", "/goals", {"title": "x", "why": "y"})
check("I23", "Access token limited to granted scope", r.status_code == 403)
r = api(RT1, "GET", "/goals")
check("I24", "Refresh token isn't a bearer token", r.status_code == 401)
r = tok(dict(grant_type="authorization_code", code=code, redirect_uri=RED, client_id=CID, code_verifier=ver))
r2 = api(AT1, "GET", "/goals")
check("I25", "Code replay refused and ends the access it led to", r.status_code == 400 and r2.status_code == 401,
      f"replay {r.status_code}, old access {r2.status_code}")
# refresh rotation
code, ver, _ = full_flow(alice)
toks = tok(dict(grant_type="authorization_code", code=code, redirect_uri=RED, client_id=CID, code_verifier=ver)).json()
r = tok(dict(grant_type="refresh_token", refresh_token=toks["refresh_token"], client_id=CID, scope="goals:write"))
check("I26", "Refresh can't widen scope", r.status_code == 400, r.text[:80])
r = tok(dict(grant_type="refresh_token", refresh_token=toks["refresh_token"], client_id="https://other.example/"))
check("I27", "Refresh bound to client_id", r.status_code == 400)
r = tok(dict(grant_type="refresh_token", refresh_token=toks["refresh_token"], client_id=CID))
new = r.json()
check("I28", "Refresh rotates", r.status_code == 200 and new.get("refresh_token") != toks["refresh_token"])
r = tok(dict(grant_type="refresh_token", refresh_token=toks["refresh_token"], client_id=CID))
r2 = api(new["access_token"], "GET", "/goals")
r3 = tok(dict(grant_type="refresh_token", refresh_token=new["refresh_token"], client_id=CID))
check("I29", "Reused refresh token ends the whole grant", r.status_code == 400 and r2.status_code == 401 and r3.status_code == 400,
      f"{r.status_code}/{r2.status_code}/{r3.status_code}")
# concurrent refresh race
code, ver, _ = full_flow(alice)
toks = tok(dict(grant_type="authorization_code", code=code, redirect_uri=RED, client_id=CID, code_verifier=ver)).json()
outs = []
def race():
    outs.append(tok(dict(grant_type="refresh_token", refresh_token=toks["refresh_token"], client_id=CID)).status_code)
ths = [threading.Thread(target=race) for _ in range(8)]
[t.start() for t in ths]; [t.join() for t in ths]
check("I30", "Concurrent refreshes: at most one succeeds", outs.count(200) <= 1, str(outs))
# concurrent code exchange race
code, ver, _ = full_flow(alice)
outs = []
def race2():
    outs.append(tok(dict(grant_type="authorization_code", code=code, redirect_uri=RED, client_id=CID, code_verifier=ver)).status_code)
ths = [threading.Thread(target=race2) for _ in range(8)]
[t.start() for t in ths]; [t.join() for t in ths]
check("I31", "Concurrent code exchanges: at most one succeeds", outs.count(200) <= 1, str(outs))
r = tok(dict(grant_type="authorization_code", code="x", redirect_uri=RED, client_id=CID, code_verifier=ver, client_secret="s"))
check("I32", "client_secret refused", r.status_code == 401)
r = tok(dict(grant_type="password", username="alice", password=PW, client_id=CID))
check("I33", "Password grant refused", r.status_code == 400 and "unsupported_grant_type" in r.text)
r = tok(dict(grant_type="client_credentials", client_id=CID))
check("I34", "Client credentials grant refused", r.status_code == 400)
# revoke by another app
code, ver, _ = full_flow(alice)
toks = tok(dict(grant_type="authorization_code", code=code, redirect_uri=RED, client_id=CID, code_verifier=ver)).json()
requests.post(BASE + "/oauth/revoke", data={"token": toks["access_token"], "client_id": "https://other.example/"})
check("I35", "Another app can't revoke this app's tokens", api(toks["access_token"], "GET", "/goals").status_code == 200)
requests.post(BASE + "/oauth/revoke", data={"token": toks["refresh_token"], "client_id": CID})
check("I36", "Revoking the refresh token ends access", api(toks["access_token"], "GET", "/goals").status_code == 401)
# Host header influence
r = requests.get(BASE + "/.well-known/oauth-authorization-server", headers={"Host": "evil.example"})
iss = r.json().get("issuer") if r.ok else None
check("I37", "Issuer is the public address, whatever the Host header", iss == BASE, f"issuer={iss}")
# consent bound to the requester? (session swapping / CSRF on authorize)
v2, ch2 = pkce()
r = authorize(base_params(ch2))
rid_loc = r.headers["location"]
r = bob.get(rid_loc)
check("I39", "A pending request can be completed by whoever opens it (by design: it's the person's browser)",
      r.status_code == 200, info=True)
# app tokens after password change, deleted user
# throttle on token endpoint
codes = [requests.post(BASE + "/oauth/token", data={"grant_type": "x", "client_id": CID}).status_code for _ in range(65)]
check("I40", "Token endpoint throttled per address", 429 in codes, f"{codes.count(429)} × 429")
# authorize request flooding
r = [requests.get(BASE + "/oauth/authorize?" + urlencode(base_params(ch))).status_code for _ in range(65)]
check("I41", "Authorize endpoint throttled per address", 429 in r, f"{r.count(429)} × 429")

# ------------------------------------------------------------------ J. injection
print("== J. injection")
XSS = '"><script>alert(1)</script><img src=x onerror=alert(2)>{{7*7}}'
xg = api(A, "POST", "/goals", {"title": "XSS " + XSS[:150], "why": XSS}).json()
XG = xg.get("id")
api(A, "PATCH", f"/teams/{ATEAM}", {"name": "T" + XSS[:40]})
make_token(alice, ["goals:read"], XSS[:55])
hits = []
for p in ["/", "/goals", f"/goals/{XG}", f"/teams/{ATEAM}", "/teams", "/settings", f"/tasks/{AT}"]:
    t = alice.get(p, allow_redirects=True).text
    if re.search(r"<script>alert\(1\)|<img src=x onerror", t):
        hits.append(p)
check("J1", "Stored XSS payloads escaped on every page", not hits, ", ".join(hits))
r = api(A, "GET", f"/goals/{XG}")
check("J2", "API JSON has application/json type", r.headers.get("content-type", "").startswith("application/json"))
sqli = ["1' OR '1'='1", "1;DROP TABLE users--", "1 UNION SELECT password_hash FROM users"]
odd = []
for s in sqli:
    for p in [f"/goals?after={s}", f"/goals?limit={s}", f"/tasks?after={s}"]:
        r = api(A, "GET", p)
        if r.status_code >= 500 or "password_hash" in r.text or "SQL" in r.text:
            odd.append(f"{p} → {r.status_code}")
    r = api(A, "POST", "/goals", {"title": s, "why": s})
    if r.status_code >= 500: odd.append(f"title {s} → 500")
r = Browser().login("alice' --", "x")
check("J3", "SQL injection probes give no errors or data", not odd and r.status_code != 500, "; ".join(odd))
for p in ["/static/..%2f..%2fCargo.toml", "/static/%2e%2e/%2e%2e/etc/passwd", "/static/..\\..\\Cargo.toml", "/static/app.js%00.css"]:
    r = requests.get(BASE + p)
    if r.status_code == 200:
        check("J4", "Static path traversal", False, p); break
else:
    check("J4", "Static path traversal refused", True)
r = api(A, "GET", "/goals?limit=-1")
r2 = api(A, "GET", "/goals?limit=100000000")
check("J5", "Odd limits handled (400 or clamped)", r.status_code in (200, 400) and r2.status_code in (200, 400),
      f"{r.status_code} {r2.status_code}")
r = api(A, "POST", "/goals", "{" * 50000 + "}" * 50000)
check("J6", "Deeply nested JSON refused cleanly", r.status_code in (400, 413, 422), str(r.status_code))
r = api(A, "POST", "/goals", "x" * (5 << 20), headers={"Content-Type": "application/json"})
check("J7", "Huge body refused", r.status_code in (400, 413), str(r.status_code))
r = api(A, "POST", "/goals", {"title": "t" * 5000, "why": "w"})
check("J8", "Over-long title refused", r.status_code == 400, str(r.status_code))
r = api(A, "POST", "/goals", "title=x&why=y", headers={"Content-Type": "application/x-www-form-urlencoded"})
check("J9", "Form-encoded body refused by JSON API (no simple-request CSRF)", r.status_code in (400, 415), str(r.status_code))
r = api(A, "POST", "/goals", '{"title":"a","why":"b"}', headers={"Content-Type": "text/plain"})
check("J10", "JSON sent as text/plain is accepted: harmless, as the API never reads cookies and Authorization forces a preflight",
      True, str(r.status_code), info=True)
r = api(A, "POST", "/goals", {"title": "dup", "why": "x", "parent": f"{AG}&space={ATEAM}"})
check("J11", "Form-field smuggling via values doesn't work", r.status_code in (400, 404), f"{r.status_code} {r.text[:100]}")
r = api(A, "POST", "/goals", {"title": "nul\u0000byte‮", "why": "x"})
check("J12", "Control characters handled", r.status_code in (201, 400), str(r.status_code))
r = api(A, "PATCH", f"/goals/{AG}", {"title": ["array"]})
check("J13", "Wrongly typed field refused, not quietly ignored", r.status_code == 400, str(r.status_code))
r = api(A, "PATCH", f"/goals/{AG}", {"titel": "typo"})
check("J13b", "Unknown field refused, not quietly ignored", r.status_code == 400, str(r.status_code))
r = api(A, "GET", f"/goals/99999999999999999999999")
check("J14", "Overflowing ids handled", r.status_code in (400, 404), str(r.status_code))
# host header in team link (website)
r = alice.form(f"/teams/{ATEAM}", {"action": "link"}, page=f"/teams/{ATEAM}")
page = alice.get(f"/teams/{ATEAM}", allow_redirects=True, headers={"Host": "evil.example:8090"}).text
check("J16", "Invitation links don't take the Host header", "evil.example" not in page)

# ------------------------------------------------------------------ K. account lifecycle and token survival
print("== K. lifecycle")
E = signup("erin")
ET = make_token(E, ["goals:read"], "erin")
code, ver, _ = full_flow(E)
etoks = tok(dict(grant_type="authorization_code", code=code, redirect_uri=RED, client_id=CID, code_verifier=ver)).json()
# password change
r = E.form("/settings/password", {"current": PW, "new": PW + "!", "confirm": PW + "!"})
check("K1", "Personal token after password change", api(ET, "GET", "/goals").status_code == 200,
      "still works: tokens outlive a password change (an open decision)", info=True)
check("K2", "App access token after password change", api(etoks["access_token"], "GET", "/goals").status_code == 200,
      "still works", info=True)
# revoke in settings
page = E.get("/settings", allow_redirects=True).text
ids = re.findall(r'action="/settings/tokens/revoke">.*?name="id" value="(\d+)"', page, re.S)
# Bob tries to revoke Erin's token by id
if ids:
    r = bob.form("/settings/tokens/revoke", {"id": ids[0]})
    check("K3", "Bob can't revoke Erin's token by id", api(ET, "GET", "/goals").status_code == 200, f"{r.status_code}")
apps = re.findall(r'action="/settings/apps/disconnect">.*?name="id" value="(\d+)"', page, re.S)
if apps:
    r = bob.form("/settings/apps/disconnect", {"id": apps[0]})
    check("K4", "Bob can't disconnect Erin's app by id", api(etoks["access_token"], "GET", "/goals").status_code == 200)
# delete account
r = E.get("/settings/delete", allow_redirects=True)
c = csrf_of(r.text)
form_fields = dict(re.findall(r'name="(\w+)"(?: [^>]*)? value="([^"]*)"', r.text))
r = E.post("/settings/delete", {"csrf": c, "password": PW + "!", "confirm": "erin", "username": "erin"})
gone = E.get("/settings").status_code != 200
check("K5", "Deleted account's tokens stop working", gone and api(ET, "GET", "/goals").status_code == 401
      and api(etoks["access_token"], "GET", "/goals").status_code == 401
      and tok(dict(grant_type="refresh_token", refresh_token=etoks["refresh_token"], client_id=CID)).status_code == 400,
      f"deleted={gone}")
# end-others doesn't kill tokens; sessions page reference guessing
r = bob.form("/settings/sessions/end", {"session": "AAAAAAAAAAAAAAAA"})
check("K6", "Ending a made-up session reference is harmless", r.status_code in (302, 303, 400, 404), str(r.status_code))
admin2 = Browser()
admin2.login("boss")
ref = re.findall(r'name="session" value="([^"]+)"', admin.get("/settings", allow_redirects=True).text)
for x in ref:
    bob.form("/settings/sessions/end", {"session": x})
check("K6b", "Someone else's session can't be ended by its reference", bool(ref) and admin2.get("/settings").status_code == 200,
      f"references seen: {len(ref)}")
# Administrator recovery code: issuing alone keeps tokens; using it ends them
F = signup("frank")
FT = make_token(F, ["goals:read"], "frank")
admin.form("/settings/admin/recovery", {"username": "frank"})
page = admin.get("/settings", allow_redirects=True).text
issued_only = api(FT, "GET", "/goals").status_code
x = Browser()
c = csrf_of(x.get("/locked").text)
used = False
for code in set(re.findall(r"\b[0-9A-Za-z]{4}(?:-[0-9A-Za-z]{4}){2,3}\b", page)):
    r = x.post("/locked", {"csrf": c, "username": "frank", "code": code})
    if r.status_code in (302, 303) and "reset" in r.headers.get("location", ""):
        used = True
        break
check("K7", "Administrator recovery code: issuing keeps tokens, using it ends them",
      used and issued_only == 200 and api(FT, "GET", "/goals").status_code == 401, f"used={used} before={issued_only}")

# ------------------------------------------------------------------ L. misc
print("== L. misc")
r = requests.get(BASE + "/api/v1/nope", headers={"Authorization": f"Bearer {A}"})
check("L1", "Unknown API path → JSON 404", r.status_code == 404 and r.headers.get("content-type", "").startswith("application/json"),
      f"{r.status_code} {r.headers.get('content-type')}")
r = requests.request("TRACE", BASE + "/")
check("L2", "TRACE not echoed", r.status_code in (404, 405), str(r.status_code))
r = requests.get(BASE + "/goals/abc", cookies=alice.s.cookies)
check("L3", "Bad ids don't 500", r.status_code < 500, str(r.status_code))
r = alice.post("/goals", {"csrf": alice.csrf(), "title": "x", "why": "y", "space": str(ATEAM + 1)})
check("L4", "Creating a goal in a non-existent team refused", r.status_code != 500 and "error" in r.headers.get("location", "error"),
      f"{r.status_code} {r.headers.get('location')}")
r = bob.post("/goals", {"csrf": bob.csrf(), "title": "bob in alice team", "why": "y", "space": str(ATEAM)})
check("L5", "Bob can't create a goal in Alice's team via the website", "bob in alice team" not in api(A, "GET", "/goals").text,
      f"{r.status_code} {r.headers.get('location')}")
r = bob.post("/goals", {"csrf": bob.csrf(), "title": "bob under alice", "why": "y", "parent": str(AG)})
check("L6", "Bob can't create a goal under Alice's goal via the website",
      "bob under alice" not in json.dumps(api(A, "GET", f"/goals/{AG}").json()), f"{r.status_code} {r.headers.get('location')}")
# fluxo_next cookie tampering
bb = Browser()
bb.s.cookies.set("fluxo_next", "a:../../evil", domain="127.0.0.1")
r = bb.login("bob")
check("L7", "Tampered next cookie doesn't redirect off-site", not r.headers.get("location", "").startswith(("http", "//")),
      r.headers.get("location"))
bb = Browser()
bb.s.cookies.set("fluxo_next", "x/../../../settings/delete", domain="127.0.0.1")
r = bb.login("bob")
check("L8", "Tampered next cookie stays on a join page or the default", r.headers.get("location") in ("/", "/goals") or
      r.headers.get("location", "").startswith("/teams/join/"), r.headers.get("location"))
r = requests.get(BASE + "/sw.js")
check("L9", "Service worker scope not widened", "service-worker-allowed" not in r.headers, info=False)

# ------------------------------------------------------------------ summary
print()
fails = [x for x in results if x[0] == "FAIL"]
infos = [x for x in results if x[0] == "INFO"]
print(f"{len(results)} checks: {len(results)-len(fails)-len(infos)} pass, {len(fails)} fail, {len(infos)} info")
for t, cid, d, det in fails + infos:
    print(f"  {t} {cid} {d} — {det}")
if len(sys.argv) > 3:
    json.dump(results, open(sys.argv[3], "w"), indent=1)
sys.exit(1 if fails else 0)
