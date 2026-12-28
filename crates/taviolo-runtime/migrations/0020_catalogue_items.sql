-- Logical items, provider identities and source provenance are distinct records.
CREATE TABLE catalogue_items (
 id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),
 principal_id INTEGER NOT NULL REFERENCES authority_principals(id) ON DELETE RESTRICT,
 library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
 registered_at INTEGER NOT NULL CHECK(registered_at>=0)
) STRICT;
CREATE TABLE catalogue_item_identities (
 id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),
 principal_id INTEGER NOT NULL REFERENCES authority_principals(id) ON DELETE RESTRICT,
 library_id INTEGER NOT NULL REFERENCES authority_libraries(id) ON DELETE RESTRICT,
 namespace_key TEXT NOT NULL CHECK(length(CAST(namespace_key AS BLOB)) BETWEEN 1 AND 64
  AND length(CAST(namespace_key AS BLOB))=length(namespace_key) AND namespace_key NOT GLOB '*[^A-Za-z0-9._-]*'),
 identifier TEXT NOT NULL CHECK(length(CAST(identifier AS BLOB)) BETWEEN 1 AND 1024),
 item_id INTEGER NOT NULL REFERENCES catalogue_items(id) ON DELETE RESTRICT,
 registered_at INTEGER NOT NULL CHECK(registered_at>=0),
 UNIQUE(principal_id,library_id,namespace_key,identifier)
) STRICT;
CREATE INDEX catalogue_item_identity_item ON catalogue_item_identities(item_id,id);
CREATE TABLE catalogue_source_items (
 source_id INTEGER NOT NULL REFERENCES discovery_sources(id) ON DELETE RESTRICT,
 identity_id INTEGER NOT NULL REFERENCES catalogue_item_identities(id) ON DELETE RESTRICT,
 registered_at INTEGER NOT NULL CHECK(registered_at>=0),
 PRIMARY KEY(source_id,identity_id)
) STRICT;
CREATE INDEX catalogue_source_item_identity ON catalogue_source_items(identity_id,source_id);
CREATE TRIGGER catalogue_item_insert BEFORE INSERT ON catalogue_items
WHEN EXISTS(SELECT 1 FROM catalogue_items WHERE id=NEW.id)
BEGIN SELECT RAISE(ABORT,'catalogue item exists'); END;
CREATE TRIGGER catalogue_item_fixed BEFORE UPDATE ON catalogue_items
BEGIN SELECT RAISE(ABORT,'immutable catalogue item'); END;
CREATE TRIGGER catalogue_item_retained BEFORE DELETE ON catalogue_items
BEGIN SELECT RAISE(ABORT,'retained catalogue item'); END;
CREATE TRIGGER catalogue_identity_insert BEFORE INSERT ON catalogue_item_identities
WHEN EXISTS(SELECT 1 FROM catalogue_item_identities WHERE id=NEW.id OR
 (principal_id=NEW.principal_id AND library_id=NEW.library_id AND namespace_key=NEW.namespace_key AND identifier=NEW.identifier))
 OR NOT EXISTS(SELECT 1 FROM catalogue_items WHERE id=NEW.item_id AND principal_id=NEW.principal_id AND library_id=NEW.library_id)
BEGIN SELECT RAISE(ABORT,'catalogue identity binding'); END;
CREATE TRIGGER catalogue_identity_fixed BEFORE UPDATE ON catalogue_item_identities
BEGIN SELECT RAISE(ABORT,'immutable catalogue identity'); END;
CREATE TRIGGER catalogue_identity_retained BEFORE DELETE ON catalogue_item_identities
BEGIN SELECT RAISE(ABORT,'retained catalogue identity'); END;
CREATE TRIGGER catalogue_source_item_insert BEFORE INSERT ON catalogue_source_items
WHEN EXISTS(SELECT 1 FROM catalogue_source_items WHERE source_id=NEW.source_id AND identity_id=NEW.identity_id)
 OR NOT EXISTS(SELECT 1 FROM discovery_sources s JOIN catalogue_item_identities i
 ON i.principal_id=s.principal_id AND i.library_id=s.library_id AND i.namespace_key=s.namespace_key
 WHERE s.id=NEW.source_id AND i.id=NEW.identity_id)
BEGIN SELECT RAISE(ABORT,'catalogue source provenance'); END;
CREATE TRIGGER catalogue_source_item_fixed BEFORE UPDATE ON catalogue_source_items
BEGIN SELECT RAISE(ABORT,'immutable catalogue provenance'); END;
CREATE TRIGGER catalogue_source_item_retained BEFORE DELETE ON catalogue_source_items
BEGIN SELECT RAISE(ABORT,'retained catalogue provenance'); END;
