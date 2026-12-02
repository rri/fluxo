-- Teams and their organizations (docs/teams.md). Every goal and task lives in exactly one space:
-- a team (nodes.team_id) or its owner's Personal space (nodes.space_user_id). Spaces are sealed:
-- links and needs never cross them (enforced below as well as in the code). Existing data is
-- moved into Personal spaces, and IDs are renumbered, by the one-time upgrade in
-- `fluxo_web::upgrade`, which runs right after this migration.

CREATE TABLE teams (
    id               INTEGER PRIMARY KEY,
    name             TEXT    NOT NULL,
    parent_id        INTEGER REFERENCES teams(id),
    created_by       INTEGER REFERENCES users(id),
    created_at       INTEGER NOT NULL,
    -- Policies (P1), set by members: sets of relations, as bits: 1 parent, 2 children,
    -- 4 siblings, 8 other ancestors, 16 other descendants, 32 the rest of the organization.
    -- 63 = the whole organization.
    share_in         INTEGER NOT NULL DEFAULT 63 CHECK (share_in BETWEEN 0 AND 63),
    share_out        INTEGER NOT NULL DEFAULT 63 CHECK (share_out BETWEEN 0 AND 63),
    name_visible     INTEGER NOT NULL DEFAULT 63 CHECK (name_visible BETWEEN 0 AND 63),
    -- Limits for its organization (P2), set by its Managers: 1 = stays inside the organization.
    ceil_share_in    INTEGER NOT NULL DEFAULT 0,
    ceil_share_out   INTEGER NOT NULL DEFAULT 0,
    ceil_names       INTEGER NOT NULL DEFAULT 0,
    -- Rows of the policy taken from the team above (T28), as bits like share_in.
    inherit_rows     INTEGER NOT NULL DEFAULT 0 CHECK (inherit_rows BETWEEN 0 AND 63),
    CHECK (parent_id IS NULL OR parent_id != id)
) STRICT;
CREATE INDEX teams_by_parent ON teams(parent_id);

CREATE TABLE team_members (
    team_id     INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    user_id     INTEGER NOT NULL REFERENCES users(id),
    joined_at   INTEGER NOT NULL,
    invited_by  INTEGER REFERENCES users(id),
    PRIMARY KEY (team_id, user_id)
) STRICT;
CREATE INDEX team_members_by_user ON team_members(user_id);

-- Single-use invitation links (T15). Only the SHA-256 of the token is stored.
CREATE TABLE team_invites (
    id          INTEGER PRIMARY KEY,
    team_id     INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    token_hash  BLOB    NOT NULL UNIQUE,
    note        TEXT    NOT NULL DEFAULT '',
    created_by  INTEGER NOT NULL REFERENCES users(id),
    created_at  INTEGER NOT NULL,
    expires_at  INTEGER NOT NULL,
    used_by     INTEGER REFERENCES users(id),
    used_at     INTEGER,
    answer      TEXT    CHECK (answer IN ('accepted', 'declined')),
    revoked_at  INTEGER
) STRICT;
CREATE INDEX team_invites_by_team ON team_invites(team_id);

-- A team's own Managers (principles 3 and 4), all members of it.
CREATE TABLE team_managers (
    team_id  INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    user_id  INTEGER NOT NULL REFERENCES users(id),
    since    INTEGER NOT NULL,
    PRIMARY KEY (team_id, user_id)
) STRICT;
CREATE INDEX team_managers_by_user ON team_managers(user_id);

-- The Manager role offered to a member, waiting for their answer.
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

-- Proposals to move a team (principle 7): from old_parent_id to new_parent_id (NULL = no team
-- above it).
CREATE TABLE team_moves (
    id             INTEGER PRIMARY KEY,
    team_id        INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    old_parent_id  INTEGER REFERENCES teams(id) ON DELETE CASCADE,
    new_parent_id  INTEGER REFERENCES teams(id) ON DELETE CASCADE,
    proposed_by    INTEGER NOT NULL REFERENCES users(id),
    created_at     INTEGER NOT NULL,
    status         TEXT    NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'done', 'cancelled')),
    resolved_at    INTEGER
) STRICT;
CREATE INDEX team_moves_by_team ON team_moves(team_id, status);
CREATE INDEX team_moves_by_parent ON team_moves(new_parent_id, status);

