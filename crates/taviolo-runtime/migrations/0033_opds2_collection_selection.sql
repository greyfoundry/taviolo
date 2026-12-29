-- Explicit locations in one immutable, fully retained owned OPDS2 catalog.
-- Ordinals locate original collections; they are never provider/canonical identities.
CREATE TABLE discovery_opds2_collection_maps (
 source_id INTEGER NOT NULL,
 revision INTEGER NOT NULL CHECK(revision>0),
 PRIMARY KEY(source_id,revision),
 FOREIGN KEY(source_id,revision) REFERENCES discovery_opds2_catalog_completions(source_id,revision) ON DELETE RESTRICT,
 FOREIGN KEY(source_id,revision) REFERENCES discovery_opds2_collection_map_completions(source_id,revision) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TABLE discovery_opds2_collection_members (
 source_id INTEGER NOT NULL,
 revision INTEGER NOT NULL,
 ordinal INTEGER NOT NULL CHECK(ordinal BETWEEN 0 AND 64),
 publication_count INTEGER NOT NULL CHECK(publication_count BETWEEN 0 AND 256),
 PRIMARY KEY(source_id,revision,ordinal),
 FOREIGN KEY(source_id,revision) REFERENCES discovery_opds2_collection_maps(source_id,revision) ON DELETE RESTRICT
) STRICT;
CREATE TABLE discovery_opds2_collection_map_completions (
 source_id INTEGER NOT NULL,
 revision INTEGER NOT NULL,
 PRIMARY KEY(source_id,revision),
 FOREIGN KEY(source_id,revision) REFERENCES discovery_opds2_collection_maps(source_id,revision) ON DELETE RESTRICT
) STRICT;
CREATE TABLE recurring_opds2_collection_selections (
 cycle_id INTEGER PRIMARY KEY,
 run_id INTEGER NOT NULL UNIQUE REFERENCES recurring_opds2_observations(run_id) ON DELETE RESTRICT,
 source_id INTEGER NOT NULL,
 revision INTEGER NOT NULL,
 ordinal INTEGER NOT NULL CHECK(ordinal BETWEEN 0 AND 64),
 FOREIGN KEY(source_id,revision,ordinal) REFERENCES discovery_opds2_collection_members(source_id,revision,ordinal) ON DELETE RESTRICT,
 FOREIGN KEY(source_id,revision) REFERENCES discovery_opds2_collection_map_completions(source_id,revision) ON DELETE RESTRICT,
 FOREIGN KEY(cycle_id) REFERENCES recurring_opds2_pages(cycle_id) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER opds2_collection_map_insert BEFORE INSERT ON discovery_opds2_collection_maps
WHEN EXISTS(SELECT 1 FROM discovery_opds2_collection_maps WHERE source_id=NEW.source_id AND revision=NEW.revision)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds2_observations o JOIN recurring_opds2_runs r ON r.id=o.run_id
 JOIN recurring_opds2_observation_links a ON a.run_id=o.run_id
 WHERE o.catalog_source=NEW.source_id AND o.catalog_revision=NEW.revision AND r.phase=4 AND r.mode=0 AND a.result_phase=4)
BEGIN SELECT RAISE(ABORT,'original completed owned OPDS2 catalog required'); END;
CREATE TRIGGER opds2_collection_member_insert BEFORE INSERT ON discovery_opds2_collection_members
WHEN EXISTS(SELECT 1 FROM discovery_opds2_collection_members WHERE source_id=NEW.source_id AND revision=NEW.revision AND ordinal=NEW.ordinal)
 OR EXISTS(SELECT 1 FROM discovery_opds2_collection_map_completions WHERE source_id=NEW.source_id AND revision=NEW.revision)
 OR NOT EXISTS(SELECT 1 FROM discovery_opds2_catalogs c JOIN discovery_opds2_collection_maps m ON m.source_id=c.source_id AND m.revision=c.revision
 WHERE c.source_id=NEW.source_id AND c.revision=NEW.revision AND NEW.ordinal<=c.groups
 AND (NEW.ordinal<>0 OR NEW.publication_count=c.root_publications))
BEGIN SELECT RAISE(ABORT,'original OPDS2 collection position'); END;
CREATE TRIGGER opds2_collection_map_complete BEFORE INSERT ON discovery_opds2_collection_map_completions
WHEN EXISTS(SELECT 1 FROM discovery_opds2_collection_map_completions WHERE source_id=NEW.source_id AND revision=NEW.revision)
 OR NOT EXISTS(SELECT 1 FROM discovery_opds2_catalogs c JOIN discovery_opds2_collection_maps m ON m.source_id=c.source_id AND m.revision=c.revision
 WHERE c.source_id=NEW.source_id AND c.revision=NEW.revision
 AND (SELECT count(*) FROM discovery_opds2_collection_members i WHERE i.source_id=c.source_id AND i.revision=c.revision)=c.groups+1
 AND (SELECT sum(publication_count) FROM discovery_opds2_collection_members i WHERE i.source_id=c.source_id AND i.revision=c.revision)=c.publications)
BEGIN SELECT RAISE(ABORT,'complete original OPDS2 collection map required'); END;
CREATE TRIGGER opds2_collection_selection_insert BEFORE INSERT ON recurring_opds2_collection_selections
WHEN EXISTS(SELECT 1 FROM recurring_opds2_collection_selections WHERE cycle_id=NEW.cycle_id OR run_id=NEW.run_id)
 OR EXISTS(SELECT 1 FROM recurring_opds2_pages WHERE cycle_id=NEW.cycle_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds2_runs r JOIN recurring_opds2_observations o ON o.run_id=r.id
 JOIN recurring_opds2_observation_links a ON a.run_id=r.id
 WHERE r.id=NEW.run_id AND r.cycle_id=NEW.cycle_id AND r.phase=4 AND r.mode=0 AND a.result_phase=4
 AND o.catalog_source=NEW.source_id AND o.catalog_revision=NEW.revision)
BEGIN SELECT RAISE(ABORT,'original owned OPDS2 collection selection required'); END;
-- Preserve the published root rule. The additional branch requires the new
-- immutable selection, complete map and original completed observation.
DROP TRIGGER recurring_opds2_page_insert;
CREATE TRIGGER recurring_opds2_page_insert BEFORE INSERT ON recurring_opds2_pages
WHEN EXISTS(SELECT 1 FROM recurring_opds2_pages WHERE cycle_id=NEW.cycle_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds2_modes m JOIN recurring_cycle_policies p ON p.cycle_id=m.cycle_id
 JOIN discovery_opds2_catalogs c ON c.source_id=NEW.catalog_source_id AND c.revision=NEW.catalog_revision
 WHERE m.cycle_id=NEW.cycle_id AND m.kind=0 AND m.projected_cycle_id=NEW.cycle_id
 AND m.source_id=NEW.catalog_source_id AND p.interest_id=NEW.interest_id
 AND ((NOT EXISTS(SELECT 1 FROM recurring_opds2_collection_selections WHERE cycle_id=NEW.cycle_id)
 AND c.groups=0 AND c.root_publications=c.publications AND c.publications=NEW.observation_count)
 OR EXISTS(SELECT 1 FROM recurring_opds2_collection_selections s
 JOIN discovery_opds2_collection_map_completions a ON a.source_id=s.source_id AND a.revision=s.revision
 JOIN discovery_opds2_collection_members i ON i.source_id=s.source_id AND i.revision=s.revision AND i.ordinal=s.ordinal
 JOIN recurring_opds2_observations o ON o.run_id=s.run_id
 JOIN recurring_opds2_runs r ON r.id=o.run_id
 WHERE s.cycle_id=NEW.cycle_id AND s.source_id=c.source_id AND s.revision=c.revision
 AND i.publication_count=NEW.observation_count AND o.catalog_source=c.source_id AND o.catalog_revision=c.revision
 AND r.cycle_id=NEW.cycle_id AND r.phase=4 AND r.mode=0)))
BEGIN SELECT RAISE(ABORT,'complete original OPDS2 collection required'); END;
CREATE TRIGGER opds2_collection_map_fixed BEFORE UPDATE ON discovery_opds2_collection_maps BEGIN SELECT RAISE(ABORT,'OPDS2 collection map immutable'); END;
CREATE TRIGGER opds2_collection_map_retained BEFORE DELETE ON discovery_opds2_collection_maps BEGIN SELECT RAISE(ABORT,'OPDS2 collection map retained'); END;
CREATE TRIGGER opds2_collection_member_fixed BEFORE UPDATE ON discovery_opds2_collection_members BEGIN SELECT RAISE(ABORT,'OPDS2 collection member immutable'); END;
CREATE TRIGGER opds2_collection_member_retained BEFORE DELETE ON discovery_opds2_collection_members BEGIN SELECT RAISE(ABORT,'OPDS2 collection member retained'); END;
CREATE TRIGGER opds2_collection_completion_fixed BEFORE UPDATE ON discovery_opds2_collection_map_completions BEGIN SELECT RAISE(ABORT,'OPDS2 collection completion immutable'); END;
CREATE TRIGGER opds2_collection_completion_retained BEFORE DELETE ON discovery_opds2_collection_map_completions BEGIN SELECT RAISE(ABORT,'OPDS2 collection completion retained'); END;
CREATE TRIGGER opds2_collection_selection_fixed BEFORE UPDATE ON recurring_opds2_collection_selections BEGIN SELECT RAISE(ABORT,'OPDS2 collection selection immutable'); END;
CREATE TRIGGER opds2_collection_selection_retained BEFORE DELETE ON recurring_opds2_collection_selections BEGIN SELECT RAISE(ABORT,'OPDS2 collection selection retained'); END;
