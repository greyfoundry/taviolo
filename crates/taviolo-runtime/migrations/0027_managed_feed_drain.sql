-- Existing26 runs remain document observations. New mode adoption is immutable.
ALTER TABLE recurring_feed_runs ADD COLUMN mode INTEGER NOT NULL DEFAULT 0 CHECK(mode IN(0,1));
CREATE TRIGGER feed_run_mode_fixed BEFORE UPDATE OF mode ON recurring_feed_runs
WHEN NEW.mode<>OLD.mode
BEGIN SELECT RAISE(ABORT,'feed run immutable mode'); END;
CREATE TRIGGER feed_observation_mode BEFORE INSERT ON recurring_feed_observations
WHEN EXISTS(SELECT 1 FROM recurring_feed_runs WHERE id=NEW.run_id AND mode<>0)
BEGIN SELECT RAISE(ABORT,'document observation requires observe mode'); END;
CREATE TRIGGER feed_feedback_mode BEFORE INSERT ON recurring_feed_cooldown_events
WHEN EXISTS(SELECT 1 FROM recurring_feed_runs WHERE id=NEW.run_id AND mode<>0)
BEGIN SELECT RAISE(ABORT,'HTTP feedback requires observe mode'); END;

-- Native drain evidence is separate from a successful source document or media transfer.
CREATE TABLE recurring_feed_pending_results (
 run_id INTEGER PRIMARY KEY REFERENCES recurring_feed_runs(id) ON DELETE RESTRICT,
 generation INTEGER NOT NULL,
 cycle_id INTEGER NOT NULL UNIQUE REFERENCES discovery_cycles(id) ON DELETE RESTRICT,
 admitted INTEGER NOT NULL CHECK(admitted>=0),
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0),
 FOREIGN KEY(run_id,generation) REFERENCES recurring_feed_attempts(run_id,generation) ON DELETE RESTRICT
) STRICT;
CREATE TRIGGER feed_pending_result_insert BEFORE INSERT ON recurring_feed_pending_results
WHEN NOT EXISTS(SELECT 1 FROM recurring_feed_runs r
 JOIN recurring_feed_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts
 JOIN discovery_cycles d ON d.id=r.cycle_id
 JOIN recurring_cycle_policies p ON p.cycle_id=d.id
 JOIN recurring_selections w ON w.cycle_id=d.id
 WHERE r.id=NEW.run_id AND r.mode=1 AND r.cycle_id=NEW.cycle_id AND r.phase=1
 AND a.generation=NEW.generation AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL
 AND NEW.recorded_at>=a.dispatched_at AND d.closed=1 AND d.admitted=NEW.admitted
 AND (d.admitted=d.item_limit OR NOT EXISTS(SELECT 1 FROM recurring_candidates k
  WHERE k.interest_id=p.interest_id AND k.eligibility=1 AND k.id>=w.lower_position AND k.id<=w.upper_position
  AND NOT EXISTS(SELECT 1 FROM recurring_item_charges c WHERE c.interest_id=k.interest_id AND c.item_id=k.item_id))))
