-- Shares no longer wait for the receiving team to accept them (docs/teams.md P4): any member could
-- accept, so the step protected nothing. A share takes effect when it's made, if both teams'
-- policies allow it, and either team can stop it. Shares that were waiting take effect now, as
-- their sharers asked. The "accept each share" setting goes, inherited or not.
--
-- Inherited is the default for every team (P19): each row of a policy follows the team above until
-- a member unticks it. Existing teams switch to inheriting; a team with no parent keeps using its
-- own values. Shares the new policies don't allow end when the server starts (lib.rs, migrate).

-- Updates about offering, accepting and declining shares describe a step that no longer exists.
DELETE FROM team_events WHERE kind IN ('share_offered', 'share_accepted', 'share_declined');

ALTER TABLE teams DROP COLUMN share_in_accept;
ALTER TABLE teams DROP COLUMN inherit_accept;
UPDATE teams SET inherit_rows = 63;

CREATE TABLE shares_new (
    id           INTEGER PRIMARY KEY,
    node_id      INTEGER NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    from_team    INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    to_team      INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
    shared_by    INTEGER NOT NULL REFERENCES users(id),
    created_at   INTEGER NOT NULL,
    UNIQUE (node_id, to_team),
    CHECK (from_team != to_team)
) STRICT;
INSERT INTO shares_new (id, node_id, from_team, to_team, shared_by, created_at)
    SELECT id, node_id, from_team, to_team, shared_by, created_at FROM shares;
DROP TABLE shares;
ALTER TABLE shares_new RENAME TO shares;
CREATE INDEX shares_by_to ON shares(to_team);
CREATE INDEX shares_by_from ON shares(from_team);

CREATE TRIGGER shares_from_own_team BEFORE INSERT ON shares
WHEN NOT EXISTS (SELECT 1 FROM nodes n WHERE n.id = NEW.node_id AND n.team_id = NEW.from_team)
BEGIN SELECT RAISE(ABORT, 'only a team''s own goals can be shared from it'); END;
