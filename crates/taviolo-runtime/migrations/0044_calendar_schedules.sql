-- Explicit retained calendar rules and one immutable bounded decision per tip.
-- Desired metadata and an empty discovery cycle do not grant source effects.
CREATE TABLE calendar_schedules (
 id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),
 principal_id INTEGER NOT NULL REFERENCES authority_principals(id) ON DELETE RESTRICT,
 library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
 schedule_key TEXT NOT NULL CHECK(length(CAST(schedule_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(schedule_key AS BLOB))=length(schedule_key) AND schedule_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 head_revision INTEGER NOT NULL DEFAULT 0 CHECK(head_revision>=0),
 UNIQUE(principal_id,library_id,schedule_key)
) STRICT;
CREATE TABLE calendar_schedule_revisions (
 schedule_id INTEGER NOT NULL REFERENCES calendar_schedules(id) ON DELETE RESTRICT,
 revision INTEGER NOT NULL CHECK(revision>0),
 definition TEXT NOT NULL CHECK(length(CAST(definition AS BLOB)) BETWEEN 1 AND 4096
  AND json_valid(definition)=1 AND json_extract(definition,'$.version') IS 1),
 rules_release TEXT NOT NULL CHECK(length(CAST(rules_release AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(rules_release AS BLOB))=length(rules_release) AND rules_release NOT GLOB '*[^A-Za-z0-9._-]*'),
 rules_tzif BLOB NOT NULL CHECK(length(rules_tzif) BETWEEN 1 AND 65536),
 item_limit INTEGER NOT NULL CHECK(item_limit BETWEEN 1 AND 4294967295),
 PRIMARY KEY(schedule_id,revision)
) STRICT;
CREATE TABLE calendar_positions (
 schedule_id INTEGER NOT NULL,
 revision INTEGER NOT NULL,
 last_decision INTEGER NOT NULL DEFAULT 0 CHECK(last_decision>=0),
 PRIMARY KEY(schedule_id,revision),
 FOREIGN KEY(schedule_id,revision) REFERENCES calendar_schedule_revisions(schedule_id,revision) ON DELETE RESTRICT
) STRICT;
CREATE TABLE calendar_decisions (
 schedule_id INTEGER NOT NULL,
 revision INTEGER NOT NULL,
 sequence INTEGER NOT NULL CHECK(sequence>0),
 previous_sequence INTEGER NOT NULL CHECK(previous_sequence>=0 AND sequence=previous_sequence+1),
 observed_at INTEGER NOT NULL CHECK(observed_at>=0),
 slot_budget INTEGER NOT NULL CHECK(slot_budget BETWEEN 1 AND 65535),
 examined_slots INTEGER NOT NULL CHECK(examined_slots BETWEEN 0 AND slot_budget),
 skipped_gap_slots INTEGER NOT NULL CHECK(skipped_gap_slots BETWEEN 0 AND examined_slots),
 skipped_month_slots INTEGER NOT NULL CHECK(skipped_month_slots BETWEEN 0 AND examined_slots),
 coalesced INTEGER NOT NULL CHECK(coalesced IN(0,1)),
 occurrence_json TEXT CHECK(occurrence_json IS NULL OR
  (length(CAST(occurrence_json AS BLOB)) BETWEEN 1 AND 1024 AND json_valid(occurrence_json)=1)),
 tick INTEGER CHECK(tick IS NULL OR tick>=0),
 part INTEGER CHECK(part IS NULL OR part IN(0,1)),
 last_occurrence_sequence INTEGER CHECK(last_occurrence_sequence IS NULL OR
  (last_occurrence_sequence>0 AND last_occurrence_sequence<=sequence)),
 state_json TEXT NOT NULL CHECK(length(CAST(state_json AS BLOB)) BETWEEN 1 AND 8192
  AND json_valid(state_json)=1 AND json_extract(state_json,'$.version') IS 1),
 cycle_id INTEGER UNIQUE REFERENCES discovery_cycles(id) ON DELETE RESTRICT,
 PRIMARY KEY(schedule_id,revision,sequence),
 UNIQUE(schedule_id,revision,previous_sequence),
 UNIQUE(schedule_id,revision,tick,part),
 FOREIGN KEY(schedule_id,revision) REFERENCES calendar_schedule_revisions(schedule_id,revision) ON DELETE RESTRICT,
 CHECK((occurrence_json IS NULL AND tick IS NULL AND part IS NULL AND cycle_id IS NULL AND coalesced=0)
  OR (occurrence_json IS NOT NULL AND tick IS NOT NULL AND part IS NOT NULL AND cycle_id IS NOT NULL
   AND json_extract(occurrence_json,'$.tick') IS tick
   AND ((part=1 AND json_extract(occurrence_json,'$.resolution') IS 3)
    OR (part=0 AND json_extract(occurrence_json,'$.resolution') IN(0,1,2)))))
) STRICT;
CREATE TRIGGER calendar_schedule_insert BEFORE INSERT ON calendar_schedules
WHEN NEW.head_revision<>0 OR EXISTS(SELECT 1 FROM calendar_schedules WHERE id=NEW.id
 OR (principal_id=NEW.principal_id AND library_id=NEW.library_id AND schedule_key=NEW.schedule_key))
BEGIN SELECT RAISE(ABORT,'calendar initial identity'); END;
CREATE TRIGGER calendar_schedule_identity BEFORE UPDATE OF id,principal_id,library_id,schedule_key ON calendar_schedules
BEGIN SELECT RAISE(ABORT,'immutable calendar identity'); END;
CREATE TRIGGER calendar_schedule_retained BEFORE DELETE ON calendar_schedules
BEGIN SELECT RAISE(ABORT,'retained calendar schedule'); END;
CREATE TRIGGER calendar_schedule_head BEFORE UPDATE OF head_revision ON calendar_schedules
WHEN NEW.head_revision<>OLD.head_revision+1 OR NOT EXISTS(SELECT 1 FROM calendar_schedule_revisions
 WHERE schedule_id=OLD.id AND revision=NEW.head_revision)
BEGIN SELECT RAISE(ABORT,'calendar revision head'); END;
CREATE TRIGGER calendar_revision_insert BEFORE INSERT ON calendar_schedule_revisions
WHEN NOT EXISTS(SELECT 1 FROM calendar_schedules WHERE id=NEW.schedule_id AND head_revision=NEW.revision-1)
 OR EXISTS(SELECT 1 FROM calendar_schedule_revisions WHERE schedule_id=NEW.schedule_id AND revision=NEW.revision)
BEGIN SELECT RAISE(ABORT,'calendar revision sequence'); END;
CREATE TRIGGER calendar_revision_added AFTER INSERT ON calendar_schedule_revisions
BEGIN
 INSERT INTO calendar_positions(schedule_id,revision) VALUES(NEW.schedule_id,NEW.revision);
 UPDATE calendar_schedules SET head_revision=NEW.revision WHERE id=NEW.schedule_id;
END;
CREATE TRIGGER calendar_revision_fixed BEFORE UPDATE ON calendar_schedule_revisions
BEGIN SELECT RAISE(ABORT,'immutable calendar revision'); END;
CREATE TRIGGER calendar_revision_retained BEFORE DELETE ON calendar_schedule_revisions
BEGIN SELECT RAISE(ABORT,'retained calendar revision'); END;
CREATE TRIGGER calendar_position_insert BEFORE INSERT ON calendar_positions
WHEN NEW.last_decision<>0 OR EXISTS(SELECT 1 FROM calendar_positions WHERE schedule_id=NEW.schedule_id AND revision=NEW.revision)
BEGIN SELECT RAISE(ABORT,'calendar initial position'); END;
CREATE TRIGGER calendar_position_identity BEFORE UPDATE OF schedule_id,revision ON calendar_positions
BEGIN SELECT RAISE(ABORT,'immutable calendar position identity'); END;
CREATE TRIGGER calendar_position_advance BEFORE UPDATE OF last_decision ON calendar_positions
WHEN NEW.last_decision<>OLD.last_decision+1 OR NOT EXISTS(SELECT 1 FROM calendar_decisions
 WHERE schedule_id=OLD.schedule_id AND revision=OLD.revision AND previous_sequence=OLD.last_decision AND sequence=NEW.last_decision)
BEGIN SELECT RAISE(ABORT,'calendar decision successor'); END;
CREATE TRIGGER calendar_position_retained BEFORE DELETE ON calendar_positions
BEGIN SELECT RAISE(ABORT,'retained calendar position'); END;
CREATE TRIGGER calendar_decision_insert BEFORE INSERT ON calendar_decisions
WHEN NOT EXISTS(SELECT 1 FROM calendar_schedules h JOIN calendar_schedule_revisions r ON r.schedule_id=h.id
 JOIN calendar_positions p ON p.schedule_id=r.schedule_id AND p.revision=r.revision
 LEFT JOIN discovery_cycles c ON c.id=NEW.cycle_id
 WHERE h.id=NEW.schedule_id AND h.head_revision=NEW.revision AND r.revision=NEW.revision
 AND p.last_decision=NEW.previous_sequence
 AND (NEW.cycle_id IS NULL OR (c.principal_id=h.principal_id AND c.library_id=h.library_id
  AND c.item_limit=r.item_limit AND c.admitted=0 AND c.closed=0)))
 OR (NEW.occurrence_json IS NOT NULL AND NEW.last_occurrence_sequence IS NOT NEW.sequence)
 OR (NEW.occurrence_json IS NULL AND NEW.last_occurrence_sequence IS NOT
  (SELECT last_occurrence_sequence FROM calendar_decisions
   WHERE schedule_id=NEW.schedule_id AND revision=NEW.revision AND sequence=NEW.previous_sequence))
BEGIN SELECT RAISE(ABORT,'calendar decision binding'); END;
CREATE TRIGGER calendar_decision_advance AFTER INSERT ON calendar_decisions
BEGIN UPDATE calendar_positions SET last_decision=NEW.sequence WHERE schedule_id=NEW.schedule_id AND revision=NEW.revision; END;
CREATE TRIGGER calendar_decision_fixed BEFORE UPDATE ON calendar_decisions
BEGIN SELECT RAISE(ABORT,'immutable calendar decision'); END;
CREATE TRIGGER calendar_decision_retained BEFORE DELETE ON calendar_decisions
BEGIN SELECT RAISE(ABORT,'retained calendar decision'); END;
