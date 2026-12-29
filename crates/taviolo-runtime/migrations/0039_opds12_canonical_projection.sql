-- Complete original XML projection; no selected-link charge or provider exhaustion claim.
CREATE TABLE recurring_opds12_pages (
 cycle_id INTEGER PRIMARY KEY REFERENCES recurring_cycle_policies(cycle_id) ON DELETE RESTRICT,
 sequence INTEGER NOT NULL CHECK(sequence=1),
 interest_id INTEGER NOT NULL REFERENCES recurring_interests(id) ON DELETE RESTRICT,
 document_source INTEGER NOT NULL,
 document_revision INTEGER NOT NULL CHECK(document_revision>0),
 observation_count INTEGER NOT NULL CHECK(observation_count BETWEEN 0 AND 256),
 run_id INTEGER UNIQUE REFERENCES recurring_opds12_observations(run_id) ON DELETE RESTRICT,
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0),
 UNIQUE(cycle_id,sequence),
 UNIQUE(interest_id,document_source,document_revision),
 FOREIGN KEY(document_source,document_revision) REFERENCES discovery_opds12_document_completions(source_id,revision) ON DELETE RESTRICT,
 FOREIGN KEY(cycle_id,sequence) REFERENCES recurring_pages(cycle_id,sequence) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TABLE recurring_opds12_items (
 cycle_id INTEGER NOT NULL,
 sequence INTEGER NOT NULL CHECK(sequence=1),
 ordinal INTEGER NOT NULL CHECK(ordinal BETWEEN 1 AND 256),
 entry_kind INTEGER NOT NULL CHECK(entry_kind BETWEEN 0 AND 2),
 representation_count INTEGER NOT NULL CHECK(representation_count BETWEEN 0 AND 64),
 publication_status INTEGER NOT NULL CHECK(publication_status BETWEEN 0 AND 4),
 PRIMARY KEY(cycle_id,sequence,ordinal),
 FOREIGN KEY(cycle_id,sequence) REFERENCES recurring_opds12_pages(cycle_id,sequence) ON DELETE RESTRICT,
 FOREIGN KEY(cycle_id,sequence,ordinal) REFERENCES recurring_observations(cycle_id,sequence,ordinal) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER opds12_projection_insert BEFORE INSERT ON recurring_opds12_pages
WHEN EXISTS(SELECT 1 FROM recurring_opds12_pages WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM recurring_source_modes WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM recurring_opds2_modes WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM recurring_feed_runs WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM recurring_selections WHERE cycle_id=NEW.cycle_id)
 OR NOT EXISTS(SELECT 1 FROM discovery_cycles c JOIN discovery_cycle_sources b ON b.cycle_id=c.id
  JOIN recurring_cycle_policies p ON p.cycle_id=c.id
  JOIN discovery_opds12_documents d ON d.source_id=b.source_id
  WHERE c.id=NEW.cycle_id AND c.closed=0 AND c.admitted=0 AND p.interest_id=NEW.interest_id
  AND b.source_id=NEW.document_source AND d.revision=NEW.document_revision AND d.entries=NEW.observation_count)
 OR (NEW.run_id IS NULL AND EXISTS(SELECT 1 FROM recurring_opds12_runs WHERE cycle_id=NEW.cycle_id))
 OR (NEW.run_id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM recurring_opds12_runs r
  JOIN recurring_opds12_observations o ON o.run_id=r.id
  JOIN recurring_opds12_observation_links l ON l.run_id=o.run_id AND l.generation=o.generation
  JOIN discovery_opds12_documents d ON d.source_id=o.document_source AND d.revision=o.document_revision
  WHERE r.id=NEW.run_id AND r.cycle_id=NEW.cycle_id AND r.phase=4
  AND d.configuration_revision=r.configuration_revision
  AND o.document_source=NEW.document_source AND o.document_revision=NEW.document_revision))
BEGIN SELECT RAISE(ABORT,'complete original XML projection context required'); END;
CREATE TRIGGER opds12_projection_item_insert BEFORE INSERT ON recurring_opds12_items
WHEN EXISTS(SELECT 1 FROM recurring_opds12_items WHERE cycle_id=NEW.cycle_id AND sequence=NEW.sequence AND ordinal=NEW.ordinal)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds12_pages p WHERE p.cycle_id=NEW.cycle_id AND p.sequence=NEW.sequence AND NEW.ordinal<=p.observation_count)
BEGIN SELECT RAISE(ABORT,'original XML entry position required'); END;
CREATE TRIGGER opds12_projection_page_complete BEFORE INSERT ON recurring_pages
WHEN EXISTS(SELECT 1 FROM recurring_opds12_pages WHERE cycle_id=NEW.cycle_id)
 AND NOT EXISTS(SELECT 1 FROM recurring_opds12_pages p WHERE p.cycle_id=NEW.cycle_id AND p.sequence=NEW.sequence
 AND p.observation_count=NEW.observation_count
 AND (SELECT count(*) FROM recurring_opds12_items i WHERE i.cycle_id=p.cycle_id AND i.sequence=p.sequence)=p.observation_count)
