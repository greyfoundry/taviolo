-- Bounded observations and local receipt positions, never provider secret tokens.
CREATE TABLE discovery_page_heads (
 cycle_id INTEGER PRIMARY KEY REFERENCES discovery_cycle_sources(cycle_id) ON DELETE RESTRICT CHECK(cycle_id>0),
 last_sequence INTEGER NOT NULL DEFAULT 0 CHECK(last_sequence>=0)
) STRICT;
CREATE TABLE discovery_pages (
 cycle_id INTEGER NOT NULL REFERENCES discovery_page_heads(cycle_id) ON DELETE RESTRICT,
 sequence INTEGER NOT NULL CHECK(sequence>0),
 page_key TEXT NOT NULL CHECK(length(CAST(page_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(page_key AS BLOB))=length(page_key) AND page_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 observed_at INTEGER NOT NULL CHECK(observed_at>=0),
 page_end INTEGER NOT NULL CHECK(page_end IN(0,1)),
 item_count INTEGER NOT NULL CHECK(item_count BETWEEN 0 AND 256),
 PRIMARY KEY(cycle_id,sequence),
 UNIQUE(cycle_id,page_key)
) STRICT;
CREATE TABLE discovery_page_entries (
 cycle_id INTEGER NOT NULL,
 sequence INTEGER NOT NULL CHECK(sequence>0),
 ordinal INTEGER NOT NULL CHECK(ordinal BETWEEN 1 AND 256),
 item_key TEXT NOT NULL CHECK(length(CAST(item_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(item_key AS BLOB))=length(item_key) AND item_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 eligibility INTEGER NOT NULL CHECK(eligibility IN(0,1,2)),
 PRIMARY KEY(cycle_id,sequence,ordinal),
 UNIQUE(cycle_id,sequence,item_key),
 FOREIGN KEY(cycle_id,sequence) REFERENCES discovery_pages(cycle_id,sequence) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER discovery_page_head_insert BEFORE INSERT ON discovery_page_heads
WHEN NEW.last_sequence<>0 OR EXISTS(SELECT 1 FROM discovery_page_heads WHERE cycle_id=NEW.cycle_id)
 OR NOT EXISTS(SELECT 1 FROM discovery_cycle_sources s JOIN discovery_cycles c ON c.id=s.cycle_id WHERE c.id=NEW.cycle_id AND c.closed=0)
BEGIN SELECT RAISE(ABORT,'page initial head'); END;
CREATE TRIGGER discovery_page_head_identity BEFORE UPDATE OF cycle_id ON discovery_page_heads
BEGIN SELECT RAISE(ABORT,'immutable page head identity'); END;
CREATE TRIGGER discovery_page_head_advance BEFORE UPDATE OF last_sequence ON discovery_page_heads
WHEN NEW.last_sequence<>OLD.last_sequence+1 OR NOT EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=OLD.cycle_id AND sequence=NEW.last_sequence)
BEGIN SELECT RAISE(ABORT,'page head binding'); END;
CREATE TRIGGER discovery_page_head_retained BEFORE DELETE ON discovery_page_heads
BEGIN SELECT RAISE(ABORT,'retained page head'); END;
CREATE TRIGGER discovery_page_entry_insert BEFORE INSERT ON discovery_page_entries
WHEN NOT EXISTS(SELECT 1 FROM discovery_page_heads h JOIN discovery_cycles c ON c.id=h.cycle_id
 WHERE h.cycle_id=NEW.cycle_id AND h.last_sequence=NEW.sequence-1 AND c.closed=0)
 OR EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=NEW.cycle_id AND sequence=NEW.sequence)
 OR EXISTS(SELECT 1 FROM discovery_page_entries WHERE cycle_id=NEW.cycle_id AND sequence=NEW.sequence AND (ordinal=NEW.ordinal OR item_key=NEW.item_key))
BEGIN SELECT RAISE(ABORT,'page entry binding'); END;
CREATE TRIGGER discovery_page_entry_fixed BEFORE UPDATE ON discovery_page_entries
BEGIN SELECT RAISE(ABORT,'immutable page entry'); END;
CREATE TRIGGER discovery_page_entry_retained BEFORE DELETE ON discovery_page_entries
BEGIN SELECT RAISE(ABORT,'retained page entry'); END;
CREATE TRIGGER discovery_page_insert BEFORE INSERT ON discovery_pages
WHEN EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=NEW.cycle_id AND (sequence=NEW.sequence OR page_key=NEW.page_key))
 OR NOT EXISTS(SELECT 1 FROM discovery_page_heads h JOIN discovery_cycles c ON c.id=h.cycle_id
 WHERE h.cycle_id=NEW.cycle_id AND h.last_sequence=NEW.sequence-1 AND c.closed=0
 AND (h.last_sequence=0 OR EXISTS(SELECT 1 FROM discovery_pages p WHERE p.cycle_id=h.cycle_id AND p.sequence=h.last_sequence AND p.page_end=0)))
 OR (SELECT count(*) FROM discovery_page_entries WHERE cycle_id=NEW.cycle_id AND sequence=NEW.sequence)<>NEW.item_count
 OR (NEW.item_count>0 AND ((SELECT min(ordinal) FROM discovery_page_entries WHERE cycle_id=NEW.cycle_id AND sequence=NEW.sequence)<>1
 OR (SELECT max(ordinal) FROM discovery_page_entries WHERE cycle_id=NEW.cycle_id AND sequence=NEW.sequence)<>NEW.item_count))
BEGIN SELECT RAISE(ABORT,'complete page binding'); END;
CREATE TRIGGER discovery_page_added AFTER INSERT ON discovery_pages
BEGIN UPDATE discovery_page_heads SET last_sequence=NEW.sequence WHERE cycle_id=NEW.cycle_id; END;
CREATE TRIGGER discovery_page_fixed BEFORE UPDATE ON discovery_pages
BEGIN SELECT RAISE(ABORT,'immutable discovery page'); END;
CREATE TRIGGER discovery_page_retained BEFORE DELETE ON discovery_pages
BEGIN SELECT RAISE(ABORT,'retained discovery page'); END;
