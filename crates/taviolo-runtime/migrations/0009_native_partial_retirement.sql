ALTER TABLE acquisition_state ADD COLUMN retained_bytes INTEGER NOT NULL DEFAULT 0 CHECK (retained_bytes>=0);

CREATE TABLE native_stopped_attempts (
    job_id INTEGER NOT NULL REFERENCES acquisition_jobs(id) ON DELETE RESTRICT,
    generation INTEGER NOT NULL CHECK (generation BETWEEN 1 AND 65535),
    incarnation BLOB NOT NULL CHECK (length(incarnation)=16 AND incarnation<>zeroblob(16)),
    owner BLOB NOT NULL CHECK (length(owner)=16 AND owner<>zeroblob(16)),
    storage_id INTEGER NOT NULL REFERENCES storage_roots(id) ON DELETE RESTRICT,
    stage_id BLOB UNIQUE REFERENCES acquisition_stages(id) ON DELETE RESTRICT,
    reservation_bytes INTEGER NOT NULL CHECK (reservation_bytes>=0),
    disposition INTEGER NOT NULL CHECK (disposition IN(0,1)),
    retry_at INTEGER NOT NULL CHECK (retry_at>=0 AND (disposition=1 OR retry_at=0)),
    result_phase INTEGER NOT NULL CHECK (result_phase IN(0,5,6)),
    observed_at INTEGER NOT NULL CHECK (observed_at>=0),
    PRIMARY KEY(job_id,generation),
    CHECK ((stage_id IS NULL AND reservation_bytes=0) OR
        (stage_id IS NOT NULL AND length(stage_id)=16 AND reservation_bytes>0))
) STRICT;
CREATE TRIGGER native_stopped_insert BEFORE INSERT ON native_stopped_attempts
WHEN EXISTS(SELECT 1 FROM native_stopped_attempts WHERE job_id=NEW.job_id AND generation=NEW.generation)
    OR NOT EXISTS(SELECT 1 FROM acquisition_jobs j JOIN acquisition_attempts a ON a.job_id=j.id
        JOIN acquisition_state s ON s.id=j.state_id
        WHERE j.id=NEW.job_id AND j.phase IN(1,2,3) AND j.attempts=NEW.generation
        AND a.generation=NEW.generation AND a.owner=NEW.owner AND s.execution_incarnation=NEW.incarnation
        AND NEW.result_phase=CASE WHEN j.phase=2 OR (j.phase=3 AND j.cancel_requested=1) THEN 5
            WHEN NEW.disposition=0 OR j.attempts=j.max_attempts THEN 6 ELSE 0 END)
    OR (NEW.stage_id IS NULL AND EXISTS(SELECT 1 FROM acquisition_stages
        WHERE job_id=NEW.job_id AND generation=NEW.generation AND owner=NEW.owner))
    OR (NEW.stage_id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM acquisition_stages s
        JOIN acquisition_jobs j ON j.id=s.job_id WHERE s.id=NEW.stage_id
        AND s.job_id=NEW.job_id AND s.generation=NEW.generation AND s.owner=NEW.owner
        AND s.incarnation=NEW.incarnation AND s.storage_id=NEW.storage_id AND s.phase=0
        AND NEW.reservation_bytes=j.max_bytes))
BEGIN SELECT RAISE(ABORT,'invalid stopped native attempt'); END;
CREATE TRIGGER native_stopped_fixed BEFORE UPDATE ON native_stopped_attempts
BEGIN SELECT RAISE(ABORT,'immutable stopped native attempt'); END;
CREATE TRIGGER native_stopped_retained BEFORE DELETE ON native_stopped_attempts
BEGIN SELECT RAISE(ABORT,'retained stopped native attempt'); END;
CREATE TRIGGER native_stopped_charge AFTER INSERT ON native_stopped_attempts
BEGIN UPDATE acquisition_state SET retained_bytes=retained_bytes+NEW.reservation_bytes WHERE id=1; END;
CREATE TRIGGER native_stopped_stage_fixed BEFORE UPDATE ON acquisition_stages
WHEN EXISTS(SELECT 1 FROM native_stopped_attempts WHERE stage_id=OLD.id)
BEGIN SELECT RAISE(ABORT,'retired native stage'); END;
