//! The one-time move to teams (docs/teams.md §4.4–4.5), run once after migration 0011.
//!
//! 1. Every goal and task moves into the Personal space of the person who owns the top of its home
//!    chain (T19). If that goal has no owner, it goes to its previous owner if their account
//!    still exists; otherwise it had no one, and it's deleted with everything homed beneath it.
//!    Personal spaces are solo, so their person owns everything in them.
//! 2. Links and needs that now cross spaces are removed. Each removal is recorded in the item's
//!    History.
//! 3. Contributor and Watcher roles, invitations, ownership offers and snoozes are removed.
//! 4. IDs that appear in addresses or forms are renumbered with random ones (T23): people, goals
//!    and tasks, risks, sign-up invitations and Administrator recovery codes. Event details that
//!    mention them are rewritten to match, and sealed values (authenticator secrets), whose label
//!    names the person's ID, are sealed again under the new one.
//!
//! All in one transaction: either all of it happens, or none. Before it commits, it checks that
//! every sealed value that opened before still opens; if one doesn't, nothing changes.

use std::collections::{HashMap, HashSet};

use serde_json::Value;
use sqlx::{Row, SqlitePool};

use crate::auth::secrets::{SEALED_USER_COLUMNS, SecretBox, user_label};
use crate::util::fresh_id;
use crate::{Result, now};

type Id = i64;
type Map = HashMap<Id, Id>;

