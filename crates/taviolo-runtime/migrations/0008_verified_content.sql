CREATE TABLE storage_roots (
    id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id>0),
    name TEXT NOT NULL UNIQUE CHECK (name='native-local'),
    identity BLOB NOT NULL UNIQUE CHECK (length(identity)=16 AND identity<>zeroblob(16)),
    kind INTEGER NOT NULL CHECK (kind=1)
) STRICT;
CREATE TRIGGER storage_root_fixed BEFORE UPDATE ON storage_roots
BEGIN SELECT RAISE(ABORT,'immutable storage root'); END;
CREATE TABLE content_blobs (
    id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id>0),
    sha256 BLOB NOT NULL UNIQUE CHECK (length(sha256)=32),
    byte_length INTEGER NOT NULL CHECK (byte_length>=0)
) STRICT;
CREATE TRIGGER content_blob_fixed BEFORE UPDATE ON content_blobs
BEGIN SELECT RAISE(ABORT,'immutable content blob'); END;
CREATE TABLE content_locations (
    blob_id INTEGER NOT NULL REFERENCES content_blobs(id) ON DELETE RESTRICT,
    storage_id INTEGER NOT NULL REFERENCES storage_roots(id) ON DELETE RESTRICT,
    verified_at INTEGER NOT NULL CHECK (verified_at>=0),
    PRIMARY KEY(blob_id,storage_id)
) STRICT;
CREATE TRIGGER content_location_fixed BEFORE UPDATE ON content_locations
BEGIN SELECT RAISE(ABORT,'immutable verified location'); END;
CREATE TABLE assets (
    id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id>0),
    library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
    created_by INTEGER NOT NULL REFERENCES authority_principals(id) ON DELETE RESTRICT,
    blob_id INTEGER NOT NULL REFERENCES content_blobs(id) ON DELETE RESTRICT,
    verified_at INTEGER NOT NULL CHECK (verified_at>=0)
) STRICT;
CREATE INDEX assets_library ON assets(library_id,id);
CREATE TRIGGER asset_fixed BEFORE UPDATE ON assets
BEGIN SELECT RAISE(ABORT,'immutable stored asset'); END;
CREATE TABLE acquisition_stages (
    id BLOB PRIMARY KEY NOT NULL CHECK (length(id)=16 AND id<>zeroblob(16)),
    job_id INTEGER NOT NULL REFERENCES acquisition_jobs(id) ON DELETE RESTRICT,
    incarnation BLOB NOT NULL CHECK (length(incarnation)=16 AND incarnation<>zeroblob(16)),
    generation INTEGER NOT NULL CHECK (generation BETWEEN 1 AND 65535),
    owner BLOB NOT NULL CHECK (length(owner)=16 AND owner<>zeroblob(16)),
    storage_id INTEGER NOT NULL REFERENCES storage_roots(id) ON DELETE RESTRICT,
    phase INTEGER NOT NULL CHECK (phase IN(0,1,2)),
    sha256 BLOB CHECK (sha256 IS NULL OR length(sha256)=32),
    byte_length INTEGER CHECK (byte_length IS NULL OR byte_length>=0),
    UNIQUE(job_id,generation,owner),
    CHECK ((phase=0 AND sha256 IS NULL AND byte_length IS NULL) OR
        (phase IN(1,2) AND sha256 IS NOT NULL AND byte_length IS NOT NULL))
) STRICT;
CREATE INDEX acquisition_stages_recovery ON acquisition_stages(phase,job_id);
CREATE TRIGGER acquisition_stage_insert BEFORE INSERT ON acquisition_stages
WHEN NEW.phase<>0 OR EXISTS(SELECT 1 FROM acquisition_stages WHERE id=NEW.id OR
    (job_id=NEW.job_id AND generation=NEW.generation AND owner=NEW.owner))
    OR NOT EXISTS(SELECT 1 FROM acquisition_jobs j JOIN acquisition_attempts a ON a.job_id=j.id
    JOIN acquisition_state s ON s.id=j.state_id WHERE j.id=NEW.job_id AND j.phase=1
    AND j.attempts=NEW.generation AND a.owner=NEW.owner AND s.execution_incarnation=NEW.incarnation)
BEGIN SELECT RAISE(ABORT,'invalid native stage'); END;
CREATE TRIGGER acquisition_stage_identity BEFORE UPDATE OF id,job_id,incarnation,generation,owner,storage_id ON acquisition_stages
BEGIN SELECT RAISE(ABORT,'immutable native stage'); END;
CREATE TRIGGER acquisition_stage_transition BEFORE UPDATE ON acquisition_stages
WHEN NOT ((OLD.phase=0 AND NEW.phase=1 AND NEW.byte_length<=
    (SELECT max_bytes FROM acquisition_jobs WHERE id=OLD.job_id)) OR
    (OLD.phase=1 AND NEW.phase=2 AND OLD.sha256=NEW.sha256 AND OLD.byte_length=NEW.byte_length
    AND EXISTS(SELECT 1 FROM acquisition_results WHERE stage_id=OLD.id)))
BEGIN SELECT RAISE(ABORT,'invalid native finalization'); END;
CREATE TABLE acquisition_results (
    job_id INTEGER PRIMARY KEY REFERENCES acquisition_jobs(id) ON DELETE RESTRICT,
    stage_id BLOB NOT NULL UNIQUE REFERENCES acquisition_stages(id) ON DELETE RESTRICT,
    asset_id INTEGER NOT NULL UNIQUE REFERENCES assets(id) ON DELETE RESTRICT
) STRICT;
CREATE TRIGGER acquisition_result_binding BEFORE INSERT ON acquisition_results
WHEN EXISTS(SELECT 1 FROM acquisition_results WHERE job_id=NEW.job_id OR stage_id=NEW.stage_id OR asset_id=NEW.asset_id)
    OR NOT EXISTS(SELECT 1 FROM acquisition_stages s JOIN acquisition_jobs j ON j.id=s.job_id
    JOIN assets a ON a.id=NEW.asset_id JOIN content_blobs b ON b.id=a.blob_id
    JOIN content_locations l ON l.blob_id=b.id AND l.storage_id=s.storage_id
    WHERE s.id=NEW.stage_id AND s.job_id=NEW.job_id AND s.phase=1
    AND j.attempts=s.generation AND a.library_id=j.library_id AND a.created_by=j.principal_id
    AND b.sha256=s.sha256 AND b.byte_length=s.byte_length)
BEGIN SELECT RAISE(ABORT,'invalid acquisition result binding'); END;
CREATE TRIGGER acquisition_result_fixed BEFORE UPDATE ON acquisition_results
BEGIN SELECT RAISE(ABORT,'immutable acquisition result'); END;
