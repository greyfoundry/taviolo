-- Published31 plans retain their original observe contract.
ALTER TABLE recurring_opds2_runs ADD COLUMN mode INTEGER NOT NULL DEFAULT 0 CHECK(mode IN(0,1));
CREATE TRIGGER opds2_run_mode_fixed BEFORE UPDATE OF mode ON recurring_opds2_runs
WHEN NEW.mode<>OLD.mode BEGIN SELECT RAISE(ABORT,'OPDS2 run immutable mode'); END;
-- Typed dispatch intent and completed owned HTTP observations. Catalog byte custody
-- retains its original supplied-input semantics; only these receipts claim HTTP.
CREATE UNIQUE INDEX opds2_attempt_dispatch_identity ON recurring_opds2_attempts(run_id,generation,dispatched_at);
CREATE UNIQUE INDEX opds2_run_result_identity ON recurring_opds2_runs(id,phase);
CREATE TABLE recurring_opds2_dispatches (
 run_id INTEGER NOT NULL,
 generation INTEGER NOT NULL CHECK(generation BETWEEN 1 AND 4294967295),
 began_at INTEGER NOT NULL CHECK(began_at>=0),
 failure INTEGER NOT NULL CHECK(failure IN(0,1)),
 retry_at INTEGER CHECK(retry_at>=0),
 PRIMARY KEY(run_id,generation),
 CHECK((failure=0 AND retry_at IS NULL) OR (failure=1 AND retry_at IS NOT NULL)),
 FOREIGN KEY(run_id,generation) REFERENCES recurring_opds2_attempts(run_id,generation) ON DELETE RESTRICT,
 FOREIGN KEY(run_id,generation) REFERENCES recurring_opds2_dispatch_links(run_id,generation)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TABLE recurring_opds2_dispatch_links (
 run_id INTEGER NOT NULL,
 generation INTEGER NOT NULL,
 began_at INTEGER NOT NULL,
 PRIMARY KEY(run_id,generation),
 FOREIGN KEY(run_id,generation) REFERENCES recurring_opds2_dispatches(run_id,generation) ON DELETE RESTRICT,
 FOREIGN KEY(run_id,generation,began_at) REFERENCES recurring_opds2_attempts(run_id,generation,dispatched_at)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER opds2_dispatch_insert BEFORE INSERT ON recurring_opds2_dispatches
WHEN EXISTS(SELECT 1 FROM recurring_opds2_dispatches WHERE run_id=NEW.run_id AND generation=NEW.generation)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds2_runs r JOIN recurring_opds2_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts
 WHERE r.id=NEW.run_id AND a.generation=NEW.generation AND r.phase=1 AND r.cancel_requested=0
 AND a.dispatched_at IS NULL AND a.stopped_at IS NULL AND a.observed_at<=NEW.began_at AND a.lease_until>NEW.began_at)
BEGIN SELECT RAISE(ABORT,'OPDS2 dispatch original active context'); END;
CREATE TRIGGER opds2_dispatch_fixed BEFORE UPDATE ON recurring_opds2_dispatches
BEGIN SELECT RAISE(ABORT,'OPDS2 dispatch immutable'); END;
CREATE TRIGGER opds2_dispatch_retained BEFORE DELETE ON recurring_opds2_dispatches
BEGIN SELECT RAISE(ABORT,'OPDS2 dispatch retained'); END;
CREATE TRIGGER opds2_dispatch_link_insert BEFORE INSERT ON recurring_opds2_dispatch_links
WHEN EXISTS(SELECT 1 FROM recurring_opds2_dispatch_links WHERE run_id=NEW.run_id AND generation=NEW.generation)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds2_dispatches d JOIN recurring_opds2_attempts a ON a.run_id=d.run_id AND a.generation=d.generation
 WHERE d.run_id=NEW.run_id AND d.generation=NEW.generation AND d.began_at=NEW.began_at
 AND a.dispatched_at=d.began_at AND a.dispatch_failure=d.failure AND a.dispatch_retry_at IS d.retry_at)
