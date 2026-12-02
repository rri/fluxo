//! Turning stored goals, tasks and risks into what pages show.

use std::collections::{HashMap, HashSet};

use sqlx::SqlitePool;

use crate::Result;
use crate::store::{Id, Node, RiskRow, World};
use fluxo_core::access::Space;

pub struct Crumb {
    pub title: String,
    pub href: String,
}

/// An `<option>` in a select.
pub struct Option_ {
    pub value: Id,
    pub label: String,
    pub selected: bool,
}

/// One step in a goal's path, for the graph (and its no-JavaScript list).
pub struct StepView {
    pub id: Id,
    pub is_goal: bool,
    pub title: String,
    pub href: String,
    pub kind_label: String,
    pub meta_l: String,
    pub meta_r: String,
    /// Ids of sibling steps this one needs, space-separated, for `data-deps`.
    pub deps: String,
    /// The same, as words, for the list shown without JavaScript.
    pub needs_text: String,
    /// Steps under other goals this one waits on (D16).
    pub waiting_on: String,
    pub done: bool,
    pub hidden: bool,
    /// Criticality bucket class `c0`…`c10` for the left bar (no inline styles under the CSP).
    pub crit: String,
    pub on_path: bool,
}

pub struct Feed {
    pub id: Id,
    pub title: String,
    pub href: String,
    pub home: bool,
}

pub struct RiskView {
    pub id: Id,
    pub title: String,
    pub likelihood: i64,
    pub retired: bool,
    pub impact: String,
    pub spark: String,
    pub history: String,
}

pub struct PathRisk {
    pub title: String,
    pub node_title: String,
    pub node_href: String,
    pub likelihood: i64,
    pub impact: String,
}

pub fn days(d: f64) -> String {
    // An empty sum of floats is -0.0, which would print as "-0d".
    let d = if d == 0.0 { 0.0 } else { d };
    let s = format!("{d:.1}");
    format!("{}d", s.trim_end_matches(".0"))
}

/// Working days: a positive number in half-day steps, up to 1,000.
pub fn parse_days(s: &str) -> Option<f64> {
    let v: f64 = s.trim().trim_end_matches('d').trim().parse().ok()?;
    (v.is_finite() && v > 0.0 && v <= 1000.0).then(|| (v * 2.0).round() / 2.0).filter(|v| *v > 0.0)
}

/// Characters that never belong in text people type here: control characters (a single-line field
/// also loses line breaks) and the invisible bidirectional overrides that can make text display as
/// something other than what it is. Removed rather than refused, since they usually arrive by
/// pasting. The result is trimmed.
pub fn clean(s: &str, multiline: bool) -> String {
    let bidi = |c: char| matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    s.replace("\r\n", "\n")
        .chars()
        .filter(|&c| !bidi(c) && (!c.is_control() || (multiline && (c == '\n' || c == '\t'))))
        .collect::<String>()
        .trim()
        .to_string()
}

/// A goal's why: required, up to 2,000 characters.
pub fn check_why(w: &str) -> Option<&'static str> {
    let n = w.chars().count();
    (n == 0 || n > 2000).then_some("Say why it matters, in up to 2,000 characters.")
}

pub fn check_title(t: &str) -> Option<&'static str> {
    let n = t.chars().count();
    (n == 0 || n > 200).then_some("Give it a title of up to 200 characters.")
}

pub fn error_text(key: Option<&str>) -> Option<&'static str> {
    Some(match key? {
        "loop" => "That link would make a loop: something would end up waiting on itself.",
        "risk" => "Give the risk a title, a likelihood from 0 to 100%, and an impact range in days (smallest first).",
        "title" => "Give it a title of up to 200 characters.",
        "why" => "Say why it matters, in up to 2,000 characters.",
        "estimate" => "Give the task an estimate in working days, like 3 or 0.5.",
        "not-member" => "Only members of this goal’s team can be added.",
        "share" => "That goal can’t be shared with that team.",
        "crossing" => "Remove its links to your other Personal work first.",
        "already" => "They already have a role here.",
        "already-owner" => "They already own it.",
        "link-owner" => "Only an owner can make that change. Ask the owner.",
        "size" => {
            "Give a rough size as two numbers of working days, smallest first, like 5 and 15. Leave both blank for none."
        }
        _ => return None,
    })
}

pub fn done_text(key: Option<&str>) -> Option<&'static str> {
    Some(match key? {
        "invited" => "Invitation sent.",
        "transfer" => "Request sent. It’s yours until they accept.",
        "shared" => "Shared.",
        "claimed" => "It’s yours now.",
        _ => return None,
    })
}

