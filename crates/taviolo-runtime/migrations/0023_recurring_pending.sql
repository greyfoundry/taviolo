-- Compound raw observations, logical candidates and original item charges.
CREATE TABLE recurring_pages (
 cycle_id INTEGER NOT NULL REFERENCES recurring_cycle_policies(cycle_id) ON DELETE RESTRICT,
 sequence INTEGER NOT NULL CHECK(sequence>0),
 observation_count INTEGER NOT NULL CHECK(observation_count BETWEEN 0 AND 256),
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0),
 PRIMARY KEY(cycle_id,sequence),
 FOREIGN KEY(cycle_id,sequence) REFERENCES discovery_pages(cycle_id,sequence)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TABLE recurring_observations (
 id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),
 cycle_id INTEGER NOT NULL,
 sequence INTEGER NOT NULL CHECK(sequence>0),
 ordinal INTEGER NOT NULL CHECK(ordinal BETWEEN 1 AND 256),
 interest_id INTEGER NOT NULL REFERENCES recurring_interests(id) ON DELETE RESTRICT,
 item_id INTEGER NOT NULL REFERENCES catalogue_items(id) ON DELETE RESTRICT,
 identity_id INTEGER NOT NULL REFERENCES catalogue_item_identities(id) ON DELETE RESTRICT,
 eligibility INTEGER NOT NULL CHECK(eligibility IN(0,1,2)),
 published_at INTEGER CHECK(published_at>=0),
 UNIQUE(cycle_id,sequence,ordinal),
 UNIQUE(cycle_id,sequence,identity_id),
 FOREIGN KEY(cycle_id,sequence) REFERENCES recurring_pages(cycle_id,sequence) ON DELETE RESTRICT
) STRICT;
CREATE INDEX recurring_observation_identity ON recurring_observations(interest_id,identity_id,id);
CREATE INDEX recurring_observation_item ON recurring_observations(interest_id,item_id,id);
CREATE TABLE recurring_identity_heads (
 interest_id INTEGER NOT NULL REFERENCES recurring_interests(id) ON DELETE RESTRICT,
 identity_id INTEGER NOT NULL REFERENCES catalogue_item_identities(id) ON DELETE RESTRICT,
 item_id INTEGER NOT NULL REFERENCES catalogue_items(id) ON DELETE RESTRICT,
 observation_id INTEGER NOT NULL UNIQUE REFERENCES recurring_observations(id) ON DELETE RESTRICT,
 PRIMARY KEY(interest_id,identity_id)
) STRICT;
CREATE INDEX recurring_identity_head_item ON recurring_identity_heads(interest_id,item_id);
CREATE TABLE recurring_candidates (
 id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),
 interest_id INTEGER NOT NULL REFERENCES recurring_interests(id) ON DELETE RESTRICT,
 item_id INTEGER NOT NULL REFERENCES catalogue_items(id) ON DELETE RESTRICT,
 first_observation_id INTEGER NOT NULL REFERENCES recurring_observations(id) ON DELETE RESTRICT,
 last_observation_id INTEGER NOT NULL REFERENCES recurring_observations(id) ON DELETE RESTRICT,
 eligibility INTEGER NOT NULL CHECK(eligibility IN(0,1,2)),
 UNIQUE(interest_id,item_id)
) STRICT;
CREATE INDEX recurring_candidate_position ON recurring_candidates(interest_id,id);
CREATE INDEX recurring_candidate_eligible ON recurring_candidates(interest_id,eligibility,id);
CREATE TABLE recurring_selections (
 cycle_id INTEGER PRIMARY KEY REFERENCES recurring_cycle_policies(cycle_id) ON DELETE RESTRICT,
 lower_position INTEGER NOT NULL CHECK(lower_position>=0),
 upper_position INTEGER NOT NULL CHECK(upper_position>=lower_position),
 recorded_at INTEGER NOT NULL CHECK(recorded_at>=0)
) STRICT;
CREATE TABLE recurring_item_charges (
 interest_id INTEGER NOT NULL REFERENCES recurring_interests(id) ON DELETE RESTRICT,
 item_id INTEGER NOT NULL REFERENCES catalogue_items(id) ON DELETE RESTRICT,
 identity_id INTEGER NOT NULL REFERENCES catalogue_item_identities(id) ON DELETE RESTRICT,
 observation_id INTEGER NOT NULL REFERENCES recurring_observations(id) ON DELETE RESTRICT,
 cycle_id INTEGER NOT NULL REFERENCES recurring_selections(cycle_id) ON DELETE RESTRICT,
 item_key TEXT NOT NULL,
 ordinal INTEGER NOT NULL CHECK(ordinal BETWEEN 1 AND 4294967295),
 job_id INTEGER NOT NULL UNIQUE REFERENCES acquisition_jobs(id) ON DELETE RESTRICT,
 PRIMARY KEY(interest_id,item_id),
 UNIQUE(cycle_id,item_key),
 FOREIGN KEY(cycle_id,item_key) REFERENCES discovery_cycle_items(cycle_id,item_key)
 ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE TRIGGER recurring_page_insert BEFORE INSERT ON recurring_pages
WHEN EXISTS(SELECT 1 FROM recurring_pages WHERE cycle_id=NEW.cycle_id AND sequence=NEW.sequence)
 OR NOT EXISTS(SELECT 1 FROM discovery_page_heads h JOIN discovery_cycles c ON c.id=h.cycle_id
 WHERE h.cycle_id=NEW.cycle_id AND h.last_sequence=NEW.sequence-1 AND c.closed=0)
 OR EXISTS(SELECT 1 FROM recurring_selections WHERE cycle_id=NEW.cycle_id)
BEGIN SELECT RAISE(ABORT,'recurring page phase'); END;
CREATE TRIGGER recurring_observation_insert BEFORE INSERT ON recurring_observations
WHEN EXISTS(SELECT 1 FROM recurring_observations WHERE id=NEW.id OR
 (cycle_id=NEW.cycle_id AND sequence=NEW.sequence AND (ordinal=NEW.ordinal OR identity_id=NEW.identity_id)))
 OR NOT EXISTS(SELECT 1 FROM recurring_pages rp JOIN recurring_cycle_policies p ON p.cycle_id=rp.cycle_id
 JOIN discovery_cycle_sources s ON s.cycle_id=p.cycle_id
 JOIN catalogue_source_items si ON si.source_id=s.source_id AND si.identity_id=NEW.identity_id
 JOIN catalogue_item_identities ci ON ci.id=si.identity_id AND ci.item_id=NEW.item_id
 JOIN discovery_page_heads h ON h.cycle_id=rp.cycle_id
 JOIN discovery_cycles c ON c.id=rp.cycle_id
 WHERE rp.cycle_id=NEW.cycle_id AND rp.sequence=NEW.sequence AND p.interest_id=NEW.interest_id
 AND h.last_sequence=NEW.sequence-1 AND c.closed=0 AND NEW.ordinal<=rp.observation_count)
 OR EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=NEW.cycle_id AND sequence=NEW.sequence)
 OR NEW.ordinal<>(SELECT count(*)+1 FROM recurring_observations WHERE cycle_id=NEW.cycle_id AND sequence=NEW.sequence)