BEGIN SELECT RAISE(ABORT,'OPDS2 dispatch complete context'); END;
CREATE TRIGGER opds2_dispatch_link_fixed BEFORE UPDATE ON recurring_opds2_dispatch_links
BEGIN SELECT RAISE(ABORT,'OPDS2 dispatch link immutable'); END;
CREATE TRIGGER opds2_dispatch_link_retained BEFORE DELETE ON recurring_opds2_dispatch_links
BEGIN SELECT RAISE(ABORT,'OPDS2 dispatch link retained'); END;
DROP TRIGGER opds2_ownership_no_dispatch_or_success;
CREATE TRIGGER opds2_owned_dispatch_guard BEFORE UPDATE ON recurring_opds2_attempts
WHEN (OLD.dispatched_at IS NULL AND NEW.dispatched_at IS NOT NULL AND NOT EXISTS(
 SELECT 1 FROM recurring_opds2_dispatches d WHERE d.run_id=NEW.run_id AND d.generation=NEW.generation
 AND d.began_at=NEW.dispatched_at AND d.failure=NEW.dispatch_failure AND d.retry_at IS NEW.dispatch_retry_at))
 OR (NEW.stopped_at IS NOT NULL AND NEW.recovery_owner IS NULL AND NEW.dispatched_at IS NULL)
BEGIN SELECT RAISE(ABORT,'OPDS2 ownership foundation requires a complete owned consumer context'); END;
CREATE TRIGGER opds2_dispatch_ack AFTER UPDATE ON recurring_opds2_attempts
WHEN OLD.dispatched_at IS NULL AND NEW.dispatched_at IS NOT NULL
BEGIN
 INSERT INTO recurring_opds2_dispatch_links(run_id,generation,began_at) VALUES(NEW.run_id,NEW.generation,NEW.dispatched_at);
 SELECT CASE WHEN NOT EXISTS(SELECT 1 FROM recurring_opds2_dispatch_links WHERE run_id=NEW.run_id AND generation=NEW.generation AND began_at=NEW.dispatched_at)
 THEN RAISE(ABORT,'complete OPDS2 dispatch acknowledgement') END;
END;

