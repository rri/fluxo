-- Every team has at most one Manager (docs/teams.md T30–T33). Only Managers change the hierarchy:
-- a team's Manager proposes where it sits, and the Manager of the team it would sit beneath
-- accepts. Managers have no other powers. The person who creates a team becomes its Manager;
-- the role is handed over like a goal's ownership (offered, then accepted), and a team whose
-- Manager leaves has none until a member claims the role.

ALTER TABLE teams ADD COLUMN manager_id INTEGER REFERENCES users(id);

-- Existing teams: the creator, if they're still a member (P23). Otherwise no one, and any member
-- can claim the role.
UPDATE teams SET manager_id = created_by
WHERE created_by IS NOT NULL
  AND EXISTS (SELECT 1 FROM team_members m WHERE m.team_id = teams.id AND m.user_id = teams.created_by);

-- The Manager role, offered to another member and waiting for their answer (T31).
CREATE TABLE manager_offers (
    id          INTEGER PRIMARY KEY,
    team_id     INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    from_user   INTEGER NOT NULL REFERENCES users(id),
    to_user     INTEGER NOT NULL REFERENCES users(id),
    created_at  INTEGER NOT NULL,
    status      TEXT    NOT NULL DEFAULT 'pending'
                CHECK (status IN ('pending', 'accepted', 'declined', 'cancelled')),
    resolved_at INTEGER,
    CHECK (from_user != to_user)
) STRICT;
CREATE INDEX manager_offers_by_to ON manager_offers(to_user, status);
CREATE INDEX manager_offers_by_team ON manager_offers(team_id, status);

-- Proposals made under the old rule (any member proposes, another member of each team approves)
-- don't stand under the new one. Their teams hear that they were withdrawn.
INSERT INTO team_events (team_id, actor_id, about_user, kind, detail, at)
    SELECT team_id, NULL, NULL, 'move_withdrawn', json_object('why', 'managers'), unixepoch()
    FROM team_moves WHERE status = 'pending';
UPDATE team_moves SET status = 'cancelled', resolved_at = unixepoch() WHERE status = 'pending';