BEGIN SELECT RAISE(ABORT,'recurring observation binding'); END;
CREATE TRIGGER recurring_identity_head_insert BEFORE INSERT ON recurring_identity_heads
WHEN EXISTS(SELECT 1 FROM recurring_identity_heads WHERE interest_id=NEW.interest_id AND identity_id=NEW.identity_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_observations o WHERE o.id=NEW.observation_id AND o.interest_id=NEW.interest_id AND o.identity_id=NEW.identity_id AND o.item_id=NEW.item_id)
BEGIN SELECT RAISE(ABORT,'recurring identity head'); END;
CREATE TRIGGER recurring_identity_head_advance BEFORE UPDATE ON recurring_identity_heads
WHEN NEW.interest_id<>OLD.interest_id OR NEW.identity_id<>OLD.identity_id OR NEW.item_id<>OLD.item_id
 OR NEW.observation_id<=OLD.observation_id
 OR NOT EXISTS(SELECT 1 FROM recurring_observations o WHERE o.id=NEW.observation_id AND o.interest_id=NEW.interest_id AND o.identity_id=NEW.identity_id AND o.item_id=NEW.item_id)
 OR NEW.observation_id<>(SELECT max(id) FROM recurring_observations WHERE interest_id=NEW.interest_id AND identity_id=NEW.identity_id)
