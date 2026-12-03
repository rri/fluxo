//! `/admin/stats` (ST4–ST8): usage metrics for Administrators only (anyone else gets the 404 page).
//! By day (30 days), week (26 weeks) or month (24 months), through yesterday, in UTC or the
//! viewer's own time zone (Settings › Working calendar); the latest week or month may be partial.
//!
//! Users and teams are counted the same way (growth accounting), from the hours they were active
//! (`stats.rs`): a user is active when they view fluxo, a team when its space is modified.

use std::collections::{BTreeMap, HashMap, HashSet};

use askama::Template;
use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum_extra::extract::cookie::CookieJar;
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::charts::{Chart, Fmt, Form, Series, format};
use crate::stats::CHURN_DAYS;
use crate::util::civil;
use crate::{Result, Shared, now, page, require_user};

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTHS_LONG: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
/// "Active" looks back this many days, ending on the day counted.
pub const ACTIVE_DAYS: i64 = 28;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum By {
    Day,
    Week,
    Month,
}

impl By {
    fn key(self) -> &'static str {
        match self {
            By::Day => "day",
            By::Week => "week",
            By::Month => "month",
        }
    }
    /// How many periods the page shows.
    fn count(self) -> usize {
        match self {
            By::Day => 30,
            By::Week => 26,
            By::Month => 24,
        }
    }
    /// "this week", for the legends.
    fn this(self) -> &'static str {
        match self {
            By::Day => "today",
            By::Week => "this week",
            By::Month => "this month",
        }
    }
}

/// The days are counted in UTC, or in a time zone.
pub struct Zone {
    tz: TimeZone,
    pub local: bool,
}

impl Zone {
    /// The day (from 1970-01-01) the moment `t` falls on in this zone.
    pub fn day(&self, t: i64) -> i64 {
        let off = Timestamp::from_second(t).map_or(0, |ts| self.tz.to_offset(ts).seconds() as i64);
        (t + off).div_euclid(86_400)
    }
}

/// A span of days, with its labels.
#[derive(Clone, Debug)]
pub struct Period {
    pub first: i64,
    pub last: i64,
    /// Still running: it ends after yesterday.
    pub partial: bool,
    pub short: String,
    pub long: String,
}

fn ymd(day: i64) -> (i64, u32, u32) {
    civil(day * 86_400)
}

/// The last `count` periods, oldest first, ending with the one holding `yesterday`.
pub fn periods(by: By, yesterday: i64, count: usize) -> Vec<Period> {
    let mut out = Vec::new();
    match by {
        By::Day => {
            for d in yesterday + 1 - count as i64..=yesterday {
                let (y, m, dd) = ymd(d);
                out.push(Period {
                    first: d,
                    last: d,
                    partial: false,
                    short: format!("{} {dd}", MONTHS[m as usize - 1]),
                    long: format!("{} {dd}, {y}", MONTHS[m as usize - 1]),
                });
            }
        }
        By::Week => {
            let monday = yesterday - (yesterday + 3).rem_euclid(7);
            for k in (0..count as i64).rev() {
                let first = monday - 7 * k;
                let last = (first + 6).min(yesterday);
                let (y, m, dd) = ymd(first);
                let partial = last < first + 6;
                out.push(Period {
                    first,
                    last,
                    partial,
                    short: format!("{} {dd}", MONTHS[m as usize - 1]),
                    long: format!(
                        "Week of {} {dd}, {y}{}",
                        MONTHS[m as usize - 1],
                        if partial { " (so far)" } else { "" }
                    ),
                });
            }
        }
        By::Month => {
            let (mut y, mut m, _) = ymd(yesterday);
            let mut months = Vec::new();
            for _ in 0..count {
                months.push((y, m));
                if m == 1 {
                    y -= 1;
                    m = 12;
                } else {
                    m -= 1;
                }
            }
            for (y, m) in months.into_iter().rev() {
                let first = crate::util::day_number(&format!("{y:04}-{m:02}-01")).expect("a real date");
                let next = if m == 12 { format!("{:04}-01-01", y + 1) } else { format!("{y:04}-{:02}-01", m + 1) };
                let end = crate::util::day_number(&next).expect("a real date") - 1;
                let last = end.min(yesterday);
                let partial = last < end;
                out.push(Period {
                    first,
                    last,
                    partial,
                    short: if m == 1 { format!("{} {y}", MONTHS[0]) } else { MONTHS[m as usize - 1].to_string() },
                    long: format!("{} {y}{}", MONTHS_LONG[m as usize - 1], if partial { " (so far)" } else { "" }),
                });
            }
        }
    }
    out
}

