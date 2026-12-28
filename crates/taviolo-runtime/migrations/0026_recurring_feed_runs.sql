-- One recurring interest owns one interval identity; each due occurrence retains its plan.
CREATE TABLE recurring_feed_schedule_bindings (
 interest_id INTEGER PRIMARY KEY REFERENCES recurring_interests(id) ON DELETE RESTRICT,
 schedule_id INTEGER NOT NULL UNIQUE REFERENCES interval_schedules(id) ON DELETE RESTRICT,
 source_id INTEGER NOT NULL REFERENCES discovery_sources(id) ON DELETE RESTRICT,
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0)
) STRICT;
CREATE TRIGGER feed_schedule_binding_insert BEFORE INSERT ON recurring_feed_schedule_bindings
WHEN EXISTS(SELECT 1 FROM recurring_feed_schedule_bindings WHERE interest_id=NEW.interest_id OR schedule_id=NEW.schedule_id)
 OR EXISTS(SELECT 1 FROM interval_occurrences WHERE schedule_id=NEW.schedule_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_interests i JOIN interval_schedules s ON s.id=NEW.schedule_id
  WHERE i.id=NEW.interest_id AND i.source_id=NEW.source_id AND i.principal_id=s.principal_id AND i.library_id=s.library_id AND s.head_revision>0)
BEGIN SELECT RAISE(ABORT,'feed schedule binding'); END;
CREATE TRIGGER feed_schedule_binding_fixed BEFORE UPDATE ON recurring_feed_schedule_bindings
BEGIN SELECT RAISE(ABORT,'feed schedule immutable'); END;
CREATE TRIGGER feed_schedule_binding_retained BEFORE DELETE ON recurring_feed_schedule_bindings
BEGIN SELECT RAISE(ABORT,'feed schedule retained'); END;
CREATE TABLE recurring_feed_runs (
 id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),
 cycle_id INTEGER NOT NULL UNIQUE REFERENCES recurring_cycle_policies(cycle_id) ON DELETE RESTRICT,
 schedule_id INTEGER NOT NULL REFERENCES recurring_feed_schedule_bindings(schedule_id) ON DELETE RESTRICT,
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
 FOREIGN KEY(id,active_generation) REFERENCES recurring_feed_attempts(active_run_id,generation) DEFERRABLE INITIALLY DEFERRED,
 FOREIGN KEY(source_id,configuration_revision) REFERENCES discovery_feed_configurations(source_id,revision) ON DELETE RESTRICT,
 FOREIGN KEY(cycle_id) REFERENCES recurring_feed_occurrence_links(cycle_id) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TABLE recurring_feed_occurrence_links (
 cycle_id INTEGER PRIMARY KEY REFERENCES interval_occurrences(cycle_id) ON DELETE RESTRICT,
 FOREIGN KEY(cycle_id) REFERENCES recurring_feed_runs(cycle_id) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER feed_occurrence_link AFTER INSERT ON interval_occurrences
WHEN EXISTS(SELECT 1 FROM recurring_feed_schedule_bindings WHERE schedule_id=NEW.schedule_id)
BEGIN
 INSERT INTO recurring_feed_occurrence_links(cycle_id) VALUES(NEW.cycle_id);
 SELECT CASE WHEN NOT EXISTS(SELECT 1 FROM recurring_feed_occurrence_links WHERE cycle_id=NEW.cycle_id)
 THEN RAISE(ABORT,'complete feed occurrence link') END;
END;
CREATE TRIGGER feed_occurrence_link_insert BEFORE INSERT ON recurring_feed_occurrence_links
WHEN EXISTS(SELECT 1 FROM recurring_feed_occurrence_links WHERE cycle_id=NEW.cycle_id)
 OR NOT EXISTS(SELECT 1 FROM interval_occurrences o JOIN recurring_feed_schedule_bindings b ON b.schedule_id=o.schedule_id WHERE o.cycle_id=NEW.cycle_id)
BEGIN SELECT RAISE(ABORT,'feed occurrence link'); END;
CREATE TRIGGER feed_occurrence_link_fixed BEFORE UPDATE ON recurring_feed_occurrence_links
BEGIN SELECT RAISE(ABORT,'feed occurrence link immutable'); END;
CREATE TRIGGER feed_occurrence_link_retained BEFORE DELETE ON recurring_feed_occurrence_links
BEGIN SELECT RAISE(ABORT,'feed occurrence link retained'); END;
CREATE TRIGGER feed_run_insert BEFORE INSERT ON recurring_feed_runs
WHEN EXISTS(SELECT 1 FROM recurring_feed_runs WHERE id=NEW.id OR cycle_id=NEW.cycle_id OR (schedule_id=NEW.schedule_id AND schedule_revision=NEW.schedule_revision AND previous_tick=NEW.previous_tick))
 OR NEW.phase<>0 OR NEW.attempts<>0 OR NEW.cancel_requested<>0 OR NEW.active_generation IS NOT NULL
 OR NOT EXISTS(SELECT 1 FROM interval_occurrences o JOIN recurring_feed_schedule_bindings b ON b.schedule_id=o.schedule_id
  JOIN recurring_cycle_policies p ON p.cycle_id=o.cycle_id JOIN discovery_cycles c ON c.id=o.cycle_id JOIN recurring_interests i ON i.id=b.interest_id
  JOIN discovery_feed_configurations f ON f.source_id=NEW.source_id AND f.revision=NEW.configuration_revision
  JOIN recurring_feed_occurrence_links l ON l.cycle_id=o.cycle_id
  WHERE o.cycle_id=NEW.cycle_id AND o.schedule_id=NEW.schedule_id AND o.revision=NEW.schedule_revision AND o.previous_tick=NEW.previous_tick
   AND o.observed_at=NEW.observed_at AND o.scheduled_for=NEW.not_before AND p.interest_id=b.interest_id AND p.purpose=0
   AND b.source_id=NEW.source_id AND i.principal_id=c.principal_id AND i.library_id=c.library_id AND c.admitted=0 AND c.closed=0)
BEGIN SELECT RAISE(ABORT,'feed run original binding'); END;
CREATE TRIGGER feed_run_fixed BEFORE UPDATE ON recurring_feed_runs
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
   AND EXISTS(SELECT 1 FROM recurring_feed_attempts a WHERE a.run_id=OLD.id AND a.generation=OLD.attempts
    AND a.stopped_at IS NOT NULL AND a.result_phase=NEW.phase AND a.retry_at=NEW.not_before))
 )