BEGIN SELECT RAISE(ABORT,'recurring identity head advance'); END;
CREATE TRIGGER recurring_candidate_insert BEFORE INSERT ON recurring_candidates
WHEN EXISTS(SELECT 1 FROM recurring_candidates WHERE id=NEW.id OR (interest_id=NEW.interest_id AND item_id=NEW.item_id))
 OR NEW.first_observation_id<>NEW.last_observation_id
 OR NOT EXISTS(SELECT 1 FROM recurring_observations o JOIN recurring_identity_heads h ON h.observation_id=o.id WHERE o.id=NEW.last_observation_id AND o.interest_id=NEW.interest_id AND o.item_id=NEW.item_id)
 OR NEW.eligibility<>CASE WHEN EXISTS(SELECT 1 FROM recurring_identity_heads h JOIN recurring_observations o ON o.id=h.observation_id WHERE h.interest_id=NEW.interest_id AND h.item_id=NEW.item_id AND o.eligibility=1) THEN 1
 WHEN EXISTS(SELECT 1 FROM recurring_identity_heads h JOIN recurring_observations o ON o.id=h.observation_id WHERE h.interest_id=NEW.interest_id AND h.item_id=NEW.item_id AND o.eligibility=0) THEN 0 ELSE 2 END
BEGIN SELECT RAISE(ABORT,'recurring candidate binding'); END;
CREATE TRIGGER recurring_candidate_advance BEFORE UPDATE ON recurring_candidates
WHEN NEW.id<>OLD.id OR NEW.interest_id<>OLD.interest_id OR NEW.item_id<>OLD.item_id OR NEW.first_observation_id<>OLD.first_observation_id
 OR NEW.last_observation_id<=OLD.last_observation_id
 OR NEW.last_observation_id<>(SELECT max(id) FROM recurring_observations WHERE interest_id=NEW.interest_id AND item_id=NEW.item_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_observations o JOIN recurring_identity_heads h ON h.observation_id=o.id WHERE o.id=NEW.last_observation_id AND o.interest_id=NEW.interest_id AND o.item_id=NEW.item_id)
 OR NEW.eligibility<>CASE WHEN EXISTS(SELECT 1 FROM recurring_identity_heads h JOIN recurring_observations o ON o.id=h.observation_id WHERE h.interest_id=NEW.interest_id AND h.item_id=NEW.item_id AND o.eligibility=1) THEN 1
 WHEN EXISTS(SELECT 1 FROM recurring_identity_heads h JOIN recurring_observations o ON o.id=h.observation_id WHERE h.interest_id=NEW.interest_id AND h.item_id=NEW.item_id AND o.eligibility=0) THEN 0 ELSE 2 END
