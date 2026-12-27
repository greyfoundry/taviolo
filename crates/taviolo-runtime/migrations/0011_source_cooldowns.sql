CREATE TABLE source_cooldown_keys (
    id INTEGER PRIMARY KEY REFERENCES acquisition_state(id) ON DELETE RESTRICT CHECK (id = 1),
    material_id BLOB NOT NULL CHECK (length(material_id) = 16),
    key_id BLOB NOT NULL UNIQUE CHECK (length(key_id) = 16 AND key_id <> zeroblob(16)),
    sealed_key BLOB NOT NULL CHECK (length(sealed_key) BETWEEN 41 AND 256)
) STRICT;
CREATE TRIGGER source_cooldown_keys_immutable BEFORE UPDATE ON source_cooldown_keys
BEGIN SELECT RAISE(ABORT, 'immutable source cooldown key'); END;
CREATE TRIGGER source_cooldown_keys_no_delete BEFORE DELETE ON source_cooldown_keys
BEGIN SELECT RAISE(ABORT, 'retained source cooldown key'); END;

CREATE TABLE source_cooldowns (
    id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id > 0),
    selector BLOB NOT NULL UNIQUE CHECK (length(selector) = 16 AND selector <> zeroblob(16)),
    key_id INTEGER NOT NULL DEFAULT 1 REFERENCES source_cooldown_keys(id) ON DELETE RESTRICT CHECK (key_id = 1),
    principal_id INTEGER NOT NULL REFERENCES authority_principals(id) ON DELETE RESTRICT,
    library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
    scope INTEGER NOT NULL CHECK (scope IN (0, 1)),
    host_tag BLOB,
    job_id INTEGER UNIQUE REFERENCES acquisition_jobs(id) ON DELETE RESTRICT,
    revision INTEGER NOT NULL CHECK (revision > 0),
    observed_at INTEGER NOT NULL CHECK (observed_at >= 0),
    not_before INTEGER CHECK (not_before >= 0),
    last_job INTEGER NOT NULL REFERENCES acquisition_jobs(id) ON DELETE RESTRICT,
    last_generation INTEGER NOT NULL CHECK (last_generation BETWEEN 1 AND 65535),
    last_status INTEGER NOT NULL CHECK (last_status IN (301, 302, 303, 307, 308, 429, 503)),
    UNIQUE (principal_id, library_id, host_tag),
    CHECK ((scope = 0 AND host_tag IS NOT NULL AND length(host_tag) = 32 AND job_id IS NULL)
        OR (scope = 1 AND host_tag IS NULL AND job_id IS NOT NULL))
) STRICT;
CREATE TRIGGER source_cooldowns_identity_immutable
BEFORE UPDATE OF id, selector, key_id, principal_id, library_id, scope, host_tag, job_id ON source_cooldowns
BEGIN SELECT RAISE(ABORT, 'immutable source cooldown identity'); END;
CREATE TRIGGER source_cooldowns_revision BEFORE UPDATE ON source_cooldowns
WHEN OLD.revision = 9223372036854775807 OR NEW.revision <> OLD.revision + 1
    OR NEW.observed_at < OLD.observed_at
    OR (NEW.not_before IS NOT NULL AND NEW.not_before <> 0
        AND (OLD.not_before IS NULL OR NEW.not_before < OLD.not_before))
BEGIN SELECT RAISE(ABORT, 'invalid source cooldown transition'); END;
CREATE TRIGGER source_cooldowns_no_delete BEFORE DELETE ON source_cooldowns
BEGIN SELECT RAISE(ABORT, 'retained source cooldown history'); END;
CREATE TRIGGER source_cooldowns_scope_insert BEFORE INSERT ON source_cooldowns
WHEN NOT EXISTS (SELECT 1 FROM acquisition_jobs j WHERE j.id=NEW.last_job
    AND j.principal_id=NEW.principal_id AND j.library_id=NEW.library_id
    AND (NEW.scope=0 OR NEW.job_id=j.id))
BEGIN SELECT RAISE(ABORT, 'source cooldown job scope mismatch'); END;
CREATE TRIGGER source_cooldowns_scope_update BEFORE UPDATE ON source_cooldowns
WHEN NOT EXISTS (SELECT 1 FROM acquisition_jobs j WHERE j.id=NEW.last_job
    AND j.principal_id=NEW.principal_id AND j.library_id=NEW.library_id
    AND (NEW.scope=0 OR NEW.job_id=j.id))
BEGIN SELECT RAISE(ABORT, 'source cooldown job scope mismatch'); END;

CREATE TABLE source_cooldown_observations (
    job_id INTEGER NOT NULL REFERENCES acquisition_jobs(id) ON DELETE RESTRICT,
    generation INTEGER NOT NULL CHECK (generation BETWEEN 1 AND 65535),
    hop INTEGER NOT NULL CHECK (hop BETWEEN 0 AND 255),
    incarnation BLOB NOT NULL CHECK (length(incarnation) = 16 AND incarnation <> zeroblob(16)),
    owner BLOB NOT NULL CHECK (length(owner) = 16 AND owner <> zeroblob(16)),
    cooldown_id INTEGER NOT NULL REFERENCES source_cooldowns(id) ON DELETE RESTRICT,
    responding_host_tag BLOB NOT NULL CHECK (length(responding_host_tag) = 32),
    status INTEGER NOT NULL CHECK (status IN (301, 302, 303, 307, 308, 429, 503)),
    received_at INTEGER NOT NULL CHECK (received_at >= 0),
    not_before INTEGER CHECK (not_before >= received_at),
    PRIMARY KEY (job_id, generation, hop)
) STRICT;
CREATE TRIGGER source_cooldown_observations_scope BEFORE INSERT ON source_cooldown_observations
WHEN NOT EXISTS (SELECT 1 FROM acquisition_jobs j JOIN source_cooldowns c ON c.id=NEW.cooldown_id
    WHERE j.id=NEW.job_id AND j.principal_id=c.principal_id AND j.library_id=c.library_id
    AND ((c.scope=0 AND c.host_tag=NEW.responding_host_tag) OR (c.scope=1 AND c.job_id=j.id)))
BEGIN SELECT RAISE(ABORT, 'source cooldown observation scope mismatch'); END;
CREATE TRIGGER source_cooldown_observations_immutable BEFORE UPDATE ON source_cooldown_observations
BEGIN SELECT RAISE(ABORT, 'immutable source cooldown observation'); END;
CREATE TRIGGER source_cooldown_observations_no_delete BEFORE DELETE ON source_cooldown_observations
BEGIN SELECT RAISE(ABORT, 'retained source cooldown observation'); END;