BEGIN SELECT RAISE(ABORT,'feed run immutable plan'); END;
CREATE TRIGGER feed_run_retained BEFORE DELETE ON recurring_feed_runs
BEGIN SELECT RAISE(ABORT,'feed run retained'); END;

-- Source-run capacity is independent of acquisition byte/slot accounting. History is retained.
CREATE TABLE recurring_feed_attempts (
 run_id INTEGER NOT NULL REFERENCES recurring_feed_runs(id) ON DELETE RESTRICT,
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
 FOREIGN KEY(active_run_id,generation) REFERENCES recurring_feed_runs(id,active_generation) DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE INDEX feed_run_ready ON recurring_feed_runs(phase,not_before,id);
CREATE TRIGGER feed_attempt_insert BEFORE INSERT ON recurring_feed_attempts
WHEN EXISTS(SELECT 1 FROM recurring_feed_attempts WHERE run_id=NEW.run_id AND (generation=NEW.generation OR stopped_at IS NULL))
 OR NEW.stopped_at IS NOT NULL OR NEW.dispatched_at IS NOT NULL OR NEW.observed_at<>NEW.claimed_at
 OR NOT EXISTS(SELECT 1 FROM recurring_feed_runs r JOIN acquisition_state s ON s.id=r.state_id
  WHERE r.id=NEW.run_id AND r.phase=1 AND r.attempts=NEW.generation AND r.active_generation=NEW.generation
   AND NEW.incarnation=s.execution_incarnation AND r.not_before<=NEW.claimed_at)
 OR NEW.generation<>1+(SELECT coalesce(max(generation),0) FROM recurring_feed_attempts WHERE run_id=NEW.run_id)
BEGIN SELECT RAISE(ABORT,'feed attempt original claim'); END;
CREATE TRIGGER feed_attempt_update BEFORE UPDATE ON recurring_feed_attempts
WHEN NEW.run_id<>OLD.run_id OR NEW.generation<>OLD.generation OR NEW.owner<>OLD.owner OR NEW.incarnation<>OLD.incarnation
 OR NEW.claimed_at<>OLD.claimed_at OR OLD.stopped_at IS NOT NULL
 OR (OLD.dispatched_at IS NOT NULL AND (NEW.dispatched_at IS NOT OLD.dispatched_at OR NEW.dispatch_failure IS NOT OLD.dispatch_failure OR NEW.dispatch_retry_at IS NOT OLD.dispatch_retry_at))
 OR (NEW.dispatched_at IS NOT OLD.dispatched_at AND NEW.dispatched_at<>NEW.observed_at)
 OR NEW.observed_at<OLD.observed_at OR NEW.lease_until<OLD.lease_until
 OR (NEW.stopped_at IS NULL AND NOT EXISTS(SELECT 1 FROM recurring_feed_runs r WHERE r.id=OLD.run_id AND r.phase=1))
BEGIN SELECT RAISE(ABORT,'feed attempt retained fence'); END;
CREATE TRIGGER feed_attempt_retained BEFORE DELETE ON recurring_feed_attempts
BEGIN SELECT RAISE(ABORT,'feed attempt retained'); END;

-- A positive run result links its one complete bounded document to the exact stopped attempt.
CREATE TABLE recurring_feed_observations (
 run_id INTEGER PRIMARY KEY REFERENCES recurring_feed_runs(id) ON DELETE RESTRICT,
 generation INTEGER NOT NULL,
 cycle_id INTEGER NOT NULL UNIQUE,
 sequence INTEGER NOT NULL CHECK(sequence=1),
 byte_length INTEGER NOT NULL CHECK(byte_length BETWEEN 0 AND 4194304),
 status INTEGER NOT NULL CHECK(status BETWEEN 200 AND 299),
 redirects INTEGER NOT NULL CHECK(redirects BETWEEN 0 AND 10),
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0),
 FOREIGN KEY(run_id,generation) REFERENCES recurring_feed_attempts(run_id,generation) ON DELETE RESTRICT,
 FOREIGN KEY(cycle_id,sequence) REFERENCES recurring_source_pages(cycle_id,sequence) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TABLE recurring_feed_observation_links (
 cycle_id INTEGER PRIMARY KEY REFERENCES recurring_feed_observations(cycle_id) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED,
 sequence INTEGER NOT NULL CHECK(sequence=1),
 FOREIGN KEY(cycle_id,sequence) REFERENCES recurring_source_pages(cycle_id,sequence) ON DELETE RESTRICT
) STRICT;
CREATE TRIGGER feed_observation_page AFTER INSERT ON recurring_source_pages
WHEN EXISTS(SELECT 1 FROM recurring_feed_runs WHERE cycle_id=NEW.cycle_id)
BEGIN
 INSERT INTO recurring_feed_observation_links(cycle_id,sequence) VALUES(NEW.cycle_id,NEW.sequence);
 SELECT CASE WHEN NOT EXISTS(SELECT 1 FROM recurring_feed_observation_links WHERE cycle_id=NEW.cycle_id AND sequence=NEW.sequence) THEN RAISE(ABORT,'complete feed observation link') END;
END;
CREATE TRIGGER feed_observation_insert BEFORE INSERT ON recurring_feed_observations
WHEN EXISTS(SELECT 1 FROM recurring_feed_observations WHERE run_id=NEW.run_id OR cycle_id=NEW.cycle_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_feed_runs r JOIN recurring_feed_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts
  JOIN discovery_feed_configurations f ON f.source_id=r.source_id AND f.revision=r.configuration_revision
  WHERE r.id=NEW.run_id AND r.cycle_id=NEW.cycle_id AND r.phase=1 AND a.generation=NEW.generation
   AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL AND NEW.byte_length<=f.max_bytes)
BEGIN SELECT RAISE(ABORT,'feed observation exact dispatched attempt'); END;
CREATE TRIGGER feed_observation_fixed BEFORE UPDATE ON recurring_feed_observations BEGIN SELECT RAISE(ABORT,'feed observation immutable'); END;
CREATE TRIGGER feed_observation_retained BEFORE DELETE ON recurring_feed_observations BEGIN SELECT RAISE(ABORT,'feed observation retained'); END;
CREATE TRIGGER feed_observation_link_insert BEFORE INSERT ON recurring_feed_observation_links
WHEN EXISTS(SELECT 1 FROM recurring_feed_observation_links WHERE cycle_id=NEW.cycle_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_feed_runs WHERE cycle_id=NEW.cycle_id)
BEGIN SELECT RAISE(ABORT,'feed observation link'); END;
CREATE TRIGGER feed_observation_link_fixed BEFORE UPDATE ON recurring_feed_observation_links BEGIN SELECT RAISE(ABORT,'feed observation link immutable'); END;
CREATE TRIGGER feed_observation_link_retained BEFORE DELETE ON recurring_feed_observation_links BEGIN SELECT RAISE(ABORT,'feed observation link retained'); END;
CREATE TRIGGER feed_attempt_result BEFORE UPDATE ON recurring_feed_attempts
WHEN NEW.stopped_at IS NOT NULL AND (
 (NEW.dispatched_at IS NULL AND NEW.recovery_owner IS NULL)
 OR (NEW.result_phase=0 AND NEW.recovery_owner IS NULL AND (NEW.dispatch_failure<>1 OR NEW.retry_at IS NOT NEW.dispatch_retry_at))
 OR (NEW.recovery_owner IS NOT NULL AND NEW.result_phase=4)
 OR (NEW.recovery_owner IS NOT NULL AND OLD.dispatched_at IS NOT NULL AND (NEW.recovery_owner=OLD.owner OR NOT EXISTS(SELECT 1 FROM recurring_feed_runs WHERE id=OLD.run_id AND phase=3)))
 OR (NEW.result_phase=4 AND NOT EXISTS(SELECT 1 FROM recurring_feed_observations WHERE run_id=NEW.run_id AND generation=NEW.generation))
 OR (NEW.result_phase<>4 AND EXISTS(SELECT 1 FROM recurring_feed_observations WHERE run_id=NEW.run_id AND generation=NEW.generation))
)
BEGIN SELECT RAISE(ABORT,'feed stopped result companion'); END;

-- Discovery-source restrictions are conservative across every configured URI of that stable source.
CREATE TABLE recurring_feed_cooldown_events (
 source_id INTEGER NOT NULL REFERENCES discovery_sources(id) ON DELETE RESTRICT,
 run_id INTEGER NOT NULL,
 generation INTEGER NOT NULL,
 hop INTEGER NOT NULL CHECK(hop BETWEEN 0 AND 10),
 status INTEGER NOT NULL CHECK(status BETWEEN 300 AND 399 OR status IN(429,503)),
 key_id INTEGER NOT NULL DEFAULT 1 CHECK(key_id=1) REFERENCES source_cooldown_keys(id) ON DELETE RESTRICT,
 host_tag BLOB NOT NULL CHECK(length(host_tag)=32),
 received_at INTEGER NOT NULL CHECK(received_at>=0),
 not_before INTEGER CHECK(not_before>=0),
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0),
 PRIMARY KEY(run_id,generation,hop),
 UNIQUE(source_id,run_id,generation,hop),
 FOREIGN KEY(run_id,generation) REFERENCES recurring_feed_attempts(run_id,generation) ON DELETE RESTRICT
) STRICT;
CREATE TABLE recurring_feed_cooldowns (
 source_id INTEGER PRIMARY KEY REFERENCES discovery_sources(id) ON DELETE RESTRICT,
 revision INTEGER NOT NULL CHECK(revision>0),
 observed_at INTEGER NOT NULL CHECK(observed_at>=0),
 not_before INTEGER CHECK(not_before>=0),
 last_run INTEGER NOT NULL,
 last_generation INTEGER NOT NULL,
 last_hop INTEGER NOT NULL,
 cleared INTEGER NOT NULL DEFAULT 0 CHECK(cleared IN(0,1)),
 cleared_at INTEGER,
 CHECK((cleared=0 AND cleared_at IS NULL) OR (cleared=1 AND not_before=0 AND cleared_at>=0 AND observed_at=cleared_at)),
 FOREIGN KEY(source_id,last_run,last_generation,last_hop) REFERENCES recurring_feed_cooldown_events(source_id,run_id,generation,hop) ON DELETE RESTRICT
) STRICT;
CREATE TRIGGER feed_cooldown_event_insert BEFORE INSERT ON recurring_feed_cooldown_events
WHEN EXISTS(SELECT 1 FROM recurring_feed_cooldown_events WHERE run_id=NEW.run_id AND generation=NEW.generation AND hop=NEW.hop)
 OR NOT EXISTS(SELECT 1 FROM recurring_feed_runs r JOIN recurring_feed_attempts a ON a.active_run_id=r.id
  WHERE r.id=NEW.run_id AND r.source_id=NEW.source_id AND a.generation=NEW.generation AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL)
