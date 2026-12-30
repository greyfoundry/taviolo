-- Explicit native XML pending runs use original observations in later destination cycles.
-- The format40 original-charge table and its same-cycle CHECK stay unchanged.
ALTER TABLE recurring_opds12_runs ADD COLUMN mode INTEGER NOT NULL DEFAULT 0 CHECK(mode IN(0,1));
CREATE TRIGGER opds12_run_mode_fixed BEFORE UPDATE OF mode ON recurring_opds12_runs
WHEN NEW.mode<>OLD.mode
BEGIN SELECT RAISE(ABORT,'XML run mode immutable'); END;

CREATE TABLE recurring_opds12_pending_modes (
 cycle_id INTEGER PRIMARY KEY REFERENCES recurring_cycle_policies(cycle_id) ON DELETE RESTRICT,
 run_id INTEGER NOT NULL UNIQUE REFERENCES recurring_opds12_runs(id) ON DELETE RESTRICT,
 source_id INTEGER NOT NULL REFERENCES discovery_sources(id) ON DELETE RESTRICT
) STRICT;
CREATE TRIGGER opds12_pending_mode_insert BEFORE INSERT ON recurring_opds12_pending_modes
WHEN EXISTS(SELECT 1 FROM recurring_opds12_pending_modes WHERE cycle_id=NEW.cycle_id OR run_id=NEW.run_id)
 OR EXISTS(SELECT 1 FROM recurring_opds12_pages WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM recurring_source_modes WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM recurring_opds2_modes WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=NEW.cycle_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds12_runs r
  JOIN recurring_opds12_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts
  JOIN discovery_cycles d ON d.id=r.cycle_id JOIN discovery_cycle_sources b ON b.cycle_id=d.id
  JOIN recurring_selections w ON w.cycle_id=d.id
  WHERE r.id=NEW.run_id AND r.cycle_id=NEW.cycle_id AND r.source_id=NEW.source_id
  AND b.source_id=NEW.source_id AND d.closed=0 AND d.admitted=0
  AND r.mode=1 AND r.phase=1 AND r.cancel_requested=0
  AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL)
BEGIN SELECT RAISE(ABORT,'XML pending mode requires original active destination'); END;
CREATE TRIGGER opds12_pending_mode_fixed BEFORE UPDATE ON recurring_opds12_pending_modes
BEGIN SELECT RAISE(ABORT,'XML pending destination immutable'); END;
CREATE TRIGGER opds12_pending_mode_retained BEFORE DELETE ON recurring_opds12_pending_modes
BEGIN SELECT RAISE(ABORT,'XML pending destination retained'); END;

