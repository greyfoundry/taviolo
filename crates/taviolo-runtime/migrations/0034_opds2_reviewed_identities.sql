-- Host-reviewed existing source identities. Original catalog bytes/identity states stay original.
CREATE TABLE recurring_opds2_identity_reviews (
 run_id INTEGER NOT NULL REFERENCES recurring_opds2_observations(run_id) ON DELETE RESTRICT,
 source_id INTEGER NOT NULL,
 revision INTEGER NOT NULL CHECK(revision>0),
 collection INTEGER NOT NULL CHECK(collection BETWEEN 0 AND 64),
 publication INTEGER NOT NULL CHECK(publication BETWEEN 1 AND 256),
 original_kind INTEGER NOT NULL CHECK(original_kind IN(1,2)),
 identity_id INTEGER NOT NULL REFERENCES catalogue_item_identities(id) ON DELETE RESTRICT,
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0),
 PRIMARY KEY(run_id,collection,publication),
 FOREIGN KEY(source_id,revision,collection) REFERENCES discovery_opds2_collection_members(source_id,revision,ordinal) ON DELETE RESTRICT,
 FOREIGN KEY(source_id,revision) REFERENCES discovery_opds2_collection_map_completions(source_id,revision) ON DELETE RESTRICT,
 FOREIGN KEY(source_id,identity_id) REFERENCES catalogue_source_items(source_id,identity_id) ON DELETE RESTRICT
) STRICT;
CREATE TRIGGER opds2_identity_review_insert BEFORE INSERT ON recurring_opds2_identity_reviews
WHEN EXISTS(SELECT 1 FROM recurring_opds2_identity_reviews WHERE run_id=NEW.run_id AND collection=NEW.collection AND publication=NEW.publication)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds2_runs r JOIN recurring_opds2_observations o ON o.run_id=r.id
 JOIN recurring_opds2_observation_links a ON a.run_id=o.run_id
 JOIN discovery_cycles d ON d.id=r.cycle_id
 JOIN discovery_sources s ON s.id=NEW.source_id
 JOIN catalogue_item_identities i ON i.id=NEW.identity_id
 JOIN catalogue_source_items p ON p.source_id=s.id AND p.identity_id=i.id
 JOIN discovery_opds2_collection_members m ON m.source_id=NEW.source_id AND m.revision=NEW.revision AND m.ordinal=NEW.collection
 WHERE r.id=NEW.run_id AND r.mode=0 AND r.phase=4 AND a.result_phase=4
 AND o.catalog_source=NEW.source_id AND o.catalog_revision=NEW.revision
 AND i.principal_id=d.principal_id AND i.library_id=d.library_id AND i.namespace_key=s.namespace_key
 AND NEW.publication<=m.publication_count
 AND NOT EXISTS(SELECT 1 FROM recurring_opds2_pages WHERE cycle_id=r.cycle_id))
BEGIN SELECT RAISE(ABORT,'original owned location and existing source identity required'); END;
-- The canonical acknowledgement must use the exact reviewed identity for this original location.
-- Original identifiers retain their existing branch when there is no review decision.
CREATE TRIGGER opds2_reviewed_observation_complete BEFORE INSERT ON recurring_observations
WHEN EXISTS(SELECT 1 FROM recurring_opds2_collection_selections s
 JOIN recurring_opds2_identity_reviews v ON v.run_id=s.run_id AND v.collection=s.ordinal AND v.publication=NEW.ordinal
 JOIN catalogue_item_identities i ON i.id=v.identity_id
 WHERE s.cycle_id=NEW.cycle_id AND NEW.sequence=1
 AND (NEW.identity_id<>v.identity_id OR NEW.item_id<>i.item_id))
BEGIN SELECT RAISE(ABORT,'exact reviewed OPDS2 source identity required'); END;
CREATE TRIGGER opds2_identity_review_fixed BEFORE UPDATE ON recurring_opds2_identity_reviews BEGIN SELECT RAISE(ABORT,'OPDS2 identity review immutable'); END;
CREATE TRIGGER opds2_identity_review_retained BEFORE DELETE ON recurring_opds2_identity_reviews BEGIN SELECT RAISE(ABORT,'OPDS2 identity review retained'); END;
