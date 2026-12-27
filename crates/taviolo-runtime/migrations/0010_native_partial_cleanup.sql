CREATE TABLE native_cleanup_intents (
    stage_id BLOB PRIMARY KEY NOT NULL REFERENCES native_stopped_attempts(stage_id) ON DELETE RESTRICT,
    requested_at INTEGER NOT NULL CHECK (requested_at>=0)
) STRICT;
CREATE TRIGGER native_cleanup_intent_insert BEFORE INSERT ON native_cleanup_intents
WHEN EXISTS(SELECT 1 FROM native_cleanup_intents WHERE stage_id=NEW.stage_id)
    OR NOT EXISTS(SELECT 1 FROM native_stopped_attempts r JOIN acquisition_stages s ON s.id=r.stage_id
        WHERE r.stage_id=NEW.stage_id AND r.reservation_bytes>0 AND s.phase=0
        AND s.job_id=r.job_id AND s.generation=r.generation AND s.incarnation=r.incarnation
        AND s.owner=r.owner AND s.storage_id=r.storage_id
        AND NOT EXISTS(SELECT 1 FROM acquisition_results WHERE stage_id=s.id))
BEGIN SELECT RAISE(ABORT,'invalid native cleanup intent'); END;
CREATE TRIGGER native_cleanup_intent_fixed BEFORE UPDATE ON native_cleanup_intents
BEGIN SELECT RAISE(ABORT,'immutable native cleanup intent'); END;
CREATE TRIGGER native_cleanup_intent_retained BEFORE DELETE ON native_cleanup_intents
BEGIN SELECT RAISE(ABORT,'retained native cleanup intent'); END;

CREATE TABLE native_cleanup_confirmations (
    stage_id BLOB PRIMARY KEY NOT NULL REFERENCES native_cleanup_intents(stage_id) ON DELETE RESTRICT,
    observed_at INTEGER NOT NULL CHECK (observed_at>=0)
) STRICT;
CREATE TRIGGER native_cleanup_confirmation_insert BEFORE INSERT ON native_cleanup_confirmations
WHEN EXISTS(SELECT 1 FROM native_cleanup_confirmations WHERE stage_id=NEW.stage_id)
    OR NOT EXISTS(SELECT 1 FROM native_cleanup_intents WHERE stage_id=NEW.stage_id)
BEGIN SELECT RAISE(ABORT,'invalid native cleanup confirmation'); END;
CREATE TRIGGER native_cleanup_confirmation_fixed BEFORE UPDATE ON native_cleanup_confirmations
BEGIN SELECT RAISE(ABORT,'immutable native cleanup confirmation'); END;
CREATE TRIGGER native_cleanup_confirmation_retained BEFORE DELETE ON native_cleanup_confirmations
BEGIN SELECT RAISE(ABORT,'retained native cleanup confirmation'); END;
CREATE TRIGGER native_cleanup_release AFTER INSERT ON native_cleanup_confirmations
BEGIN UPDATE acquisition_state SET retained_bytes=retained_bytes-
    (SELECT reservation_bytes FROM native_stopped_attempts WHERE stage_id=NEW.stage_id) WHERE id=1; END;
