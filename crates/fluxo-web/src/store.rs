//! Reading and writing goals, tasks, links and risks.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

pub use fluxo_core::access::Space;
use fluxo_core::access::{self, Access, Graph, Role};
use sqlx::SqlitePool;

use crate::{Result, now};

pub type Id = i64;

/// The spaces one person can see (T20): their Personal space, the teams they're in, and the
/// teams that share goals with those teams (only the shared parts of which reach them).
#[derive(Clone, Debug, Default)]
pub struct Scope {
    pub user: Id,
    pub teams: Vec<Id>,
    pub foreign: Vec<Id>,
}

impl Scope {
    pub async fn of(db: &SqlitePool, user: Id) -> Result<Scope> {
        let teams: Vec<Id> =
            sqlx::query_scalar!("SELECT team_id FROM team_members WHERE user_id = ? ORDER BY team_id", user)
                .fetch_all(db)
                .await?;
        let mine = json_ids(&teams);
        let foreign: Vec<Id> = sqlx::query_scalar!(
            "SELECT DISTINCT from_team FROM shares
             WHERE status = 'active' AND to_team IN (SELECT value FROM json_each(?))
               AND from_team NOT IN (SELECT value FROM json_each(?)) ORDER BY from_team",
            mine,
            mine
        )
        .fetch_all(db)
        .await?;
        Ok(Scope { user, teams, foreign })
    }

    /// Every team whose space is loaded (own and foreign), as a JSON array for `json_each`.
    pub fn all_teams_json(&self) -> String {
        json_ids(self.teams.iter().chain(&self.foreign))
    }

    pub fn teams_json(&self) -> String {
        json_ids(&self.teams)
    }
}

/// `[1,2,3]`, for `IN (SELECT value FROM json_each(?))` in queries.
pub fn json_ids<'a>(ids: impl IntoIterator<Item = &'a Id>) -> String {
    format!("[{}]", ids.into_iter().map(|i| i.to_string()).collect::<Vec<_>>().join(","))
}

#[derive(Clone, Debug)]
pub struct Node {
    pub id: Id,
    pub space: Space,
    pub kind: String,
    pub title: String,
    pub what: String,
    pub why: String,
    pub owner_id: Option<Id>,
    pub home_parent_id: Option<Id>,
    pub coverage: Option<String>,
    pub clarity: Option<String>,
    pub estimate_days: Option<f64>,
    pub remaining_days: Option<f64>,
    pub status: String,
    pub started_at: Option<i64>,
    pub achieved_at: Option<i64>,
    pub private: bool,
    pub statement_changed_at: i64,
    pub created_at: i64,
    pub archived_at: Option<i64>,
    /// Goals not yet broken down: a rough size in working days.
    pub size: Option<(f64, f64)>,
}

impl Node {
    pub fn is_goal(&self) -> bool {
        self.kind == "goal"
    }
    pub fn is_done(&self) -> bool {
        if self.is_goal() { self.achieved_at.is_some() } else { self.status == "done" }
    }
    pub fn href(&self) -> String {
        if self.is_goal() { format!("/goals/{}", self.id) } else { format!("/tasks/{}", self.id) }
    }
}

macro_rules! node_from {
    ($r:expr) => {
        Node {
            id: $r.id,
            space: match ($r.team_id, $r.space_user_id) {
                (Some(t), _) => Space::Team(t),
                (None, Some(u)) => Space::Personal(u),
                (None, None) => Space::Personal(0),
            },
            kind: $r.kind,
            title: $r.title,
            what: $r.what,
            why: $r.why,
            owner_id: $r.owner_id,
            home_parent_id: $r.home_parent_id,
            coverage: $r.coverage,
            clarity: $r.clarity,
            estimate_days: $r.estimate_days,
            remaining_days: $r.remaining_days,
            status: $r.status,
            started_at: $r.started_at,
            achieved_at: $r.achieved_at,
            private: $r.private != 0,
            statement_changed_at: $r.statement_changed_at,
            created_at: $r.created_at,
            archived_at: $r.archived_at,
            size: $r.size_min_days.zip($r.size_max_days),
        }
    };
}

