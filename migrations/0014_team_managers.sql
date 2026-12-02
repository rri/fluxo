-- Managers (docs/teams.md T30–T36). Only Managers change the hierarchy. A team has any number of
-- Managers of its own, all members of it, and a Manager of a team is also a Manager of every team
-- beneath it. Moving a team needs a Manager of: the team, the team it moves beneath, the team it
-- moves away from, and every team above it with a limit the move would escape. Managers have no
-- other powers, except that only a Manager can remove a Manager from a team.

-- A team's own Managers (T30, T31).
CREATE TABLE team_managers (
    team_id  INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    user_id  INTEGER NOT NULL REFERENCES users(id),
    since    INTEGER NOT NULL,
    PRIMARY KEY (team_id, user_id)
) STRICT;
CREATE INDEX team_managers_by_user ON team_managers(user_id);

-- Existing teams: the creator, if they're still a member (P23). Otherwise none.
INSERT INTO team_managers (team_id, user_id, since)
    SELECT t.id, t.created_by, unixepoch() FROM teams t
    WHERE t.created_by IS NOT NULL
      AND EXISTS (SELECT 1 FROM team_members m WHERE m.team_id = t.id AND m.user_id = t.created_by);

-- The Manager role offered to a member by a Manager, waiting for their answer (T31).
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

-- A member asking for the role in a team whose only Managers are above it (P30).
CREATE TABLE manager_requests (
    id          INTEGER PRIMARY KEY,
    team_id     INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    user_id     INTEGER NOT NULL REFERENCES users(id),
    created_at  INTEGER NOT NULL,
    status      TEXT    NOT NULL DEFAULT 'pending'
                CHECK (status IN ('pending', 'accepted', 'declined', 'cancelled')),
    answered_by INTEGER REFERENCES users(id),
    resolved_at INTEGER
) STRICT;
CREATE INDEX manager_requests_by_team ON manager_requests(team_id, status);

-- Proposals now record where the team was, and the teams whose Managers must accept (T34).
-- Proposals made under the old rule (any member proposes, another member of each team approves)
-- don't stand under the new one; their teams hear that they were withdrawn.
INSERT INTO team_events (team_id, actor_id, about_user, kind, detail, at)
    SELECT team_id, NULL, NULL, 'move_withdrawn', json_object('why', 'managers'), unixepoch()
    FROM team_moves WHERE status = 'pending';
CREATE TABLE team_moves_new (
    id             INTEGER PRIMARY KEY,
    team_id        INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    old_parent_id  INTEGER REFERENCES teams(id) ON DELETE CASCADE,
    new_parent_id  INTEGER REFERENCES teams(id) ON DELETE CASCADE,  -- NULL = no team above
    proposed_by    INTEGER NOT NULL REFERENCES users(id),
    created_at     INTEGER NOT NULL,
    status         TEXT    NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'done', 'cancelled')),
    resolved_at    INTEGER
) STRICT;
INSERT INTO team_moves_new (id, team_id, old_parent_id, new_parent_id, proposed_by, created_at, status, resolved_at)
    SELECT id, team_id, NULL, new_parent_id, proposed_by, created_at,
           CASE status WHEN 'pending' THEN 'cancelled' ELSE status END,
           CASE status WHEN 'pending' THEN unixepoch() ELSE resolved_at END
    FROM team_moves;
DROP TABLE team_moves;
ALTER TABLE team_moves_new RENAME TO team_moves;
CREATE INDEX team_moves_by_team ON team_moves(team_id, status);
CREATE INDEX team_moves_by_parent ON team_moves(new_parent_id, status);

-- One row per team that must accept a proposal, filled by whichever of its Managers accepts.
CREATE TABLE team_move_oks (
    move_id  INTEGER NOT NULL REFERENCES team_moves(id) ON DELETE CASCADE,
    team_id  INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    ok_by    INTEGER REFERENCES users(id),
    PRIMARY KEY (move_id, team_id)
) STRICT;