/// Users or teams: the days each was active, and the day each began.
#[derive(Default, Debug)]
pub struct Activity {
    pub days: HashMap<i64, Vec<i64>>,
    pub began: HashMap<i64, i64>,
}

/// Growth accounting for one period against the one before: new, retained, resurrected, lapsed and
/// churned.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Growth {
    pub new: f64,
    pub retained: f64,
    pub resurrected: f64,
    pub lapsed: f64,
    pub churned: f64,
}

impl Activity {
    fn active(&self, id: i64, a: i64, b: i64) -> bool {
        self.days.get(&id).is_some_and(|ds| {
            let i = ds.partition_point(|d| *d < a);
            ds.get(i).is_some_and(|d| *d <= b)
        })
    }

    /// Active at some point in the `ACTIVE_DAYS` days to `day`.
    pub fn active_on(&self, day: i64) -> usize {
        self.days.keys().filter(|id| self.active(**id, day - ACTIVE_DAYS + 1, day)).count()
    }

    /// Period `p` (first and last day) against `q`, the one before.
    pub fn growth(&self, p: (i64, i64), q: (i64, i64)) -> Growth {
        let (a, b) = p;
        let mut g = Growth::default();
        let ids: HashSet<i64> = self
            .days
            .keys()
            .copied()
            .chain(self.began.iter().filter(|(_, d)| (a..=b).contains(*d)).map(|(id, _)| *id))
            .collect();
        for id in ids {
            let new = self.began.get(&id).is_some_and(|d| (a..=b).contains(d));
            let (now, before) = (self.active(id, a, b), self.active(id, q.0, q.1));
            if new {
                g.new += 1.0;
            } else if now && before {
                g.retained += 1.0;
            } else if now {
                g.resurrected += 1.0;
            } else if before {
                g.lapsed += 1.0;
            }
            // Churned: the `CHURN_DAYS`th day without activity falls in the period.
            if let Some(ds) = self.days.get(&id) {
                for (k, last) in ds.iter().enumerate() {
                    let c = last + CHURN_DAYS;
                    if (a..=b).contains(&c) && ds.get(k + 1).is_none_or(|n| *n > c) {
                        g.churned += 1.0;
                    }
                }
            }
        }
        g
    }
}

/// Teams' members by day (UTC), from the nightly snapshot.
struct Members(BTreeMap<i64, Vec<(i64, i64)>>);

impl Members {
    /// The snapshot for `day`, or the latest before it.
    fn on(&self, day: i64) -> Option<&Vec<(i64, i64)>> {
        self.0.range(..=day).next_back().map(|(_, v)| v)
    }

    fn median(&self, day: i64) -> Option<f64> {
        let mut sizes: Vec<i64> = self.on(day)?.iter().map(|(_, m)| *m).filter(|m| *m > 0).collect();
        if sizes.is_empty() {
            return None;
        }
        sizes.sort_unstable();
        let n = sizes.len();
        Some(if n % 2 == 1 { sizes[n / 2] as f64 } else { (sizes[n / 2 - 1] + sizes[n / 2]) as f64 / 2.0 })
    }

    /// Teams with more members at the end of `day` than at the end of `before`, and with fewer.
    /// Only teams there at both ends count: a team made or ended in between is neither.
    fn grew_shrank(&self, before: i64, day: i64) -> (f64, f64) {
        let (Some(b), Some(e)) = (self.on(before), self.on(day)) else { return (0.0, 0.0) };
        let end: HashMap<i64, i64> = e.iter().copied().collect();
        let (mut grew, mut shrank) = (0.0, 0.0);
        for (team, m0) in b {
            match end.get(team) {
                Some(m1) if m1 > m0 => grew += 1.0,
                Some(m1) if m1 < m0 => shrank += 1.0,
                _ => {}
            }
        }
        (grew, shrank)
    }
}

/// Everything shown for one period.
#[derive(Clone, Debug, Default)]
pub struct Figures {
    pub active_users: f64,
    pub active_teams: f64,
    pub median_team: Option<f64>,
    pub grew: f64,
    pub shrank: f64,
    pub users: Growth,
    pub teams: Growth,
}

