-- Policies can be inherited from the team above, row by row (one bit per relation, as in share_in
-- etc.), and the "accept each share" setting too. An inherited row takes the parent's effective
-- value; a team with no parent uses its own values. Existing teams keep their own policies.
ALTER TABLE teams ADD COLUMN inherit_rows INTEGER NOT NULL DEFAULT 0 CHECK (inherit_rows BETWEEN 0 AND 63);
ALTER TABLE teams ADD COLUMN inherit_accept INTEGER NOT NULL DEFAULT 0;