BEGIN SELECT RAISE(ABORT,'feed cooldown original response'); END;
CREATE TRIGGER feed_cooldown_event_project AFTER INSERT ON recurring_feed_cooldown_events
BEGIN
 INSERT INTO recurring_feed_cooldowns(source_id,revision,observed_at,not_before,last_run,last_generation,last_hop)
 SELECT NEW.source_id,1,NEW.received_at,NEW.not_before,NEW.run_id,NEW.generation,NEW.hop WHERE NOT EXISTS(SELECT 1 FROM recurring_feed_cooldowns WHERE source_id=NEW.source_id);
 UPDATE recurring_feed_cooldowns SET revision=revision+1,observed_at=max(observed_at,NEW.received_at),
 not_before=CASE WHEN not_before IS NULL OR NEW.not_before IS NULL THEN NULL ELSE max(not_before,NEW.not_before) END,
 last_run=NEW.run_id,last_generation=NEW.generation,last_hop=NEW.hop,cleared=0,cleared_at=NULL
 WHERE source_id=NEW.source_id AND (last_run<>NEW.run_id OR last_generation<>NEW.generation OR last_hop<>NEW.hop);
 SELECT CASE WHEN NOT EXISTS(SELECT 1 FROM recurring_feed_cooldowns WHERE source_id=NEW.source_id AND last_run=NEW.run_id AND last_generation=NEW.generation AND last_hop=NEW.hop) THEN RAISE(ABORT,'complete feed cooldown projection') END;
