-- Original complete supplied root projections and exact selected-link charges.
-- This is not a managed HTTP result or a provider exhaustion assertion.
CREATE TABLE recurring_opds2_modes (
 cycle_id INTEGER PRIMARY KEY REFERENCES recurring_cycle_policies(cycle_id) ON DELETE RESTRICT,
 source_id INTEGER NOT NULL REFERENCES discovery_sources(id) ON DELETE RESTRICT,
 kind INTEGER NOT NULL CHECK(kind IN(0,1)),
 projected_cycle_id INTEGER UNIQUE,
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0),
 CHECK((kind=0 AND projected_cycle_id IS NOT NULL AND projected_cycle_id=cycle_id)
  OR (kind=1 AND projected_cycle_id IS NULL)),
 FOREIGN KEY(projected_cycle_id) REFERENCES recurring_opds2_pages(cycle_id)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TABLE recurring_opds2_pages (
 cycle_id INTEGER PRIMARY KEY REFERENCES recurring_opds2_modes(cycle_id) ON DELETE RESTRICT,
 sequence INTEGER NOT NULL CHECK(sequence=1),
 interest_id INTEGER NOT NULL REFERENCES recurring_interests(id) ON DELETE RESTRICT,
 catalog_source_id INTEGER NOT NULL,
 catalog_revision INTEGER NOT NULL CHECK(catalog_revision>0),
 observation_count INTEGER NOT NULL CHECK(observation_count BETWEEN 0 AND 256),
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0),
 UNIQUE(cycle_id,sequence),
 UNIQUE(interest_id,catalog_source_id,catalog_revision),
 FOREIGN KEY(catalog_source_id,catalog_revision) REFERENCES discovery_opds2_catalog_completions(source_id,revision) ON DELETE RESTRICT,
 FOREIGN KEY(cycle_id,sequence) REFERENCES recurring_pages(cycle_id,sequence)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TABLE recurring_opds2_items (
 cycle_id INTEGER NOT NULL,
 sequence INTEGER NOT NULL CHECK(sequence=1),
 ordinal INTEGER NOT NULL CHECK(ordinal BETWEEN 1 AND 256),
 representation_count INTEGER NOT NULL CHECK(representation_count BETWEEN 0 AND 64),
 publication_status INTEGER NOT NULL CHECK(publication_status BETWEEN 0 AND 4),
 PRIMARY KEY(cycle_id,sequence,ordinal),
 FOREIGN KEY(cycle_id,sequence) REFERENCES recurring_opds2_pages(cycle_id,sequence) ON DELETE RESTRICT,
 FOREIGN KEY(cycle_id,sequence,ordinal) REFERENCES recurring_observations(cycle_id,sequence,ordinal)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TABLE recurring_opds2_charges (
 interest_id INTEGER NOT NULL REFERENCES recurring_interests(id) ON DELETE RESTRICT,
 item_id INTEGER NOT NULL REFERENCES catalogue_items(id) ON DELETE RESTRICT,
 identity_id INTEGER NOT NULL REFERENCES catalogue_item_identities(id) ON DELETE RESTRICT,
 observation_id INTEGER NOT NULL REFERENCES recurring_observations(id) ON DELETE RESTRICT,
 cycle_id INTEGER NOT NULL REFERENCES recurring_opds2_modes(cycle_id) ON DELETE RESTRICT,
 job_id INTEGER NOT NULL UNIQUE REFERENCES acquisition_jobs(id) ON DELETE RESTRICT,
 source_cycle_id INTEGER NOT NULL,
 source_sequence INTEGER NOT NULL CHECK(source_sequence=1),
 source_ordinal INTEGER NOT NULL CHECK(source_ordinal BETWEEN 1 AND 256),
 representation_ordinal INTEGER NOT NULL CHECK(representation_ordinal BETWEEN 1 AND 64),
 PRIMARY KEY(interest_id,item_id),
 FOREIGN KEY(source_cycle_id,source_sequence,source_ordinal) REFERENCES recurring_opds2_items(cycle_id,sequence,ordinal) ON DELETE RESTRICT,
 FOREIGN KEY(interest_id,item_id) REFERENCES recurring_item_charges(interest_id,item_id)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER recurring_opds2_mode_insert BEFORE INSERT ON recurring_opds2_modes
WHEN EXISTS(SELECT 1 FROM recurring_opds2_modes WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM recurring_source_modes WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM recurring_feed_runs WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM recurring_selections WHERE cycle_id=NEW.cycle_id)
 OR NOT EXISTS(SELECT 1 FROM discovery_cycles c JOIN discovery_cycle_sources b ON b.cycle_id=c.id
  WHERE c.id=NEW.cycle_id AND c.closed=0 AND c.admitted=0 AND b.source_id=NEW.source_id)
BEGIN SELECT RAISE(ABORT,'OPDS2 requires empty open source cycle'); END;
CREATE TRIGGER recurring_opds2_legacy_mode_guard BEFORE INSERT ON recurring_source_modes
WHEN EXISTS(SELECT 1 FROM recurring_opds2_modes WHERE cycle_id=NEW.cycle_id)
BEGIN SELECT RAISE(ABORT,'OPDS2 source interface required'); END;
CREATE TRIGGER recurring_opds2_page_insert BEFORE INSERT ON recurring_opds2_pages
WHEN EXISTS(SELECT 1 FROM recurring_opds2_pages WHERE cycle_id=NEW.cycle_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds2_modes m JOIN recurring_cycle_policies p ON p.cycle_id=m.cycle_id
  JOIN discovery_opds2_catalogs c ON c.source_id=NEW.catalog_source_id AND c.revision=NEW.catalog_revision
  WHERE m.cycle_id=NEW.cycle_id AND m.kind=0 AND m.projected_cycle_id=NEW.cycle_id
  AND m.source_id=NEW.catalog_source_id AND p.interest_id=NEW.interest_id
  AND c.groups=0 AND c.root_publications=c.publications AND c.publications=NEW.observation_count)
BEGIN SELECT RAISE(ABORT,'complete unambiguous OPDS2 root required'); END;
CREATE TRIGGER recurring_opds2_item_insert BEFORE INSERT ON recurring_opds2_items
WHEN EXISTS(SELECT 1 FROM recurring_opds2_items WHERE cycle_id=NEW.cycle_id AND sequence=NEW.sequence AND ordinal=NEW.ordinal)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds2_pages p WHERE p.cycle_id=NEW.cycle_id
  AND p.sequence=NEW.sequence AND NEW.ordinal<=p.observation_count)
BEGIN SELECT RAISE(ABORT,'OPDS2 original item position'); END;
CREATE TRIGGER recurring_opds2_page_complete BEFORE INSERT ON recurring_pages
WHEN EXISTS(SELECT 1 FROM recurring_opds2_modes WHERE cycle_id=NEW.cycle_id)
 AND NOT EXISTS(SELECT 1 FROM recurring_opds2_pages p JOIN recurring_opds2_modes m ON m.cycle_id=p.cycle_id
  WHERE p.cycle_id=NEW.cycle_id AND p.sequence=NEW.sequence AND m.kind=0
  AND p.observation_count=NEW.observation_count
  AND (SELECT count(*) FROM recurring_opds2_items i WHERE i.cycle_id=p.cycle_id AND i.sequence=p.sequence)=p.observation_count)
BEGIN SELECT RAISE(ABORT,'complete OPDS2 page companions required'); END;
CREATE TRIGGER recurring_opds2_observation_complete BEFORE INSERT ON recurring_observations
WHEN EXISTS(SELECT 1 FROM recurring_opds2_modes WHERE cycle_id=NEW.cycle_id)
 AND NOT EXISTS(SELECT 1 FROM recurring_opds2_items i WHERE i.cycle_id=NEW.cycle_id AND i.sequence=NEW.sequence
  AND i.ordinal=NEW.ordinal AND ((i.publication_status=2 AND NEW.published_at IS NOT NULL)
   OR (i.publication_status IN(0,1,3,4) AND NEW.published_at IS NULL)))
BEGIN SELECT RAISE(ABORT,'complete OPDS2 original observation required'); END;
CREATE TRIGGER recurring_opds2_charge_insert BEFORE INSERT ON recurring_opds2_charges
WHEN EXISTS(SELECT 1 FROM recurring_opds2_charges WHERE (interest_id=NEW.interest_id AND item_id=NEW.item_id) OR job_id=NEW.job_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_cycle_policies p JOIN recurring_opds2_modes mode ON mode.cycle_id=p.cycle_id
  JOIN discovery_cycles cycle ON cycle.id=p.cycle_id JOIN acquisition_jobs job ON job.id=NEW.job_id
  JOIN recurring_observations o ON o.id=NEW.observation_id
  JOIN recurring_identity_heads h ON h.interest_id=o.interest_id AND h.identity_id=o.identity_id AND h.item_id=o.item_id AND h.observation_id=o.id
  JOIN recurring_opds2_items original ON original.cycle_id=o.cycle_id AND original.sequence=o.sequence AND original.ordinal=o.ordinal
  JOIN recurring_opds2_pages original_page ON original_page.cycle_id=original.cycle_id AND original_page.sequence=original.sequence
  JOIN discovery_cycle_sources source ON source.cycle_id=p.cycle_id
  WHERE p.cycle_id=NEW.cycle_id AND p.interest_id=NEW.interest_id AND original_page.interest_id=p.interest_id
  AND mode.source_id=original_page.catalog_source_id AND source.source_id=mode.source_id
  AND o.interest_id=NEW.interest_id AND o.item_id=NEW.item_id AND o.identity_id=NEW.identity_id AND o.eligibility=1
  AND o.cycle_id=NEW.source_cycle_id AND o.sequence=NEW.source_sequence AND o.ordinal=NEW.source_ordinal
  AND NEW.representation_ordinal<=original.representation_count
  AND job.principal_id=cycle.principal_id AND job.library_id=cycle.library_id)
BEGIN SELECT RAISE(ABORT,'OPDS2 original selected-link charge binding'); END;
CREATE TRIGGER recurring_opds2_charge_complete BEFORE INSERT ON recurring_item_charges
WHEN (EXISTS(SELECT 1 FROM recurring_opds2_modes WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM recurring_observations o JOIN recurring_opds2_items i ON i.cycle_id=o.cycle_id AND i.sequence=o.sequence AND i.ordinal=o.ordinal WHERE o.id=NEW.observation_id))
 AND NOT EXISTS(SELECT 1 FROM recurring_opds2_charges original WHERE original.interest_id=NEW.interest_id AND original.item_id=NEW.item_id
  AND original.identity_id=NEW.identity_id AND original.observation_id=NEW.observation_id
  AND original.cycle_id=NEW.cycle_id AND original.job_id=NEW.job_id)
BEGIN SELECT RAISE(ABORT,'complete OPDS2 original charge required'); END;
CREATE TRIGGER recurring_opds2_mode_immutable BEFORE UPDATE ON recurring_opds2_modes BEGIN SELECT RAISE(ABORT,'OPDS2 mode immutable'); END;
CREATE TRIGGER recurring_opds2_mode_retained BEFORE DELETE ON recurring_opds2_modes BEGIN SELECT RAISE(ABORT,'OPDS2 mode retained'); END;
CREATE TRIGGER recurring_opds2_page_immutable BEFORE UPDATE ON recurring_opds2_pages BEGIN SELECT RAISE(ABORT,'OPDS2 projection immutable'); END;
CREATE TRIGGER recurring_opds2_page_retained BEFORE DELETE ON recurring_opds2_pages BEGIN SELECT RAISE(ABORT,'OPDS2 projection retained'); END;
CREATE TRIGGER recurring_opds2_item_immutable BEFORE UPDATE ON recurring_opds2_items BEGIN SELECT RAISE(ABORT,'OPDS2 item immutable'); END;
CREATE TRIGGER recurring_opds2_item_retained BEFORE DELETE ON recurring_opds2_items BEGIN SELECT RAISE(ABORT,'OPDS2 item retained'); END;
CREATE TRIGGER recurring_opds2_charge_immutable BEFORE UPDATE ON recurring_opds2_charges BEGIN SELECT RAISE(ABORT,'OPDS2 charge immutable'); END;
CREATE TRIGGER recurring_opds2_charge_retained BEFORE DELETE ON recurring_opds2_charges BEGIN SELECT RAISE(ABORT,'OPDS2 charge retained'); END;
