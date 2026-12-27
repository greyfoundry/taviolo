-- One immutable revision sequence across legacy and sparse typed payloads.
-- AFTER body insertion binds its header before immediate FK checks complete.
CREATE TABLE profile_revision_headers (
 library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
 profile_key TEXT NOT NULL CHECK(length(CAST(profile_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(profile_key AS BLOB))=length(profile_key) AND profile_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 revision INTEGER NOT NULL CHECK(revision>0),
 schema_version INTEGER NOT NULL CHECK(schema_version IN (1,2)),
 PRIMARY KEY(library_id,profile_key,revision),
 UNIQUE(library_id,profile_key,revision,schema_version)
) STRICT;
CREATE TABLE profile_revisions_v2 (
 library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
 profile_key TEXT NOT NULL CHECK(length(CAST(profile_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(profile_key AS BLOB))=length(profile_key) AND profile_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 revision INTEGER NOT NULL CHECK(revision>0),
 schema_version INTEGER NOT NULL DEFAULT 2 CHECK(schema_version=2),
 parallelism INTEGER CHECK(parallelism BETWEEN 1 AND 65535),
 parent_key TEXT CHECK(parent_key IS NULL OR (length(CAST(parent_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(parent_key AS BLOB))=length(parent_key) AND parent_key NOT GLOB '*[^A-Za-z0-9._-]*')),
 parent_revision INTEGER,
 PRIMARY KEY(library_id,profile_key,revision),
 FOREIGN KEY(library_id,profile_key,revision,schema_version)
  REFERENCES profile_revision_headers(library_id,profile_key,revision,schema_version) ON DELETE RESTRICT,
 FOREIGN KEY(library_id,parent_key,parent_revision)
  REFERENCES profile_revision_headers(library_id,profile_key,revision) ON DELETE RESTRICT,
 CHECK((parent_key IS NULL AND parent_revision IS NULL)
  OR (parent_key IS NOT NULL AND parent_revision IS NOT NULL AND parent_revision>0)),
 CHECK(parent_key IS NULL OR parent_key<>profile_key OR parent_revision<>revision)
) STRICT;
INSERT INTO profile_revision_headers SELECT library_id,profile_key,revision,schema_version FROM local_profile_revisions ORDER BY library_id,profile_key,revision;
CREATE TRIGGER profile_header_insert BEFORE INSERT ON profile_revision_headers
WHEN NEW.revision<>coalesce((SELECT max(revision) FROM profile_revision_headers WHERE library_id=NEW.library_id AND profile_key=NEW.profile_key),0)+1
 OR (NEW.schema_version=1 AND NOT EXISTS(SELECT 1 FROM local_profile_revisions WHERE library_id=NEW.library_id AND profile_key=NEW.profile_key AND revision=NEW.revision AND schema_version=1))
 OR (NEW.schema_version=2 AND NOT EXISTS(SELECT 1 FROM profile_revisions_v2 WHERE library_id=NEW.library_id AND profile_key=NEW.profile_key AND revision=NEW.revision AND schema_version=2))
BEGIN SELECT RAISE(ABORT,'profile header binding'); END;
CREATE TRIGGER profile_header_update BEFORE UPDATE ON profile_revision_headers BEGIN SELECT RAISE(ABORT,'immutable profile header'); END;
CREATE TRIGGER profile_header_delete BEFORE DELETE ON profile_revision_headers BEGIN SELECT RAISE(ABORT,'immutable profile header'); END;
CREATE TRIGGER profile_legacy_head BEFORE INSERT ON local_profile_revisions
WHEN NEW.revision<>coalesce((SELECT max(revision) FROM profile_revision_headers WHERE library_id=NEW.library_id AND profile_key=NEW.profile_key),0)+1
BEGIN SELECT RAISE(ABORT,'profile current head'); END;
CREATE TRIGGER profile_legacy_header AFTER INSERT ON local_profile_revisions
BEGIN INSERT INTO profile_revision_headers VALUES(NEW.library_id,NEW.profile_key,NEW.revision,1); END;
CREATE TRIGGER profile_v2_head BEFORE INSERT ON profile_revisions_v2
WHEN NEW.revision<>coalesce((SELECT max(revision) FROM profile_revision_headers WHERE library_id=NEW.library_id AND profile_key=NEW.profile_key),0)+1
BEGIN SELECT RAISE(ABORT,'profile current head'); END;
CREATE TRIGGER profile_v2_header AFTER INSERT ON profile_revisions_v2
BEGIN INSERT INTO profile_revision_headers VALUES(NEW.library_id,NEW.profile_key,NEW.revision,2); END;
CREATE TRIGGER profile_v2_update BEFORE UPDATE ON profile_revisions_v2 BEGIN SELECT RAISE(ABORT,'immutable profile body'); END;
CREATE TRIGGER profile_v2_delete BEFORE DELETE ON profile_revisions_v2 BEGIN SELECT RAISE(ABORT,'immutable profile body'); END;
