-- Add complete interval/calendar observations without relabelling kind1 bodies.
-- Keep all existing columns, rowids, limits, indices and trigger predicates.
-- Existing RESTRICT children remain enabled and must resolve at commit.
PRAGMA defer_foreign_keys = ON;
CREATE TABLE cycle_policies_v46_copy AS SELECT * FROM recurring_cycle_policies;
DROP TABLE recurring_cycle_policies;
-- Actual discovery-family policy/context is retained with an empty scoped cycle.
CREATE TABLE recurring_cycle_policies (
 cycle_id INTEGER PRIMARY KEY REFERENCES discovery_cycle_sources(cycle_id) ON DELETE RESTRICT,
 interest_id INTEGER NOT NULL,
 interest_revision INTEGER NOT NULL CHECK(interest_revision>0),
 purpose INTEGER NOT NULL CHECK(purpose IN(0,1)),
 item_limit INTEGER NOT NULL CHECK(item_limit BETWEEN 1 AND 4294967295),
 schema_version INTEGER NOT NULL DEFAULT 1 CHECK(schema_version IN(1,2)),
 payload BLOB NOT NULL CHECK(length(payload) BETWEEN 1 AND 8192),
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0),
 FOREIGN KEY(interest_id,interest_revision)
  REFERENCES recurring_interest_revisions(interest_id,revision) ON DELETE RESTRICT
) STRICT;
INSERT INTO recurring_cycle_policies(cycle_id,interest_id,interest_revision,purpose,item_limit,schema_version,payload,recorded_at)
 SELECT cycle_id,interest_id,interest_revision,purpose,item_limit,schema_version,payload,recorded_at
 FROM cycle_policies_v46_copy ORDER BY cycle_id;
-- A previously empty reserved policy can have no children yet. Verify the
-- complete copied rows as well as the deferred foreign keys before retiring it.
CREATE TABLE cycle_policies_v46_guard(verified INTEGER NOT NULL CHECK(verified=1)) STRICT;
INSERT INTO cycle_policies_v46_guard(verified)
 SELECT CASE WHEN EXISTS(SELECT * FROM cycle_policies_v46_copy EXCEPT SELECT * FROM recurring_cycle_policies)
  OR EXISTS(SELECT * FROM recurring_cycle_policies EXCEPT SELECT * FROM cycle_policies_v46_copy)
 THEN 0 ELSE 1 END;
DROP TABLE cycle_policies_v46_guard;
DROP TABLE cycle_policies_v46_copy;
CREATE INDEX recurring_cycle_policy_interest ON recurring_cycle_policies(interest_id,cycle_id);
CREATE UNIQUE INDEX recurring_cycle_initial_backfill ON recurring_cycle_policies(interest_id) WHERE purpose=1;
CREATE TRIGGER recurring_cycle_policy_insert BEFORE INSERT ON recurring_cycle_policies
WHEN EXISTS(SELECT 1 FROM recurring_cycle_policies WHERE cycle_id=NEW.cycle_id)
 OR NOT EXISTS(SELECT 1 FROM discovery_cycles c JOIN recurring_interests i
 ON i.principal_id=c.principal_id AND i.library_id=c.library_id
 JOIN recurring_interest_revisions r ON r.interest_id=i.id AND r.revision=NEW.interest_revision
 JOIN discovery_cycle_sources s ON s.cycle_id=c.id AND s.source_id=i.source_id
 WHERE c.id=NEW.cycle_id AND i.id=NEW.interest_id AND c.item_limit=NEW.item_limit
 AND c.admitted=0 AND c.closed=0 AND r.enabled=1
 AND r.revision=(SELECT max(revision) FROM recurring_interest_revisions WHERE interest_id=i.id))
 OR EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=NEW.cycle_id)
BEGIN SELECT RAISE(ABORT,'recurring cycle policy binding'); END;
CREATE TRIGGER recurring_cycle_policy_fixed BEFORE UPDATE ON recurring_cycle_policies
BEGIN SELECT RAISE(ABORT,'immutable recurring cycle policy'); END;
CREATE TRIGGER recurring_cycle_policy_retained BEFORE DELETE ON recurring_cycle_policies
BEGIN SELECT RAISE(ABORT,'retained recurring cycle policy'); END;
