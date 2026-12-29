-- One recurring interest owns one interval identity; each due occurrence retains its plan.
CREATE TABLE recurring_opds12_schedule_bindings (
 interest_id INTEGER PRIMARY KEY REFERENCES recurring_interests(id) ON DELETE RESTRICT,
 schedule_id INTEGER NOT NULL UNIQUE REFERENCES interval_schedules(id) ON DELETE RESTRICT,
 source_id INTEGER NOT NULL REFERENCES discovery_sources(id) ON DELETE RESTRICT,
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0)
) STRICT;
CREATE TRIGGER opds12_schedule_binding_insert BEFORE INSERT ON recurring_opds12_schedule_bindings
WHEN EXISTS(SELECT 1 FROM recurring_opds12_schedule_bindings WHERE interest_id=NEW.interest_id OR schedule_id=NEW.schedule_id)
 OR EXISTS(SELECT 1 FROM recurring_feed_schedule_bindings WHERE interest_id=NEW.interest_id OR schedule_id=NEW.schedule_id)
 OR EXISTS(SELECT 1 FROM recurring_opds2_schedule_bindings WHERE interest_id=NEW.interest_id OR schedule_id=NEW.schedule_id)
 OR EXISTS(SELECT 1 FROM interval_occurrences WHERE schedule_id=NEW.schedule_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_interests i JOIN interval_schedules s ON s.id=NEW.schedule_id
  WHERE i.id=NEW.interest_id AND i.source_id=NEW.source_id AND i.principal_id=s.principal_id AND i.library_id=s.library_id AND s.head_revision>0)
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 schedule binding'); END;
CREATE TRIGGER opds12_schedule_binding_fixed BEFORE UPDATE ON recurring_opds12_schedule_bindings
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 schedule immutable'); END;
CREATE TRIGGER opds12_schedule_binding_retained BEFORE DELETE ON recurring_opds12_schedule_bindings
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 schedule retained'); END;
CREATE TABLE recurring_opds12_runs (
 id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),
 cycle_id INTEGER NOT NULL UNIQUE REFERENCES recurring_cycle_policies(cycle_id) ON DELETE RESTRICT,
 schedule_id INTEGER NOT NULL REFERENCES recurring_opds12_schedule_bindings(schedule_id) ON DELETE RESTRICT,
 schedule_revision INTEGER NOT NULL CHECK(schedule_revision>0),
 previous_tick INTEGER NOT NULL CHECK(previous_tick>=-1),
 observed_at INTEGER NOT NULL CHECK(observed_at>=0),
 source_id INTEGER NOT NULL,
 configuration_revision INTEGER NOT NULL CHECK(configuration_revision>0),
 adapter INTEGER NOT NULL CHECK(adapter=1),
 max_attempts INTEGER NOT NULL CHECK(max_attempts BETWEEN 1 AND 4294967295),
 attempts INTEGER NOT NULL DEFAULT 0 CHECK(attempts BETWEEN 0 AND max_attempts),
 phase INTEGER NOT NULL DEFAULT 0 CHECK(phase BETWEEN 0 AND 6),
 cancel_requested INTEGER NOT NULL DEFAULT 0 CHECK(cancel_requested IN (0,1)),
 active_generation INTEGER,
 not_before INTEGER NOT NULL CHECK(not_before>=0),
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0),
 state_id INTEGER NOT NULL DEFAULT 1 CHECK(state_id=1) REFERENCES acquisition_state(id) ON DELETE RESTRICT,
 CHECK((phase IN (1,2,3) AND attempts>0 AND active_generation IS NOT NULL AND active_generation=attempts) OR (phase NOT IN (1,2,3) AND active_generation IS NULL)),
 CHECK((phase=0 AND attempts<max_attempts) OR (phase IN (1,2,3,4,6) AND attempts>0) OR phase=5),
 CHECK((phase IN (0,1,4,6) AND cancel_requested=0) OR (phase IN (2,5) AND cancel_requested=1) OR phase=3),
 UNIQUE(schedule_id,schedule_revision,previous_tick),
 UNIQUE(id,active_generation),
 FOREIGN KEY(id,active_generation) REFERENCES recurring_opds12_attempts(active_run_id,generation) DEFERRABLE INITIALLY DEFERRED,
 FOREIGN KEY(source_id,configuration_revision) REFERENCES discovery_opds12_configurations(source_id,revision) ON DELETE RESTRICT,
 FOREIGN KEY(cycle_id) REFERENCES recurring_opds12_occurrence_links(cycle_id) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TABLE recurring_opds12_occurrence_links (
 cycle_id INTEGER PRIMARY KEY REFERENCES interval_occurrences(cycle_id) ON DELETE RESTRICT,
 FOREIGN KEY(cycle_id) REFERENCES recurring_opds12_runs(cycle_id) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER opds12_occurrence_link AFTER INSERT ON interval_occurrences
WHEN EXISTS(SELECT 1 FROM recurring_opds12_schedule_bindings WHERE schedule_id=NEW.schedule_id)
BEGIN
 INSERT INTO recurring_opds12_occurrence_links(cycle_id) VALUES(NEW.cycle_id);
 SELECT CASE WHEN NOT EXISTS(SELECT 1 FROM recurring_opds12_occurrence_links WHERE cycle_id=NEW.cycle_id)
 THEN RAISE(ABORT,'complete OPDS 1.2 occurrence link') END;
END;
CREATE TRIGGER opds12_occurrence_link_insert BEFORE INSERT ON recurring_opds12_occurrence_links
WHEN EXISTS(SELECT 1 FROM recurring_opds12_occurrence_links WHERE cycle_id=NEW.cycle_id)
 OR NOT EXISTS(SELECT 1 FROM interval_occurrences o JOIN recurring_opds12_schedule_bindings b ON b.schedule_id=o.schedule_id WHERE o.cycle_id=NEW.cycle_id)
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 occurrence link'); END;
CREATE TRIGGER opds12_occurrence_link_fixed BEFORE UPDATE ON recurring_opds12_occurrence_links
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 occurrence link immutable'); END;
CREATE TRIGGER opds12_occurrence_link_retained BEFORE DELETE ON recurring_opds12_occurrence_links
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 occurrence link retained'); END;
CREATE TRIGGER opds12_run_insert BEFORE INSERT ON recurring_opds12_runs
WHEN EXISTS(SELECT 1 FROM recurring_opds12_runs WHERE id=NEW.id OR cycle_id=NEW.cycle_id OR (schedule_id=NEW.schedule_id AND schedule_revision=NEW.schedule_revision AND previous_tick=NEW.previous_tick))
 OR NEW.phase<>0 OR NEW.attempts<>0 OR NEW.cancel_requested<>0 OR NEW.active_generation IS NOT NULL
 OR NOT EXISTS(SELECT 1 FROM interval_occurrences o JOIN recurring_opds12_schedule_bindings b ON b.schedule_id=o.schedule_id
  JOIN recurring_cycle_policies p ON p.cycle_id=o.cycle_id JOIN discovery_cycles c ON c.id=o.cycle_id JOIN recurring_interests i ON i.id=b.interest_id
  JOIN discovery_opds12_configurations f ON f.source_id=NEW.source_id AND f.revision=NEW.configuration_revision
  JOIN recurring_opds12_occurrence_links l ON l.cycle_id=o.cycle_id
  WHERE o.cycle_id=NEW.cycle_id AND o.schedule_id=NEW.schedule_id AND o.revision=NEW.schedule_revision AND o.previous_tick=NEW.previous_tick
   AND o.observed_at=NEW.observed_at AND o.scheduled_for=NEW.not_before AND p.interest_id=b.interest_id AND p.purpose=0
   AND b.source_id=NEW.source_id AND i.principal_id=c.principal_id AND i.library_id=c.library_id AND c.admitted=0 AND c.closed=0)
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 run original binding'); END;
CREATE TRIGGER opds12_run_fixed BEFORE UPDATE ON recurring_opds12_runs
WHEN NEW.id<>OLD.id OR NEW.cycle_id<>OLD.cycle_id OR NEW.schedule_id<>OLD.schedule_id
 OR NEW.schedule_revision<>OLD.schedule_revision OR NEW.previous_tick<>OLD.previous_tick
 OR NEW.observed_at<>OLD.observed_at OR NEW.source_id<>OLD.source_id
 OR NEW.configuration_revision<>OLD.configuration_revision OR NEW.adapter<>OLD.adapter
 OR NEW.max_attempts<>OLD.max_attempts OR NEW.recorded_at<>OLD.recorded_at OR NEW.state_id<>OLD.state_id
 OR NOT (
  (OLD.phase=0 AND NEW.phase=1 AND NEW.attempts=OLD.attempts+1 AND NEW.not_before=OLD.not_before AND NEW.cancel_requested=0)
  OR (OLD.phase=0 AND NEW.phase=5 AND NEW.attempts=OLD.attempts AND NEW.not_before=OLD.not_before)
  OR (OLD.phase IN (1,2,3) AND NEW.phase IN (2,3) AND NEW.attempts=OLD.attempts AND NEW.not_before=OLD.not_before
   AND NEW.cancel_requested>=OLD.cancel_requested AND (OLD.phase<>3 OR NEW.phase=3))
  OR (OLD.phase IN (1,2,3) AND NEW.phase NOT IN (1,2,3) AND NEW.attempts=OLD.attempts
   AND EXISTS(SELECT 1 FROM recurring_opds12_attempts a WHERE a.run_id=OLD.id AND a.generation=OLD.attempts
    AND a.stopped_at IS NOT NULL AND a.result_phase=NEW.phase AND a.retry_at=NEW.not_before))
 )
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 run immutable plan'); END;
CREATE TRIGGER opds12_run_retained BEFORE DELETE ON recurring_opds12_runs
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 run retained'); END;

-- Source-run capacity is independent of acquisition byte/slot accounting. History is retained.
CREATE TABLE recurring_opds12_attempts (
 run_id INTEGER NOT NULL REFERENCES recurring_opds12_runs(id) ON DELETE RESTRICT,
 generation INTEGER NOT NULL CHECK(generation BETWEEN 1 AND 4294967295),
 owner BLOB NOT NULL CHECK(length(owner)=16 AND owner<>zeroblob(16)),
 incarnation BLOB NOT NULL CHECK(length(incarnation)=16 AND incarnation<>zeroblob(16)),
 claimed_at INTEGER NOT NULL CHECK(claimed_at>=0),
 observed_at INTEGER NOT NULL CHECK(observed_at>=claimed_at),
 lease_until INTEGER NOT NULL CHECK(lease_until>observed_at),
 dispatched_at INTEGER CHECK(dispatched_at>=claimed_at),
 dispatch_failure INTEGER CHECK(dispatch_failure IN(0,1)),
 dispatch_retry_at INTEGER CHECK(dispatch_retry_at>=0),
 stopped_at INTEGER CHECK(stopped_at>=claimed_at),
 recovery_owner BLOB CHECK(length(recovery_owner)=16 AND recovery_owner<>zeroblob(16)),
 recovery_failure INTEGER CHECK(recovery_failure IN(0,1)),
 recovery_retry_at INTEGER CHECK(recovery_retry_at>=0),
 result_phase INTEGER CHECK(result_phase IN (0,4,5,6)),
 retry_at INTEGER CHECK(retry_at>=0),
 active_run_id INTEGER GENERATED ALWAYS AS (CASE WHEN stopped_at IS NULL THEN run_id END) STORED,
 CHECK((dispatched_at IS NULL AND dispatch_failure IS NULL AND dispatch_retry_at IS NULL) OR (dispatched_at IS NOT NULL AND dispatch_failure IS NOT NULL AND ((dispatch_failure=0 AND dispatch_retry_at IS NULL) OR (dispatch_failure=1 AND dispatch_retry_at IS NOT NULL)))),
 PRIMARY KEY(run_id,generation),
 UNIQUE(active_run_id,generation),
 CHECK((recovery_owner IS NULL AND recovery_failure IS NULL AND recovery_retry_at IS NULL) OR (recovery_owner IS NOT NULL AND stopped_at IS NOT NULL AND recovery_failure IS NOT NULL AND ((recovery_failure=0 AND recovery_retry_at IS NULL) OR (recovery_failure=1 AND recovery_retry_at IS NOT NULL)))),
 CHECK((stopped_at IS NULL AND result_phase IS NULL AND retry_at IS NULL) OR (stopped_at IS NOT NULL AND result_phase IS NOT NULL AND retry_at IS NOT NULL)),
 FOREIGN KEY(active_run_id,generation) REFERENCES recurring_opds12_runs(id,active_generation) DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE INDEX opds12_run_ready ON recurring_opds12_runs(phase,not_before,id);
CREATE TRIGGER opds12_attempt_insert BEFORE INSERT ON recurring_opds12_attempts
WHEN EXISTS(SELECT 1 FROM recurring_opds12_attempts WHERE run_id=NEW.run_id AND (generation=NEW.generation OR stopped_at IS NULL))
 OR NEW.stopped_at IS NOT NULL OR NEW.dispatched_at IS NOT NULL OR NEW.observed_at<>NEW.claimed_at
 OR NOT EXISTS(SELECT 1 FROM recurring_opds12_runs r JOIN acquisition_state s ON s.id=r.state_id
  WHERE r.id=NEW.run_id AND r.phase=1 AND r.attempts=NEW.generation AND r.active_generation=NEW.generation
   AND NEW.incarnation=s.execution_incarnation AND r.not_before<=NEW.claimed_at)
 OR NEW.generation<>1+(SELECT coalesce(max(generation),0) FROM recurring_opds12_attempts WHERE run_id=NEW.run_id)
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 attempt original claim'); END;
CREATE TRIGGER opds12_attempt_update BEFORE UPDATE ON recurring_opds12_attempts
WHEN NEW.run_id<>OLD.run_id OR NEW.generation<>OLD.generation OR NEW.owner<>OLD.owner OR NEW.incarnation<>OLD.incarnation
 OR NEW.claimed_at<>OLD.claimed_at OR OLD.stopped_at IS NOT NULL
 OR (OLD.dispatched_at IS NOT NULL AND (NEW.dispatched_at IS NOT OLD.dispatched_at OR NEW.dispatch_failure IS NOT OLD.dispatch_failure OR NEW.dispatch_retry_at IS NOT OLD.dispatch_retry_at))
 OR (NEW.dispatched_at IS NOT OLD.dispatched_at AND NEW.dispatched_at<>NEW.observed_at)
 OR NEW.observed_at<OLD.observed_at OR NEW.lease_until<OLD.lease_until
 OR (NEW.stopped_at IS NULL AND NOT EXISTS(SELECT 1 FROM recurring_opds12_runs r WHERE r.id=OLD.run_id AND r.phase=1))
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 attempt retained fence'); END;
CREATE TRIGGER opds12_attempt_retained BEFORE DELETE ON recurring_opds12_attempts
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 attempt retained'); END;


CREATE TRIGGER feed_schedule_opds12_guard BEFORE INSERT ON recurring_feed_schedule_bindings
WHEN EXISTS(SELECT 1 FROM recurring_opds12_schedule_bindings WHERE interest_id=NEW.interest_id OR schedule_id=NEW.schedule_id)
BEGIN SELECT RAISE(ABORT,'typed OPDS 1.2 schedule already bound'); END;

CREATE TRIGGER opds12_ownership_no_dispatch_or_success BEFORE UPDATE ON recurring_opds12_attempts
WHEN NEW.dispatched_at IS NOT NULL OR NEW.result_phase=4
 OR (NEW.stopped_at IS NOT NULL AND NEW.recovery_owner IS NULL)
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 ownership foundation requires explicit reconciliation; transport not installed'); END;

-- This release owns source plans and leases only, with no installed observation consumer.
CREATE TRIGGER opds12_ownership_no_page BEFORE INSERT ON discovery_pages
WHEN EXISTS(SELECT 1 FROM recurring_opds12_runs WHERE cycle_id=NEW.cycle_id)
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 ownership foundation has no completed observation'); END;
CREATE TRIGGER opds12_ownership_no_capture BEFORE INSERT ON discovery_cycle_items
WHEN EXISTS(SELECT 1 FROM recurring_opds12_runs WHERE cycle_id=NEW.cycle_id)
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 ownership foundation has no managed capture'); END;
CREATE TRIGGER opds12_ownership_no_json_projection_mode BEFORE INSERT ON recurring_opds2_modes
WHEN EXISTS(SELECT 1 FROM recurring_opds12_runs WHERE cycle_id=NEW.cycle_id)
BEGIN SELECT RAISE(ABORT,'OPDS 1.2 ownership foundation has no completed projection'); END;
CREATE TRIGGER opds12_ownership_no_legacy_mode BEFORE INSERT ON recurring_source_modes
WHEN EXISTS(SELECT 1 FROM recurring_opds12_runs WHERE cycle_id=NEW.cycle_id)
BEGIN SELECT RAISE(ABORT,'typed OPDS 1.2 source run cannot adopt legacy material'); END;

CREATE TRIGGER opds2_schedule_opds12_guard BEFORE INSERT ON recurring_opds2_schedule_bindings
WHEN EXISTS(SELECT 1 FROM recurring_opds12_schedule_bindings WHERE interest_id=NEW.interest_id OR schedule_id=NEW.schedule_id)
BEGIN SELECT RAISE(ABORT,'typed OPDS 1.2 schedule already bound'); END;
