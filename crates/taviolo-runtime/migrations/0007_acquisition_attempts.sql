ALTER TABLE acquisition_state ADD COLUMN active_attempts INTEGER NOT NULL DEFAULT 0 CHECK (active_attempts >= 0);
ALTER TABLE acquisition_state ADD COLUMN reserved_bytes INTEGER NOT NULL DEFAULT 0 CHECK (reserved_bytes >= 0);

CREATE TABLE acquisition_attempts (
    job_id INTEGER PRIMARY KEY REFERENCES acquisition_jobs(id) ON DELETE RESTRICT,
    generation INTEGER NOT NULL CHECK (generation BETWEEN 1 AND 65535),
    owner BLOB NOT NULL CHECK (length(owner) = 16 AND owner <> zeroblob(16)),
    observed_at INTEGER NOT NULL CHECK (observed_at >= 0),
    lease_until INTEGER NOT NULL CHECK (lease_until > observed_at),
    reservation_bytes INTEGER NOT NULL CHECK (reservation_bytes > 0)
) STRICT;
CREATE INDEX acquisition_attempt_expiry ON acquisition_attempts(lease_until, job_id);
CREATE TRIGGER acquisition_attempt_no_replace BEFORE INSERT ON acquisition_attempts
WHEN EXISTS (SELECT 1 FROM acquisition_attempts WHERE job_id=NEW.job_id)
BEGIN SELECT RAISE(ABORT, 'retained acquisition attempt'); END;
CREATE TRIGGER acquisition_attempt_matches_job BEFORE INSERT ON acquisition_attempts
WHEN NOT EXISTS (SELECT 1 FROM acquisition_jobs WHERE id=NEW.job_id
    AND phase IN (1,2,3) AND attempts=NEW.generation AND max_bytes=NEW.reservation_bytes)
BEGIN SELECT RAISE(ABORT, 'inconsistent acquisition attempt'); END;
CREATE TRIGGER acquisition_attempt_fixed BEFORE UPDATE OF job_id,generation,owner,reservation_bytes ON acquisition_attempts
BEGIN SELECT RAISE(ABORT, 'immutable acquisition attempt'); END;
CREATE TRIGGER acquisition_attempt_monotonic BEFORE UPDATE OF observed_at,lease_until ON acquisition_attempts
WHEN NEW.observed_at < OLD.observed_at OR NEW.lease_until < OLD.lease_until
BEGIN SELECT RAISE(ABORT, 'backwards acquisition lease'); END;
CREATE TRIGGER acquisition_attempt_job_transition BEFORE UPDATE OF phase,attempts ON acquisition_jobs
WHEN EXISTS (SELECT 1 FROM acquisition_attempts WHERE job_id=OLD.id
    AND (NEW.phase NOT IN (1,2,3) OR NEW.attempts<>generation))
BEGIN SELECT RAISE(ABORT, 'retained acquisition attempt'); END;
CREATE TRIGGER acquisition_attempt_inserted AFTER INSERT ON acquisition_attempts
BEGIN UPDATE acquisition_state SET active_attempts=active_attempts+1,
    reserved_bytes=reserved_bytes+NEW.reservation_bytes WHERE id=1; END;
CREATE TRIGGER acquisition_attempt_deleted AFTER DELETE ON acquisition_attempts
BEGIN UPDATE acquisition_state SET active_attempts=active_attempts-1,
    reserved_bytes=reserved_bytes-OLD.reservation_bytes WHERE id=1; END;
