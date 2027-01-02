-- Reserve unused civil schedule identities in the existing source ownership domain.
CREATE TABLE recurring_calendar_source_bindings (
 interest_id INTEGER PRIMARY KEY REFERENCES recurring_interests(id) ON DELETE RESTRICT,
 schedule_id INTEGER NOT NULL UNIQUE REFERENCES calendar_schedules(id) ON DELETE RESTRICT,
 source_id INTEGER NOT NULL REFERENCES discovery_sources(id) ON DELETE RESTRICT,
 family INTEGER NOT NULL CHECK(family IN(1,2,3)),
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0)
) STRICT;
CREATE TRIGGER calendar_source_binding_insert BEFORE INSERT ON recurring_calendar_source_bindings
WHEN EXISTS(SELECT 1 FROM recurring_calendar_source_bindings WHERE interest_id=NEW.interest_id OR schedule_id=NEW.schedule_id)
 OR EXISTS(SELECT 1 FROM calendar_decisions WHERE schedule_id=NEW.schedule_id)
 OR EXISTS(SELECT 1 FROM recurring_feed_schedule_bindings WHERE interest_id=NEW.interest_id)
 OR EXISTS(SELECT 1 FROM recurring_opds2_schedule_bindings WHERE interest_id=NEW.interest_id)
 OR EXISTS(SELECT 1 FROM recurring_opds12_schedule_bindings WHERE interest_id=NEW.interest_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_interests i JOIN calendar_schedules s ON s.id=NEW.schedule_id
  WHERE i.id=NEW.interest_id AND i.source_id=NEW.source_id AND i.principal_id=s.principal_id AND i.library_id=s.library_id AND s.head_revision>0)
BEGIN SELECT RAISE(ABORT,'calendar source binding'); END;
CREATE TRIGGER calendar_source_binding_fixed BEFORE UPDATE ON recurring_calendar_source_bindings
BEGIN SELECT RAISE(ABORT,'calendar source immutable'); END;
CREATE TRIGGER calendar_source_binding_retained BEFORE DELETE ON recurring_calendar_source_bindings
BEGIN SELECT RAISE(ABORT,'calendar source retained'); END;
CREATE TRIGGER feed_calendar_binding_exclusive BEFORE INSERT ON recurring_feed_schedule_bindings
WHEN EXISTS(SELECT 1 FROM recurring_calendar_source_bindings WHERE interest_id=NEW.interest_id)
BEGIN SELECT RAISE(ABORT,'calendar source reserved'); END;
CREATE TRIGGER opds2_calendar_binding_exclusive BEFORE INSERT ON recurring_opds2_schedule_bindings
WHEN EXISTS(SELECT 1 FROM recurring_calendar_source_bindings WHERE interest_id=NEW.interest_id)
BEGIN SELECT RAISE(ABORT,'calendar source reserved'); END;
CREATE TRIGGER opds12_calendar_binding_exclusive BEFORE INSERT ON recurring_opds12_schedule_bindings
WHEN EXISTS(SELECT 1 FROM recurring_calendar_source_bindings WHERE interest_id=NEW.interest_id)
BEGIN SELECT RAISE(ABORT,'calendar source reserved'); END;
-- Standalone decisions cannot act on a configured reservation. Complete configured
-- planning must add its own atomic companion contract before advancing it.
CREATE TRIGGER calendar_source_decision_reserved BEFORE INSERT ON calendar_decisions
WHEN EXISTS(SELECT 1 FROM recurring_calendar_source_bindings WHERE schedule_id=NEW.schedule_id)
BEGIN SELECT RAISE(ABORT,'calendar source reserved'); END;