BEGIN SELECT RAISE(ABORT,'complete original XML page companions required'); END;
CREATE TRIGGER opds12_projection_observation_complete BEFORE INSERT ON recurring_observations
WHEN EXISTS(SELECT 1 FROM recurring_opds12_pages WHERE cycle_id=NEW.cycle_id)
 AND NOT EXISTS(SELECT 1 FROM recurring_opds12_items i WHERE i.cycle_id=NEW.cycle_id AND i.sequence=NEW.sequence AND i.ordinal=NEW.ordinal
 AND ((i.publication_status=2 AND NEW.published_at IS NOT NULL) OR (i.publication_status IN(0,1,3,4) AND NEW.published_at IS NULL)))
BEGIN SELECT RAISE(ABORT,'original XML publication context required'); END;

DROP TRIGGER opds12_ownership_no_page;
CREATE TRIGGER opds12_ownership_no_page BEFORE INSERT ON discovery_pages
WHEN EXISTS(SELECT 1 FROM recurring_opds12_runs WHERE cycle_id=NEW.cycle_id)
 AND NOT EXISTS(SELECT 1 FROM recurring_opds12_pages p JOIN recurring_opds12_runs r ON r.id=p.run_id
 WHERE p.cycle_id=NEW.cycle_id AND p.sequence=NEW.sequence AND r.cycle_id=p.cycle_id AND r.phase=4
 AND (SELECT count(*) FROM recurring_opds12_items i WHERE i.cycle_id=p.cycle_id AND i.sequence=p.sequence)=p.observation_count)
BEGIN
 SELECT CASE WHEN EXISTS(SELECT 1 FROM recurring_opds12_runs r JOIN recurring_opds12_observations o ON o.run_id=r.id
  WHERE r.cycle_id=NEW.cycle_id AND r.phase=4)
 THEN RAISE(ABORT,'original completed XML projection required')
 ELSE RAISE(ABORT,'OPDS 1.2 ownership foundation has no completed observation') END;
END;
CREATE TRIGGER opds12_projection_no_legacy BEFORE INSERT ON recurring_source_modes
WHEN EXISTS(SELECT 1 FROM recurring_opds12_pages WHERE cycle_id=NEW.cycle_id)
BEGIN SELECT RAISE(ABORT,'original XML projection interface required'); END;
CREATE TRIGGER opds12_projection_no_json BEFORE INSERT ON recurring_opds2_modes
WHEN EXISTS(SELECT 1 FROM recurring_opds12_pages WHERE cycle_id=NEW.cycle_id)
BEGIN SELECT RAISE(ABORT,'original XML projection interface required'); END;
CREATE TRIGGER opds12_projection_no_capture BEFORE INSERT ON discovery_cycle_items
WHEN EXISTS(SELECT 1 FROM recurring_opds12_pages WHERE cycle_id=NEW.cycle_id)
BEGIN SELECT RAISE(ABORT,'original XML selected-link admission not installed'); END;
CREATE TRIGGER opds12_projection_no_charge BEFORE INSERT ON recurring_item_charges
WHEN EXISTS(SELECT 1 FROM recurring_opds12_pages WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM recurring_observations o JOIN recurring_opds12_items i
 ON i.cycle_id=o.cycle_id AND i.sequence=o.sequence AND i.ordinal=o.ordinal WHERE o.id=NEW.observation_id)
BEGIN SELECT RAISE(ABORT,'original XML selected-link admission not installed'); END;
CREATE TRIGGER opds12_projection_fixed BEFORE UPDATE ON recurring_opds12_pages BEGIN SELECT RAISE(ABORT,'original XML projection immutable'); END;
CREATE TRIGGER opds12_projection_retained BEFORE DELETE ON recurring_opds12_pages BEGIN SELECT RAISE(ABORT,'original XML projection retained'); END;
CREATE TRIGGER opds12_projection_item_fixed BEFORE UPDATE ON recurring_opds12_items BEGIN SELECT RAISE(ABORT,'original XML entry immutable'); END;
CREATE TRIGGER opds12_projection_item_retained BEFORE DELETE ON recurring_opds12_items BEGIN SELECT RAISE(ABORT,'original XML entry retained'); END;