/// Every node in the given spaces (`personal`: one person's Personal space, or -1 for none; `teams`
/// as a JSON array), archived ones included, keyed by id. Nothing outside them is read.
async fn nodes_in(db: &SqlitePool, personal: Id, teams: &str) -> Result<HashMap<Id, Node>> {
    let rows = sqlx::query!(
        r#"SELECT id AS "id!", team_id, space_user_id, kind, title, what, why, owner_id, home_parent_id, coverage,
                  clarity, estimate_days, remaining_days, status, started_at, achieved_at, private, statement_changed_at,
                  created_at, archived_at, size_min_days, size_max_days
           FROM nodes WHERE space_user_id = ? OR team_id IN (SELECT value FROM json_each(?))"#,
        personal,
        teams
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|r| (r.id, node_from!(r))).collect())
}

async fn parent_links(db: &SqlitePool, personal: Id, teams: &str) -> Result<Vec<(Id, Id)>> {
    Ok(sqlx::query!(
        "SELECT l.child_id, l.parent_id FROM node_parents l JOIN nodes n ON n.id = l.child_id
         WHERE n.space_user_id = ? OR n.team_id IN (SELECT value FROM json_each(?))",
        personal,
        teams
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|r| (r.child_id, r.parent_id))
    .collect())
}

async fn need_links(db: &SqlitePool, personal: Id, teams: &str) -> Result<Vec<(Id, Id)>> {
    Ok(sqlx::query!(
        "SELECT d.node_id, d.needs_id FROM dependencies d JOIN nodes n ON n.id = d.node_id
         WHERE n.space_user_id = ? OR n.team_id IN (SELECT value FROM json_each(?))",
        personal,
        teams
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|r| (r.node_id, r.needs_id))
    .collect())
}

/// The whole picture a page needs: nodes, links, and access rules.
pub struct World {
    /// Whose view this is (0 for a whole space loaded for forecasting).
    pub viewer: Id,
    /// The spaces it was loaded from.
    pub scope: Scope,
    /// Spaces loaded whole: the viewer's Personal space and teams (or the one space loaded).
    pub own: HashSet<Space>,
    pub nodes: HashMap<Id, Node>,
    pub parents: HashMap<Id, Vec<Id>>,
    pub children: HashMap<Id, Vec<Id>>,
    pub needs: HashMap<Id, Vec<Id>>,
    pub needed_by: HashMap<Id, Vec<Id>>,
    pub graph: Graph,
    /// Every private item, worked out once per load.
    private: HashSet<Id>,
    /// What reaches the viewer through shares, worked out once per load.
    reach: HashSet<Id>,
    /// Each person's role on every item, worked out once per load when first needed, so checking
    /// every item on a page stays linear however deep the goals go.
    roles: Mutex<HashMap<Id, Arc<HashMap<Id, Access>>>>,
}

impl World {
    /// What `user` may see: their own spaces whole, and only the shared parts of other teams'.
    pub async fn load(db: &SqlitePool, user: Id) -> Result<World> {
        let scope = Scope::of(db, user).await?;
        Self::load_scope(db, &scope).await
    }

    pub async fn load_scope(db: &SqlitePool, scope: &Scope) -> Result<World> {
        let user = scope.user;
        let own: HashSet<Space> = scope.teams.iter().map(|t| Space::Team(*t)).chain([Space::Personal(user)]).collect();
        let mine = scope.teams_json();
        let members = scope.teams.iter().map(|t| (*t, HashSet::from([user]))).collect();
        let shares = sqlx::query!(
            "SELECT node_id, to_team FROM shares WHERE status = 'active' AND to_team IN (SELECT value FROM json_each(?))",
            mine
        )
        .fetch_all(db)
        .await?;
        let mut shared: HashMap<Id, Vec<Id>> = HashMap::new();
        for r in shares {
            shared.entry(r.node_id).or_default().push(r.to_team);
        }
        // Roles: everyone's in the viewer's own teams; only the viewer's own (Watch) in foreign
        // ones, so other teams' people stay out of view.
        let foreign = json_ids(&scope.foreign);
        let roles = sqlx::query!(
            "SELECT m.node_id, m.user_id, m.role FROM memberships m JOIN nodes n ON n.id = m.node_id
             WHERE m.status = 'active'
               AND (n.team_id IN (SELECT value FROM json_each(?))
                    OR (m.user_id = ? AND n.team_id IN (SELECT value FROM json_each(?))))",
            mine,
            user,
            foreign
        )
        .fetch_all(db)
        .await?
        .into_iter()
        .map(|r| ((r.node_id, r.user_id), if r.role == "contributor" { Role::Contributor } else { Role::Watcher }))
        .collect();
        let mut w = Self::build(db, scope.clone(), own, user, &scope.all_teams_json(), roles, members, shared).await?;
        if !scope.foreign.is_empty() {
            w.prune_foreign();
        }
        Ok(w)
    }