/// The item's own history: every recorded event, newest first (kept indefinitely).
pub async fn history(db: &SqlitePool, world: &World, user: Id, id: Id) -> Result<Vec<crate::updates::Line>> {
    let names = crate::store::usernames(db).await?;
    Ok(crate::updates::of_node(db, id)
        .await?
        .into_iter()
        .take(30)
        .map(|e| crate::updates::describe(&e, world, &names, user, i64::MAX))
        .collect())
}

/// Who owns an item, as the viewer may see it: never a name from another team's space.
pub fn owner_label(world: &World, id: Id, me: Id, names: &HashMap<Id, String>) -> String {
    let Some(n) = world.nodes.get(&id) else { return "someone".into() };
    if !world.owns_space(n.space) {
        return "someone in the team that shared it".into();
    }
    match n.owner_id {
        Some(o) if o == me => "you".into(),
        Some(o) => names.get(&o).cloned().unwrap_or_else(|| "someone".into()),
        None => "no one yet".into(),
    }
}

/// The team a member can claim `id` from: an item of one of your teams that has no owner (T13).
/// Claiming is also offered on the team page.
pub fn claim_team(world: &World, id: Id) -> Option<Id> {
    let n = world.nodes.get(&id)?;
    match n.space {
        Space::Team(t) if n.owner_id.is_none() && n.archived_at.is_none() && world.owns_space(n.space) => Some(t),
        _ => None,
    }
}

/// "Launch beta › Accounts & auth": where a goal lives, for pickers.
/// "Parent › Goal" for pickers: at most the two nearest goals above, so labels stay short however
/// deep the tree is (a full path would grow with depth on every option).
pub fn path_label(world: &World, user: Id, n: &Node) -> String {
    // Walk up at most three goals: two to show, and one more to know whether to add "…".
    let mut above = Vec::new();
    let mut cur = n.home_parent_id;
    while let Some(p) = cur.filter(|_| above.len() < 3) {
        if p == n.id || above.contains(&p) {
            break;
        }
        above.push(p);
        cur = world.nodes.get(&p).and_then(|x| x.home_parent_id);
    }
    let mut parts: Vec<String> = Vec::new();
    if above.len() > 2 {
        parts.push("…".into());
    }
    parts.extend(above.iter().take(2).rev().map(|&p| world.title_for(user, p)));
    parts.push(n.title.clone());
    parts.join(" › ")
}

/// Breadcrumbs: Goals, then the home chain the person can see.
pub fn crumbs(world: &World, user: Id, id: Id) -> Vec<Crumb> {
    let mut v = vec![Crumb { title: "Goals".into(), href: "/goals".into() }];
    for n in world.home_chain(id) {
        if world.access(user, n.id).can_read() {
            v.push(Crumb { title: n.title.clone(), href: n.href() });
        } else {
            v.push(Crumb { title: "Private goal".into(), href: String::new() });
        }
    }
    v
}

pub fn steps(world: &World, user: Id, goal: Id, crit: Option<&HashMap<Id, f32>>) -> Vec<StepView> {
    let kids = world.children_of(goal);
    let ids: HashSet<Id> = kids.iter().map(|k| k.id).collect();
    kids.iter()
        .map(|k| {
            let hidden = !world.access(user, k.id).can_read();
            let inside: Vec<Id> = world.needs_of(k.id).iter().copied().filter(|d| ids.contains(d)).collect();
            let outside: Vec<String> = world
                .needs_of(k.id)
                .iter()
                .filter(|d| !ids.contains(d))
                .filter_map(|d| world.nodes.get(d))
                .filter(|d| d.archived_at.is_none())
                .map(|d| if world.access(user, d.id).can_read() { d.title.clone() } else { "a private step".into() })
                .collect();
            let title_of = |i: &Id| world.title_for(user, *i);
            let c = crit.and_then(|m| m.get(&k.id)).copied().unwrap_or(0.0);
            let pct = |s: String| match (crit.is_some(), s.is_empty()) {
                (false, _) => s,
                (true, true) => format!("{:.0}%", c * 100.0),
                (true, false) => format!("{s} · {:.0}%", c * 100.0),
            };
            let (meta_l, meta_r) = if k.is_goal() {
                let left = match (world.children_of(k.id).is_empty(), k.size) {
                    (true, Some(sz)) => size_label(sz),
                    (true, None) => "not sized yet".into(),
                    _ => format!("coverage {}", k.coverage.as_deref().unwrap_or("low")),
                };
                (left, if k.achieved_at.is_some() { "achieved".into() } else { String::new() })
            } else {
                let d = if k.status == "doing" { k.remaining_days.or(k.estimate_days) } else { k.estimate_days };
                let status = match k.status.as_str() {
                    "doing" => "in progress",
                    "done" => "done",
                    _ => "",
                };
                (d.map(days).unwrap_or_default(), status.into())
            };
            StepView {
                id: k.id,
                is_goal: k.is_goal(),
                title: if hidden { "Private step".into() } else { k.title.clone() },
                href: if hidden { String::new() } else { k.href() },
                kind_label: match (hidden, k.is_goal(), world.parents.get(&k.id).map_or(0, Vec::len)) {
                    (true, _, _) => "Private".into(),
                    (_, true, n) if n > 1 => format!("Goal · feeds {n} goals"),
                    (_, true, _) => "Goal".into(),
                    (_, false, n) if n > 1 => format!("Task · feeds {n} goals"),
                    _ => "Task".into(),
                },
                meta_l,
                meta_r: if k.is_done() { meta_r } else { pct(meta_r) },
                deps: inside.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(" "),
                needs_text: inside.iter().map(title_of).collect::<Vec<_>>().join(", "),
                waiting_on: outside.join(", "),
                done: k.is_done(),
                hidden,
                crit: format!("c{}", (c * 10.0).round() as i32),
                on_path: crit.is_some() && c >= crate::forecast::PATH_THRESHOLD && !k.is_done(),
            }
        })
        .collect()
}

