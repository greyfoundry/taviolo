-- Extend the unified immutable profile sequence with a calendar-capable body.
-- Keep foreign keys enabled. This normal migration transaction retains every
-- referenced header (including rowid) and resolves its deferred references before
-- commit; no deferred counter is reset and no existing child table is rewritten.
PRAGMA defer_foreign_keys = ON;
CREATE TABLE profile_headers_v44_copy AS
 SELECT rowid AS retained_rowid,library_id,profile_key,revision,schema_version
 FROM profile_revision_headers;
DROP TABLE profile_revision_headers;
CREATE TABLE profile_revision_headers (
 library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
 profile_key TEXT NOT NULL CHECK(length(CAST(profile_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(profile_key AS BLOB))=length(profile_key) AND profile_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 revision INTEGER NOT NULL CHECK(revision>0),
 schema_version INTEGER NOT NULL CHECK(schema_version IN (1,2,3,4)),
 PRIMARY KEY(library_id,profile_key,revision),
 UNIQUE(library_id,profile_key,revision,schema_version)
) STRICT;
INSERT INTO profile_revision_headers(rowid,library_id,profile_key,revision,schema_version)
 SELECT retained_rowid,library_id,profile_key,revision,schema_version
 FROM profile_headers_v44_copy ORDER BY retained_rowid;
DROP TABLE profile_headers_v44_copy;

CREATE TABLE profile_revisions_v4 (
 library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
 profile_key TEXT NOT NULL CHECK(length(CAST(profile_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(profile_key AS BLOB))=length(profile_key) AND profile_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 revision INTEGER NOT NULL CHECK(revision>0),
 schema_version INTEGER NOT NULL DEFAULT 4 CHECK(schema_version=4),
 parallelism INTEGER CHECK(parallelism BETWEEN 1 AND 65535),
 cadence_kind INTEGER CHECK(cadence_kind IN(0,1)),
 poll_seconds INTEGER CHECK(poll_seconds BETWEEN 1 AND 4294967295),
 poll_catch_up INTEGER CHECK(poll_catch_up IN(0,1)),
 calendar_definition TEXT CHECK(calendar_definition IS NULL OR length(CAST(calendar_definition AS BLOB)) BETWEEN 1 AND 4096),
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
 CHECK(CASE WHEN cadence_kind IS NULL THEN poll_seconds IS NULL AND poll_catch_up IS NULL AND calendar_definition IS NULL
  WHEN cadence_kind=0 THEN poll_seconds IS NOT NULL AND poll_catch_up IS NOT NULL AND calendar_definition IS NULL
  WHEN cadence_kind=1 THEN poll_seconds IS NULL AND poll_catch_up IS NULL AND calendar_definition IS NOT NULL
  ELSE 0 END),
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
 OR (NEW.schema_version=2 AND NOT EXISTS(SELECT 1 FROM profile_revisions_v2 WHERE library_id=NEW.library_id AND profile_key=NEW.profile_key AND revision=NEW.revision AND schema_version=2))
 OR (NEW.schema_version=3 AND NOT EXISTS(SELECT 1 FROM profile_revisions_v3 WHERE library_id=NEW.library_id AND profile_key=NEW.profile_key AND revision=NEW.revision AND schema_version=3))
 OR (NEW.schema_version=4 AND NOT EXISTS(SELECT 1 FROM profile_revisions_v4 WHERE library_id=NEW.library_id AND profile_key=NEW.profile_key AND revision=NEW.revision AND schema_version=4))
BEGIN SELECT RAISE(ABORT,'profile header binding'); END;
CREATE TRIGGER profile_header_update BEFORE UPDATE ON profile_revision_headers BEGIN SELECT RAISE(ABORT,'immutable profile header'); END;
CREATE TRIGGER profile_header_delete BEFORE DELETE ON profile_revision_headers BEGIN SELECT RAISE(ABORT,'immutable profile header'); END;
CREATE TRIGGER profile_v4_head BEFORE INSERT ON profile_revisions_v4
WHEN NEW.revision<>coalesce((SELECT max(revision) FROM profile_revision_headers WHERE library_id=NEW.library_id AND profile_key=NEW.profile_key),0)+1
BEGIN SELECT RAISE(ABORT,'profile current head'); END;
CREATE TRIGGER profile_v4_header AFTER INSERT ON profile_revisions_v4
BEGIN INSERT INTO profile_revision_headers VALUES(NEW.library_id,NEW.profile_key,NEW.revision,4); END;
CREATE TRIGGER profile_v4_update BEFORE UPDATE ON profile_revisions_v4 BEGIN SELECT RAISE(ABORT,'immutable profile body'); END;
CREATE TRIGGER profile_v4_delete BEFORE DELETE ON profile_revisions_v4 BEGIN SELECT RAISE(ABORT,'immutable profile body'); END;