CREATE TABLE recurring_opds2_observations (
 run_id INTEGER PRIMARY KEY REFERENCES recurring_opds2_runs(id) ON DELETE RESTRICT,
 generation INTEGER NOT NULL CHECK(generation BETWEEN 1 AND 4294967295),
 catalog_source INTEGER NOT NULL,
 catalog_revision INTEGER NOT NULL CHECK(catalog_revision>0),
 byte_length INTEGER NOT NULL CHECK(byte_length BETWEEN 1 AND 4194304),
 status INTEGER NOT NULL CHECK(status BETWEEN 200 AND 299),
 redirects INTEGER NOT NULL CHECK(redirects BETWEEN 0 AND 10),
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0),
 UNIQUE(catalog_source,catalog_revision),
 FOREIGN KEY(run_id,generation) REFERENCES recurring_opds2_dispatches(run_id,generation) ON DELETE RESTRICT,
 FOREIGN KEY(catalog_source,catalog_revision) REFERENCES discovery_opds2_catalog_completions(source_id,revision) ON DELETE RESTRICT,
 FOREIGN KEY(run_id) REFERENCES recurring_opds2_observation_links(run_id) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TABLE recurring_opds2_observation_links (
 run_id INTEGER PRIMARY KEY REFERENCES recurring_opds2_observations(run_id) ON DELETE RESTRICT,
 generation INTEGER NOT NULL,
 result_phase INTEGER NOT NULL DEFAULT 4 CHECK(result_phase=4),
 FOREIGN KEY(run_id,generation) REFERENCES recurring_opds2_attempts(run_id,generation) ON DELETE RESTRICT,
 FOREIGN KEY(run_id,result_phase) REFERENCES recurring_opds2_runs(id,phase) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER opds2_observation_insert BEFORE INSERT ON recurring_opds2_observations
WHEN EXISTS(SELECT 1 FROM recurring_opds2_observations WHERE run_id=NEW.run_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds2_runs r JOIN recurring_opds2_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts
 JOIN discovery_opds2_catalogs c ON c.source_id=NEW.catalog_source AND c.revision=NEW.catalog_revision
 WHERE r.id=NEW.run_id AND r.mode=0 AND r.phase=1 AND r.cancel_requested=0 AND a.generation=NEW.generation
 AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL AND c.source_id=r.source_id
 AND c.configuration_revision=r.configuration_revision AND c.byte_count=NEW.byte_length
 AND NEW.recorded_at>=a.observed_at AND NEW.recorded_at<a.lease_until)
BEGIN SELECT RAISE(ABORT,'OPDS2 owned observation original context'); END;
CREATE TRIGGER opds2_observation_fixed BEFORE UPDATE ON recurring_opds2_observations
BEGIN SELECT RAISE(ABORT,'OPDS2 owned observation immutable'); END;
CREATE TRIGGER opds2_observation_retained BEFORE DELETE ON recurring_opds2_observations
BEGIN SELECT RAISE(ABORT,'OPDS2 owned observation retained'); END;
CREATE TRIGGER opds2_observation_link_insert BEFORE INSERT ON recurring_opds2_observation_links
WHEN EXISTS(SELECT 1 FROM recurring_opds2_observation_links WHERE run_id=NEW.run_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds2_observations o JOIN recurring_opds2_attempts a ON a.run_id=o.run_id AND a.generation=o.generation
 WHERE o.run_id=NEW.run_id AND o.generation=NEW.generation AND a.stopped_at IS NOT NULL AND a.result_phase=4)
BEGIN SELECT RAISE(ABORT,'OPDS2 owned observation complete result'); END;
CREATE TRIGGER opds2_observation_link_fixed BEFORE UPDATE ON recurring_opds2_observation_links
BEGIN SELECT RAISE(ABORT,'OPDS2 observation link immutable'); END;
CREATE TRIGGER opds2_observation_link_retained BEFORE DELETE ON recurring_opds2_observation_links
BEGIN SELECT RAISE(ABORT,'OPDS2 observation link retained'); END;
CREATE TRIGGER opds2_owned_result_guard BEFORE UPDATE ON recurring_opds2_attempts
WHEN NEW.stopped_at IS NOT NULL AND (
 (NEW.result_phase=4 AND (NEW.recovery_owner IS NOT NULL OR NEW.dispatched_at IS NULL OR NOT EXISTS(
 SELECT 1 FROM recurring_opds2_runs r WHERE r.id=NEW.run_id AND
 ((r.mode=0 AND EXISTS(SELECT 1 FROM recurring_opds2_observations o WHERE o.run_id=r.id AND o.generation=NEW.generation))
 OR (r.mode=1 AND EXISTS(SELECT 1 FROM recurring_opds2_pending_results p WHERE p.run_id=r.id AND p.generation=NEW.generation))))))
 OR (NEW.result_phase<>4 AND (EXISTS(SELECT 1 FROM recurring_opds2_observations WHERE run_id=NEW.run_id AND generation=NEW.generation)
 OR EXISTS(SELECT 1 FROM recurring_opds2_pending_results WHERE run_id=NEW.run_id AND generation=NEW.generation))))
BEGIN SELECT RAISE(ABORT,'OPDS2 ownership foundation requires a complete owned observation'); END;
CREATE TRIGGER opds2_observation_ack AFTER UPDATE ON recurring_opds2_attempts
WHEN OLD.stopped_at IS NULL AND NEW.stopped_at IS NOT NULL AND NEW.result_phase=4
 AND EXISTS(SELECT 1 FROM recurring_opds2_runs WHERE id=NEW.run_id AND mode=0)
BEGIN
 INSERT INTO recurring_opds2_observation_links(run_id,generation) VALUES(NEW.run_id,NEW.generation);
 SELECT CASE WHEN NOT EXISTS(SELECT 1 FROM recurring_opds2_observation_links WHERE run_id=NEW.run_id AND generation=NEW.generation)
 THEN RAISE(ABORT,'complete OPDS2 owned observation acknowledgement') END;
END;

-- Actual OPDS2 response restrictions retain their distinct run provenance.
DROP TRIGGER opds2_ownership_no_page;
DROP TRIGGER opds2_ownership_no_capture;
DROP TRIGGER opds2_ownership_no_projection_mode;
CREATE TRIGGER opds2_owned_projection_mode BEFORE INSERT ON recurring_opds2_modes
WHEN EXISTS(SELECT 1 FROM recurring_opds2_runs WHERE cycle_id=NEW.cycle_id)
 AND NOT ((NEW.kind=0 AND EXISTS(SELECT 1 FROM recurring_opds2_runs r JOIN recurring_opds2_observations o ON o.run_id=r.id
 JOIN recurring_opds2_observation_links a ON a.run_id=o.run_id AND a.generation=o.generation
 WHERE r.cycle_id=NEW.cycle_id AND r.mode=0 AND r.phase=4 AND o.catalog_source=NEW.source_id))
 OR (NEW.kind=1 AND EXISTS(SELECT 1 FROM recurring_opds2_runs r JOIN recurring_opds2_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts
 WHERE r.cycle_id=NEW.cycle_id AND r.mode=1 AND r.phase=1 AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL AND r.source_id=NEW.source_id)))
BEGIN SELECT RAISE(ABORT,'OPDS2 ownership foundation has no completed projection for this cycle'); END;
CREATE TRIGGER opds2_owned_page BEFORE INSERT ON discovery_pages
WHEN EXISTS(SELECT 1 FROM recurring_opds2_runs WHERE cycle_id=NEW.cycle_id)
 AND (NEW.sequence<>1 OR NOT EXISTS(SELECT 1 FROM recurring_opds2_runs r JOIN recurring_opds2_observations o ON o.run_id=r.id
 JOIN recurring_opds2_observation_links a ON a.run_id=o.run_id AND a.generation=o.generation
 JOIN recurring_opds2_modes m ON m.cycle_id=r.cycle_id AND m.kind=0 AND m.source_id=o.catalog_source
 JOIN recurring_opds2_pages p ON p.cycle_id=r.cycle_id AND p.sequence=1 AND p.catalog_source_id=o.catalog_source AND p.catalog_revision=o.catalog_revision
 WHERE r.cycle_id=NEW.cycle_id AND r.phase=4))
BEGIN SELECT RAISE(ABORT,'OPDS2 ownership foundation has no completed observation for this cycle'); END;
CREATE TRIGGER opds2_owned_capture BEFORE INSERT ON discovery_cycle_items
WHEN EXISTS(SELECT 1 FROM recurring_opds2_runs WHERE cycle_id=NEW.cycle_id)
 AND NOT EXISTS(SELECT 1 FROM recurring_opds2_runs r JOIN recurring_opds2_observations o ON o.run_id=r.id
 JOIN recurring_opds2_observation_links a ON a.run_id=o.run_id AND a.generation=o.generation
 JOIN recurring_opds2_modes m ON m.cycle_id=r.cycle_id AND m.kind=0 AND m.source_id=o.catalog_source
 JOIN recurring_opds2_pages p ON p.cycle_id=r.cycle_id AND p.sequence=1 AND p.catalog_source_id=o.catalog_source AND p.catalog_revision=o.catalog_revision
 WHERE r.cycle_id=NEW.cycle_id AND r.mode=0 AND r.phase=4)
 AND NOT EXISTS(SELECT 1 FROM recurring_opds2_runs r JOIN recurring_opds2_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts
 JOIN recurring_opds2_modes m ON m.cycle_id=r.cycle_id AND m.kind=1 AND m.source_id=r.source_id
 WHERE r.cycle_id=NEW.cycle_id AND r.mode=1 AND r.phase=1 AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL)
BEGIN SELECT RAISE(ABORT,'OPDS2 ownership foundation has no managed capture for this cycle'); END;
CREATE TABLE recurring_opds2_cooldown_events (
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
 FOREIGN KEY(run_id,generation) REFERENCES recurring_opds2_attempts(run_id,generation) ON DELETE RESTRICT
) STRICT;
CREATE TABLE recurring_opds2_cooldowns (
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
 FOREIGN KEY(source_id,last_run,last_generation,last_hop) REFERENCES recurring_opds2_cooldown_events(source_id,run_id,generation,hop) ON DELETE RESTRICT
) STRICT;
CREATE TRIGGER opds2_cooldown_event_insert BEFORE INSERT ON recurring_opds2_cooldown_events
WHEN EXISTS(SELECT 1 FROM recurring_opds2_cooldown_events WHERE run_id=NEW.run_id AND generation=NEW.generation AND hop=NEW.hop)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds2_runs r JOIN recurring_opds2_attempts a ON a.active_run_id=r.id
  WHERE r.id=NEW.run_id AND r.source_id=NEW.source_id AND a.generation=NEW.generation AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL)
