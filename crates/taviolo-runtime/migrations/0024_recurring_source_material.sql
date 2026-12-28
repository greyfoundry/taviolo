-- Complete source-private material accompanies canonical observations in one transaction.
CREATE TABLE recurring_source_modes (
 cycle_id INTEGER PRIMARY KEY REFERENCES recurring_cycle_policies(cycle_id) ON DELETE RESTRICT,
 state_id INTEGER NOT NULL DEFAULT 1 CHECK(state_id=1) REFERENCES acquisition_state(id) ON DELETE RESTRICT,
 adapter_tag TEXT NOT NULL CHECK(length(CAST(adapter_tag AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(adapter_tag AS BLOB))=length(adapter_tag) AND adapter_tag NOT GLOB '*[^A-Za-z0-9._/-]*'),
 created_at INTEGER NOT NULL CHECK(created_at>=0)
) STRICT;
CREATE TABLE recurring_source_pages (
 cycle_id INTEGER NOT NULL REFERENCES recurring_source_modes(cycle_id) ON DELETE RESTRICT,
 sequence INTEGER NOT NULL CHECK(sequence>0),
 observation_count INTEGER NOT NULL CHECK(observation_count BETWEEN 0 AND 256),
 has_continuation INTEGER NOT NULL CHECK(has_continuation IN(0,1)),
 body BLOB NOT NULL CHECK(typeof(body)='blob' AND length(body) BETWEEN 41 AND 32808),
 PRIMARY KEY(cycle_id,sequence),
 FOREIGN KEY(cycle_id,sequence) REFERENCES recurring_pages(cycle_id,sequence)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TABLE recurring_source_items (
 cycle_id INTEGER NOT NULL,
 sequence INTEGER NOT NULL CHECK(sequence>0),
 ordinal INTEGER NOT NULL CHECK(ordinal BETWEEN 1 AND 256),
 representation_count INTEGER NOT NULL CHECK(representation_count BETWEEN 0 AND 16),
 publication_status INTEGER NOT NULL CHECK(publication_status IN(0,1,2,3)),
 body BLOB NOT NULL CHECK(typeof(body)='blob' AND length(body) BETWEEN 41 AND 32808),
 PRIMARY KEY(cycle_id,sequence,ordinal),
 FOREIGN KEY(cycle_id,sequence) REFERENCES recurring_source_pages(cycle_id,sequence) ON DELETE RESTRICT,
 FOREIGN KEY(cycle_id,sequence,ordinal) REFERENCES recurring_observations(cycle_id,sequence,ordinal)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER recurring_source_mode_empty BEFORE INSERT ON recurring_source_modes
WHEN NOT EXISTS(SELECT 1 FROM discovery_cycles c WHERE c.id=NEW.cycle_id AND c.closed=0 AND c.admitted=0)
 OR EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM recurring_selections WHERE cycle_id=NEW.cycle_id)
BEGIN SELECT RAISE(ABORT,'source mode requires an empty open policy cycle'); END;
CREATE TRIGGER recurring_source_page_complete BEFORE INSERT ON recurring_pages
WHEN EXISTS(SELECT 1 FROM recurring_source_modes WHERE cycle_id=NEW.cycle_id)
 AND NOT EXISTS(SELECT 1 FROM recurring_source_pages p WHERE p.cycle_id=NEW.cycle_id
  AND p.sequence=NEW.sequence AND p.observation_count=NEW.observation_count
  AND (SELECT count(*) FROM recurring_source_items i WHERE i.cycle_id=p.cycle_id AND i.sequence=p.sequence)=p.observation_count)
BEGIN SELECT RAISE(ABORT,'complete source page material required'); END;
CREATE TRIGGER recurring_source_observation_complete BEFORE INSERT ON recurring_observations
WHEN EXISTS(SELECT 1 FROM recurring_source_modes WHERE cycle_id=NEW.cycle_id)
 AND NOT EXISTS(SELECT 1 FROM recurring_source_items i WHERE i.cycle_id=NEW.cycle_id AND i.sequence=NEW.sequence
  AND i.ordinal=NEW.ordinal AND ((i.publication_status=2 AND NEW.published_at IS NOT NULL)
   OR (i.publication_status IN(0,1,3) AND NEW.published_at IS NULL)))
BEGIN SELECT RAISE(ABORT,'complete source observation material required'); END;
CREATE TRIGGER recurring_source_item_range BEFORE INSERT ON recurring_source_items
WHEN NOT EXISTS(SELECT 1 FROM recurring_source_pages p WHERE p.cycle_id=NEW.cycle_id AND p.sequence=NEW.sequence AND NEW.ordinal<=p.observation_count)
BEGIN SELECT RAISE(ABORT,'source observation outside declared page'); END;
CREATE TRIGGER recurring_source_mode_immutable BEFORE UPDATE ON recurring_source_modes BEGIN SELECT RAISE(ABORT,'source mode immutable'); END;
CREATE TRIGGER recurring_source_mode_retained BEFORE DELETE ON recurring_source_modes BEGIN SELECT RAISE(ABORT,'source mode retained'); END;
CREATE TRIGGER recurring_source_mode_no_replace BEFORE INSERT ON recurring_source_modes
WHEN EXISTS(SELECT 1 FROM recurring_source_modes WHERE cycle_id=NEW.cycle_id)
BEGIN SELECT RAISE(ABORT,'source mode not replaceable'); END;
CREATE TRIGGER recurring_source_page_immutable BEFORE UPDATE ON recurring_source_pages BEGIN SELECT RAISE(ABORT,'source material immutable'); END;
CREATE TRIGGER recurring_source_page_retained BEFORE DELETE ON recurring_source_pages BEGIN SELECT RAISE(ABORT,'source material retained'); END;
CREATE TRIGGER recurring_source_page_no_replace BEFORE INSERT ON recurring_source_pages
WHEN EXISTS(SELECT 1 FROM recurring_source_pages WHERE cycle_id=NEW.cycle_id AND sequence=NEW.sequence)
BEGIN SELECT RAISE(ABORT,'source material not replaceable'); END;
CREATE TRIGGER recurring_source_item_immutable BEFORE UPDATE ON recurring_source_items BEGIN SELECT RAISE(ABORT,'source item material immutable'); END;
CREATE TRIGGER recurring_source_item_retained BEFORE DELETE ON recurring_source_items BEGIN SELECT RAISE(ABORT,'source item material retained'); END;
CREATE TRIGGER recurring_source_item_no_replace BEFORE INSERT ON recurring_source_items
WHEN EXISTS(SELECT 1 FROM recurring_source_items WHERE cycle_id=NEW.cycle_id AND sequence=NEW.sequence AND ordinal=NEW.ordinal)
BEGIN SELECT RAISE(ABORT,'source item material not replaceable'); END;

-- Companion precedes the canonical charge in the same held transaction.
CREATE TABLE recurring_source_charges (
 interest_id INTEGER NOT NULL REFERENCES recurring_interests(id) ON DELETE RESTRICT,
 item_id INTEGER NOT NULL REFERENCES catalogue_items(id) ON DELETE RESTRICT,
 identity_id INTEGER NOT NULL REFERENCES catalogue_item_identities(id) ON DELETE RESTRICT,
 observation_id INTEGER NOT NULL REFERENCES recurring_observations(id) ON DELETE RESTRICT,
 cycle_id INTEGER NOT NULL REFERENCES recurring_source_modes(cycle_id) ON DELETE RESTRICT,
 job_id INTEGER NOT NULL UNIQUE REFERENCES acquisition_jobs(id) ON DELETE RESTRICT,
 source_cycle_id INTEGER NOT NULL,
 source_sequence INTEGER NOT NULL CHECK(source_sequence>0),
 source_ordinal INTEGER NOT NULL CHECK(source_ordinal BETWEEN 1 AND 256),
 representation_ordinal INTEGER NOT NULL CHECK(representation_ordinal BETWEEN 1 AND 16),
 PRIMARY KEY(interest_id,item_id),
 FOREIGN KEY(source_cycle_id,source_sequence,source_ordinal)
 REFERENCES recurring_source_items(cycle_id,sequence,ordinal) ON DELETE RESTRICT,
 FOREIGN KEY(interest_id,item_id) REFERENCES recurring_item_charges(interest_id,item_id)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER recurring_source_charge_insert BEFORE INSERT ON recurring_source_charges
WHEN EXISTS(SELECT 1 FROM recurring_source_charges WHERE
 (interest_id=NEW.interest_id AND item_id=NEW.item_id) OR job_id=NEW.job_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_cycle_policies p
 JOIN recurring_source_modes mode ON mode.cycle_id=p.cycle_id
 JOIN discovery_cycles cycle ON cycle.id=p.cycle_id
 JOIN acquisition_jobs job ON job.id=NEW.job_id
 JOIN recurring_observations o ON o.id=NEW.observation_id
 JOIN recurring_identity_heads h ON h.interest_id=o.interest_id AND h.identity_id=o.identity_id
  AND h.item_id=o.item_id AND h.observation_id=o.id
 JOIN recurring_source_items material ON material.cycle_id=o.cycle_id
  AND material.sequence=o.sequence AND material.ordinal=o.ordinal
 JOIN recurring_source_modes original ON original.cycle_id=o.cycle_id
 JOIN recurring_cycle_policies original_policy ON original_policy.cycle_id=o.cycle_id
 JOIN discovery_cycle_sources source ON source.cycle_id=p.cycle_id
 JOIN discovery_cycle_sources original_source ON original_source.cycle_id=o.cycle_id
 WHERE p.cycle_id=NEW.cycle_id AND p.interest_id=NEW.interest_id
 AND o.interest_id=NEW.interest_id AND o.item_id=NEW.item_id AND o.identity_id=NEW.identity_id
 AND o.cycle_id=NEW.source_cycle_id AND o.sequence=NEW.source_sequence AND o.ordinal=NEW.source_ordinal
 AND o.eligibility=1 AND NEW.representation_ordinal<=material.representation_count
 AND original_policy.interest_id=p.interest_id AND source.source_id=original_source.source_id
 AND mode.adapter_tag=original.adapter_tag
 AND job.principal_id=cycle.principal_id AND job.library_id=cycle.library_id)
BEGIN SELECT RAISE(ABORT,'source representation charge binding'); END;
CREATE TRIGGER recurring_source_charge_complete BEFORE INSERT ON recurring_item_charges
WHEN EXISTS(SELECT 1 FROM recurring_source_modes WHERE cycle_id=NEW.cycle_id)
 AND NOT EXISTS(SELECT 1 FROM recurring_source_charges source
 WHERE source.interest_id=NEW.interest_id AND source.item_id=NEW.item_id
 AND source.identity_id=NEW.identity_id AND source.observation_id=NEW.observation_id
 AND source.cycle_id=NEW.cycle_id AND source.job_id=NEW.job_id)
BEGIN SELECT RAISE(ABORT,'complete source charge required'); END;
CREATE TRIGGER recurring_source_charge_immutable BEFORE UPDATE ON recurring_source_charges
BEGIN SELECT RAISE(ABORT,'source charge immutable'); END;
CREATE TRIGGER recurring_source_charge_retained BEFORE DELETE ON recurring_source_charges
BEGIN SELECT RAISE(ABORT,'source charge retained'); END;