CREATE TABLE recurring_opds12_pending_charges (
 interest_id INTEGER NOT NULL REFERENCES recurring_interests(id) ON DELETE RESTRICT,
 item_id INTEGER NOT NULL REFERENCES catalogue_items(id) ON DELETE RESTRICT,
 identity_id INTEGER NOT NULL REFERENCES catalogue_item_identities(id) ON DELETE RESTRICT,
 observation_id INTEGER NOT NULL REFERENCES recurring_observations(id) ON DELETE RESTRICT,
 cycle_id INTEGER NOT NULL REFERENCES recurring_opds12_pending_modes(cycle_id) ON DELETE RESTRICT,
 job_id INTEGER NOT NULL UNIQUE REFERENCES acquisition_jobs(id) ON DELETE RESTRICT,
 source_cycle_id INTEGER NOT NULL CHECK(source_cycle_id<>cycle_id),
 source_sequence INTEGER NOT NULL CHECK(source_sequence=1),
 source_ordinal INTEGER NOT NULL CHECK(source_ordinal BETWEEN 1 AND 256),
 representation_ordinal INTEGER NOT NULL CHECK(representation_ordinal BETWEEN 1 AND 64),
 PRIMARY KEY(interest_id,item_id),
 FOREIGN KEY(source_cycle_id,source_sequence,source_ordinal) REFERENCES recurring_opds12_items(cycle_id,sequence,ordinal) ON DELETE RESTRICT,
 FOREIGN KEY(interest_id,item_id) REFERENCES recurring_item_charges(interest_id,item_id) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER opds12_pending_charge_insert BEFORE INSERT ON recurring_opds12_pending_charges
WHEN EXISTS(SELECT 1 FROM recurring_opds12_pending_charges WHERE (interest_id=NEW.interest_id AND item_id=NEW.item_id) OR job_id=NEW.job_id)
 OR EXISTS(SELECT 1 FROM recurring_opds12_charges WHERE (interest_id=NEW.interest_id AND item_id=NEW.item_id) OR job_id=NEW.job_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_cycle_policies p
  JOIN recurring_opds12_pending_modes selected ON selected.cycle_id=p.cycle_id
  JOIN recurring_opds12_runs r ON r.id=selected.run_id AND r.cycle_id=selected.cycle_id
  JOIN recurring_opds12_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts
  JOIN discovery_cycles cycle ON cycle.id=p.cycle_id JOIN acquisition_jobs job ON job.id=NEW.job_id
  JOIN recurring_observations o ON o.id=NEW.observation_id
  JOIN recurring_identity_heads h ON h.interest_id=o.interest_id AND h.identity_id=o.identity_id AND h.item_id=o.item_id AND h.observation_id=o.id
  JOIN recurring_opds12_items original ON original.cycle_id=o.cycle_id AND original.sequence=o.sequence AND original.ordinal=o.ordinal
  JOIN recurring_opds12_pages original_page ON original_page.cycle_id=original.cycle_id AND original_page.sequence=original.sequence
  JOIN discovery_cycle_sources source ON source.cycle_id=p.cycle_id
  WHERE p.cycle_id=NEW.cycle_id AND p.interest_id=NEW.interest_id AND original_page.interest_id=p.interest_id
  AND selected.source_id=original_page.document_source AND source.source_id=original_page.document_source
  AND r.mode=1 AND r.phase=1 AND r.cancel_requested=0 AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL
  AND o.interest_id=NEW.interest_id AND o.item_id=NEW.item_id AND o.identity_id=NEW.identity_id AND o.eligibility=1
  AND o.cycle_id=NEW.source_cycle_id AND o.sequence=NEW.source_sequence AND o.ordinal=NEW.source_ordinal
  AND NEW.representation_ordinal<=original.representation_count
  AND job.principal_id=cycle.principal_id AND job.library_id=cycle.library_id)
BEGIN SELECT RAISE(ABORT,'XML pending original selected-link binding'); END;
CREATE TRIGGER opds12_pending_charge_fixed BEFORE UPDATE ON recurring_opds12_pending_charges
BEGIN SELECT RAISE(ABORT,'XML pending charge immutable'); END;
CREATE TRIGGER opds12_pending_charge_retained BEFORE DELETE ON recurring_opds12_pending_charges
BEGIN SELECT RAISE(ABORT,'XML pending charge retained'); END;

DROP TRIGGER recurring_opds12_charge_insert;
CREATE TRIGGER recurring_opds12_charge_insert BEFORE INSERT ON recurring_opds12_charges
WHEN EXISTS(SELECT 1 FROM recurring_opds12_charges WHERE (interest_id=NEW.interest_id AND item_id=NEW.item_id) OR job_id=NEW.job_id)
 OR EXISTS(SELECT 1 FROM recurring_opds12_pending_charges WHERE (interest_id=NEW.interest_id AND item_id=NEW.item_id) OR job_id=NEW.job_id)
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
 OR EXISTS(SELECT 1 FROM recurring_opds12_pending_modes WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM recurring_observations o JOIN recurring_opds12_items i ON i.cycle_id=o.cycle_id AND i.sequence=o.sequence AND i.ordinal=o.ordinal WHERE o.id=NEW.observation_id))
 AND NOT EXISTS(SELECT 1 FROM recurring_opds12_charges original WHERE original.interest_id=NEW.interest_id AND original.item_id=NEW.item_id
  AND original.identity_id=NEW.identity_id AND original.observation_id=NEW.observation_id AND original.cycle_id=NEW.cycle_id AND original.job_id=NEW.job_id)
 AND NOT EXISTS(SELECT 1 FROM recurring_opds12_pending_charges original WHERE original.interest_id=NEW.interest_id AND original.item_id=NEW.item_id
  AND original.identity_id=NEW.identity_id AND original.observation_id=NEW.observation_id AND original.cycle_id=NEW.cycle_id AND original.job_id=NEW.job_id)
