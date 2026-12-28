-- Exact interval revisions and one atomic successor/cycle per prior position.
CREATE TABLE interval_schedules (
 id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),
 principal_id INTEGER NOT NULL REFERENCES authority_principals(id) ON DELETE RESTRICT,
 library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
 schedule_key TEXT NOT NULL CHECK(length(CAST(schedule_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(schedule_key AS BLOB))=length(schedule_key) AND schedule_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 head_revision INTEGER NOT NULL DEFAULT 0 CHECK(head_revision>=0),
 UNIQUE(principal_id,library_id,schedule_key)
) STRICT;
CREATE TABLE interval_schedule_revisions (
 schedule_id INTEGER NOT NULL REFERENCES interval_schedules(id) ON DELETE RESTRICT,
 revision INTEGER NOT NULL CHECK(revision>0),
 anchor INTEGER NOT NULL CHECK(anchor>=0),
 seconds INTEGER NOT NULL CHECK(seconds BETWEEN 1 AND 4294967295),
 catch_up INTEGER NOT NULL CHECK(catch_up IN(0,1)),
 item_limit INTEGER NOT NULL CHECK(item_limit BETWEEN 1 AND 4294967295),
 PRIMARY KEY(schedule_id,revision)
) STRICT;
CREATE TABLE interval_positions (
 schedule_id INTEGER NOT NULL,
 revision INTEGER NOT NULL,
 last_tick INTEGER NOT NULL DEFAULT -1 CHECK(last_tick>=-1),
 PRIMARY KEY(schedule_id,revision),
 FOREIGN KEY(schedule_id,revision) REFERENCES interval_schedule_revisions(schedule_id,revision) ON DELETE RESTRICT
) STRICT;
CREATE TABLE interval_occurrences (
 schedule_id INTEGER NOT NULL,
 revision INTEGER NOT NULL,
 tick INTEGER NOT NULL CHECK(tick>=0),
 previous_tick INTEGER NOT NULL CHECK(previous_tick>=-1 AND previous_tick<tick),
 observed_at INTEGER NOT NULL CHECK(observed_at>=0),
 scheduled_for INTEGER NOT NULL CHECK(scheduled_for>=0 AND scheduled_for<=observed_at),
 skipped_due INTEGER NOT NULL CHECK(skipped_due>=0 AND skipped_due=tick-(previous_tick+1)),
 cycle_id INTEGER NOT NULL UNIQUE REFERENCES discovery_cycles(id) ON DELETE RESTRICT,
 PRIMARY KEY(schedule_id,revision,tick),
 UNIQUE(schedule_id,revision,previous_tick),
 FOREIGN KEY(schedule_id,revision) REFERENCES interval_schedule_revisions(schedule_id,revision) ON DELETE RESTRICT
) STRICT;
CREATE TRIGGER interval_schedule_insert BEFORE INSERT ON interval_schedules
WHEN NEW.head_revision<>0 OR EXISTS(SELECT 1 FROM interval_schedules WHERE id=NEW.id
 OR (principal_id=NEW.principal_id AND library_id=NEW.library_id AND schedule_key=NEW.schedule_key))
BEGIN SELECT RAISE(ABORT,'interval initial identity'); END;
CREATE TRIGGER interval_schedule_identity BEFORE UPDATE OF id,principal_id,library_id,schedule_key ON interval_schedules
BEGIN SELECT RAISE(ABORT,'immutable interval identity'); END;
CREATE TRIGGER interval_schedule_retained BEFORE DELETE ON interval_schedules
BEGIN SELECT RAISE(ABORT,'retained interval schedule'); END;
CREATE TRIGGER interval_schedule_head BEFORE UPDATE OF head_revision ON interval_schedules
WHEN NEW.head_revision<>OLD.head_revision+1 OR NOT EXISTS(SELECT 1 FROM interval_schedule_revisions
 WHERE schedule_id=OLD.id AND revision=NEW.head_revision)
BEGIN SELECT RAISE(ABORT,'interval revision head'); END;
CREATE TRIGGER interval_revision_insert BEFORE INSERT ON interval_schedule_revisions
WHEN NOT EXISTS(SELECT 1 FROM interval_schedules WHERE id=NEW.schedule_id AND head_revision=NEW.revision-1)
 OR EXISTS(SELECT 1 FROM interval_schedule_revisions WHERE schedule_id=NEW.schedule_id AND revision=NEW.revision)
BEGIN SELECT RAISE(ABORT,'interval revision sequence'); END;
CREATE TRIGGER interval_revision_added AFTER INSERT ON interval_schedule_revisions
BEGIN
 INSERT INTO interval_positions(schedule_id,revision) VALUES(NEW.schedule_id,NEW.revision);
 UPDATE interval_schedules SET head_revision=NEW.revision WHERE id=NEW.schedule_id;
END;
CREATE TRIGGER interval_revision_fixed BEFORE UPDATE ON interval_schedule_revisions
BEGIN SELECT RAISE(ABORT,'immutable interval revision'); END;
CREATE TRIGGER interval_revision_retained BEFORE DELETE ON interval_schedule_revisions
BEGIN SELECT RAISE(ABORT,'retained interval revision'); END;
CREATE TRIGGER interval_position_insert BEFORE INSERT ON interval_positions
WHEN NEW.last_tick<>-1 OR EXISTS(SELECT 1 FROM interval_positions WHERE schedule_id=NEW.schedule_id AND revision=NEW.revision)
BEGIN SELECT RAISE(ABORT,'interval initial position'); END;
CREATE TRIGGER interval_position_identity BEFORE UPDATE OF schedule_id,revision ON interval_positions
BEGIN SELECT RAISE(ABORT,'immutable interval position identity'); END;
CREATE TRIGGER interval_position_advance BEFORE UPDATE OF last_tick ON interval_positions
WHEN NEW.last_tick<=OLD.last_tick OR NOT EXISTS(SELECT 1 FROM interval_occurrences
 WHERE schedule_id=OLD.schedule_id AND revision=OLD.revision AND previous_tick=OLD.last_tick AND tick=NEW.last_tick)
BEGIN SELECT RAISE(ABORT,'interval successor binding'); END;
CREATE TRIGGER interval_position_retained BEFORE DELETE ON interval_positions
BEGIN SELECT RAISE(ABORT,'retained interval position'); END;
CREATE TRIGGER interval_occurrence_insert BEFORE INSERT ON interval_occurrences
WHEN NOT EXISTS(SELECT 1 FROM interval_schedules h JOIN interval_schedule_revisions r ON r.schedule_id=h.id
 JOIN interval_positions p ON p.schedule_id=r.schedule_id AND p.revision=r.revision
 JOIN discovery_cycles c ON c.id=NEW.cycle_id AND c.principal_id=h.principal_id AND c.library_id=h.library_id
 WHERE h.id=NEW.schedule_id AND h.head_revision=NEW.revision AND r.revision=NEW.revision
 AND p.last_tick=NEW.previous_tick AND (r.catch_up=1 OR NEW.tick=NEW.previous_tick+1)
 AND c.item_limit=r.item_limit AND c.admitted=0 AND c.closed=0)
 OR EXISTS(SELECT 1 FROM interval_occurrences WHERE cycle_id=NEW.cycle_id
 OR (schedule_id=NEW.schedule_id AND revision=NEW.revision AND (tick=NEW.tick OR previous_tick=NEW.previous_tick)))
BEGIN SELECT RAISE(ABORT,'interval occurrence binding'); END;
CREATE TRIGGER interval_occurrence_advance AFTER INSERT ON interval_occurrences
BEGIN UPDATE interval_positions SET last_tick=NEW.tick WHERE schedule_id=NEW.schedule_id AND revision=NEW.revision; END;
CREATE TRIGGER interval_occurrence_fixed BEFORE UPDATE ON interval_occurrences
BEGIN SELECT RAISE(ABORT,'immutable interval occurrence'); END;
CREATE TRIGGER interval_occurrence_retained BEFORE DELETE ON interval_occurrences
BEGIN SELECT RAISE(ABORT,'retained interval occurrence'); END;