BEGIN SELECT RAISE(ABORT,'native pending result requires drained original window'); END;
CREATE TRIGGER feed_pending_result_fixed BEFORE UPDATE ON recurring_feed_pending_results
BEGIN SELECT RAISE(ABORT,'native pending result immutable'); END;
CREATE TRIGGER feed_pending_result_retained BEFORE DELETE ON recurring_feed_pending_results
BEGIN SELECT RAISE(ABORT,'native pending result retained'); END;
DROP TRIGGER feed_attempt_result;
CREATE TRIGGER feed_attempt_result BEFORE UPDATE ON recurring_feed_attempts
WHEN NEW.stopped_at IS NOT NULL AND (
 (NEW.dispatched_at IS NULL AND NEW.recovery_owner IS NULL)
 OR (NEW.result_phase=0 AND NEW.recovery_owner IS NULL AND (NEW.dispatch_failure<>1 OR NEW.retry_at IS NOT NEW.dispatch_retry_at))
 OR (NEW.recovery_owner IS NOT NULL AND NEW.result_phase=4)
 OR (NEW.recovery_owner IS NOT NULL AND OLD.dispatched_at IS NOT NULL AND (NEW.recovery_owner=OLD.owner OR NOT EXISTS(SELECT 1 FROM recurring_feed_runs WHERE id=OLD.run_id AND phase=3)))
 OR (NEW.result_phase=4 AND NOT EXISTS(SELECT 1 FROM recurring_feed_runs r WHERE r.id=NEW.run_id AND
  ((r.mode=0 AND EXISTS(SELECT 1 FROM recurring_feed_observations o WHERE o.run_id=NEW.run_id AND o.generation=NEW.generation))
   OR (r.mode=1 AND EXISTS(SELECT 1 FROM recurring_feed_pending_results p WHERE p.run_id=NEW.run_id AND p.generation=NEW.generation)))))
 OR (NEW.result_phase<>4 AND (EXISTS(SELECT 1 FROM recurring_feed_observations WHERE run_id=NEW.run_id AND generation=NEW.generation)
   OR EXISTS(SELECT 1 FROM recurring_feed_pending_results WHERE run_id=NEW.run_id AND generation=NEW.generation)))
)
BEGIN SELECT RAISE(ABORT,'feed stopped result companion'); END;

CREATE TRIGGER feed_pending_result_no_replace BEFORE INSERT ON recurring_feed_pending_results
WHEN EXISTS(SELECT 1 FROM recurring_feed_pending_results WHERE run_id=NEW.run_id OR cycle_id=NEW.cycle_id)
BEGIN SELECT RAISE(ABORT,'native pending result not replaceable'); END;
-- Only dispatched native pending work may adopt already frozen selection metadata.
DROP TRIGGER recurring_source_mode_empty;
CREATE TRIGGER recurring_source_mode_empty BEFORE INSERT ON recurring_source_modes
WHEN NOT EXISTS(SELECT 1 FROM discovery_cycles c WHERE c.id=NEW.cycle_id AND c.closed=0 AND c.admitted=0)
 OR EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=NEW.cycle_id)
 OR (EXISTS(SELECT 1 FROM recurring_selections WHERE cycle_id=NEW.cycle_id)
 AND NOT EXISTS(SELECT 1 FROM recurring_feed_runs r JOIN recurring_feed_attempts a
  ON a.active_run_id=r.id AND a.generation=r.attempts
  WHERE r.cycle_id=NEW.cycle_id AND r.mode=1 AND r.phase=1 AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL))
BEGIN SELECT RAISE(ABORT,'source mode requires an empty open policy cycle'); END;

CREATE TRIGGER feed_pending_source_mode BEFORE INSERT ON recurring_source_modes
WHEN EXISTS(SELECT 1 FROM recurring_feed_runs WHERE cycle_id=NEW.cycle_id AND mode=1)
 AND NEW.adapter_tag<>'rss-atom/v1'
BEGIN SELECT RAISE(ABORT,'native pending compiled adapter contract'); END;

-- Retain every original source-charge binding; only native compiled-family adoption differs.
DROP TRIGGER recurring_source_charge_insert;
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
 AND (mode.adapter_tag=original.adapter_tag OR
  (mode.adapter_tag='rss-atom/v1' AND original.adapter_tag IN('rss2/v1','atom1/v1')
   AND EXISTS(SELECT 1 FROM recurring_feed_runs r JOIN recurring_feed_attempts a
    ON a.active_run_id=r.id AND a.generation=r.attempts WHERE r.cycle_id=NEW.cycle_id
     AND r.mode=1 AND r.adapter=1 AND r.phase=1 AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL)))
 AND job.principal_id=cycle.principal_id AND job.library_id=cycle.library_id)
BEGIN SELECT RAISE(ABORT,'source representation charge binding'); END;