BEGIN SELECT RAISE(ABORT,'OPDS2 cooldown original response'); END;
CREATE TRIGGER opds2_cooldown_event_project AFTER INSERT ON recurring_opds2_cooldown_events
BEGIN
 INSERT INTO recurring_opds2_cooldowns(source_id,revision,observed_at,not_before,last_run,last_generation,last_hop)
 SELECT NEW.source_id,1,NEW.received_at,NEW.not_before,NEW.run_id,NEW.generation,NEW.hop WHERE NOT EXISTS(SELECT 1 FROM recurring_opds2_cooldowns WHERE source_id=NEW.source_id);
 UPDATE recurring_opds2_cooldowns SET revision=revision+1,observed_at=max(observed_at,NEW.received_at),
 not_before=CASE WHEN not_before IS NULL OR NEW.not_before IS NULL THEN NULL ELSE max(not_before,NEW.not_before) END,
 last_run=NEW.run_id,last_generation=NEW.generation,last_hop=NEW.hop,cleared=0,cleared_at=NULL
 WHERE source_id=NEW.source_id AND (last_run<>NEW.run_id OR last_generation<>NEW.generation OR last_hop<>NEW.hop);
 SELECT CASE WHEN NOT EXISTS(SELECT 1 FROM recurring_opds2_cooldowns WHERE source_id=NEW.source_id AND last_run=NEW.run_id AND last_generation=NEW.generation AND last_hop=NEW.hop) THEN RAISE(ABORT,'complete OPDS2 cooldown projection') END;
