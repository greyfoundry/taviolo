-- Declared private feed input for future runs, separate from identity and observed pages.
CREATE TABLE discovery_feed_configurations (
 source_id INTEGER NOT NULL REFERENCES discovery_sources(id) ON DELETE RESTRICT,
 revision INTEGER NOT NULL CHECK(revision>0),
 state_id INTEGER NOT NULL DEFAULT 1 CHECK(state_id=1) REFERENCES acquisition_state(id) ON DELETE RESTRICT,
 kind INTEGER NOT NULL CHECK(kind=1),
 max_bytes INTEGER NOT NULL CHECK(max_bytes BETWEEN 1 AND 4194304),
 max_entries INTEGER NOT NULL CHECK(max_entries BETWEEN 1 AND 256),
 max_depth INTEGER NOT NULL CHECK(max_depth BETWEEN 1 AND 64),
 max_text_bytes INTEGER NOT NULL CHECK(max_text_bytes BETWEEN 1 AND 65536),
 max_representations INTEGER NOT NULL CHECK(max_representations BETWEEN 1 AND 16),
 body BLOB NOT NULL CHECK(typeof(body)='blob' AND length(body) BETWEEN 41 AND 32808),
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0),
 PRIMARY KEY(source_id,revision),
 FOREIGN KEY(source_id) REFERENCES discovery_feed_configuration_heads(source_id)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TABLE discovery_feed_configuration_heads (
 source_id INTEGER PRIMARY KEY REFERENCES discovery_sources(id) ON DELETE RESTRICT,
 current_revision INTEGER NOT NULL CHECK(current_revision>0),
 FOREIGN KEY(source_id,current_revision) REFERENCES discovery_feed_configurations(source_id,revision)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER feed_configuration_sequential BEFORE INSERT ON discovery_feed_configurations
WHEN EXISTS(SELECT 1 FROM discovery_feed_configurations WHERE source_id=NEW.source_id AND revision=NEW.revision)
 OR NEW.revision<>coalesce((SELECT current_revision FROM discovery_feed_configuration_heads WHERE source_id=NEW.source_id),0)+1
BEGIN SELECT RAISE(ABORT,'feed configuration revision'); END;
CREATE TRIGGER feed_configuration_head_insert BEFORE INSERT ON discovery_feed_configuration_heads
WHEN NEW.current_revision<>1 OR EXISTS(SELECT 1 FROM discovery_feed_configuration_heads WHERE source_id=NEW.source_id)
 OR NOT EXISTS(SELECT 1 FROM discovery_feed_configurations WHERE source_id=NEW.source_id AND revision=NEW.current_revision)
BEGIN SELECT RAISE(ABORT,'feed configuration initial head'); END;
CREATE TRIGGER feed_configuration_head_advance BEFORE UPDATE ON discovery_feed_configuration_heads
WHEN NEW.source_id<>OLD.source_id OR NEW.current_revision<>OLD.current_revision+1
 OR NOT EXISTS(SELECT 1 FROM discovery_feed_configurations WHERE source_id=NEW.source_id AND revision=NEW.current_revision)
BEGIN SELECT RAISE(ABORT,'feed configuration head advance'); END;
CREATE TRIGGER feed_configuration_added AFTER INSERT ON discovery_feed_configurations
BEGIN
 INSERT INTO discovery_feed_configuration_heads(source_id,current_revision)
 SELECT NEW.source_id,NEW.revision WHERE NEW.revision=1;
 UPDATE discovery_feed_configuration_heads SET current_revision=NEW.revision WHERE source_id=NEW.source_id AND NEW.revision>1;
 SELECT CASE WHEN NOT EXISTS(SELECT 1 FROM discovery_feed_configuration_heads WHERE source_id=NEW.source_id AND current_revision=NEW.revision)
 THEN RAISE(ABORT,'complete feed configuration head required') END;
END;
CREATE TRIGGER feed_configuration_immutable BEFORE UPDATE ON discovery_feed_configurations
BEGIN SELECT RAISE(ABORT,'feed configuration immutable'); END;
CREATE TRIGGER feed_configuration_retained BEFORE DELETE ON discovery_feed_configurations
BEGIN SELECT RAISE(ABORT,'feed configuration retained'); END;
CREATE TRIGGER feed_configuration_head_retained BEFORE DELETE ON discovery_feed_configuration_heads
BEGIN SELECT RAISE(ABORT,'feed configuration head retained'); END;
