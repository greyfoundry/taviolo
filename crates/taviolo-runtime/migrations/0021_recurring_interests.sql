-- An interest follows one stable scoped source; policy edits retain independent history.
CREATE TABLE recurring_interests (
 id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),
 principal_id INTEGER NOT NULL REFERENCES authority_principals(id) ON DELETE RESTRICT,
 library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
 interest_key TEXT NOT NULL CHECK(length(CAST(interest_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(interest_key AS BLOB))=length(interest_key) AND interest_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 source_id INTEGER NOT NULL REFERENCES discovery_sources(id) ON DELETE RESTRICT,
 registered_at INTEGER NOT NULL CHECK(registered_at>=0),
 UNIQUE(principal_id,library_id,interest_key)
) STRICT;
CREATE INDEX recurring_interest_source ON recurring_interests(source_id,id);
CREATE TABLE recurring_interest_revisions (
 interest_id INTEGER NOT NULL REFERENCES recurring_interests(id) ON DELETE RESTRICT,
 revision INTEGER NOT NULL CHECK(revision>0),
 schema_version INTEGER NOT NULL DEFAULT 1 CHECK(schema_version=1),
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
 PRIMARY KEY(interest_id,revision),
 FOREIGN KEY(library_id,profile_key,profile_revision)
  REFERENCES profile_revision_headers(library_id,profile_key,revision) ON DELETE RESTRICT,
 CHECK((poll_seconds IS NULL AND poll_catch_up IS NULL)
  OR (poll_seconds IS NOT NULL AND poll_catch_up IS NOT NULL)),
 CHECK(CASE WHEN backfill_kind IS NULL THEN backfill_admission_limit IS NULL AND backfill_selection_limit IS NULL
  WHEN backfill_kind=0 THEN backfill_admission_limit IS NULL AND backfill_selection_limit IS NULL
  WHEN backfill_kind=1 THEN backfill_admission_limit IS NOT NULL AND backfill_selection_limit IS NULL
  WHEN backfill_kind=2 THEN backfill_admission_limit IS NOT NULL AND backfill_selection_limit IS NOT NULL
  ELSE 0 END)
) STRICT;
CREATE TRIGGER recurring_interest_insert BEFORE INSERT ON recurring_interests
WHEN EXISTS(SELECT 1 FROM recurring_interests WHERE id=NEW.id OR
 (principal_id=NEW.principal_id AND library_id=NEW.library_id AND interest_key=NEW.interest_key))
 OR NOT EXISTS(SELECT 1 FROM discovery_sources WHERE id=NEW.source_id AND principal_id=NEW.principal_id AND library_id=NEW.library_id)
BEGIN SELECT RAISE(ABORT,'recurring interest binding'); END;
CREATE TRIGGER recurring_interest_fixed BEFORE UPDATE ON recurring_interests
BEGIN SELECT RAISE(ABORT,'immutable recurring interest'); END;
CREATE TRIGGER recurring_interest_retained BEFORE DELETE ON recurring_interests
BEGIN SELECT RAISE(ABORT,'retained recurring interest'); END;
CREATE TRIGGER recurring_interest_revision_insert BEFORE INSERT ON recurring_interest_revisions
WHEN NEW.revision<>coalesce((SELECT max(revision) FROM recurring_interest_revisions WHERE interest_id=NEW.interest_id),0)+1
 OR NOT EXISTS(SELECT 1 FROM recurring_interests WHERE id=NEW.interest_id AND library_id=NEW.library_id)
BEGIN SELECT RAISE(ABORT,'recurring interest revision binding'); END;
CREATE TRIGGER recurring_interest_revision_fixed BEFORE UPDATE ON recurring_interest_revisions
BEGIN SELECT RAISE(ABORT,'immutable recurring interest revision'); END;
CREATE TRIGGER recurring_interest_revision_retained BEFORE DELETE ON recurring_interest_revisions
BEGIN SELECT RAISE(ABORT,'retained recurring interest revision'); END;