struct Data {
    users: Activity,
    teams: Activity,
    members: Members,
}

impl Data {
    fn figures(&self, p: (i64, i64), q: (i64, i64)) -> Figures {
        let (grew, shrank) = self.members.grew_shrank(p.0 - 1, p.1);
        Figures {
            active_users: self.users.active_on(p.1) as f64,
            active_teams: self.teams.active_on(p.1) as f64,
            median_team: self.members.median(p.1),
            grew,
            shrank,
            users: self.users.growth(p, q),
            teams: self.teams.growth(p, q),
        }
    }
}

/// Loads what the periods from `from` (a day) need, counted in `zone`.
async fn load(app: &Shared, zone: &Zone, from: i64) -> Result<Data> {
    let from_hour = (from - 1) * 24;
    let activity = |rows: Vec<(i64, i64)>, began: Vec<(i64, i64)>| {
        let mut days: HashMap<i64, Vec<i64>> = HashMap::new();
        for (id, hour) in rows {
            days.entry(id).or_default().push(zone.day(hour * 3_600));
        }
        for ds in days.values_mut() {
            ds.sort_unstable();
            ds.dedup();
        }
        Activity { days, began: began.into_iter().map(|(id, t)| (id, zone.day(t))).collect() }
    };
    let rows = |sql: &'static str| sqlx::query_as::<_, (i64, i64)>(sql).bind(from_hour).fetch_all(&app.db);
    let users = activity(
        rows("SELECT user_id, hour FROM activity_hours WHERE hour >= ?").await?,
        sqlx::query_as("SELECT id, created_at FROM users").fetch_all(&app.db).await?,
    );
    let teams = activity(
        rows("SELECT team_id, hour FROM team_activity_hours WHERE hour >= ?").await?,
        sqlx::query_as(
            "SELECT id, created_at FROM teams UNION SELECT team_id, MIN(created_at) FROM team_days GROUP BY team_id",
        )
        .fetch_all(&app.db)
        .await?,
    );
    let mut members: BTreeMap<i64, Vec<(i64, i64)>> = BTreeMap::new();
    for (day, team, m) in
        sqlx::query_as::<_, (i64, i64, i64)>("SELECT day, team_id, members FROM team_days WHERE day >= ?")
            .bind(from - 1)
            .fetch_all(&app.db)
            .await?
    {
        members.entry(day).or_default().push((team, m));
    }
    Ok(Data { users, teams, members: Members(members) })
}

/// A figure at the top of the page.
pub struct Tile {
    pub label: &'static str,
    pub value: String,
    pub change: Option<Change>,
    pub note: String,
}

pub struct TileGroup {
    pub heading: String,
    pub tiles: Vec<Tile>,
}

/// How a figure moved: "+12% on the week before", which way (the arrow), and whether that's good
/// news (the colour; lapsed and churned going up isn't).
#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    pub text: String,
    pub up: Option<bool>,
    pub good: Option<bool>,
}

fn change(now: Option<f64>, before: Option<f64>, than: &str, up_is_good: bool) -> Option<Change> {
    let (n, b) = (now?, before?);
    let moved = |text: String, up: bool| Change { text, up: Some(up), good: Some(up == up_is_good) };
    if b == 0.0 {
        return (n > 0.0).then(|| moved("Up from none".into(), true));
    }
    let pct = (n - b) / b * 100.0;
    if pct.abs() < 0.5 {
        return Some(Change { text: "Holding steady".into(), up: None, good: None });
    }
    let sign = if pct > 0.0 { "+" } else { "−" };
    Some(moved(format!("{sign}{:.0}% on {than}", pct.abs()), pct > 0.0))
}

#[derive(Template)]
#[template(path = "stats.html")]
struct StatsPage<'a> {
    theme: &'a str,
    nav: &'a str,
    csrf: &'a str,
    username: &'a str,
    me: crate::Me,
    focus_count: usize,
    by: &'static str,
    tz: &'static str,
    zone_name: String,
    links: Links,
    user_toggles: Vec<Toggle>,
    team_toggles: Vec<Toggle>,
    /// The growth series picked (`new,churned`), or empty for all.
    users_picked: String,
    teams_picked: String,
    through: String,
    groups: Vec<TileGroup>,
    charts: Vec<Chart>,
}

