-- Stable identities and independently revisioned mutable provider aliases.
CREATE TABLE discovery_sources (
 id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),
 principal_id INTEGER NOT NULL REFERENCES authority_principals(id) ON DELETE RESTRICT,
 library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
 namespace_key TEXT NOT NULL CHECK(length(CAST(namespace_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(namespace_key AS BLOB))=length(namespace_key) AND namespace_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 identifier TEXT NOT NULL CHECK(length(CAST(identifier AS BLOB)) BETWEEN 1 AND 1024),
 created_at INTEGER NOT NULL CHECK(created_at>=0),
 UNIQUE(principal_id,library_id,namespace_key,identifier)
) STRICT;
CREATE TABLE discovery_source_aliases (
 id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),
 principal_id INTEGER NOT NULL REFERENCES authority_principals(id) ON DELETE RESTRICT,
 library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
 namespace_key TEXT NOT NULL CHECK(length(CAST(namespace_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(namespace_key AS BLOB))=length(namespace_key) AND namespace_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 alias_key TEXT NOT NULL CHECK(length(CAST(alias_key AS BLOB)) BETWEEN 1 AND 1024),
 head_revision INTEGER NOT NULL DEFAULT 0 CHECK(head_revision>=0),
 UNIQUE(principal_id,library_id,namespace_key,alias_key)
) STRICT;
CREATE TABLE discovery_source_alias_revisions (
 alias_id INTEGER NOT NULL REFERENCES discovery_source_aliases(id) ON DELETE RESTRICT,
 revision INTEGER NOT NULL CHECK(revision>0),
 target_source_id INTEGER REFERENCES discovery_sources(id) ON DELETE RESTRICT,
 observed_at INTEGER NOT NULL CHECK(observed_at>=0),
 PRIMARY KEY(alias_id,revision)
) STRICT;
CREATE TRIGGER discovery_source_insert BEFORE INSERT ON discovery_sources
WHEN EXISTS(SELECT 1 FROM discovery_sources WHERE id=NEW.id OR (principal_id=NEW.principal_id
 AND library_id=NEW.library_id AND namespace_key=NEW.namespace_key AND identifier=NEW.identifier))
BEGIN SELECT RAISE(ABORT,'source identity exists'); END;
CREATE TRIGGER discovery_source_fixed BEFORE UPDATE ON discovery_sources
BEGIN SELECT RAISE(ABORT,'immutable source identity'); END;
CREATE TRIGGER discovery_source_retained BEFORE DELETE ON discovery_sources
BEGIN SELECT RAISE(ABORT,'retained source identity'); END;
CREATE TRIGGER discovery_alias_insert BEFORE INSERT ON discovery_source_aliases
WHEN NEW.head_revision<>0 OR EXISTS(SELECT 1 FROM discovery_source_aliases WHERE id=NEW.id OR
 (principal_id=NEW.principal_id AND library_id=NEW.library_id AND namespace_key=NEW.namespace_key AND alias_key=NEW.alias_key))
BEGIN SELECT RAISE(ABORT,'alias initial identity'); END;
CREATE TRIGGER discovery_alias_identity BEFORE UPDATE OF id,principal_id,library_id,namespace_key,alias_key ON discovery_source_aliases
BEGIN SELECT RAISE(ABORT,'immutable alias identity'); END;
CREATE TRIGGER discovery_alias_retained BEFORE DELETE ON discovery_source_aliases
BEGIN SELECT RAISE(ABORT,'retained alias identity'); END;
CREATE TRIGGER discovery_alias_head BEFORE UPDATE OF head_revision ON discovery_source_aliases
WHEN NEW.head_revision<>OLD.head_revision+1 OR NOT EXISTS(SELECT 1 FROM discovery_source_alias_revisions
 WHERE alias_id=OLD.id AND revision=NEW.head_revision)
BEGIN SELECT RAISE(ABORT,'alias revision head'); END;
CREATE TRIGGER discovery_alias_revision_insert BEFORE INSERT ON discovery_source_alias_revisions
WHEN NOT EXISTS(SELECT 1 FROM discovery_source_aliases h WHERE h.id=NEW.alias_id AND h.head_revision=NEW.revision-1
 AND (NEW.target_source_id IS NULL OR EXISTS(SELECT 1 FROM discovery_sources s WHERE s.id=NEW.target_source_id
 AND s.principal_id=h.principal_id AND s.library_id=h.library_id AND s.namespace_key=h.namespace_key)))
 OR EXISTS(SELECT 1 FROM discovery_source_alias_revisions WHERE alias_id=NEW.alias_id AND revision=NEW.revision)
BEGIN SELECT RAISE(ABORT,'alias revision binding'); END;
CREATE TRIGGER discovery_alias_revision_added AFTER INSERT ON discovery_source_alias_revisions
BEGIN UPDATE discovery_source_aliases SET head_revision=NEW.revision WHERE id=NEW.alias_id; END;
CREATE TRIGGER discovery_alias_revision_fixed BEFORE UPDATE ON discovery_source_alias_revisions
BEGIN SELECT RAISE(ABORT,'immutable alias revision'); END;
CREATE TRIGGER discovery_alias_revision_retained BEFORE DELETE ON discovery_source_alias_revisions
BEGIN SELECT RAISE(ABORT,'retained alias revision'); END;