-- One row per team that must accept a proposal, filled by whichever of its Managers accepts.
CREATE TABLE team_move_oks (
    move_id  INTEGER NOT NULL REFERENCES team_moves(id) ON DELETE CASCADE,
    team_id  INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    ok_by    INTEGER REFERENCES users(id),
    PRIMARY KEY (move_id, team_id)
) STRICT;

-- A goal (and everything beneath it) shared from its team with another team (T3, T4).
CREATE TABLE shares (
    id           INTEGER PRIMARY KEY,
    node_id      INTEGER NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    from_team    INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    to_team      INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    shared_by    INTEGER NOT NULL REFERENCES users(id),
    created_at   INTEGER NOT NULL,
    UNIQUE (node_id, to_team),
    CHECK (from_team != to_team)
) STRICT;
CREATE INDEX shares_by_to ON shares(to_team);
CREATE INDEX shares_by_from ON shares(from_team);

-- What happened to a team, for its members' Updates (P7). about_user: the person a removal was
-- about, who also hears of it after leaving.
CREATE TABLE team_events (
    id          INTEGER PRIMARY KEY,
    team_id     INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    actor_id    INTEGER REFERENCES users(id),
    about_user  INTEGER REFERENCES users(id),
    kind        TEXT    NOT NULL,
    detail      TEXT    NOT NULL DEFAULT '{}',
    at          INTEGER NOT NULL
) STRICT;
CREATE INDEX team_events_by_team ON team_events(team_id, at);
CREATE INDEX team_events_by_about ON team_events(about_user, at);

ALTER TABLE nodes ADD COLUMN team_id INTEGER REFERENCES teams(id);
ALTER TABLE nodes ADD COLUMN space_user_id INTEGER REFERENCES users(id);
CREATE INDEX nodes_by_team ON nodes(team_id);
CREATE INDEX nodes_by_space_user ON nodes(space_user_id);
CREATE INDEX events_by_node_time ON events(node_id, at);

-- Updates are read up to a time, not an event ID (event IDs never appear in pages, T23).
ALTER TABLE update_reads ADD COLUMN read_upto_at INTEGER NOT NULL DEFAULT 0;
UPDATE update_reads SET read_upto_at = COALESCE((SELECT at FROM events WHERE id = last_read_event_id), 0);

-- Set once the one-time upgrade to teams has run.
ALTER TABLE instance ADD COLUMN teams_upgraded_at INTEGER;

-- Sealed spaces (T2), enforced by the database too.
CREATE TRIGGER nodes_one_space_insert BEFORE INSERT ON nodes
WHEN (NEW.team_id IS NULL) = (NEW.space_user_id IS NULL)
BEGIN SELECT RAISE(ABORT, 'a goal or task lives in exactly one space'); END;

CREATE TRIGGER nodes_one_space_update BEFORE UPDATE OF team_id, space_user_id ON nodes
WHEN (NEW.team_id IS NULL) = (NEW.space_user_id IS NULL)
BEGIN SELECT RAISE(ABORT, 'a goal or task lives in exactly one space'); END;

CREATE TRIGGER node_parents_same_space BEFORE INSERT ON node_parents
WHEN NOT EXISTS (
    SELECT 1 FROM nodes c, nodes p
    WHERE c.id = NEW.child_id AND p.id = NEW.parent_id
      AND c.team_id IS p.team_id AND c.space_user_id IS p.space_user_id)
BEGIN SELECT RAISE(ABORT, 'links stay inside one space'); END;

CREATE TRIGGER dependencies_same_space BEFORE INSERT ON dependencies
WHEN NOT EXISTS (
    SELECT 1 FROM nodes a, nodes b
    WHERE a.id = NEW.node_id AND b.id = NEW.needs_id
      AND a.team_id IS b.team_id AND a.space_user_id IS b.space_user_id)
BEGIN SELECT RAISE(ABORT, 'needs stay inside one space'); END;

CREATE TRIGGER shares_from_own_team BEFORE INSERT ON shares
WHEN NOT EXISTS (SELECT 1 FROM nodes n WHERE n.id = NEW.node_id AND n.team_id = NEW.from_team)
BEGIN SELECT RAISE(ABORT, 'only a team''s own goals can be shared from it'); END;