END;
CREATE TRIGGER opds2_cooldown_event_fixed BEFORE UPDATE ON recurring_opds2_cooldown_events BEGIN SELECT RAISE(ABORT,'OPDS2 cooldown event immutable'); END;
CREATE TRIGGER opds2_cooldown_event_retained BEFORE DELETE ON recurring_opds2_cooldown_events BEGIN SELECT RAISE(ABORT,'OPDS2 cooldown event retained'); END;
CREATE TRIGGER opds2_cooldown_insert BEFORE INSERT ON recurring_opds2_cooldowns
WHEN EXISTS(SELECT 1 FROM recurring_opds2_cooldowns WHERE source_id=NEW.source_id) OR NOT EXISTS(SELECT 1 FROM recurring_opds2_cooldown_events WHERE source_id=NEW.source_id AND run_id=NEW.last_run AND generation=NEW.last_generation AND hop=NEW.last_hop AND received_at=NEW.observed_at AND not_before IS NEW.not_before)
 OR (NOT EXISTS(SELECT 1 FROM recurring_opds2_cooldowns WHERE source_id=NEW.source_id) AND NEW.revision<>1)
BEGIN SELECT RAISE(ABORT,'OPDS2 cooldown response head'); END;
CREATE TRIGGER opds2_cooldown_update BEFORE UPDATE ON recurring_opds2_cooldowns
WHEN NEW.source_id<>OLD.source_id OR NEW.revision<>OLD.revision+1 OR NOT (
 (NEW.cleared=1 AND NEW.not_before=0 AND NEW.last_run=OLD.last_run AND NEW.last_generation=OLD.last_generation AND NEW.last_hop=OLD.last_hop)
 OR (NEW.cleared=0 AND EXISTS(SELECT 1 FROM recurring_opds2_cooldown_events e WHERE e.source_id=NEW.source_id AND e.run_id=NEW.last_run AND e.generation=NEW.last_generation AND e.hop=NEW.last_hop
  AND (NEW.last_run<>OLD.last_run OR NEW.last_generation<>OLD.last_generation OR NEW.last_hop<>OLD.last_hop)
  AND NEW.observed_at=max(OLD.observed_at,e.received_at)
  AND NEW.not_before IS (CASE WHEN OLD.not_before IS NULL OR e.not_before IS NULL THEN NULL ELSE max(OLD.not_before,e.not_before) END)))
)
BEGIN SELECT RAISE(ABORT,'OPDS2 cooldown checked transition'); END;
CREATE TRIGGER opds2_cooldown_retained BEFORE DELETE ON recurring_opds2_cooldowns BEGIN SELECT RAISE(ABORT,'OPDS2 cooldown retained'); END;