BEGIN SELECT RAISE(ABORT,'recurring candidate advance'); END;
CREATE TRIGGER recurring_observation_project AFTER INSERT ON recurring_observations
BEGIN
 INSERT INTO recurring_identity_heads(interest_id,identity_id,item_id,observation_id)
 SELECT NEW.interest_id,NEW.identity_id,NEW.item_id,NEW.id
 WHERE NOT EXISTS(SELECT 1 FROM recurring_identity_heads WHERE interest_id=NEW.interest_id AND identity_id=NEW.identity_id);
 UPDATE recurring_identity_heads SET observation_id=NEW.id
 WHERE interest_id=NEW.interest_id AND identity_id=NEW.identity_id AND observation_id<>NEW.id;
 INSERT INTO recurring_candidates(interest_id,item_id,first_observation_id,last_observation_id,eligibility)
 SELECT NEW.interest_id,NEW.item_id,NEW.id,NEW.id,CASE WHEN EXISTS(SELECT 1 FROM recurring_identity_heads h JOIN recurring_observations o ON o.id=h.observation_id WHERE h.interest_id=NEW.interest_id AND h.item_id=NEW.item_id AND o.eligibility=1) THEN 1
 WHEN EXISTS(SELECT 1 FROM recurring_identity_heads h JOIN recurring_observations o ON o.id=h.observation_id WHERE h.interest_id=NEW.interest_id AND h.item_id=NEW.item_id AND o.eligibility=0) THEN 0 ELSE 2 END
 WHERE NOT EXISTS(SELECT 1 FROM recurring_candidates WHERE interest_id=NEW.interest_id AND item_id=NEW.item_id);
 UPDATE recurring_candidates SET last_observation_id=NEW.id,eligibility=CASE WHEN EXISTS(SELECT 1 FROM recurring_identity_heads h JOIN recurring_observations o ON o.id=h.observation_id WHERE h.interest_id=NEW.interest_id AND h.item_id=NEW.item_id AND o.eligibility=1) THEN 1
 WHEN EXISTS(SELECT 1 FROM recurring_identity_heads h JOIN recurring_observations o ON o.id=h.observation_id WHERE h.interest_id=NEW.interest_id AND h.item_id=NEW.item_id AND o.eligibility=0) THEN 0 ELSE 2 END
 WHERE interest_id=NEW.interest_id AND item_id=NEW.item_id AND last_observation_id<>NEW.id;
END;
CREATE TRIGGER recurring_selection_insert BEFORE INSERT ON recurring_selections
WHEN EXISTS(SELECT 1 FROM recurring_selections WHERE cycle_id=NEW.cycle_id)
 OR NOT EXISTS(SELECT 1 FROM recurring_cycle_policies p JOIN discovery_cycles c ON c.id=p.cycle_id
 JOIN recurring_interest_revisions r ON r.interest_id=p.interest_id
 WHERE p.cycle_id=NEW.cycle_id AND c.closed=0 AND c.admitted=0 AND r.enabled=1
 AND r.revision=(SELECT max(revision) FROM recurring_interest_revisions WHERE interest_id=p.interest_id)
 AND NEW.upper_position=(SELECT coalesce(max(id),0) FROM recurring_candidates WHERE interest_id=p.interest_id))
BEGIN SELECT RAISE(ABORT,'recurring selection window'); END;
CREATE TRIGGER recurring_charge_insert BEFORE INSERT ON recurring_item_charges
WHEN EXISTS(SELECT 1 FROM recurring_item_charges WHERE (interest_id=NEW.interest_id AND item_id=NEW.item_id) OR job_id=NEW.job_id OR (cycle_id=NEW.cycle_id AND item_key=NEW.item_key))
 OR NEW.item_key<>'canonical-'||NEW.item_id
 OR NOT EXISTS(SELECT 1 FROM recurring_cycle_policies p JOIN recurring_selections w ON w.cycle_id=p.cycle_id
 JOIN discovery_cycles c ON c.id=p.cycle_id
 JOIN recurring_interest_revisions r ON r.interest_id=p.interest_id
 JOIN recurring_candidates k ON k.interest_id=p.interest_id AND k.item_id=NEW.item_id AND k.eligibility=1
 JOIN recurring_identity_heads h ON h.interest_id=k.interest_id AND h.item_id=k.item_id AND h.identity_id=NEW.identity_id AND h.observation_id=NEW.observation_id
 JOIN recurring_observations o ON o.id=h.observation_id AND o.eligibility=1
 JOIN acquisition_jobs j ON j.id=NEW.job_id AND j.principal_id=c.principal_id AND j.library_id=c.library_id
 WHERE p.cycle_id=NEW.cycle_id AND p.interest_id=NEW.interest_id AND c.closed=0 AND c.admitted<c.item_limit
 AND NEW.ordinal=c.admitted+1 AND k.id>=w.lower_position AND k.id<=w.upper_position
 AND r.enabled=1 AND r.revision=(SELECT max(revision) FROM recurring_interest_revisions WHERE interest_id=p.interest_id))
