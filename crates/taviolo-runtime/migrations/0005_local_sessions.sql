CREATE TABLE local_authenticated_sessions (
    session_id TEXT PRIMARY KEY NOT NULL
        CHECK (length(CAST(session_id AS BLOB)) = 22
            AND length(session_id) = 22 AND session_id NOT GLOB '*[^A-Za-z0-9_-]*'),
    principal_id INTEGER NOT NULL REFERENCES local_password_credentials(principal_id) ON DELETE RESTRICT,
    credential_revision INTEGER NOT NULL CHECK (credential_revision > 0),
    issued_at INTEGER NOT NULL CHECK (issued_at >= 0),
    expires_at INTEGER NOT NULL CHECK (expires_at > issued_at
        AND expires_at <= issued_at + 2592000 AND expires_at <= 253402300799)
) STRICT;

CREATE INDEX local_sessions_principal_expiry ON local_authenticated_sessions(principal_id, expires_at);
CREATE INDEX local_sessions_expiry ON local_authenticated_sessions(expires_at);

CREATE TRIGGER local_sessions_immutable BEFORE UPDATE ON local_authenticated_sessions
WHEN NEW.session_id IS NOT OLD.session_id OR NEW.principal_id IS NOT OLD.principal_id
    OR NEW.credential_revision IS NOT OLD.credential_revision
    OR NEW.issued_at IS NOT OLD.issued_at OR NEW.expires_at IS NOT OLD.expires_at
BEGIN SELECT RAISE(ABORT, 'session binding is immutable'); END;
