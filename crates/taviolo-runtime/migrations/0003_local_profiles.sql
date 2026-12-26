CREATE TABLE local_profile_revisions (
    library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
    profile_key TEXT NOT NULL
        CHECK (length(CAST(profile_key AS BLOB)) BETWEEN 1 AND 64
            AND length(CAST(profile_key AS BLOB)) = length(profile_key)
            AND profile_key NOT GLOB '*[^A-Za-z0-9._-]*'),
    revision INTEGER NOT NULL CHECK (revision > 0),
    schema_version INTEGER NOT NULL CHECK (schema_version = 1),
    parallelism INTEGER NOT NULL CHECK (parallelism BETWEEN 1 AND 65535),
    PRIMARY KEY (library_id, profile_key, revision)
) STRICT;
CREATE TRIGGER local_profile_revisions_sequential
BEFORE INSERT ON local_profile_revisions
WHEN NEW.revision <> COALESCE((
    SELECT revision FROM local_profile_revisions
    WHERE library_id = NEW.library_id AND profile_key = NEW.profile_key
    ORDER BY revision DESC LIMIT 1
), 0) + 1
BEGIN
    SELECT RAISE(ABORT, 'local profile revision is not the next revision');
END;
CREATE TRIGGER local_profile_revisions_no_update
BEFORE UPDATE ON local_profile_revisions
BEGIN
    SELECT RAISE(ABORT, 'local profile revision is immutable');
END;
CREATE TRIGGER local_profile_revisions_no_delete
BEFORE DELETE ON local_profile_revisions
BEGIN
    SELECT RAISE(ABORT, 'local profile revision is immutable');
END;