END;
CREATE TRIGGER feed_cooldown_event_fixed BEFORE UPDATE ON recurring_feed_cooldown_events BEGIN SELECT RAISE(ABORT,'feed cooldown event immutable'); END;
CREATE TRIGGER feed_cooldown_event_retained BEFORE DELETE ON recurring_feed_cooldown_events BEGIN SELECT RAISE(ABORT,'feed cooldown event retained'); END;
CREATE TRIGGER feed_cooldown_insert BEFORE INSERT ON recurring_feed_cooldowns
WHEN EXISTS(SELECT 1 FROM recurring_feed_cooldowns WHERE source_id=NEW.source_id) OR NOT EXISTS(SELECT 1 FROM recurring_feed_cooldown_events WHERE source_id=NEW.source_id AND run_id=NEW.last_run AND generation=NEW.last_generation AND hop=NEW.last_hop AND received_at=NEW.observed_at AND not_before IS NEW.not_before)
 OR (NOT EXISTS(SELECT 1 FROM recurring_feed_cooldowns WHERE source_id=NEW.source_id) AND NEW.revision<>1)
BEGIN SELECT RAISE(ABORT,'feed cooldown response head'); END;
CREATE TRIGGER feed_cooldown_update BEFORE UPDATE ON recurring_feed_cooldowns
WHEN NEW.source_id<>OLD.source_id OR NEW.revision<>OLD.revision+1 OR NOT (
 (NEW.cleared=1 AND NEW.not_before=0 AND NEW.last_run=OLD.last_run AND NEW.last_generation=OLD.last_generation AND NEW.last_hop=OLD.last_hop)
 OR (NEW.cleared=0 AND EXISTS(SELECT 1 FROM recurring_feed_cooldown_events e WHERE e.source_id=NEW.source_id AND e.run_id=NEW.last_run AND e.generation=NEW.last_generation AND e.hop=NEW.last_hop
  AND (NEW.last_run<>OLD.last_run OR NEW.last_generation<>OLD.last_generation OR NEW.last_hop<>OLD.last_hop)
  AND NEW.observed_at=max(OLD.observed_at,e.received_at)
  AND NEW.not_before IS (CASE WHEN OLD.not_before IS NULL OR e.not_before IS NULL THEN NULL ELSE max(OLD.not_before,e.not_before) END)))
)
BEGIN SELECT RAISE(ABORT,'feed cooldown checked transition'); END;
CREATE TRIGGER feed_cooldown_retained BEFORE DELETE ON recurring_feed_cooldowns BEGIN SELECT RAISE(ABORT,'feed cooldown retained'); END;