-- One shared host head for actual feed 429/503 responses; acquisition provenance stays distinct.
CREATE TABLE recurring_opds2_host_cooldowns (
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
 FOREIGN KEY(last_source,last_run,last_generation,last_hop) REFERENCES recurring_opds2_cooldown_events(source_id,run_id,generation,hop) ON DELETE RESTRICT
) STRICT;
CREATE INDEX opds2_host_scope_id ON recurring_opds2_host_cooldowns(principal_id,library_id,id);
CREATE TRIGGER opds2_host_event_project AFTER INSERT ON recurring_opds2_cooldown_events
WHEN NEW.status IN(429,503)
BEGIN
 INSERT INTO recurring_opds2_host_cooldowns(principal_id,library_id,host_tag,revision,observed_at,not_before,last_source,last_run,last_generation,last_hop)
 SELECT s.principal_id,s.library_id,NEW.host_tag,1,NEW.received_at,NEW.not_before,NEW.source_id,NEW.run_id,NEW.generation,NEW.hop FROM discovery_sources s WHERE s.id=NEW.source_id
  AND NOT EXISTS(SELECT 1 FROM recurring_opds2_host_cooldowns h WHERE h.principal_id=s.principal_id AND h.library_id=s.library_id AND h.host_tag=NEW.host_tag);
 UPDATE recurring_opds2_host_cooldowns SET revision=revision+1,observed_at=max(observed_at,NEW.received_at),
 not_before=CASE WHEN not_before IS NULL OR NEW.not_before IS NULL THEN NULL ELSE max(not_before,NEW.not_before) END,
 last_source=NEW.source_id,last_run=NEW.run_id,last_generation=NEW.generation,last_hop=NEW.hop,cleared_at=NULL
 WHERE (principal_id,library_id)=(SELECT principal_id,library_id FROM discovery_sources WHERE id=NEW.source_id) AND host_tag=NEW.host_tag
  AND (last_run<>NEW.run_id OR last_generation<>NEW.generation OR last_hop<>NEW.hop);
 SELECT CASE WHEN NOT EXISTS(SELECT 1 FROM recurring_opds2_host_cooldowns h JOIN discovery_sources s ON s.id=NEW.source_id
  WHERE h.principal_id=s.principal_id AND h.library_id=s.library_id AND h.host_tag=NEW.host_tag AND h.last_source=NEW.source_id AND h.last_run=NEW.run_id AND h.last_generation=NEW.generation AND h.last_hop=NEW.hop)
 THEN RAISE(ABORT,'complete shared OPDS2 host restriction') END;
