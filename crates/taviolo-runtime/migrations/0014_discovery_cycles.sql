-- Immutable scoped discovery cycles and logical-item admission charges.
CREATE TABLE discovery_cycles (
 id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),
 principal_id INTEGER NOT NULL REFERENCES authority_principals(id) ON DELETE RESTRICT,
 library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
 cycle_key TEXT NOT NULL CHECK(length(CAST(cycle_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(cycle_key AS BLOB))=length(cycle_key) AND cycle_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 item_limit INTEGER NOT NULL CHECK(item_limit BETWEEN 1 AND 4294967295),
 admitted INTEGER NOT NULL DEFAULT 0 CHECK(admitted BETWEEN 0 AND item_limit),
 closed INTEGER NOT NULL DEFAULT 0 CHECK(closed IN(0,1)),
 created_at INTEGER NOT NULL CHECK(created_at>=0),
 UNIQUE(principal_id,library_id,cycle_key)
) STRICT;
CREATE TABLE discovery_cycle_items (
 cycle_id INTEGER NOT NULL REFERENCES discovery_cycles(id) ON DELETE RESTRICT,
 item_key TEXT NOT NULL CHECK(length(CAST(item_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(item_key AS BLOB))=length(item_key) AND item_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 ordinal INTEGER NOT NULL CHECK(ordinal BETWEEN 1 AND 4294967295),
 job_id INTEGER NOT NULL UNIQUE REFERENCES acquisition_jobs(id) ON DELETE RESTRICT,
 PRIMARY KEY(cycle_id,item_key),
 UNIQUE(cycle_id,ordinal)
) STRICT;
CREATE TRIGGER discovery_cycle_insert BEFORE INSERT ON discovery_cycles
WHEN NEW.admitted<>0 OR NEW.closed<>0
 OR EXISTS(SELECT 1 FROM discovery_cycles WHERE id=NEW.id
  OR (principal_id=NEW.principal_id AND library_id=NEW.library_id AND cycle_key=NEW.cycle_key))
BEGIN SELECT RAISE(ABORT,'cycle identity or initial state'); END;
CREATE TRIGGER discovery_cycle_immutable BEFORE UPDATE OF id,principal_id,library_id,cycle_key,item_limit,created_at ON discovery_cycles
BEGIN SELECT RAISE(ABORT,'immutable cycle identity'); END;
CREATE TRIGGER discovery_cycle_no_delete BEFORE DELETE ON discovery_cycles
BEGIN SELECT RAISE(ABORT,'retained cycle'); END;
CREATE TRIGGER discovery_cycle_transition BEFORE UPDATE OF admitted,closed ON discovery_cycles
WHEN (NEW.closed<>OLD.closed AND NOT(OLD.closed=0 AND NEW.closed=1 AND NEW.admitted=OLD.admitted))
 OR (NEW.admitted<>OLD.admitted AND NOT(OLD.closed=0 AND NEW.closed=OLD.closed
  AND NEW.admitted=OLD.admitted+1 AND EXISTS(SELECT 1 FROM discovery_cycle_items WHERE cycle_id=OLD.id AND ordinal=NEW.admitted)))
BEGIN SELECT RAISE(ABORT,'cycle transition binding'); END;
CREATE TRIGGER discovery_item_insert BEFORE INSERT ON discovery_cycle_items
WHEN NOT EXISTS(SELECT 1 FROM discovery_cycles c JOIN acquisition_jobs j
 ON j.id=NEW.job_id AND j.principal_id=c.principal_id AND j.library_id=c.library_id
 WHERE c.id=NEW.cycle_id AND c.closed=0 AND c.admitted<c.item_limit AND NEW.ordinal=c.admitted+1)
 OR EXISTS(SELECT 1 FROM discovery_cycle_items WHERE job_id=NEW.job_id OR (cycle_id=NEW.cycle_id AND item_key=NEW.item_key))
BEGIN SELECT RAISE(ABORT,'cycle item binding'); END;
CREATE TRIGGER discovery_item_count AFTER INSERT ON discovery_cycle_items
BEGIN UPDATE discovery_cycles SET admitted=admitted+1 WHERE id=NEW.cycle_id; END;
CREATE TRIGGER discovery_item_immutable BEFORE UPDATE ON discovery_cycle_items
BEGIN SELECT RAISE(ABORT,'immutable cycle item'); END;
CREATE TRIGGER discovery_item_no_delete BEFORE DELETE ON discovery_cycle_items
BEGIN SELECT RAISE(ABORT,'retained cycle item'); END;
