-- Pin selected stable identity/provenance before a cycle admits any work.
CREATE TABLE discovery_cycle_sources (
 cycle_id INTEGER PRIMARY KEY REFERENCES discovery_cycles(id) ON DELETE RESTRICT CHECK(cycle_id>0),
 source_id INTEGER NOT NULL REFERENCES discovery_sources(id) ON DELETE RESTRICT CHECK(source_id>0),
 alias_id INTEGER,
 alias_revision INTEGER,
 bound_at INTEGER NOT NULL CHECK(bound_at>=0),
 CHECK((alias_id IS NULL AND alias_revision IS NULL) OR
  (alias_id IS NOT NULL AND alias_id>0 AND alias_revision IS NOT NULL AND alias_revision>0)),
 FOREIGN KEY(alias_id,alias_revision) REFERENCES discovery_source_alias_revisions(alias_id,revision) ON DELETE RESTRICT
) STRICT;
CREATE TRIGGER discovery_cycle_source_insert BEFORE INSERT ON discovery_cycle_sources
WHEN EXISTS(SELECT 1 FROM discovery_cycle_sources WHERE cycle_id=NEW.cycle_id)
 OR NOT EXISTS(SELECT 1 FROM discovery_cycles c JOIN discovery_sources s
 ON s.principal_id=c.principal_id AND s.library_id=c.library_id
 WHERE c.id=NEW.cycle_id AND s.id=NEW.source_id AND c.admitted=0 AND c.closed=0
 AND (NEW.alias_id IS NULL OR EXISTS(SELECT 1 FROM discovery_source_aliases a
 JOIN discovery_source_alias_revisions r ON r.alias_id=a.id
 WHERE a.id=NEW.alias_id AND r.revision=NEW.alias_revision AND r.target_source_id=s.id
 AND a.principal_id=s.principal_id AND a.library_id=s.library_id AND a.namespace_key=s.namespace_key)))
BEGIN SELECT RAISE(ABORT,'cycle source binding'); END;
CREATE TRIGGER discovery_cycle_source_fixed BEFORE UPDATE ON discovery_cycle_sources
BEGIN SELECT RAISE(ABORT,'immutable cycle source'); END;
CREATE TRIGGER discovery_cycle_source_retained BEFORE DELETE ON discovery_cycle_sources
BEGIN SELECT RAISE(ABORT,'retained cycle source'); END;