END;
CREATE TRIGGER opds2_host_insert BEFORE INSERT ON recurring_opds2_host_cooldowns
WHEN EXISTS(SELECT 1 FROM recurring_opds2_host_cooldowns WHERE id=NEW.id OR (principal_id=NEW.principal_id AND library_id=NEW.library_id AND host_tag=NEW.host_tag))
 OR NEW.revision<>1 OR NEW.cleared_at IS NOT NULL
 OR NOT EXISTS(SELECT 1 FROM recurring_opds2_cooldown_events e JOIN discovery_sources s ON s.id=e.source_id
  WHERE e.source_id=NEW.last_source AND e.run_id=NEW.last_run AND e.generation=NEW.last_generation AND e.hop=NEW.last_hop
   AND s.principal_id=NEW.principal_id AND s.library_id=NEW.library_id AND e.host_tag=NEW.host_tag AND e.key_id=NEW.key_id
   AND e.status IN(429,503) AND NEW.observed_at=e.received_at AND NEW.not_before IS e.not_before)
BEGIN SELECT RAISE(ABORT,'shared OPDS2 host original event'); END;
CREATE TRIGGER opds2_host_update BEFORE UPDATE ON recurring_opds2_host_cooldowns
WHEN NEW.id<>OLD.id OR NEW.key_id<>OLD.key_id OR NEW.principal_id<>OLD.principal_id OR NEW.library_id<>OLD.library_id OR NEW.host_tag<>OLD.host_tag
 OR NEW.revision<>OLD.revision+1 OR NOT (
  (NEW.cleared_at IS NOT NULL AND NEW.not_before=0 AND NEW.observed_at=max(OLD.observed_at,NEW.cleared_at)
   AND NEW.last_source=OLD.last_source AND NEW.last_run=OLD.last_run AND NEW.last_generation=OLD.last_generation AND NEW.last_hop=OLD.last_hop)
  OR (NEW.cleared_at IS NULL AND EXISTS(SELECT 1 FROM recurring_opds2_cooldown_events e JOIN discovery_sources s ON s.id=e.source_id
   WHERE e.source_id=NEW.last_source AND e.run_id=NEW.last_run AND e.generation=NEW.last_generation AND e.hop=NEW.last_hop
    AND (NEW.last_run<>OLD.last_run OR NEW.last_generation<>OLD.last_generation OR NEW.last_hop<>OLD.last_hop)
    AND s.principal_id=NEW.principal_id AND s.library_id=NEW.library_id AND e.host_tag=NEW.host_tag AND e.key_id=NEW.key_id AND e.status IN(429,503)
    AND NEW.observed_at=max(OLD.observed_at,e.received_at)
    AND NEW.not_before IS (CASE WHEN OLD.not_before IS NULL OR e.not_before IS NULL THEN NULL ELSE max(OLD.not_before,e.not_before) END)))
 )
BEGIN SELECT RAISE(ABORT,'shared OPDS2 host checked transition'); END;
CREATE TRIGGER opds2_host_retained BEFORE DELETE ON recurring_opds2_host_cooldowns BEGIN SELECT RAISE(ABORT,'shared OPDS2 host retained'); END;

DROP TRIGGER recurring_opds2_mode_insert;
CREATE TRIGGER recurring_opds2_mode_insert BEFORE INSERT ON recurring_opds2_modes
WHEN EXISTS(SELECT 1 FROM recurring_opds2_modes WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM recurring_source_modes WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM recurring_feed_runs WHERE cycle_id=NEW.cycle_id)
 OR EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=NEW.cycle_id)
 OR (EXISTS(SELECT 1 FROM recurring_selections WHERE cycle_id=NEW.cycle_id) AND NOT EXISTS(
 SELECT 1 FROM recurring_opds2_runs r JOIN recurring_opds2_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts
 WHERE r.cycle_id=NEW.cycle_id AND r.mode=1 AND r.phase=1 AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL))
 OR NOT EXISTS(SELECT 1 FROM discovery_cycles c JOIN discovery_cycle_sources b ON b.cycle_id=c.id
  WHERE c.id=NEW.cycle_id AND c.closed=0 AND c.admitted=0 AND b.source_id=NEW.source_id)
BEGIN SELECT RAISE(ABORT,'OPDS2 requires empty open source cycle'); END;

