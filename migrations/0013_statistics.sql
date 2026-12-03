-- Statistics for Administrators (ST1–ST8 in docs/spec.md).
--
-- Activity is kept by the hour, so the page can count days in UTC or in the viewer's time zone.
-- Hours are counted from 1970-01-01 00:00 UTC.

-- Who used fluxo in which hour (any signed-in page or API request); kept 25 months.
CREATE TABLE activity_hours (
    user_id  INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    hour     INTEGER NOT NULL,
    PRIMARY KEY (user_id, hour)
) STRICT, WITHOUT ROWID;
CREATE INDEX activity_hours_by_hour ON activity_hours(hour, user_id);

-- In which hours something changed in a team's space; kept 25 months, and kept when the team ends.
CREATE TABLE team_activity_hours (
    team_id  INTEGER NOT NULL,
    hour     INTEGER NOT NULL,
    PRIMARY KEY (team_id, hour)
) STRICT, WITHOUT ROWID;
CREATE INDEX team_activity_hours_by_hour ON team_activity_hours(hour, team_id);

-- Each team's members at the end of each UTC day; kept when the team ends.
CREATE TABLE team_days (
    day         INTEGER NOT NULL,   -- days from 1970-01-01
    team_id     INTEGER NOT NULL,
    created_at  INTEGER NOT NULL,
    members     INTEGER NOT NULL,
    PRIMARY KEY (day, team_id)
) STRICT, WITHOUT ROWID;

-- One-time steps done (the first catch-up's backfill).
CREATE TABLE stats_marks (
    name  TEXT    PRIMARY KEY,
    at    INTEGER NOT NULL
) STRICT;
