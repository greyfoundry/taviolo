-- Exact selected original XML links join the sole canonical charge and HTTP job.
-- No worker, pending-drain mode, transfer guarantee or provider permission is inferred.
CREATE TABLE recurring_opds12_charges (
 interest_id INTEGER NOT NULL REFERENCES recurring_interests(id) ON DELETE RESTRICT,
 item_id INTEGER NOT NULL REFERENCES catalogue_items(id) ON DELETE RESTRICT,
 identity_id INTEGER NOT NULL REFERENCES catalogue_item_identities(id) ON DELETE RESTRICT,
 observation_id INTEGER NOT NULL REFERENCES recurring_observations(id) ON DELETE RESTRICT,
 cycle_id INTEGER NOT NULL REFERENCES recurring_opds12_pages(cycle_id) ON DELETE RESTRICT,
 job_id INTEGER NOT NULL UNIQUE REFERENCES acquisition_jobs(id) ON DELETE RESTRICT,
 source_cycle_id INTEGER NOT NULL CHECK(source_cycle_id=cycle_id),
 source_sequence INTEGER NOT NULL CHECK(source_sequence=1),
 source_ordinal INTEGER NOT NULL CHECK(source_ordinal BETWEEN 1 AND 256),
 representation_ordinal INTEGER NOT NULL CHECK(representation_ordinal BETWEEN 1 AND 64),
 PRIMARY KEY(interest_id,item_id),
 FOREIGN KEY(source_cycle_id,source_sequence,source_ordinal) REFERENCES recurring_opds12_items(cycle_id,sequence,ordinal) ON DELETE RESTRICT,
 FOREIGN KEY(interest_id,item_id) REFERENCES recurring_item_charges(interest_id,item_id)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER recurring_opds12_charge_insert BEFORE INSERT ON recurring_opds12_charges
WHEN EXISTS(SELECT 1 FROM recurring_opds12_charges WHERE (interest_id=NEW.interest_id AND item_id=NEW.item_id) OR job_id=NEW.job_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_cycle_policies p JOIN recurring_opds12_pages selected_page ON selected_page.cycle_id=p.cycle_id
  JOIN discovery_cycles cycle ON cycle.id=p.cycle_id JOIN acquisition_jobs job ON job.id=NEW.job_id
  JOIN recurring_observations o ON o.id=NEW.observation_id
  JOIN recurring_identity_heads h ON h.interest_id=o.interest_id AND h.identity_id=o.identity_id AND h.item_id=o.item_id AND h.observation_id=o.id
  JOIN recurring_opds12_items original ON original.cycle_id=o.cycle_id AND original.sequence=o.sequence AND original.ordinal=o.ordinal
  JOIN recurring_opds12_pages original_page ON original_page.cycle_id=original.cycle_id AND original_page.sequence=original.sequence
  JOIN discovery_cycle_sources source ON source.cycle_id=p.cycle_id
  WHERE p.cycle_id=NEW.cycle_id AND p.interest_id=NEW.interest_id AND original_page.interest_id=p.interest_id
  AND selected_page.cycle_id=original_page.cycle_id AND source.source_id=original_page.document_source
  AND o.interest_id=NEW.interest_id AND o.item_id=NEW.item_id AND o.identity_id=NEW.identity_id AND o.eligibility=1
  AND o.cycle_id=NEW.source_cycle_id AND o.sequence=NEW.source_sequence AND o.ordinal=NEW.source_ordinal
  AND NEW.representation_ordinal<=original.representation_count
  AND job.principal_id=cycle.principal_id AND job.library_id=cycle.library_id)
BEGIN SELECT RAISE(ABORT,'XML original selected-link charge binding'); END;
DROP TRIGGER opds12_projection_no_charge;
CREATE TRIGGER opds12_projection_no_charge BEFORE INSERT ON recurring_item_charges
WHEN (EXISTS(SELECT 1 FROM recurring_opds12_pages WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM recurring_observations o JOIN recurring_opds12_items i ON i.cycle_id=o.cycle_id AND i.sequence=o.sequence AND i.ordinal=o.ordinal WHERE o.id=NEW.observation_id))
 AND NOT EXISTS(SELECT 1 FROM recurring_opds12_charges original WHERE original.interest_id=NEW.interest_id AND original.item_id=NEW.item_id
  AND original.identity_id=NEW.identity_id AND original.observation_id=NEW.observation_id
  AND original.cycle_id=NEW.cycle_id AND original.job_id=NEW.job_id)
BEGIN SELECT RAISE(ABORT,'complete XML original charge required'); END;
CREATE TRIGGER recurring_opds12_charge_immutable BEFORE UPDATE ON recurring_opds12_charges BEGIN SELECT RAISE(ABORT,'XML charge immutable'); END;
CREATE TRIGGER recurring_opds12_charge_retained BEFORE DELETE ON recurring_opds12_charges BEGIN SELECT RAISE(ABORT,'XML charge retained'); END;

DROP TRIGGER opds12_projection_no_capture;
CREATE TRIGGER opds12_projection_no_capture BEFORE INSERT ON discovery_cycle_items
WHEN EXISTS(SELECT 1 FROM recurring_opds12_pages WHERE cycle_id=NEW.cycle_id)
 AND NOT EXISTS(SELECT 1 FROM recurring_item_charges charge
 JOIN recurring_opds12_charges original ON original.interest_id=charge.interest_id AND original.item_id=charge.item_id
 WHERE charge.cycle_id=NEW.cycle_id AND charge.item_key=NEW.item_key
 AND charge.job_id=NEW.job_id AND charge.ordinal=NEW.ordinal
 AND original.cycle_id=charge.cycle_id AND original.job_id=charge.job_id
 AND original.identity_id=charge.identity_id AND original.observation_id=charge.observation_id)
BEGIN SELECT RAISE(ABORT,'complete original XML selected-link capture required'); END;
DROP TRIGGER opds12_ownership_no_capture;
CREATE TRIGGER opds12_ownership_no_capture BEFORE INSERT ON discovery_cycle_items
WHEN EXISTS(SELECT 1 FROM recurring_opds12_runs WHERE cycle_id=NEW.cycle_id)
 AND NOT EXISTS(SELECT 1 FROM recurring_opds12_pages p
 JOIN recurring_opds12_runs r ON r.id=p.run_id AND r.cycle_id=p.cycle_id
 JOIN recurring_item_charges charge ON charge.cycle_id=p.cycle_id
 JOIN recurring_opds12_charges original ON original.interest_id=charge.interest_id AND original.item_id=charge.item_id
 WHERE p.cycle_id=NEW.cycle_id AND r.phase=4 AND charge.item_key=NEW.item_key
 AND charge.job_id=NEW.job_id AND charge.ordinal=NEW.ordinal
 AND original.cycle_id=charge.cycle_id AND original.job_id=charge.job_id
 AND original.identity_id=charge.identity_id AND original.observation_id=charge.observation_id)
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 ownership foundation has no managed capture'); END;