CREATE TABLE recurring_opds2_pending_results (
 run_id INTEGER PRIMARY KEY REFERENCES recurring_opds2_runs(id) ON DELETE RESTRICT,
 generation INTEGER NOT NULL,
 cycle_id INTEGER NOT NULL UNIQUE REFERENCES discovery_cycles(id) ON DELETE RESTRICT,
 admitted INTEGER NOT NULL CHECK(admitted>=0),
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0),
 FOREIGN KEY(run_id) REFERENCES recurring_opds2_pending_links(run_id) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED,
 FOREIGN KEY(run_id,generation) REFERENCES recurring_opds2_attempts(run_id,generation) ON DELETE RESTRICT
) STRICT;
CREATE TRIGGER opds2_pending_result_insert BEFORE INSERT ON recurring_opds2_pending_results
WHEN EXISTS(SELECT 1 FROM recurring_opds2_pending_results WHERE run_id=NEW.run_id OR cycle_id=NEW.cycle_id) OR NOT EXISTS(SELECT 1 FROM recurring_opds2_runs r
 JOIN recurring_opds2_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts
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
CREATE TRIGGER opds2_pending_result_fixed BEFORE UPDATE ON recurring_opds2_pending_results
BEGIN SELECT RAISE(ABORT,'native pending result immutable'); END;
CREATE TRIGGER opds2_pending_result_retained BEFORE DELETE ON recurring_opds2_pending_results
BEGIN SELECT RAISE(ABORT,'native pending result retained'); END;

CREATE TABLE recurring_opds2_pending_links (
 run_id INTEGER PRIMARY KEY REFERENCES recurring_opds2_pending_results(run_id) ON DELETE RESTRICT,
 generation INTEGER NOT NULL,
 result_phase INTEGER NOT NULL DEFAULT 4 CHECK(result_phase=4),
 FOREIGN KEY(run_id,generation) REFERENCES recurring_opds2_attempts(run_id,generation) ON DELETE RESTRICT,
 FOREIGN KEY(run_id,result_phase) REFERENCES recurring_opds2_runs(id,phase) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER opds2_pending_link_insert BEFORE INSERT ON recurring_opds2_pending_links
WHEN EXISTS(SELECT 1 FROM recurring_opds2_pending_links WHERE run_id=NEW.run_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_opds2_pending_results p JOIN recurring_opds2_attempts a ON a.run_id=p.run_id AND a.generation=p.generation
 WHERE p.run_id=NEW.run_id AND p.generation=NEW.generation AND a.stopped_at IS NOT NULL AND a.result_phase=4)
BEGIN SELECT RAISE(ABORT,'OPDS2 pending complete result'); END;
CREATE TRIGGER opds2_pending_link_fixed BEFORE UPDATE ON recurring_opds2_pending_links BEGIN SELECT RAISE(ABORT,'OPDS2 pending link immutable'); END;
CREATE TRIGGER opds2_pending_link_retained BEFORE DELETE ON recurring_opds2_pending_links BEGIN SELECT RAISE(ABORT,'OPDS2 pending link retained'); END;
CREATE TRIGGER opds2_pending_ack AFTER UPDATE ON recurring_opds2_attempts
WHEN OLD.stopped_at IS NULL AND NEW.stopped_at IS NOT NULL AND NEW.result_phase=4
 AND EXISTS(SELECT 1 FROM recurring_opds2_runs WHERE id=NEW.run_id AND mode=1)
BEGIN
 INSERT INTO recurring_opds2_pending_links(run_id,generation) VALUES(NEW.run_id,NEW.generation);
 SELECT CASE WHEN NOT EXISTS(SELECT 1 FROM recurring_opds2_pending_links WHERE run_id=NEW.run_id AND generation=NEW.generation)
 THEN RAISE(ABORT,'complete OPDS2 pending acknowledgement') END;
END;
CREATE TRIGGER opds2_feedback_mode BEFORE INSERT ON recurring_opds2_cooldown_events
WHEN EXISTS(SELECT 1 FROM recurring_opds2_runs WHERE id=NEW.run_id AND mode<>0)
BEGIN SELECT RAISE(ABORT,'OPDS2 HTTP feedback requires observe mode'); END;
