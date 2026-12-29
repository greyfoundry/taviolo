-- Complete supplied original documents; no canonical page, HTTP receipt or capture authority.
CREATE TABLE discovery_opds12_documents (
 source_id INTEGER NOT NULL REFERENCES discovery_sources(id) ON DELETE RESTRICT,
 revision INTEGER NOT NULL CHECK(revision>0),
 configuration_revision INTEGER NOT NULL CHECK(configuration_revision>0),
 state_id INTEGER NOT NULL DEFAULT 1 CHECK(state_id=1) REFERENCES acquisition_state(id) ON DELETE RESTRICT,
 origin INTEGER NOT NULL CHECK(origin=0),
 byte_count INTEGER NOT NULL CHECK(byte_count BETWEEN 1 AND 4194304),
 part_count INTEGER NOT NULL CHECK(part_count BETWEEN 1 AND 1024 AND part_count=(byte_count+4095)/4096),
 document_kind INTEGER NOT NULL CHECK(document_kind BETWEEN 0 AND 4),
 entries INTEGER NOT NULL CHECK(entries BETWEEN 0 AND 256 AND (document_kind<>4 OR entries=1)),
 continuation INTEGER NOT NULL CHECK(continuation BETWEEN 0 AND 2),
 body BLOB NOT NULL CHECK(typeof(body)='blob' AND length(body) BETWEEN 41 AND 32808),
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0),
 PRIMARY KEY(source_id,revision),
 FOREIGN KEY(source_id,configuration_revision) REFERENCES discovery_opds12_configurations(source_id,revision) ON DELETE RESTRICT,
 FOREIGN KEY(source_id,revision) REFERENCES discovery_opds12_document_completions(source_id,revision)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TABLE discovery_opds12_document_parts (
 source_id INTEGER NOT NULL,
 revision INTEGER NOT NULL CHECK(revision>0),
 ordinal INTEGER NOT NULL CHECK(ordinal BETWEEN 1 AND 1024),
 raw_length INTEGER NOT NULL CHECK(raw_length BETWEEN 1 AND 4096),
 body BLOB NOT NULL CHECK(typeof(body)='blob' AND length(body) BETWEEN 41 AND 32808),
 PRIMARY KEY(source_id,revision,ordinal),
 FOREIGN KEY(source_id,revision) REFERENCES discovery_opds12_documents(source_id,revision) ON DELETE RESTRICT
) STRICT;
CREATE TABLE discovery_opds12_document_completions (
 source_id INTEGER NOT NULL,
 revision INTEGER NOT NULL CHECK(revision>0),
 PRIMARY KEY(source_id,revision),
 FOREIGN KEY(source_id,revision) REFERENCES discovery_opds12_documents(source_id,revision) ON DELETE RESTRICT,
 FOREIGN KEY(source_id) REFERENCES discovery_opds12_document_heads(source_id)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TABLE discovery_opds12_document_heads (
 source_id INTEGER PRIMARY KEY REFERENCES discovery_sources(id) ON DELETE RESTRICT,
 current_revision INTEGER NOT NULL CHECK(current_revision>0),
 FOREIGN KEY(source_id,current_revision) REFERENCES discovery_opds12_document_completions(source_id,revision)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER opds12_document_sequential BEFORE INSERT ON discovery_opds12_documents
WHEN EXISTS(SELECT 1 FROM discovery_opds12_documents WHERE source_id=NEW.source_id AND revision=NEW.revision)
 OR NEW.revision<>coalesce((SELECT current_revision FROM discovery_opds12_document_heads WHERE source_id=NEW.source_id),0)+1
BEGIN SELECT RAISE(ABORT,'OPDS1.2 document revision'); END;
CREATE TRIGGER opds12_document_part_guard BEFORE INSERT ON discovery_opds12_document_parts
WHEN EXISTS(SELECT 1 FROM discovery_opds12_document_completions WHERE source_id=NEW.source_id AND revision=NEW.revision)
 OR NOT EXISTS(SELECT 1 FROM discovery_opds12_documents WHERE source_id=NEW.source_id AND revision=NEW.revision
 AND NEW.ordinal<=part_count AND NEW.raw_length=min(4096,byte_count-4096*(NEW.ordinal-1)))
BEGIN SELECT RAISE(ABORT,'OPDS1.2 document part'); END;
CREATE TRIGGER opds12_document_complete_guard BEFORE INSERT ON discovery_opds12_document_completions
WHEN NOT EXISTS(SELECT 1 FROM discovery_opds12_documents c WHERE c.source_id=NEW.source_id AND c.revision=NEW.revision
 AND c.part_count=(SELECT count(*) FROM discovery_opds12_document_parts p WHERE p.source_id=c.source_id AND p.revision=c.revision)
 AND c.byte_count=(SELECT coalesce(sum(raw_length),0) FROM discovery_opds12_document_parts p WHERE p.source_id=c.source_id AND p.revision=c.revision)
 AND c.part_count=(SELECT max(ordinal) FROM discovery_opds12_document_parts p WHERE p.source_id=c.source_id AND p.revision=c.revision))
BEGIN SELECT RAISE(ABORT,'complete OPDS1.2 document required'); END;
CREATE TRIGGER opds12_document_head_insert BEFORE INSERT ON discovery_opds12_document_heads
WHEN NEW.current_revision<>1 OR EXISTS(SELECT 1 FROM discovery_opds12_document_heads WHERE source_id=NEW.source_id)
 OR NOT EXISTS(SELECT 1 FROM discovery_opds12_document_completions WHERE source_id=NEW.source_id AND revision=NEW.current_revision)
BEGIN SELECT RAISE(ABORT,'OPDS1.2 document initial head'); END;
CREATE TRIGGER opds12_document_head_advance BEFORE UPDATE ON discovery_opds12_document_heads
WHEN NEW.source_id<>OLD.source_id OR NEW.current_revision<>OLD.current_revision+1
 OR NOT EXISTS(SELECT 1 FROM discovery_opds12_document_completions WHERE source_id=NEW.source_id AND revision=NEW.current_revision)
BEGIN SELECT RAISE(ABORT,'OPDS1.2 document head advance'); END;
CREATE TRIGGER opds12_document_added AFTER INSERT ON discovery_opds12_document_completions
BEGIN
 INSERT INTO discovery_opds12_document_heads(source_id,current_revision) SELECT NEW.source_id,NEW.revision WHERE NEW.revision=1;
 UPDATE discovery_opds12_document_heads SET current_revision=NEW.revision WHERE source_id=NEW.source_id AND NEW.revision>1;
 SELECT CASE WHEN NOT EXISTS(SELECT 1 FROM discovery_opds12_document_heads WHERE source_id=NEW.source_id AND current_revision=NEW.revision)
 THEN RAISE(ABORT,'complete OPDS1.2 document head required') END;
END;
CREATE TRIGGER opds12_document_immutable BEFORE UPDATE ON discovery_opds12_documents
BEGIN SELECT RAISE(ABORT,'OPDS1.2 document immutable'); END;
CREATE TRIGGER opds12_document_retained BEFORE DELETE ON discovery_opds12_documents
BEGIN SELECT RAISE(ABORT,'OPDS1.2 document retained'); END;
CREATE TRIGGER opds12_document_part_immutable BEFORE UPDATE ON discovery_opds12_document_parts
BEGIN SELECT RAISE(ABORT,'OPDS1.2 document part immutable'); END;
CREATE TRIGGER opds12_document_part_retained BEFORE DELETE ON discovery_opds12_document_parts
BEGIN SELECT RAISE(ABORT,'OPDS1.2 document part retained'); END;
CREATE TRIGGER opds12_document_completion_immutable BEFORE UPDATE ON discovery_opds12_document_completions
BEGIN SELECT RAISE(ABORT,'OPDS1.2 document completion immutable'); END;
CREATE TRIGGER opds12_document_completion_retained BEFORE DELETE ON discovery_opds12_document_completions
BEGIN SELECT RAISE(ABORT,'OPDS1.2 document completion retained'); END;
CREATE TRIGGER opds12_document_head_retained BEFORE DELETE ON discovery_opds12_document_heads
BEGIN SELECT RAISE(ABORT,'OPDS1.2 document head retained'); END;