#[derive(Default)]
pub struct StatsQuery {
    by: Option<String>,
    tz: Option<String>,
    /// The growth series shown, by key: from the legend's checkboxes (`users=new&users=churned`)
    /// or a link (`users=new,churned`); all when absent.
    users: Option<String>,
    teams: Option<String>,
}

impl StatsQuery {
    fn parse(raw: Option<&str>) -> StatsQuery {
        let mut q = StatsQuery::default();
        for (k, v) in url::form_urlencoded::parse(raw.unwrap_or_default().as_bytes()) {
            let add = |to: &mut Option<String>| match to {
                Some(s) => *s = format!("{s},{v}"),
                None => *to = Some(v.to_string()),
            };
            match k.as_ref() {
                "by" => q.by = Some(v.to_string()),
                "tz" => q.tz = Some(v.to_string()),
                "users" => add(&mut q.users),
                "teams" => add(&mut q.teams),
                _ => {}
            }
        }
        q
    }
}

/// The growth series, by key, in the legend's order.
pub const GROWTH: [&str; 5] = ["new", "retained", "resurrected", "lapsed", "churned"];

/// The series asked for (known keys, in the legend's order), or all of them.
fn shown(asked: Option<&str>) -> Vec<&'static str> {
    let asked: HashSet<&str> = asked.unwrap_or_default().split(',').map(str::trim).collect();
    let picked: Vec<&'static str> = GROWTH.into_iter().filter(|k| asked.contains(k)).collect();
    if picked.is_empty() { GROWTH.to_vec() } else { picked }
}

/// The page's address with these choices; growth selections only when they aren't everything.
fn href(by: By, local: bool, users: &[&str], teams: &[&str], anchor: &str) -> String {
    let mut q = format!("/admin/stats?by={}&tz={}", by.key(), if local { "local" } else { "utc" });
    for (name, keys) in [("users", users), ("teams", teams)] {
        if keys.len() < GROWTH.len() {
            q += &format!("&{name}={}", keys.join(","));
        }
    }
    if !anchor.is_empty() {
        q += &format!("#{anchor}");
    }
    q
}

/// A legend item, with the checkbox that shows its series.
pub struct Toggle {
    pub name: String,
    pub detail: String,
    /// The series' key, and its colour role.
    pub color: &'static str,
    pub shown: bool,
}

/// The tabs' and the time zone toggle's addresses, keeping every other choice.
pub struct Links {
    pub day: String,
    pub week: String,
    pub month: String,
    pub utc: String,
    pub local: String,
}

