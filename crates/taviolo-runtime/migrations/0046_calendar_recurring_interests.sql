-- Extend desired interest history in its existing immutable revision sequence.
-- Retain rowids and all earlier columns. Foreign keys stay enabled; the normal
-- transaction resolves existing child references before commit.
PRAGMA defer_foreign_keys = ON;
CREATE TABLE interest_revisions_v45_copy AS
 SELECT rowid AS retained_rowid,* FROM recurring_interest_revisions;
DROP TABLE recurring_interest_revisions;
CREATE TABLE recurring_interest_revisions (
 interest_id INTEGER NOT NULL REFERENCES recurring_interests(id) ON DELETE RESTRICT,
 revision INTEGER NOT NULL CHECK(revision>0),
 schema_version INTEGER NOT NULL DEFAULT 1 CHECK(schema_version IN(1,2)),
 library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
 enabled INTEGER NOT NULL CHECK(enabled IN(0,1)),
 profile_key TEXT NOT NULL CHECK(length(CAST(profile_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(profile_key AS BLOB))=length(profile_key) AND profile_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 profile_revision INTEGER NOT NULL CHECK(profile_revision>0),
 poll_seconds INTEGER CHECK(poll_seconds BETWEEN 1 AND 4294967295),
 poll_catch_up INTEGER CHECK(poll_catch_up IN(0,1)),
 recurring_item_limit INTEGER CHECK(recurring_item_limit BETWEEN 1 AND 4294967295),
 backfill_kind INTEGER CHECK(backfill_kind IN(0,1,2)),
 backfill_admission_limit INTEGER CHECK(backfill_admission_limit BETWEEN 1 AND 4294967295),
 backfill_selection_limit INTEGER CHECK(backfill_selection_limit BETWEEN 1 AND 4294967295),
 candidate_order INTEGER CHECK(candidate_order IN(0,1)),
 registered_at INTEGER NOT NULL CHECK(registered_at>=0),
 cadence_kind INTEGER CHECK(cadence_kind IN(0,1)),
 calendar_definition TEXT CHECK(calendar_definition IS NULL OR length(CAST(calendar_definition AS BLOB)) BETWEEN 1 AND 4096),
 PRIMARY KEY(interest_id,revision),
 FOREIGN KEY(library_id,profile_key,profile_revision)
  REFERENCES profile_revision_headers(library_id,profile_key,revision) ON DELETE RESTRICT,
 CHECK(CASE WHEN schema_version=1 THEN cadence_kind IS NULL AND calendar_definition IS NULL
   AND ((poll_seconds IS NULL AND poll_catch_up IS NULL)
     OR (poll_seconds IS NOT NULL AND poll_catch_up IS NOT NULL))
  WHEN cadence_kind IS NULL THEN poll_seconds IS NULL AND poll_catch_up IS NULL AND calendar_definition IS NULL
  WHEN cadence_kind=0 THEN poll_seconds IS NOT NULL AND poll_catch_up IS NOT NULL AND calendar_definition IS NULL
  WHEN cadence_kind=1 THEN poll_seconds IS NULL AND poll_catch_up IS NULL AND calendar_definition IS NOT NULL
  ELSE 0 END),
 CHECK(CASE WHEN backfill_kind IS NULL THEN backfill_admission_limit IS NULL AND backfill_selection_limit IS NULL
  WHEN backfill_kind=0 THEN backfill_admission_limit IS NULL AND backfill_selection_limit IS NULL
  WHEN backfill_kind=1 THEN backfill_admission_limit IS NOT NULL AND backfill_selection_limit IS NULL
  WHEN backfill_kind=2 THEN backfill_admission_limit IS NOT NULL AND backfill_selection_limit IS NOT NULL
  ELSE 0 END)
) STRICT;
INSERT INTO recurring_interest_revisions(rowid,interest_id,revision,schema_version,library_id,enabled,
 profile_key,profile_revision,poll_seconds,poll_catch_up,recurring_item_limit,backfill_kind,
 backfill_admission_limit,backfill_selection_limit,candidate_order,registered_at)
 SELECT retained_rowid,interest_id,revision,schema_version,library_id,enabled,
 profile_key,profile_revision,poll_seconds,poll_catch_up,recurring_item_limit,backfill_kind,
 backfill_admission_limit,backfill_selection_limit,candidate_order,registered_at
 FROM interest_revisions_v45_copy ORDER BY retained_rowid;
DROP TABLE interest_revisions_v45_copy;
CREATE TRIGGER recurring_interest_revision_insert BEFORE INSERT ON recurring_interest_revisions
WHEN NEW.revision<>coalesce((SELECT max(revision) FROM recurring_interest_revisions WHERE interest_id=NEW.interest_id),0)+1
 OR NOT EXISTS(SELECT 1 FROM recurring_interests WHERE id=NEW.interest_id AND library_id=NEW.library_id)
 OR (NEW.schema_version=1 AND EXISTS(SELECT 1 FROM recurring_interest_revisions WHERE interest_id=NEW.interest_id AND schema_version=2))
BEGIN SELECT RAISE(ABORT,'recurring interest revision binding'); END;
CREATE TRIGGER recurring_interest_revision_fixed BEFORE UPDATE ON recurring_interest_revisions
BEGIN SELECT RAISE(ABORT,'immutable recurring interest revision'); END;
CREATE TRIGGER recurring_interest_revision_retained BEFORE DELETE ON recurring_interest_revisions
BEGIN SELECT RAISE(ABORT,'retained recurring interest revision'); END;