-- One shared host head for actual feed 429/503 responses; acquisition provenance stays distinct.
CREATE TABLE recurring_feed_host_cooldowns (
 id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),
 key_id INTEGER NOT NULL DEFAULT 1 CHECK(key_id=1) REFERENCES source_cooldown_keys(id) ON DELETE RESTRICT,
 principal_id INTEGER NOT NULL REFERENCES authority_principals(id) ON DELETE RESTRICT,
 library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
 host_tag BLOB NOT NULL CHECK(length(host_tag)=32),
 revision INTEGER NOT NULL CHECK(revision>0),
 observed_at INTEGER NOT NULL CHECK(observed_at>=0),
 not_before INTEGER CHECK(not_before>=0),
 last_source INTEGER NOT NULL,
 last_run INTEGER NOT NULL,
 last_generation INTEGER NOT NULL,
 last_hop INTEGER NOT NULL,
 cleared_at INTEGER CHECK(cleared_at>=0),
 CHECK(cleared_at IS NULL OR not_before=0),
 UNIQUE(principal_id,library_id,host_tag),
 FOREIGN KEY(last_source,last_run,last_generation,last_hop) REFERENCES recurring_feed_cooldown_events(source_id,run_id,generation,hop) ON DELETE RESTRICT
) STRICT;
CREATE INDEX feed_host_scope_id ON recurring_feed_host_cooldowns(principal_id,library_id,id);
CREATE TRIGGER feed_host_event_project AFTER INSERT ON recurring_feed_cooldown_events
WHEN NEW.status IN(429,503)
BEGIN
 INSERT INTO recurring_feed_host_cooldowns(principal_id,library_id,host_tag,revision,observed_at,not_before,last_source,last_run,last_generation,last_hop)
 SELECT s.principal_id,s.library_id,NEW.host_tag,1,NEW.received_at,NEW.not_before,NEW.source_id,NEW.run_id,NEW.generation,NEW.hop FROM discovery_sources s WHERE s.id=NEW.source_id
  AND NOT EXISTS(SELECT 1 FROM recurring_feed_host_cooldowns h WHERE h.principal_id=s.principal_id AND h.library_id=s.library_id AND h.host_tag=NEW.host_tag);
 UPDATE recurring_feed_host_cooldowns SET revision=revision+1,observed_at=max(observed_at,NEW.received_at),
 not_before=CASE WHEN not_before IS NULL OR NEW.not_before IS NULL THEN NULL ELSE max(not_before,NEW.not_before) END,
 last_source=NEW.source_id,last_run=NEW.run_id,last_generation=NEW.generation,last_hop=NEW.hop,cleared_at=NULL
 WHERE (principal_id,library_id)=(SELECT principal_id,library_id FROM discovery_sources WHERE id=NEW.source_id) AND host_tag=NEW.host_tag
  AND (last_run<>NEW.run_id OR last_generation<>NEW.generation OR last_hop<>NEW.hop);
 SELECT CASE WHEN NOT EXISTS(SELECT 1 FROM recurring_feed_host_cooldowns h JOIN discovery_sources s ON s.id=NEW.source_id
  WHERE h.principal_id=s.principal_id AND h.library_id=s.library_id AND h.host_tag=NEW.host_tag AND h.last_source=NEW.source_id AND h.last_run=NEW.run_id AND h.last_generation=NEW.generation AND h.last_hop=NEW.hop)
 THEN RAISE(ABORT,'complete shared feed host restriction') END;