/// Goals at or beneath `goal` with no steps and no rough size: forecasts above them leave them
/// out, so pages say so.
pub fn unsized_below(world: &World, user: Id, goal: Id) -> Vec<Crumb> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = vec![goal];
    while let Some(i) = stack.pop() {
        if !seen.insert(i) {
            continue;
        }
        let Some(n) = world.nodes.get(&i) else { continue };
        let kids = world.children_of(i);
        if n.is_goal() && n.achieved_at.is_none() && kids.is_empty() && n.size.is_none() {
            let visible = world.access(user, i).can_read();
            out.push(Crumb {
                title: if visible { n.title.clone() } else { "A private goal".into() },
                href: if visible { n.href() } else { String::new() },
            });
        }
        stack.extend(kids.iter().map(|k| k.id));
    }
    out
}

/// "about 5–15d"
pub fn size_label(size: (f64, f64)) -> String {
    format!("about {}–{}", days(size.0).trim_end_matches('d'), days(size.1))
}

/// Steps of `goal` the person can see, for "what does it need?" pickers.
pub fn step_options(world: &World, user: Id, goal: Id) -> Vec<Option_> {
    world
        .children_of(goal)
        .into_iter()
        .filter(|k| world.access(user, k.id).can_read())
        .map(|k| Option_ { value: k.id, label: k.title.clone(), selected: false })
        .collect()
}

pub fn feeds(world: &World, user: Id, id: Id) -> Vec<Feed> {
    let home = world.nodes.get(&id).and_then(|n| n.home_parent_id);
    world
        .parents_of(id)
        .into_iter()
        .map(|p| {
            let visible = world.access(user, p.id).can_read();
            Feed {
                id: p.id,
                title: if visible { p.title.clone() } else { "A private goal".into() },
                href: if visible { p.href() } else { String::new() },
                home: Some(p.id) == home,
            }
        })
        .collect()
}

fn spark(history: &[i64]) -> String {
    let n = history.len().max(2) - 1;
    let pts: Vec<String> = if history.len() == 1 {
        vec![format!("0,{}", 18 - history[0] * 16 / 100), format!("100,{}", 18 - history[0] * 16 / 100)]
    } else {
        history.iter().enumerate().map(|(i, p)| format!("{},{}", i * 100 / n, 18 - p * 16 / 100)).collect()
    };
    pts.join(" ")
}

pub fn risk_views(rows: Vec<RiskRow>) -> Vec<RiskView> {
    rows.into_iter()
        .map(|r| RiskView {
            id: r.id,
            title: r.title,
            likelihood: r.likelihood,
            retired: r.likelihood == 0,
            impact: format!("+{}–{}", days(r.min).trim_end_matches('d'), days(r.max)),
            spark: spark(&r.history),
            history: r.history.iter().map(|h| format!("{h}%")).collect::<Vec<_>>().join(" → "),
        })
        .collect()
}