BEGIN SELECT RAISE(ABORT,'recurring original item charge'); END;
DROP TRIGGER recurring_cycle_page_interface;
CREATE TRIGGER recurring_cycle_page_interface BEFORE INSERT ON discovery_pages
WHEN EXISTS(SELECT 1 FROM recurring_cycle_policies WHERE cycle_id=NEW.cycle_id)
 AND (NOT EXISTS(SELECT 1 FROM recurring_pages rp WHERE rp.cycle_id=NEW.cycle_id AND rp.sequence=NEW.sequence
 AND rp.observation_count=(SELECT count(*) FROM recurring_observations WHERE cycle_id=NEW.cycle_id AND sequence=NEW.sequence))
 OR NEW.item_count<>(SELECT count(DISTINCT item_id) FROM recurring_observations WHERE cycle_id=NEW.cycle_id AND sequence=NEW.sequence)
 OR EXISTS(SELECT 1 FROM discovery_page_entries e WHERE e.cycle_id=NEW.cycle_id AND e.sequence=NEW.sequence
 AND NOT EXISTS(SELECT 1 FROM recurring_observations o JOIN recurring_candidates k ON k.interest_id=o.interest_id AND k.item_id=o.item_id
 WHERE o.cycle_id=e.cycle_id AND o.sequence=e.sequence AND e.item_key='canonical-'||o.item_id
 AND e.eligibility=k.eligibility AND k.last_observation_id=(SELECT max(id) FROM recurring_observations WHERE interest_id=o.interest_id AND item_id=o.item_id))))
BEGIN SELECT RAISE(ABORT,'complete compound recurring page required'); END;
DROP TRIGGER recurring_cycle_item_interface;
CREATE TRIGGER recurring_cycle_item_interface BEFORE INSERT ON discovery_cycle_items
WHEN EXISTS(SELECT 1 FROM recurring_cycle_policies WHERE cycle_id=NEW.cycle_id)
 AND NOT EXISTS(SELECT 1 FROM recurring_item_charges WHERE cycle_id=NEW.cycle_id AND item_key=NEW.item_key AND ordinal=NEW.ordinal AND job_id=NEW.job_id)
BEGIN SELECT RAISE(ABORT,'complete compound recurring charge required'); END;
CREATE TRIGGER recurring_pages_fixed BEFORE UPDATE ON recurring_pages
BEGIN SELECT RAISE(ABORT,'immutable recurring receipt'); END;
CREATE TRIGGER recurring_observations_fixed BEFORE UPDATE ON recurring_observations
BEGIN SELECT RAISE(ABORT,'immutable recurring receipt'); END;
CREATE TRIGGER recurring_selections_fixed BEFORE UPDATE ON recurring_selections
BEGIN SELECT RAISE(ABORT,'immutable recurring receipt'); END;
CREATE TRIGGER recurring_item_charges_fixed BEFORE UPDATE ON recurring_item_charges
BEGIN SELECT RAISE(ABORT,'immutable recurring receipt'); END;
CREATE TRIGGER recurring_pages_retained BEFORE DELETE ON recurring_pages
BEGIN SELECT RAISE(ABORT,'retained recurring history'); END;
CREATE TRIGGER recurring_observations_retained BEFORE DELETE ON recurring_observations
BEGIN SELECT RAISE(ABORT,'retained recurring history'); END;
CREATE TRIGGER recurring_selections_retained BEFORE DELETE ON recurring_selections
BEGIN SELECT RAISE(ABORT,'retained recurring history'); END;
CREATE TRIGGER recurring_item_charges_retained BEFORE DELETE ON recurring_item_charges
BEGIN SELECT RAISE(ABORT,'retained recurring history'); END;
CREATE TRIGGER recurring_candidates_retained BEFORE DELETE ON recurring_candidates
BEGIN SELECT RAISE(ABORT,'retained recurring history'); END;
CREATE TRIGGER recurring_identity_heads_retained BEFORE DELETE ON recurring_identity_heads
BEGIN SELECT RAISE(ABORT,'retained recurring history'); END;