BEGIN SELECT RAISE(ABORT,'complete XML original charge required'); END;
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
 AND NOT EXISTS(SELECT 1 FROM recurring_opds12_runs r
 JOIN recurring_opds12_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts
 JOIN recurring_opds12_pending_modes m ON m.run_id=r.id AND m.cycle_id=r.cycle_id
 JOIN recurring_item_charges charge ON charge.cycle_id=m.cycle_id
 JOIN recurring_opds12_pending_charges original ON original.interest_id=charge.interest_id AND original.item_id=charge.item_id
 WHERE r.cycle_id=NEW.cycle_id AND r.mode=1 AND r.phase=1 AND r.cancel_requested=0
 AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL
 AND charge.item_key=NEW.item_key AND charge.job_id=NEW.job_id AND charge.ordinal=NEW.ordinal
 AND original.cycle_id=charge.cycle_id AND original.job_id=charge.job_id
 AND original.identity_id=charge.identity_id AND original.observation_id=charge.observation_id)
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 ownership foundation has no managed capture'); END;
DROP TRIGGER opds12_observation_insert;
CREATE TRIGGER opds12_observation_insert BEFORE INSERT ON recurring_opds12_observations
WHEN EXISTS(SELECT 1 FROM recurring_opds12_observations WHERE run_id=NEW.run_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds12_runs r JOIN recurring_opds12_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts
 JOIN discovery_opds12_documents c ON c.source_id=NEW.document_source AND c.revision=NEW.document_revision
 WHERE r.id=NEW.run_id AND r.mode=0 AND r.phase=1 AND r.cancel_requested=0 AND a.generation=NEW.generation
 AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL AND c.source_id=r.source_id
 AND c.configuration_revision=r.configuration_revision AND c.byte_count=NEW.byte_length
 AND NEW.recorded_at>=a.observed_at AND NEW.recorded_at<a.lease_until)
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 owned observation original context'); END;
DROP TRIGGER opds12_observation_ack;
CREATE TRIGGER opds12_observation_ack AFTER UPDATE ON recurring_opds12_attempts
WHEN OLD.stopped_at IS NULL AND NEW.stopped_at IS NOT NULL AND NEW.result_phase=4
 AND EXISTS(SELECT 1 FROM recurring_opds12_runs WHERE id=NEW.run_id AND mode=0)
BEGIN
 INSERT INTO recurring_opds12_observation_links(run_id,generation) VALUES(NEW.run_id,NEW.generation);
 SELECT CASE WHEN NOT EXISTS(SELECT 1 FROM recurring_opds12_observation_links WHERE run_id=NEW.run_id AND generation=NEW.generation)
 THEN RAISE(ABORT,'complete OPDS 1.2 owned observation acknowledgement') END;