/// Open risks anywhere beneath `goal` (and on it), largest expected delay first, plus the total
/// expected delay they add (likelihood × average impact, summed).
pub async fn path_risks(db: &SqlitePool, world: &World, user: Id, goal: Id) -> Result<(Vec<PathRisk>, f64)> {
    let mut below = HashSet::from([goal]);
    let mut stack = vec![goal];
    while let Some(i) = stack.pop() {
        for k in world.children_of(i) {
            if below.insert(k.id) {
                stack.push(k.id);
            }
        }
    }
    // Only risks on items beneath this goal are read.
    let ids = crate::store::json_ids(&below);
    let rows = sqlx::query!(
        r#"SELECT r.node_id, r.title, r.impact_min_days, r.impact_max_days,
                  (SELECT likelihood_pct FROM risk_likelihood l WHERE l.risk_id = r.id ORDER BY l.id DESC LIMIT 1) AS "p!: i64"
           FROM risks r WHERE r.node_id IN (SELECT value FROM json_each(?))"#,
        ids
    )
    .fetch_all(db)
    .await?;
    let mut v: Vec<(f64, PathRisk)> = rows
        .into_iter()
        .filter(|r| below.contains(&r.node_id) && r.p > 0 && world.access(user, r.node_id).can_read())
        .map(|r| {
            let n = &world.nodes[&r.node_id];
            let score = r.p as f64 * (r.impact_min_days + r.impact_max_days) / 2.0;
            (
                score,
                PathRisk {
                    title: r.title,
                    node_title: n.title.clone(),
                    node_href: n.href(),
                    likelihood: r.p,
                    impact: format!("+{}–{}", days(r.impact_min_days).trim_end_matches('d'), days(r.impact_max_days)),
                },
            )
        })
        .collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    let exposure = v.iter().map(|(s, _)| s / 100.0).sum();
    Ok((v.into_iter().take(5).map(|(_, r)| r).collect(), exposure))
}

/// The finish-date distribution as an inline SVG bar chart: bars up to P50 in the accent color,
/// P50–P85 lighter, the tail grey, with dashed P50/P85 markers. Server-drawn, so it needs no
/// JavaScript; colors come from CSS classes so both themes work.
pub fn histogram_svg(bins: &[u32], max: f64, p50: f64, p85: f64) -> String {
    let (w, h, top) = (600.0, 64.0, 14.0);
    let peak = bins.iter().copied().max().unwrap_or(1).max(1) as f64;
    let bw = w / bins.len() as f64;
    let mut out = format!(
        r#"<svg class="dist-svg" viewBox="0 0 {w} {h}" preserveAspectRatio="none" role="img" aria-label="Finish distribution: half of runs by {p50:.0} working days, 85% by {p85:.0}">"#
    );
    for (i, &c) in bins.iter().enumerate() {
        let bh = c as f64 / peak * (h - top);
        let mid = (i as f64 + 0.5) / bins.len() as f64 * max;
        let class = if mid <= p50 {
            "b50"
        } else if mid <= p85 {
            "b85"
        } else {
            "btail"
        };
        out += &format!(
            r#"<rect class="{class}" x="{:.1}" y="{:.1}" width="{:.1}" height="{bh:.1}" rx="1.5"/>"#,
            i as f64 * bw + 1.0,
            h - bh,
            (bw - 2.0).max(0.5)
        );
    }
    for (d, label) in [(p50, "P50"), (p85, "P85")] {
        let x = (d / max * w).min(w - 1.0);
        out += &format!(
            r#"<line class="mark" x1="{x:.1}" x2="{x:.1}" y1="0" y2="{h}"/><text class="mark-label" x="{:.1}" y="10">{label}</text>"#,
            x + 4.0
        );
    }
    out + "</svg>"
}

#[cfg(test)]
mod tests {
    #[test]
    fn histogram_draws_one_bar_per_bin_and_two_markers() {
        let svg = super::histogram_svg(&[0, 5, 10, 5, 1], 10.0, 4.0, 6.0);
        assert_eq!(svg.matches("<rect").count(), 5);
        assert!(svg.contains(r#"class="b50""#) && svg.contains(r#"class="b85""#) && svg.contains(r#"class="btail""#));
        assert_eq!(svg.matches("<line").count(), 2);
    }

    #[test]
    fn day_formats() {
        assert_eq!(super::days(3.0), "3d");
        assert_eq!(super::days(1.5), "1.5d");
        assert_eq!(super::days(-0.0), "0d");
        assert_eq!(super::days(std::iter::empty::<f64>().sum()), "0d");
        assert_eq!(super::parse_days("2.3"), Some(2.5));
        assert_eq!(super::parse_days("0"), None);
        assert_eq!(super::parse_days("3d"), Some(3.0));
        assert_eq!(super::parse_days("abc"), None);
    }
}
