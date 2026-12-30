-- Explicit existing-source decisions preserve original XML fields and custody.
CREATE TABLE recurring_opds12_identity_reviews (
 run_id INTEGER NOT NULL REFERENCES recurring_opds12_observations(run_id) ON DELETE RESTRICT,
 source_id INTEGER NOT NULL,
 revision INTEGER NOT NULL CHECK(revision>0),
 entry INTEGER NOT NULL CHECK(entry BETWEEN 1 AND 256),
 original_kind INTEGER NOT NULL CHECK(original_kind IN(1,2)),
 identity_id INTEGER NOT NULL REFERENCES catalogue_item_identities(id) ON DELETE RESTRICT,
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0),
 PRIMARY KEY(run_id,entry),
 FOREIGN KEY(source_id,revision) REFERENCES discovery_opds12_document_completions(source_id,revision) ON DELETE RESTRICT,
 FOREIGN KEY(source_id,identity_id) REFERENCES catalogue_source_items(source_id,identity_id) ON DELETE RESTRICT
) STRICT;
CREATE TRIGGER opds12_identity_review_insert BEFORE INSERT ON recurring_opds12_identity_reviews
WHEN EXISTS(SELECT 1 FROM recurring_opds12_identity_reviews WHERE run_id=NEW.run_id AND entry=NEW.entry)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds12_runs r JOIN recurring_opds12_observations o ON o.run_id=r.id
 JOIN recurring_opds12_observation_links a ON a.run_id=o.run_id AND a.generation=o.generation
 JOIN discovery_cycles d ON d.id=r.cycle_id
 JOIN discovery_sources s ON s.id=NEW.source_id
 JOIN catalogue_item_identities i ON i.id=NEW.identity_id
 JOIN catalogue_source_items p ON p.source_id=s.id AND p.identity_id=i.id
 JOIN discovery_opds12_documents document ON document.source_id=NEW.source_id AND document.revision=NEW.revision
 WHERE r.id=NEW.run_id AND r.phase=4 AND a.result_phase=4
 AND o.document_source=NEW.source_id AND o.document_revision=NEW.revision
 AND i.principal_id=d.principal_id AND i.library_id=d.library_id AND i.namespace_key=s.namespace_key
 AND NEW.entry<=document.entries
 AND NOT EXISTS(SELECT 1 FROM recurring_opds12_pages WHERE cycle_id=r.cycle_id))
BEGIN SELECT RAISE(ABORT,'original XML location and existing source identity required'); END;
CREATE TRIGGER opds12_reviewed_observation_complete BEFORE INSERT ON recurring_observations
WHEN EXISTS(SELECT 1 FROM recurring_opds12_pages p
 JOIN recurring_opds12_identity_reviews v ON v.run_id=p.run_id AND v.entry=NEW.ordinal
 JOIN catalogue_item_identities i ON i.id=v.identity_id
 WHERE p.cycle_id=NEW.cycle_id AND NEW.sequence=1
 AND (NEW.identity_id<>v.identity_id OR NEW.item_id<>i.item_id))
BEGIN SELECT RAISE(ABORT,'exact reviewed XML source identity required'); END;
CREATE TRIGGER opds12_identity_review_fixed BEFORE UPDATE ON recurring_opds12_identity_reviews
BEGIN SELECT RAISE(ABORT,'XML identity review immutable'); END;
CREATE TRIGGER opds12_identity_review_retained BEFORE DELETE ON recurring_opds12_identity_reviews
BEGIN SELECT RAISE(ABORT,'XML identity review retained'); END;
