CREATE TABLE authority_principals (
    id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id > 0)
) STRICT;
CREATE TABLE authority_libraries (
    id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id > 0)
) STRICT;
CREATE TABLE authority_grants (
    principal_id INTEGER NOT NULL REFERENCES authority_principals(id) ON DELETE RESTRICT,
    library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
    action INTEGER NOT NULL CHECK (action IN (1, 2)),
    PRIMARY KEY (principal_id, library_id, action)
) STRICT;
CREATE TABLE authority_provisioning (
    request_key TEXT NOT NULL PRIMARY KEY
        CHECK (length(CAST(request_key AS BLOB)) BETWEEN 1 AND 64
            AND length(CAST(request_key AS BLOB)) = length(request_key)
            AND request_key NOT GLOB '*[^A-Za-z0-9._-]*'),
    principal_id INTEGER NOT NULL UNIQUE REFERENCES authority_principals(id) ON DELETE RESTRICT,
    library_id INTEGER NOT NULL UNIQUE REFERENCES authority_libraries(id) ON DELETE RESTRICT
) STRICT;