/// Run the move if it hasn't run yet. Returns whether it ran.
pub async fn run(db: &SqlitePool, secrets: &SecretBox) -> Result<bool> {
    let done: Option<i64> =
        sqlx::query_scalar("SELECT teams_upgraded_at FROM instance WHERE id = 1").fetch_one(db).await?;
    if done.is_some() {
        return Ok(false);
    }
    let mut tx = db.begin().await?;
    // Foreign keys are checked once, at the end: IDs change in several tables in turn.
    sqlx::query("PRAGMA defer_foreign_keys = ON").execute(&mut *tx).await?;
    let t = now();

    // ---- 1. spaces
    let live: HashSet<Id> = sqlx::query_scalar("SELECT id FROM users WHERE deleted_at IS NULL")
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .collect();
    let rows =
        sqlx::query("SELECT id, owner_id, previous_owner_id, home_parent_id FROM nodes").fetch_all(&mut *tx).await?;
    let mut owner: Map = HashMap::new();
    let mut previous: Map = HashMap::new();
    let mut home: Map = HashMap::new();
    let mut ids: Vec<Id> = Vec::new();
    for r in &rows {
        let id: Id = r.get("id");
        ids.push(id);
        if let Some(o) = r.get::<Option<Id>, _>("owner_id") {
            owner.insert(id, o);
        }
        if let Some(p) = r.get::<Option<Id>, _>("previous_owner_id") {
            previous.insert(id, p);
        }
        if let Some(h) = r.get::<Option<Id>, _>("home_parent_id") {
            home.insert(id, h);
        }
    }
    let top = |id: Id| {
        let mut cur = id;
        let mut seen = HashSet::from([id]);
        while let Some(&h) = home.get(&cur) {
            if !seen.insert(h) {
                break;
            }
            cur = h;
        }
        cur
    };
    let mut space: Map = HashMap::new();
    let mut doomed: Vec<Id> = Vec::new();
    for &id in &ids {
        let root = top(id);
        let person = owner
            .get(&root)
            .copied()
            .filter(|o| live.contains(o))
            .or_else(|| previous.get(&root).copied().filter(|p| live.contains(p)));
        match person {
            Some(p) => {
                space.insert(id, p);
            }
            None => doomed.push(id),
        }
    }
    for id in &doomed {
        sqlx::query("DELETE FROM nodes WHERE id = ?").bind(id).execute(&mut *tx).await?;
    }
    for (id, person) in &space {
        sqlx::query(
            "UPDATE nodes SET space_user_id = ?, owner_id = ?, previous_owner_id = NULL, unowned_since = NULL
             WHERE id = ?",
        )
        .bind(person)
        .bind(person)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }

    // ---- 2. links and needs that cross spaces
    let links: Vec<(Id, Id)> =
        sqlx::query_as("SELECT child_id, parent_id FROM node_parents").fetch_all(&mut *tx).await?;
    for (c, p) in links {
        if space.get(&c) != space.get(&p) {
            sqlx::query("DELETE FROM node_parents WHERE child_id = ? AND parent_id = ?")
                .bind(c)
                .bind(p)
                .execute(&mut *tx)
                .await?;
            record(&mut tx, c, "parent_removed", serde_json::json!({ "goal": p, "teams_move": true }), t).await?;
        }
    }
    let needs: Vec<(Id, Id)> = sqlx::query_as("SELECT node_id, needs_id FROM dependencies").fetch_all(&mut *tx).await?;
    for (a, b) in needs {
        if space.get(&a) != space.get(&b) {
            sqlx::query("DELETE FROM dependencies WHERE node_id = ? AND needs_id = ?")
                .bind(a)
                .bind(b)
                .execute(&mut *tx)
                .await?;
            record(&mut tx, a, "need_removed", serde_json::json!({ "needs": b, "teams_move": true }), t).await?;
        }
    }

    // ---- 3. roles and pending offers
    for table in ["memberships", "transfers", "focus_snoozes"] {
        sqlx::query(&format!("DELETE FROM {table}")).execute(&mut *tx).await?;
    }

    // ---- 4. random IDs
    let sealed_before = sealed_values(&mut tx).await?;
    let broken_before = unopenable(secrets, &sealed_before).len();
    let users = renumber(
        &mut tx,
        "users",
        &[
            ("sessions", "user_id"),
            ("recovery_codes", "user_id"),
            ("user_calendar", "user_id"),
            ("signup_invites", "created_by"),
            ("signup_invites", "used_by"),
            ("admin_codes", "user_id"),
            ("admin_codes", "issued_by"),
            ("nodes", "owner_id"),
            ("nodes", "created_by"),
            ("nodes", "archived_by"),
            ("nodes", "previous_owner_id"),
            ("nodes", "space_user_id"),
            ("risks", "created_by"),
            ("risk_likelihood", "set_by"),
            ("events", "actor_id"),
            ("update_reads", "user_id"),
        ],
    )
    .await?;
    let nodes = renumber(
        &mut tx,
        "nodes",
        &[
            ("nodes", "home_parent_id"),
            ("node_parents", "child_id"),
            ("node_parents", "parent_id"),
            ("dependencies", "node_id"),
            ("dependencies", "needs_id"),
            ("risks", "node_id"),
            ("events", "node_id"),
            ("forecast_marks", "goal_id"),
            ("slip_marks", "goal_id"),
        ],
    )
    .await?;
    let risks = renumber(&mut tx, "risks", &[("risk_likelihood", "risk_id")]).await?;
    renumber(&mut tx, "signup_invites", &[]).await?;
    renumber(&mut tx, "admin_codes", &[]).await?;

    // Sealed values name the person's ID in their label: seal each again under the new ID. One
    // that didn't open before (it never could) is left as it was.
    for v in &sealed_before {
        let Some(&new) = users.get(&v.user_id) else { continue };
        let Ok(plain) = secrets.open(&user_label(v.prefix, v.user_id), &v.sealed) else { continue };
        sqlx::query(&format!("UPDATE users SET {} = ? WHERE id = ?", v.column))
            .bind(secrets.seal(&user_label(v.prefix, new), &plain))
            .bind(new)
            .execute(&mut *tx)
            .await?;
    }
    let broken_after = unopenable(secrets, &sealed_values(&mut tx).await?);
    if broken_after.len() > broken_before {
        return Err(crate::AppError(format!(
            "renumbering would leave sealed values unopenable ({broken_after:?}); nothing was changed"
        )));
    }

    // Event details name goals, people and risks by ID.
    let events: Vec<(Id, String, String)> =
        sqlx::query_as("SELECT id, kind, detail FROM events").fetch_all(&mut *tx).await?;
    let maps = Maps { users: &users, nodes: &nodes, risks: &risks };
    for (id, kind, detail) in events {
        let Ok(mut v) = serde_json::from_str::<Value>(&detail) else { continue };
        if maps.remap(&kind, &mut v) {
            sqlx::query("UPDATE events SET detail = ? WHERE id = ?")
                .bind(v.to_string())
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
    }

    sqlx::query("UPDATE instance SET teams_upgraded_at = ? WHERE id = 1").bind(t).execute(&mut *tx).await?;
    tx.commit().await?;
    tracing::info!(
        items = space.len(),
        removed = doomed.len(),
        people = users.len(),
        "moved goals and tasks into Personal spaces and renumbered IDs"
    );
    Ok(true)
}

async fn record(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    node: Id,
    kind: &str,
    detail: Value,
    at: i64,
) -> Result<()> {
    sqlx::query("INSERT INTO events (node_id, actor_id, kind, detail, at) VALUES (?, NULL, ?, ?, ?)")
        .bind(node)
        .bind(kind)
        .bind(detail.to_string())
        .bind(at)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// One sealed value in `users`.
#[derive(Debug)]
pub struct Sealed {
    pub user_id: Id,
    pub column: &'static str,
    pub prefix: &'static str,
    pub sealed: Vec<u8>,
}

/// Every sealed value in the database ([`SEALED_USER_COLUMNS`]).
pub async fn sealed_values(conn: &mut sqlx::SqliteConnection) -> Result<Vec<Sealed>> {
    let mut out = Vec::new();
    for &(column, prefix) in SEALED_USER_COLUMNS {
        let rows: Vec<(Id, Vec<u8>)> =
            sqlx::query_as(&format!("SELECT id, {column} FROM users WHERE {column} IS NOT NULL"))
                .fetch_all(&mut *conn)
                .await?;
        out.extend(rows.into_iter().map(|(user_id, sealed)| Sealed { user_id, column, prefix, sealed }));
    }
    Ok(out)
}

/// The sealed values that don't open under their current label: (user ID, column).
pub fn unopenable(secrets: &SecretBox, values: &[Sealed]) -> Vec<(Id, &'static str)> {
    values
        .iter()
        .filter(|v| secrets.open(&user_label(v.prefix, v.user_id), &v.sealed).is_err())
        .map(|v| (v.user_id, v.column))
        .collect()
}

/// Give every row of `table` a fresh random ID, and point `refs` (table, column) at the new ones.
async fn renumber(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, table: &str, refs: &[(&str, &str)]) -> Result<Map> {
    let old: Vec<Id> = sqlx::query_scalar(&format!("SELECT id FROM {table}")).fetch_all(&mut **tx).await?;
    if old.iter().any(|&i| i >= 1 << 32) {
        // Already random (or something unexpected): renumbering could collide, so leave it.
        return Err(crate::AppError(format!("{table} has IDs beyond 2^32; not renumbering")));
    }
    let mut map: Map = HashMap::with_capacity(old.len());
    let mut used = HashSet::new();
    for o in old {
        let mut n = fresh_id();
        while !used.insert(n) {
            n = fresh_id();
        }
        map.insert(o, n);
    }
    sqlx::query("DROP TABLE IF EXISTS temp.idmap").execute(&mut **tx).await?;
    sqlx::query("CREATE TEMP TABLE idmap (old INTEGER PRIMARY KEY, new INTEGER NOT NULL UNIQUE)")
        .execute(&mut **tx)
        .await?;
    for (o, n) in &map {
        sqlx::query("INSERT INTO temp.idmap (old, new) VALUES (?, ?)").bind(o).bind(n).execute(&mut **tx).await?;
    }
    for (t, c) in refs.iter().chain([&(table, "id")]) {
        sqlx::query(&format!(
            "UPDATE {t} SET {c} = (SELECT new FROM temp.idmap WHERE old = {t}.{c}) WHERE {c} IN (SELECT old FROM temp.idmap)"
        ))
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query("DROP TABLE temp.idmap").execute(&mut **tx).await?;
    Ok(map)
}

struct Maps<'a> {
    users: &'a Map,
    nodes: &'a Map,
    risks: &'a Map,
}

impl Maps<'_> {
    /// Rewrite the IDs in one event's details. Returns whether anything changed. An ID with no
    /// new number (its row is gone) becomes null, so it can't be mistaken for a new one.
    fn remap(&self, kind: &str, v: &mut Value) -> bool {
        let one = |v: &mut Value, key: &str, map: &Map| -> bool {
            match v.get(key).and_then(Value::as_i64) {
                Some(old) => {
                    v[key] = map.get(&old).map(|n| Value::from(*n)).unwrap_or(Value::Null);
                    true
                }
                None => false,
            }
        };
        match kind {
            "created" => one(v, "parent", self.nodes),
            "parent_added" | "parent_removed" => one(v, "goal", self.nodes),
            "need_added" | "need_removed" => one(v, "needs", self.nodes),
            "risk_added" | "risk_likelihood" | "risk_removed" => one(v, "risk", self.risks),
            "member_invited" | "member_left" => one(v, "user", self.users),
            "owner_changed" => {
                let a = one(v, "from", self.users);
                one(v, "to", self.users) | a
            }
            "forecast_moved" => {
                let mut changed = false;
                if let Some(causes) = v.get_mut("causes").and_then(Value::as_array_mut) {
                    for c in causes {
                        changed |= one(c, "node", self.nodes);
                        changed |= one(c, "actor", self.users);
                        let k = c.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
                        if let Some(d) = c.get_mut("detail") {
                            changed |= self.remap(&k, d);
                        }
                    }
                }
                changed
            }
            _ => false,
        }
    }
}