END;
DROP TRIGGER opds12_owned_result_guard;
CREATE TRIGGER opds12_owned_result_guard BEFORE UPDATE ON recurring_opds12_attempts
WHEN NEW.stopped_at IS NOT NULL AND (
 (NEW.result_phase=4 AND (NEW.recovery_owner IS NOT NULL OR NEW.dispatched_at IS NULL OR NOT EXISTS(
 SELECT 1 FROM recurring_opds12_runs r WHERE r.id=NEW.run_id AND
 ((r.mode=0 AND EXISTS(SELECT 1 FROM recurring_opds12_observations o WHERE o.run_id=r.id AND o.generation=NEW.generation))
 OR (r.mode=1 AND EXISTS(SELECT 1 FROM recurring_opds12_pending_results p WHERE p.run_id=r.id AND p.generation=NEW.generation))))))
 OR (NEW.result_phase<>4 AND (EXISTS(SELECT 1 FROM recurring_opds12_observations WHERE run_id=NEW.run_id AND generation=NEW.generation)
 OR EXISTS(SELECT 1 FROM recurring_opds12_pending_results WHERE run_id=NEW.run_id AND generation=NEW.generation))))
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 ownership foundation requires a complete owned observation'); END;
CREATE TABLE recurring_opds12_pending_results (
 run_id INTEGER PRIMARY KEY REFERENCES recurring_opds12_runs(id) ON DELETE RESTRICT,
 generation INTEGER NOT NULL,
 cycle_id INTEGER NOT NULL UNIQUE REFERENCES discovery_cycles(id) ON DELETE RESTRICT,
 admitted INTEGER NOT NULL CHECK(admitted>=0),
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0),
 FOREIGN KEY(run_id) REFERENCES recurring_opds12_pending_links(run_id) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED,
 FOREIGN KEY(run_id,generation) REFERENCES recurring_opds12_attempts(run_id,generation) ON DELETE RESTRICT
) STRICT;
CREATE TRIGGER opds12_pending_result_insert BEFORE INSERT ON recurring_opds12_pending_results
WHEN EXISTS(SELECT 1 FROM recurring_opds12_pending_results WHERE run_id=NEW.run_id OR cycle_id=NEW.cycle_id) OR NOT EXISTS(SELECT 1 FROM recurring_opds12_runs r
 JOIN recurring_opds12_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts
 JOIN discovery_cycles d ON d.id=r.cycle_id
 JOIN recurring_cycle_policies p ON p.cycle_id=d.id
 JOIN recurring_selections w ON w.cycle_id=d.id
 WHERE r.id=NEW.run_id AND r.mode=1 AND r.cycle_id=NEW.cycle_id AND r.phase=1
 AND a.generation=NEW.generation AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL
 AND NEW.recorded_at>=a.observed_at AND NEW.recorded_at<a.lease_until AND d.closed=1 AND d.admitted=NEW.admitted
 AND (d.admitted=d.item_limit OR NOT EXISTS(SELECT 1 FROM recurring_candidates k
  WHERE k.interest_id=p.interest_id AND k.eligibility=1 AND k.id>=w.lower_position AND k.id<=w.upper_position
  AND NOT EXISTS(SELECT 1 FROM recurring_item_charges c WHERE c.interest_id=k.interest_id AND c.item_id=k.item_id))))
BEGIN SELECT RAISE(ABORT,'native pending result requires drained original window'); END;
CREATE TRIGGER opds12_pending_result_fixed BEFORE UPDATE ON recurring_opds12_pending_results
BEGIN SELECT RAISE(ABORT,'native pending result immutable'); END;
CREATE TRIGGER opds12_pending_result_retained BEFORE DELETE ON recurring_opds12_pending_results
BEGIN SELECT RAISE(ABORT,'native pending result retained'); END;

