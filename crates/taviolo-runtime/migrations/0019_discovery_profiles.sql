-- Extend the unified immutable chain; published migration 13 stays unchanged.
-- Parent/child copies keep foreign keys enabled throughout this transaction.
-- Cross-table triggers are recreated only after both replacement tables exist.
CREATE TABLE profile_headers_next (
 library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
 profile_key TEXT NOT NULL CHECK(length(CAST(profile_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(profile_key AS BLOB))=length(profile_key) AND profile_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 revision INTEGER NOT NULL CHECK(revision>0),
 schema_version INTEGER NOT NULL CHECK(schema_version IN (1,2,3)),
 PRIMARY KEY(library_id,profile_key,revision),
 UNIQUE(library_id,profile_key,revision,schema_version)
) STRICT;
CREATE TABLE profile_v2_next (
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
  REFERENCES profile_headers_next(library_id,profile_key,revision,schema_version) ON DELETE RESTRICT,
 FOREIGN KEY(library_id,parent_key,parent_revision)
  REFERENCES profile_headers_next(library_id,profile_key,revision) ON DELETE RESTRICT,
 CHECK((parent_key IS NULL AND parent_revision IS NULL)
  OR (parent_key IS NOT NULL AND parent_revision IS NOT NULL AND parent_revision>0)),
 CHECK(parent_key IS NULL OR parent_key<>profile_key OR parent_revision<>revision)
) STRICT;
INSERT INTO profile_headers_next SELECT * FROM profile_revision_headers;
INSERT INTO profile_v2_next SELECT * FROM profile_revisions_v2;
DROP TRIGGER profile_header_insert;
DROP TRIGGER profile_header_update;
DROP TRIGGER profile_header_delete;
DROP TRIGGER profile_legacy_head;
DROP TRIGGER profile_legacy_header;
DROP TRIGGER profile_v2_head;
DROP TRIGGER profile_v2_header;
DROP TRIGGER profile_v2_update;
DROP TRIGGER profile_v2_delete;
DROP TABLE profile_revisions_v2;
DROP TABLE profile_revision_headers;
ALTER TABLE profile_headers_next RENAME TO profile_revision_headers;
ALTER TABLE profile_v2_next RENAME TO profile_revisions_v2;
CREATE TABLE profile_revisions_v3 (
 library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
 profile_key TEXT NOT NULL CHECK(length(CAST(profile_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(profile_key AS BLOB))=length(profile_key) AND profile_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 revision INTEGER NOT NULL CHECK(revision>0),
 schema_version INTEGER NOT NULL DEFAULT 3 CHECK(schema_version=3),
 parallelism INTEGER CHECK(parallelism BETWEEN 1 AND 65535),
 poll_seconds INTEGER CHECK(poll_seconds BETWEEN 1 AND 4294967295),
 poll_catch_up INTEGER CHECK(poll_catch_up IN(0,1)),
 recurring_item_limit INTEGER CHECK(recurring_item_limit BETWEEN 1 AND 4294967295),
 backfill_kind INTEGER CHECK(backfill_kind IN(0,1,2)),
 backfill_admission_limit INTEGER CHECK(backfill_admission_limit BETWEEN 1 AND 4294967295),
 backfill_selection_limit INTEGER CHECK(backfill_selection_limit BETWEEN 1 AND 4294967295),
 candidate_order INTEGER CHECK(candidate_order IN(0,1)),
 parent_key TEXT CHECK(parent_key IS NULL OR (length(CAST(parent_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(parent_key AS BLOB))=length(parent_key) AND parent_key NOT GLOB '*[^A-Za-z0-9._-]*')),
 parent_revision INTEGER,
 PRIMARY KEY(library_id,profile_key,revision),
 FOREIGN KEY(library_id,profile_key,revision,schema_version)
  REFERENCES profile_revision_headers(library_id,profile_key,revision,schema_version) ON DELETE RESTRICT,
 FOREIGN KEY(library_id,parent_key,parent_revision)
  REFERENCES profile_revision_headers(library_id,profile_key,revision) ON DELETE RESTRICT,
 CHECK((poll_seconds IS NULL AND poll_catch_up IS NULL)
  OR (poll_seconds IS NOT NULL AND poll_catch_up IS NOT NULL)),
 CHECK(CASE WHEN backfill_kind IS NULL THEN backfill_admission_limit IS NULL AND backfill_selection_limit IS NULL
  WHEN backfill_kind=0 THEN backfill_admission_limit IS NULL AND backfill_selection_limit IS NULL
  WHEN backfill_kind=1 THEN backfill_admission_limit IS NOT NULL AND backfill_selection_limit IS NULL
  WHEN backfill_kind=2 THEN backfill_admission_limit IS NOT NULL AND backfill_selection_limit IS NOT NULL
  ELSE 0 END),
 CHECK((parent_key IS NULL AND parent_revision IS NULL)
  OR (parent_key IS NOT NULL AND parent_revision IS NOT NULL AND parent_revision>0)),
 CHECK(parent_key IS NULL OR parent_key<>profile_key OR parent_revision<>revision)
) STRICT;
CREATE TRIGGER profile_header_insert BEFORE INSERT ON profile_revision_headers
WHEN NEW.revision<>coalesce((SELECT max(revision) FROM profile_revision_headers WHERE library_id=NEW.library_id AND profile_key=NEW.profile_key),0)+1
 OR (NEW.schema_version=1 AND NOT EXISTS(SELECT 1 FROM local_profile_revisions WHERE library_id=NEW.library_id AND profile_key=NEW.profile_key AND revision=NEW.revision AND schema_version=1))
 OR (NEW.schema_version=3 AND NOT EXISTS(SELECT 1 FROM profile_revisions_v3 WHERE library_id=NEW.library_id AND profile_key=NEW.profile_key AND revision=NEW.revision AND schema_version=3))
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
WHEN EXISTS(SELECT 1 FROM profile_revision_headers WHERE library_id=NEW.library_id AND profile_key=NEW.profile_key AND schema_version>2)
 OR NEW.revision<>coalesce((SELECT max(revision) FROM profile_revision_headers WHERE library_id=NEW.library_id AND profile_key=NEW.profile_key),0)+1
BEGIN SELECT RAISE(ABORT,'profile current head'); END;
CREATE TRIGGER profile_v2_header AFTER INSERT ON profile_revisions_v2
BEGIN INSERT INTO profile_revision_headers VALUES(NEW.library_id,NEW.profile_key,NEW.revision,2); END;
CREATE TRIGGER profile_v2_update BEFORE UPDATE ON profile_revisions_v2 BEGIN SELECT RAISE(ABORT,'immutable profile body'); END;
CREATE TRIGGER profile_v2_delete BEFORE DELETE ON profile_revisions_v2 BEGIN SELECT RAISE(ABORT,'immutable profile body'); END;
CREATE TRIGGER profile_v3_head BEFORE INSERT ON profile_revisions_v3
WHEN NEW.revision<>coalesce((SELECT max(revision) FROM profile_revision_headers WHERE library_id=NEW.library_id AND profile_key=NEW.profile_key),0)+1
BEGIN SELECT RAISE(ABORT,'profile current head'); END;
CREATE TRIGGER profile_v3_header AFTER INSERT ON profile_revisions_v3
BEGIN INSERT INTO profile_revision_headers VALUES(NEW.library_id,NEW.profile_key,NEW.revision,3); END;
CREATE TRIGGER profile_v3_update BEFORE UPDATE ON profile_revisions_v3 BEGIN SELECT RAISE(ABORT,'immutable profile body'); END;
CREATE TRIGGER profile_v3_delete BEFORE DELETE ON profile_revisions_v3 BEGIN SELECT RAISE(ABORT,'immutable profile body'); END;