pub async fn show(State(app): State<Shared>, jar: CookieJar, RawQuery(raw): RawQuery) -> Result<Response> {
    let q = StatsQuery::parse(raw.as_deref());
    let ctx = match require_user(&app, &jar).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    if !ctx.is_admin {
        return Ok(crate::not_found_page().await);
    }
    crate::stats::catch_up(&app).await?;
    let by = match q.by.as_deref() {
        Some("week") => By::Week,
        Some("month") => By::Month,
        _ => By::Day,
    };
    let own: String = sqlx::query_scalar("SELECT time_zone FROM user_calendar WHERE user_id = ?")
        .bind(ctx.user_id)
        .fetch_optional(&app.db)
        .await?
        .unwrap_or_else(|| "UTC".into());
    let zone = if q.tz.as_deref() == Some("local") {
        Zone { tz: TimeZone::get(&own).unwrap_or(TimeZone::UTC), local: true }
    } else {
        Zone { tz: TimeZone::UTC, local: false }
    };
    let yesterday = zone.day(now()) - 1;
    // One period more than shown: the first one shown is compared with it.
    let all = periods(by, yesterday, by.count() + 1);
    let data = load(&app, &zone, all[0].first - CHURN_DAYS - ACTIVE_DAYS).await?;
    let ps = &all[1..];
    let fs: Vec<Figures> =
        ps.iter().zip(&all).map(|(p, before)| data.figures((p.first, p.last), (before.first, before.last))).collect();

    // Chart series.
    let labels: Vec<String> = ps.iter().map(|p| p.short.clone()).collect();
    let long_labels: Vec<String> = ps.iter().map(|p| p.long.clone()).collect();
    let partial = ps.last().is_some_and(|p| p.partial);
    let chart = |id: &str, title: &str, note: &str, form: Form, fmt: Fmt, wide: bool, series: Vec<Series>| Chart {
        id: id.into(),
        title: title.into(),
        note: note.into(),
        form,
        fmt,
        wide,
        labels: labels.clone(),
        long_labels: long_labels.clone(),
        partial_last: partial,
        series,
    };
    let s = |name: &str, detail: String, color: &'static str, below: bool, values: Vec<Option<f64>>| Series {
        name: name.into(),
        detail,
        color,
        below,
        values,
    };
    let col = |f: &dyn Fn(&Figures) -> Option<f64>| fs.iter().map(f).collect::<Vec<_>>();
    let this = by.this();
    let growth = |what: &str, g: fn(&Figures) -> Growth| {
        vec![
            s("Sign-ups", format!("new {what} {this}"), "new", false, col(&|f| Some(g(f).new))),
            s(
                &format!("Retained {what}"),
                format!("active {this}, active previously"),
                "retained",
                false,
                col(&|f| Some(g(f).retained)),
            ),
            s(
                &format!("Resurrected {what}"),
                format!("active {this}, inactive previously"),
                "resurrected",
                false,
                col(&|f| Some(g(f).resurrected)),
            ),
            s(
                &format!("Lapsed {what}"),
                format!("inactive {this}, active previously"),
                "lapsed",
                true,
                col(&|f| Some(g(f).lapsed)),
            ),
            s(
                &format!("Churned {what}"),
                "crossing 4 weeks of inactivity".into(),
                "churned",
                true,
                col(&|f| Some(g(f).churned)),
            ),
        ]
    };
    let (users, teams) = (shown(q.users.as_deref()), shown(q.teams.as_deref()));
    let pick =
        |all: Vec<Series>, keep: &[&str]| all.into_iter().filter(|s| keep.contains(&s.color)).collect::<Vec<_>>();
    // The legends that choose what each growth chart shows.
    let toggles = |all: Vec<Series>, keep: &[&'static str]| {
        all.into_iter()
            .map(|s| Toggle { shown: keep.contains(&s.color), name: s.name, detail: s.detail, color: s.color })
            .collect::<Vec<_>>()
    };
    let user_toggles = toggles(growth("users", |f| f.users), &users);
    let team_toggles = toggles(growth("teams", |f| f.teams), &teams);
    // Each chart's form carries the other's choice, unless it's everything.
    let picked = |keys: &[&str]| if keys.len() < GROWTH.len() { keys.join(",") } else { String::new() };
    let links = Links {
        day: href(By::Day, zone.local, &users, &teams, ""),
        week: href(By::Week, zone.local, &users, &teams, ""),
        month: href(By::Month, zone.local, &users, &teams, ""),
        utc: href(by, false, &users, &teams, ""),
        local: href(by, true, &users, &teams, ""),
    };
    let charts = vec![
        chart(
            "users",
            "Active users",
            "Viewed in the last 28 days",
            Form::Line,
            Fmt::Count,
            false,
            vec![s("Active users", String::new(), "accent", false, col(&|f| Some(f.active_users)))],
        ),
        chart(
            "teams",
            "Active teams",
            "Modified in the last 28 days",
            Form::Line,
            Fmt::Count,
            false,
            vec![s("Active teams", String::new(), "accent", false, col(&|f| Some(f.active_teams)))],
        ),
        chart(
            "median",
            "Median team size",
            "",
            Form::Line,
            Fmt::Decimal,
            false,
            vec![s("Median team size", String::new(), "accent", false, col(&|f| f.median_team))],
        ),
        chart(
            "size",
            "Changes to team size",
            "",
            Form::Stack,
            Fmt::Count,
            false,
            vec![
                s("Grew", String::new(), "accent", false, col(&|f| Some(f.grew))),
                s("Shrank", String::new(), "orange", true, col(&|f| Some(f.shrank))),
            ],
        ),
        chart(
            "user-growth",
            "User growth",
            "",
            Form::Stack,
            Fmt::Count,
            true,
            pick(growth("users", |f| f.users), &users),
        ),
        chart(
            "team-growth",
            "Team growth",
            "",
            Form::Stack,
            Fmt::Count,
            true,
            pick(growth("teams", |f| f.teams), &teams),
        ),
    ];

    // The figures at the top: the latest period, against the one before (a period still running,
    // against the same days of the one before).
    let n = ps.len();
    let now_f = fs[n - 1].clone();
    let (prev, than) = match ps.last() {
        Some(cur) if cur.partial => {
            let p = &ps[n - 2];
            let same = (p.first, p.first + (cur.last - cur.first));
            let before = &all[n - 1];
            (data.figures(same, (before.first, before.last)), format!("the same days last {}", by.key()))
        }
        _ => (fs[n - 2].clone(), format!("the {} before", by.key())),
    };
    let count = |v: f64| format(Fmt::Count, v);
    let current = match by {
        By::Day => "Yesterday",
        By::Week => "This week",
        By::Month => "This month",
    };
    let tile = |label, value: String, now: Option<f64>, before: Option<f64>, good: bool, note: String| Tile {
        label,
        value,
        change: change(now, before, &than, good),
        note,
    };
    let growth_tiles = |what: &'static str, g: fn(&Figures) -> Growth| {
        let (a, b) = (g(&now_f), g(&prev));
        let tiles: [(&'static str, f64, f64, bool); 5] = [
            ("Sign-ups", a.new, b.new, true),
            ("Retained", a.retained, b.retained, true),
            ("Resurrected", a.resurrected, b.resurrected, true),
            ("Lapsed", a.lapsed, b.lapsed, false),
            ("Churned", a.churned, b.churned, false),
        ];
        TileGroup {
            heading: format!("{what} · {current}"),
            tiles: tiles
                .into_iter()
                .map(|(l, x, y, good)| tile(l, count(x), Some(x), Some(y), good, String::new()))
                .collect(),
        }
    };
    let groups = vec![
        TileGroup {
            heading: String::new(),
            tiles: vec![
                tile(
                    "Active users",
                    count(now_f.active_users),
                    Some(now_f.active_users),
                    Some(prev.active_users),
                    true,
                    "Viewed in the last 28 days".into(),
                ),
                tile(
                    "Active teams",
                    count(now_f.active_teams),
                    Some(now_f.active_teams),
                    Some(prev.active_teams),
                    true,
                    "Modified in the last 28 days".into(),
                ),
                tile(
                    "Median team size",
                    now_f.median_team.map_or("–".into(), |m| format(Fmt::Decimal, m)),
                    now_f.median_team,
                    prev.median_team,
                    true,
                    "Members".into(),
                ),
            ],
        },
        growth_tiles("User growth", |f| f.users),
        growth_tiles("Team growth", |f| f.teams),
    ];

    Ok(page(StatsPage {
        theme: &ctx.theme,
        nav: "stats",
        csrf: &ctx.session.csrf_token,
        username: &ctx.username,
        me: ctx.me(),
        focus_count: crate::updates::badge(&app.db, ctx.user_id).await?,
        by: by.key(),
        tz: if zone.local { "local" } else { "utc" },
        zone_name: own,
        links,
        users_picked: picked(&users),
        teams_picked: picked(&teams),
        user_toggles,
        team_toggles,
        through: crate::util::date(yesterday * 86_400),
        groups,
        charts,
    })?
    .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn periods_cover_whole_weeks_and_months_and_end_yesterday() {
        let y = crate::util::day_number("2026-12-02").unwrap(); // a Wednesday
        let d = periods(By::Day, y, 30);
        assert_eq!((d.len(), d[29].last, d[29].short.as_str(), d[29].partial), (30, y, "Dec 2", false));
        let w = periods(By::Week, y, 26);
        assert_eq!(crate::util::iso(w[25].first), "2026-11-30", "a Monday");
        assert!(w[25].partial && w[25].long.ends_with("(so far)") && !w[24].partial);
        assert_eq!(w[24].last - w[24].first, 6);
        let m = periods(By::Month, y, 24);
        assert_eq!(crate::util::iso(m[23].first), "2026-12-01");
        assert_eq!(m[23].long, "December 2026 (so far)");
        assert_eq!(crate::util::iso(m[22].last), "2026-11-30");
        assert_eq!(m[12].short, "Jan 2026");
    }

    #[test]
    fn days_are_counted_in_the_chosen_zone() {
        let t = crate::util::day_number("2026-12-02").unwrap() * 86_400 + 2 * 3_600; // 02:00 UTC
        let utc = Zone { tz: TimeZone::UTC, local: false };
        let chicago = Zone { tz: TimeZone::get("America/Chicago").unwrap(), local: true };
        let tokyo = Zone { tz: TimeZone::get("Asia/Tokyo").unwrap(), local: true };
        assert_eq!(crate::util::iso(utc.day(t)), "2026-12-02");
        assert_eq!(crate::util::iso(chicago.day(t)), "2026-12-01", "20:00 the evening before");
        assert_eq!(crate::util::iso(tokyo.day(t)), "2026-12-02");
    }

    fn activity(days: &[(i64, &[i64])], began: &[(i64, i64)]) -> Activity {
        Activity {
            days: days.iter().map(|(id, ds)| (*id, ds.to_vec())).collect(),
            began: began.iter().copied().collect(),
        }
    }

    #[test]
    fn growth_accounting_splits_new_retained_resurrected_lapsed_and_churned() {
        // Period 10–16 against 3–9.
        let a = activity(
            &[
                (1, &[0, 5, 12]), // retained
                (2, &[0, 12]),    // resurrected: nothing in 3–9
                (3, &[4]),        // lapsed
                (4, &[11, 12]),   // new
                (5, &[-15]),      // churned: day 28 without is day 13
                (6, &[-20, -10]), // its 28th quiet day is 18: not yet
            ],
            &[(1, -50), (2, -50), (3, -50), (4, 11), (5, -50), (6, -50)],
        );
        let g = a.growth((10, 16), (3, 9));
        assert_eq!(g, Growth { new: 1.0, retained: 1.0, resurrected: 1.0, lapsed: 1.0, churned: 1.0 });
        assert_eq!(g.new + g.retained + g.resurrected, 3.0, "together, everyone active in the period");
        assert_eq!(a.active_on(12), 6, "active in the 28 days to day 12 (back to day -15)");
        assert_eq!(a.active_on(13), 5, "day -15 has left the window");
        assert_eq!(a.active_on(40), 0, "four weeks after the last activity");
    }

    #[test]
    fn teams_size_by_median_and_by_who_grew() {
        let m = Members(BTreeMap::from([(1, vec![(10, 2), (11, 5), (12, 3)]), (5, vec![(10, 4), (11, 5), (13, 0)])]));
        assert_eq!(m.median(1), Some(3.0));
        assert_eq!(m.median(5), Some(4.5), "even count: the middle two; empty teams don't count");
        assert_eq!(m.median(3), Some(3.0), "the latest snapshot before");
        assert_eq!(m.grew_shrank(1, 5), (1.0, 0.0), "10 grew; 12 ended and 13 is new: neither counts");
        assert_eq!(m.median(0), None);
    }

    #[test]
    fn changes_say_which_way_and_whether_it_is_good() {
        let c = |text: &str, up, good| Some(Change { text: text.into(), up, good });
        assert_eq!(
            change(Some(12.0), Some(10.0), "the week before", true),
            c("+20% on the week before", Some(true), Some(true))
        );
        assert_eq!(
            change(Some(12.0), Some(10.0), "the week before", false),
            c("+20% on the week before", Some(true), Some(false)),
            "more churn: up, and bad"
        );
        assert_eq!(
            change(Some(8.0), Some(10.0), "the week before", false),
            c("−20% on the week before", Some(false), Some(true)),
            "less churn: down, and good"
        );
        assert_eq!(change(Some(10.0), Some(10.0), "the day before", true), c("Holding steady", None, None));
        assert_eq!(change(Some(3.0), Some(0.0), "the month before", false), c("Up from none", Some(true), Some(false)));
        assert_eq!(change(Some(0.0), Some(0.0), "the day before", true), None);
    }
}

#[cfg(test)]
mod selection_tests {
    use super::*;

    #[test]
    fn growth_series_are_picked_by_key_and_never_none() {
        assert_eq!(shown(None), GROWTH.to_vec());
        assert_eq!(shown(Some("churned,new,bogus")), vec!["new", "churned"], "known keys, in the legend's order");
        assert_eq!(shown(Some("")), GROWTH.to_vec(), "nothing picked shows everything");
        assert_eq!(
            href(By::Week, true, &GROWTH, &["new"], "chart-team-growth"),
            "/admin/stats?by=week&tz=local&teams=new#chart-team-growth"
        );
    }
}