    /// One whole space, for forecasting and housekeeping. Not for showing to anyone: it has no
    /// viewer, so every access check answers None.
    pub async fn load_space(db: &SqlitePool, space: Space) -> Result<World> {
        let (personal, teams, scope) = match space {
            Space::Personal(u) => (u, "[]".to_string(), Scope::default()),
            Space::Team(t) => (-1, json_ids([&t]), Scope { user: 0, teams: vec![t], foreign: Vec::new() }),
        };
        let own = HashSet::from([space]);
        Self::build(db, scope, own, personal, &teams, HashMap::new(), HashMap::new(), HashMap::new()).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn build(
        db: &SqlitePool,
        scope: Scope,
        own: HashSet<Space>,
        personal: Id,
        teams: &str,
        roles: HashMap<(Id, Id), Role>,
        members: HashMap<Id, HashSet<Id>>,
        shares: HashMap<Id, Vec<Id>>,
    ) -> Result<World> {
        let nodes = nodes_in(db, personal, teams).await?;
        let mut parents: HashMap<Id, Vec<Id>> = HashMap::new();
        let mut children: HashMap<Id, Vec<Id>> = HashMap::new();
        for (c, p) in parent_links(db, personal, teams).await? {
            parents.entry(c).or_default().push(p);
            children.entry(p).or_default().push(c);
        }
        for v in children.values_mut() {
            v.sort_by_key(|id| (nodes.get(id).map(|n| n.created_at).unwrap_or(0), *id));
        }
        let mut needs: HashMap<Id, Vec<Id>> = HashMap::new();
        let mut needed_by: HashMap<Id, Vec<Id>> = HashMap::new();
        for (n, d) in need_links(db, personal, teams).await? {
            needs.entry(n).or_default().push(d);
            needed_by.entry(d).or_default().push(n);
        }
        let graph = Graph {
            nodes: nodes
                .values()
                .map(|n| {
                    let ps = parents.get(&n.id).cloned().unwrap_or_default();
                    (
                        n.id,
                        access::Node {
                            space: n.space,
                            owner: n.owner_id,
                            home: n.home_parent_id,
                            parents: ps,
                            private: n.private,
                            archived: n.archived_at.is_some(),
                        },
                    )
                })
                .collect(),
            roles,
            members,
            shares,
        };
        let private = graph.private_set();
        let viewer = scope.user;
        let reach = if viewer == 0 { HashSet::new() } else { graph.shared_reach(viewer) };
        Ok(World {
            viewer,
            scope,
            own,
            nodes,
            parents,
            children,
            needs,
            needed_by,
            graph,
            private,
            reach,
            roles: Mutex::default(),
        })
    }

    /// Drop everything of other teams' spaces that the viewer doesn't reach through a share,
    /// keeping only what's needed to place the shared items (their parents, what they need and
    /// what needs them, and the goals above them), which access shows as "private". After this,
    /// nothing else of those spaces is in memory for the page to show by mistake.
    fn prune_foreign(&mut self) {
        let mut keep: HashSet<Id> = HashSet::new();
        for &id in &self.reach {
            keep.insert(id);
            keep.extend(self.parents.get(&id).into_iter().flatten());
            keep.extend(self.needs.get(&id).into_iter().flatten());
            keep.extend(self.needed_by.get(&id).into_iter().flatten());
            let mut cur = self.nodes.get(&id).and_then(|n| n.home_parent_id);
            while let Some(p) = cur.filter(|p| keep.insert(*p)) {
                cur = self.nodes.get(&p).and_then(|n| n.home_parent_id);
            }
        }
        let own = self.own.clone();
        let stays = |id: &Id, nodes: &HashMap<Id, Node>| {
            nodes.get(id).is_some_and(|n| own.contains(&n.space)) || keep.contains(id)
        };
        let gone: HashSet<Id> = self.nodes.keys().copied().filter(|id| !stays(id, &self.nodes)).collect();
        if gone.is_empty() {
            return;
        }
        for map in [&mut self.parents, &mut self.children, &mut self.needs, &mut self.needed_by] {
            map.retain(|k, _| !gone.contains(k));
            for v in map.values_mut() {
                v.retain(|i| !gone.contains(i));
            }
        }
        self.nodes.retain(|k, _| !gone.contains(k));
        self.graph.nodes.retain(|k, _| !gone.contains(k));
        for n in self.graph.nodes.values_mut() {
            n.parents.retain(|i| !gone.contains(i));
        }
        self.graph.shares.retain(|k, _| !gone.contains(k));
        self.private.retain(|k| !gone.contains(k));
    }

    /// Is this space loaded whole (the viewer's own), rather than just its shared parts?
    pub fn owns_space(&self, space: Space) -> bool {
        self.own.contains(&space)
    }

    /// Every space with anything loaded, own ones first.
    pub fn spaces(&self) -> Vec<Space> {
        let mut v: Vec<Space> = self.nodes.values().map(|n| n.space).collect::<HashSet<_>>().into_iter().collect();
        v.sort_by_key(|s| (!self.own.contains(s), *s));
        v
    }

    /// The person's role on `id`, ignoring privacy and archiving (see [`Graph::role`]).
    pub fn role(&self, user: Id, id: Id) -> Access {
        self.roles_for(user).get(&id).copied().unwrap_or(Access::None)
    }

    pub fn access(&self, user: Id, id: Id) -> Access {
        if user != self.viewer {
            // A World holds only what its viewer may see; it can't answer for anyone else.
            return Access::None;
        }
        self.graph.access_with(user, id, self.role(user, id), &self.private, &self.reach)
    }

    /// Private if it, or any goal on its home-parent chain, is marked private.
    pub fn is_private(&self, id: Id) -> bool {
        self.private.contains(&id)
    }

    fn roles_for(&self, user: Id) -> Arc<HashMap<Id, Access>> {
        let mut cache = self.roles.lock().unwrap_or_else(|e| e.into_inner());
        cache.entry(user).or_insert_with(|| Arc::new(self.graph.roles_for(user))).clone()
    }

    /// The title `user` may see for `id`: the real one if they can read it, else a placeholder.
    pub fn title_for(&self, user: Id, id: Id) -> String {
        match self.nodes.get(&id) {
            Some(n) if self.access(user, id).can_read() => n.title.clone(),
            Some(n) if n.is_goal() => "a private goal".into(),
            Some(_) => "a private step".into(),
            None => "something".into(),
        }
    }

    pub fn children_of(&self, id: Id) -> Vec<&Node> {
        self.children
            .get(&id)
            .map(|c| c.iter().filter_map(|i| self.nodes.get(i)).filter(|n| n.archived_at.is_none()).collect())
            .unwrap_or_default()
    }

    pub fn archived_children_of(&self, id: Id) -> Vec<&Node> {
        self.children
            .get(&id)
            .map(|c| c.iter().filter_map(|i| self.nodes.get(i)).filter(|n| n.archived_at.is_some()).collect())
            .unwrap_or_default()
    }

    pub fn parents_of(&self, id: Id) -> Vec<&Node> {
        self.parents.get(&id).map(|p| p.iter().filter_map(|i| self.nodes.get(i)).collect()).unwrap_or_default()
    }

    pub fn needs_of(&self, id: Id) -> &[Id] {
        self.needs.get(&id).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn needed_by(&self, id: Id) -> &[Id] {
        self.needed_by.get(&id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Home-parent chain from the top down to (not including) `id`.
    pub fn home_chain(&self, id: Id) -> Vec<&Node> {
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut cur = self.nodes.get(&id).and_then(|n| n.home_parent_id);
        while let Some(p) = cur {
            if !seen.insert(p) {
                break;
            }
            let Some(n) = self.nodes.get(&p) else { break };
            out.push(n);
            cur = n.home_parent_id;
        }
        out.reverse();
        out
    }

    /// Would these extra links make an order of work impossible (a loop)? Uses the simulation
    /// engine's own validation, so anything accepted here can be forecast.
    pub fn would_loop(&self, extra_parent: Option<(Id, Id)>, extra_need: Option<(Id, Id)>) -> bool {
        use fluxo_sim::{Clarity, Coverage, Model, Node as SimNode};
        let ids: Vec<Id> = self.nodes.keys().copied().collect();
        let index: HashMap<Id, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        let mut m = Model::default();
        for id in &ids {
            let n = &self.nodes[id];
            m.add(if n.is_goal() { SimNode::goal(Coverage::Full) } else { SimNode::task(0.0, Clarity::High) });
        }
        let link_parent = |m: &mut Model, c: Id, p: Id| {
            if let (Some(&ci), Some(&pi)) = (index.get(&c), index.get(&p)) {
                m.feed(ci, pi);
            }
        };
        for (c, ps) in &self.parents {
            for p in ps {
                link_parent(&mut m, *c, *p);
            }
        }
        if let Some((c, p)) = extra_parent {
            link_parent(&mut m, c, p);
        }
        let link_need = |m: &mut Model, a: Id, b: Id| {
            if let (Some(&ai), Some(&bi)) = (index.get(&a), index.get(&b)) {
                m.need(ai, bi);
            }
        };
        for (a, ds) in &self.needs {
            for d in ds {
                link_need(&mut m, *a, *d);
            }
        }
        if let Some((a, b)) = extra_need {
            link_need(&mut m, a, b);
        }
        matches!(
            m.compile(),
            Err(fluxo_sim::ModelError::Cycle { .. }) | Err(fluxo_sim::ModelError::ParentIsNotAGoal { .. })
        )
    }
}

/// Days an archived goal or task is kept before it's deleted for good.
pub async fn retention_days(db: &SqlitePool) -> Result<i64> {
    Ok(sqlx::query_scalar!("SELECT archive_retention_days FROM instance WHERE id = 1").fetch_one(db).await?)
}

pub async fn usernames(db: &SqlitePool) -> Result<HashMap<Id, String>> {
    Ok(sqlx::query!(r#"SELECT id AS "id!", username FROM users"#)
        .fetch_all(db)
        .await?
        .into_iter()
        .map(|r| (r.id, r.username))
        .collect())
}

pub async fn record(db: &SqlitePool, node: Id, actor: Id, kind: &str, detail: serde_json::Value) -> Result<()> {
    let (t, detail) = (now(), detail.to_string());
    sqlx::query!(
        "INSERT INTO events (node_id, actor_id, kind, detail, at) VALUES (?, ?, ?, ?, ?)",
        node,
        actor,
        kind,
        detail,
        t
    )
    .execute(db)
    .await?;
    Ok(())
}

pub struct RiskRow {
    pub id: Id,
    pub title: String,
    pub min: f64,
    pub max: f64,
    pub likelihood: i64,
    /// Likelihood history, oldest first.
    pub history: Vec<i64>,
}

pub async fn risks(db: &SqlitePool, node: Id) -> Result<Vec<RiskRow>> {
    let rows = sqlx::query!(
        r#"SELECT r.id AS "id!", r.title, r.impact_min_days, r.impact_max_days, l.likelihood_pct
           FROM risks r JOIN risk_likelihood l ON l.risk_id = r.id
           WHERE r.node_id = ? ORDER BY r.created_at, r.id, l.id"#,
        node
    )
    .fetch_all(db)
    .await?;
    let mut out: Vec<RiskRow> = Vec::new();
    for r in rows {
        match out.last_mut() {
            Some(last) if last.id == r.id => {
                last.history.push(r.likelihood_pct);
                last.likelihood = r.likelihood_pct;
            }
            _ => out.push(RiskRow {
                id: r.id,
                title: r.title,
                min: r.impact_min_days,
                max: r.impact_max_days,
                likelihood: r.likelihood_pct,
                history: vec![r.likelihood_pct],
            }),
        }
    }
    Ok(out)
}
