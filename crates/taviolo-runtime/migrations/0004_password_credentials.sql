CREATE TABLE local_password_credentials (
    principal_id INTEGER PRIMARY KEY REFERENCES authority_principals(id) ON DELETE RESTRICT,
    login_name TEXT NOT NULL UNIQUE
        CHECK (length(CAST(login_name AS BLOB)) BETWEEN 1 AND 64
            AND length(CAST(login_name AS BLOB)) = length(login_name)
            AND login_name NOT GLOB '*[^A-Za-z0-9._-]*'),
    revision INTEGER NOT NULL CHECK (revision > 0),
    hash_schema INTEGER NOT NULL CHECK (hash_schema = 1),
    password_hash TEXT CHECK (password_hash IS NULL OR
        (length(CAST(password_hash AS BLOB)) BETWEEN 32 AND 512
         AND length(CAST(password_hash AS BLOB)) = length(password_hash)))
) STRICT;

CREATE TRIGGER local_password_credentials_initial BEFORE INSERT ON local_password_credentials
WHEN NEW.revision <> 1
    OR EXISTS (SELECT 1 FROM local_password_credentials
               WHERE principal_id = NEW.principal_id OR login_name = NEW.login_name)
BEGIN SELECT RAISE(ABORT, 'invalid credential creation'); END;

CREATE TRIGGER local_password_credentials_transition BEFORE UPDATE ON local_password_credentials
WHEN NEW.principal_id <> OLD.principal_id OR NEW.login_name <> OLD.login_name
    OR NEW.hash_schema <> OLD.hash_schema OR NEW.revision <> OLD.revision + 1
BEGIN SELECT RAISE(ABORT, 'invalid credential transition'); END;

CREATE TRIGGER local_password_credentials_no_delete BEFORE DELETE ON local_password_credentials
BEGIN SELECT RAISE(ABORT, 'credential binding cannot be deleted'); END;