CREATE TABLE recurring_opds12_pending_links (
 run_id INTEGER PRIMARY KEY REFERENCES recurring_opds12_pending_results(run_id) ON DELETE RESTRICT,
 generation INTEGER NOT NULL,
 result_phase INTEGER NOT NULL DEFAULT 4 CHECK(result_phase=4),
 FOREIGN KEY(run_id,generation) REFERENCES recurring_opds12_attempts(run_id,generation) ON DELETE RESTRICT,
 FOREIGN KEY(run_id,result_phase) REFERENCES recurring_opds12_runs(id,phase) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER opds12_pending_link_insert BEFORE INSERT ON recurring_opds12_pending_links
WHEN EXISTS(SELECT 1 FROM recurring_opds12_pending_links WHERE run_id=NEW.run_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds12_pending_results p JOIN recurring_opds12_attempts a ON a.run_id=p.run_id AND a.generation=p.generation
 WHERE p.run_id=NEW.run_id AND p.generation=NEW.generation AND a.stopped_at IS NOT NULL AND a.result_phase=4)
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 pending complete result'); END;
CREATE TRIGGER opds12_pending_link_fixed BEFORE UPDATE ON recurring_opds12_pending_links BEGIN SELECT RAISE(ABORT,'OPDS 1.2 pending link immutable'); END;
CREATE TRIGGER opds12_pending_link_retained BEFORE DELETE ON recurring_opds12_pending_links BEGIN SELECT RAISE(ABORT,'OPDS 1.2 pending link retained'); END;
CREATE TRIGGER opds12_pending_ack AFTER UPDATE ON recurring_opds12_attempts
WHEN OLD.stopped_at IS NULL AND NEW.stopped_at IS NOT NULL AND NEW.result_phase=4
 AND EXISTS(SELECT 1 FROM recurring_opds12_runs WHERE id=NEW.run_id AND mode=1)
BEGIN
 INSERT INTO recurring_opds12_pending_links(run_id,generation) VALUES(NEW.run_id,NEW.generation);
 SELECT CASE WHEN NOT EXISTS(SELECT 1 FROM recurring_opds12_pending_links WHERE run_id=NEW.run_id AND generation=NEW.generation)
 THEN RAISE(ABORT,'complete OPDS 1.2 pending acknowledgement') END;
END;
CREATE TRIGGER opds12_feedback_mode BEFORE INSERT ON recurring_opds12_cooldown_events
WHEN EXISTS(SELECT 1 FROM recurring_opds12_runs WHERE id=NEW.run_id AND mode<>0)
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 HTTP feedback requires observe mode'); END;
DROP TRIGGER opds12_projection_insert;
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
  WHERE r.id=NEW.run_id AND r.cycle_id=NEW.cycle_id AND r.mode=0 AND r.phase=4
  AND d.configuration_revision=r.configuration_revision
  AND o.document_source=NEW.document_source AND o.document_revision=NEW.document_revision))
BEGIN SELECT RAISE(ABORT,'complete original XML projection context required'); END;
DROP TRIGGER opds12_identity_review_insert;
CREATE TRIGGER opds12_identity_review_insert BEFORE INSERT ON recurring_opds12_identity_reviews
WHEN EXISTS(SELECT 1 FROM recurring_opds12_identity_reviews WHERE run_id=NEW.run_id AND entry=NEW.entry)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds12_runs r JOIN recurring_opds12_observations o ON o.run_id=r.id
 JOIN recurring_opds12_observation_links a ON a.run_id=o.run_id AND a.generation=o.generation
 JOIN discovery_cycles d ON d.id=r.cycle_id
 JOIN discovery_sources s ON s.id=NEW.source_id
 JOIN catalogue_item_identities i ON i.id=NEW.identity_id
 JOIN catalogue_source_items p ON p.source_id=s.id AND p.identity_id=i.id
 JOIN discovery_opds12_documents document ON document.source_id=NEW.source_id AND document.revision=NEW.revision
 WHERE r.id=NEW.run_id AND r.mode=0 AND r.phase=4 AND a.result_phase=4
 AND o.document_source=NEW.source_id AND o.document_revision=NEW.revision
 AND i.principal_id=d.principal_id AND i.library_id=d.library_id AND i.namespace_key=s.namespace_key
 AND NEW.entry<=document.entries
 AND NOT EXISTS(SELECT 1 FROM recurring_opds12_pages WHERE cycle_id=r.cycle_id))
BEGIN SELECT RAISE(ABORT,'original XML location and existing source identity required'); END;
