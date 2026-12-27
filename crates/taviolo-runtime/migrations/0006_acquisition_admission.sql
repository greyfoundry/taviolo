CREATE TABLE acquisition_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    material_id BLOB NOT NULL CHECK (length(material_id) = 16),
    execution_incarnation BLOB NOT NULL CHECK (length(execution_incarnation) = 16),
    key_check BLOB NOT NULL CHECK (length(key_check) BETWEEN 41 AND 128),
    pending_jobs INTEGER NOT NULL CHECK (pending_jobs >= 0)
) STRICT;
CREATE TRIGGER acquisition_state_immutable
BEFORE UPDATE OF id, material_id, key_check ON acquisition_state
BEGIN SELECT RAISE(ABORT, 'immutable acquisition key registration'); END;
CREATE TRIGGER acquisition_state_no_delete BEFORE DELETE ON acquisition_state
BEGIN SELECT RAISE(ABORT, 'retained acquisition key registration'); END;

CREATE TABLE acquisition_jobs (
    id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id > 0),
    state_id INTEGER NOT NULL DEFAULT 1 REFERENCES acquisition_state(id) ON DELETE RESTRICT CHECK (state_id = 1),
    principal_id INTEGER NOT NULL REFERENCES authority_principals(id) ON DELETE RESTRICT,
    library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
    request_key TEXT NOT NULL CHECK (length(CAST(request_key AS BLOB)) BETWEEN 1 AND 64
        AND length(request_key) = length(CAST(request_key AS BLOB))
        AND request_key NOT GLOB '*[^A-Za-z0-9._-]*'),
    max_bytes INTEGER NOT NULL CHECK (max_bytes > 0),
    max_attempts INTEGER NOT NULL CHECK (max_attempts BETWEEN 1 AND 65535),
    attempts INTEGER NOT NULL CHECK (attempts BETWEEN 0 AND max_attempts),
    phase INTEGER NOT NULL CHECK (phase BETWEEN 0 AND 6),
    not_before INTEGER NOT NULL CHECK (not_before >= 0),
    cancel_requested INTEGER NOT NULL CHECK (cancel_requested IN (0, 1) AND (phase = 3 OR cancel_requested = 0)),
    created_at INTEGER NOT NULL CHECK (created_at >= 0),
    UNIQUE (principal_id, library_id, request_key),
    CHECK (phase = 5 OR (phase = 0 AND attempts < max_attempts)
        OR (phase IN (1, 2, 3, 4, 6) AND attempts > 0))
) STRICT;
CREATE INDEX acquisition_jobs_due ON acquisition_jobs(phase, not_before, id);
CREATE TRIGGER acquisition_job_immutable
BEFORE UPDATE OF id, state_id, principal_id, library_id, request_key, max_bytes, max_attempts, created_at ON acquisition_jobs
BEGIN SELECT RAISE(ABORT, 'immutable acquisition intent'); END;
CREATE TRIGGER acquisition_job_terminal
BEFORE UPDATE ON acquisition_jobs WHEN OLD.phase IN (4, 5, 6)
BEGIN SELECT RAISE(ABORT, 'terminal acquisition intent'); END;
CREATE TRIGGER acquisition_job_inserted AFTER INSERT ON acquisition_jobs
WHEN NEW.phase IN (0, 1, 2, 3)
BEGIN UPDATE acquisition_state SET pending_jobs = pending_jobs + 1 WHERE id = 1; END;
CREATE TRIGGER acquisition_job_updated AFTER UPDATE OF phase ON acquisition_jobs
WHEN (OLD.phase IN (0, 1, 2, 3)) <> (NEW.phase IN (0, 1, 2, 3))
BEGIN UPDATE acquisition_state SET pending_jobs = pending_jobs
    + (NEW.phase IN (0, 1, 2, 3)) - (OLD.phase IN (0, 1, 2, 3)) WHERE id = 1; END;
CREATE TRIGGER acquisition_job_deleted AFTER DELETE ON acquisition_jobs
WHEN OLD.phase IN (0, 1, 2, 3)
BEGIN UPDATE acquisition_state SET pending_jobs = pending_jobs - 1 WHERE id = 1; END;

CREATE TABLE acquisition_inputs (
    job_id INTEGER PRIMARY KEY REFERENCES acquisition_jobs(id) ON DELETE RESTRICT,
    ciphertext BLOB NOT NULL CHECK (length(ciphertext) BETWEEN 41 AND 32808)
) STRICT;
CREATE TRIGGER acquisition_input_immutable BEFORE UPDATE ON acquisition_inputs
BEGIN SELECT RAISE(ABORT, 'immutable acquisition input'); END;