END;
CREATE TRIGGER feed_host_insert BEFORE INSERT ON recurring_feed_host_cooldowns
WHEN EXISTS(SELECT 1 FROM recurring_feed_host_cooldowns WHERE id=NEW.id OR (principal_id=NEW.principal_id AND library_id=NEW.library_id AND host_tag=NEW.host_tag))
 OR NEW.revision<>1 OR NEW.cleared_at IS NOT NULL
 OR NOT EXISTS(SELECT 1 FROM recurring_feed_cooldown_events e JOIN discovery_sources s ON s.id=e.source_id
  WHERE e.source_id=NEW.last_source AND e.run_id=NEW.last_run AND e.generation=NEW.last_generation AND e.hop=NEW.last_hop
   AND s.principal_id=NEW.principal_id AND s.library_id=NEW.library_id AND e.host_tag=NEW.host_tag AND e.key_id=NEW.key_id
   AND e.status IN(429,503) AND NEW.observed_at=e.received_at AND NEW.not_before IS e.not_before)
BEGIN SELECT RAISE(ABORT,'shared feed host original event'); END;
CREATE TRIGGER feed_host_update BEFORE UPDATE ON recurring_feed_host_cooldowns
WHEN NEW.id<>OLD.id OR NEW.key_id<>OLD.key_id OR NEW.principal_id<>OLD.principal_id OR NEW.library_id<>OLD.library_id OR NEW.host_tag<>OLD.host_tag
 OR NEW.revision<>OLD.revision+1 OR NOT (
  (NEW.cleared_at IS NOT NULL AND NEW.not_before=0 AND NEW.observed_at=max(OLD.observed_at,NEW.cleared_at)
   AND NEW.last_source=OLD.last_source AND NEW.last_run=OLD.last_run AND NEW.last_generation=OLD.last_generation AND NEW.last_hop=OLD.last_hop)
  OR (NEW.cleared_at IS NULL AND EXISTS(SELECT 1 FROM recurring_feed_cooldown_events e JOIN discovery_sources s ON s.id=e.source_id
   WHERE e.source_id=NEW.last_source AND e.run_id=NEW.last_run AND e.generation=NEW.last_generation AND e.hop=NEW.last_hop
    AND (NEW.last_run<>OLD.last_run OR NEW.last_generation<>OLD.last_generation OR NEW.last_hop<>OLD.last_hop)
    AND s.principal_id=NEW.principal_id AND s.library_id=NEW.library_id AND e.host_tag=NEW.host_tag AND e.key_id=NEW.key_id AND e.status IN(429,503)
    AND NEW.observed_at=max(OLD.observed_at,e.received_at)
    AND NEW.not_before IS (CASE WHEN OLD.not_before IS NULL OR e.not_before IS NULL THEN NULL ELSE max(OLD.not_before,e.not_before) END)))
 )
BEGIN SELECT RAISE(ABORT,'shared feed host checked transition'); END;
CREATE TRIGGER feed_host_retained BEFORE DELETE ON recurring_feed_host_cooldowns BEGIN SELECT RAISE(ABORT,'shared feed host retained'); END;
