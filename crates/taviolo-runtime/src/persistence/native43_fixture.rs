//! Genuine accepted43 owned capture, complete layout and frozen legacy observations.
use std::{io::Write, path::Path};

pub(in crate::persistence) fn restore(root: &Path) -> serde_json::Value {
    let text = include_str!("../../tests/fixtures/native-v43.json");
    assert!(text.len() < 3_100_000);
    let value: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(value["format"], "taviolo-native-v43-fixture");
    assert_eq!(
        value["source_commit"],
        "f63eacba01452e4de5ffce50494a16dfc0799f3c"
    );
    assert_eq!(
        value["source_tree"],
        "83d3c18e60fcf80279e4536c9ccc6b53203807a9"
    );
    assert_eq!(
        value["accepted_main"],
        "bf316423f729e96e4b90ce14731229d9bd19cf4f"
    );
    assert_eq!(value["synthetic_key_material"], true);
    assert_eq!(value["owned_loopback_only"], true);
    assert_eq!(value["actual_offline_bytes"], 48);
    assert_eq!(value["principal"], 1);
    assert_eq!(value["library"], 1);
    assert_eq!(value["completed_job"], 1);
    assert_eq!(value["asset"], 1);
    let directories = value["directories"].as_array().unwrap();
    assert_eq!(directories.len(), 3);
    assert_eq!(directories[0], "content-v1");
    assert_eq!(directories[1], "content-v1/objects");
    assert_eq!(directories[2], "content-v1/staging");
    for name in directories {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(root.join(name.as_str().unwrap())).unwrap();
    }
    let files = value["files"].as_object().unwrap();
    assert_eq!(files.len(), 5);
    for (name, encoded) in files {
        assert!(["state.sqlite3", "acquisition.key", "instance.lock", "content-v1/identity", "content-v1/objects/52471694fa2f0718ba1e400b4b4850683418fcba5317f2793761f29f1e508009"].contains(&name.as_str()));
        let text = encoded.as_str().unwrap();
        assert_eq!(text.len() % 2, 0);
        assert!(text.bytes().all(|b| b.is_ascii_hexdigit()));
        let bytes = (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect::<Vec<_>>();
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(if name == "state.sqlite3" {
                0o644
            } else {
                0o600
            });
        }
        let mut file = options.open(root.join(name)).unwrap();
        file.write_all(&bytes).unwrap();
        file.sync_all().unwrap();
    }
    value
}

// Fixed queries over every original format43 table; no current-format projection.
pub(in crate::persistence) async fn rows(
    c: &mut sqlx::SqliteConnection,
) -> Vec<(&'static str, Vec<Vec<String>>)> {
    use sqlx::Row;
    const QUERIES: &[(&str, &str)] = &[
        (
            "_sqlx_migrations",
            "SELECT quote(\"version\"),quote(\"description\"),quote(\"installed_on\"),quote(\"success\"),quote(\"checksum\"),quote(\"execution_time\") FROM \"_sqlx_migrations\" WHERE version <= 43 ORDER BY 1,2,3,4,5,6",
        ),
        (
            "acquisition_attempts",
            "SELECT quote(\"job_id\"),quote(\"generation\"),quote(\"owner\"),quote(\"observed_at\"),quote(\"lease_until\"),quote(\"reservation_bytes\") FROM \"acquisition_attempts\" ORDER BY 1,2,3,4,5,6",
        ),
        (
            "acquisition_inputs",
            "SELECT quote(\"job_id\"),quote(\"ciphertext\") FROM \"acquisition_inputs\" ORDER BY 1,2",
        ),
        (
            "acquisition_jobs",
            "SELECT quote(\"id\"),quote(\"state_id\"),quote(\"principal_id\"),quote(\"library_id\"),quote(\"request_key\"),quote(\"max_bytes\"),quote(\"max_attempts\"),quote(\"attempts\"),quote(\"phase\"),quote(\"not_before\"),quote(\"cancel_requested\"),quote(\"created_at\") FROM \"acquisition_jobs\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12",
        ),
        (
            "acquisition_results",
            "SELECT quote(\"job_id\"),quote(\"stage_id\"),quote(\"asset_id\") FROM \"acquisition_results\" ORDER BY 1,2,3",
        ),
        (
            "acquisition_stages",
            "SELECT quote(\"id\"),quote(\"job_id\"),quote(\"incarnation\"),quote(\"generation\"),quote(\"owner\"),quote(\"storage_id\"),quote(\"phase\"),quote(\"sha256\"),quote(\"byte_length\") FROM \"acquisition_stages\" ORDER BY 1,2,3,4,5,6,7,8,9",
        ),
        (
            "acquisition_state",
            "SELECT quote(\"id\"),quote(\"material_id\"),quote(\"execution_incarnation\"),quote(\"key_check\"),quote(\"pending_jobs\"),quote(\"active_attempts\"),quote(\"reserved_bytes\"),quote(\"retained_bytes\") FROM \"acquisition_state\" ORDER BY 1,2,3,4,5,6,7,8",
        ),
        (
            "assets",
            "SELECT quote(\"id\"),quote(\"library_id\"),quote(\"created_by\"),quote(\"blob_id\"),quote(\"verified_at\") FROM \"assets\" ORDER BY 1,2,3,4,5",
        ),
        (
            "authority_grants",
            "SELECT quote(\"principal_id\"),quote(\"library_id\"),quote(\"action\") FROM \"authority_grants\" ORDER BY 1,2,3",
        ),
        (
            "authority_libraries",
            "SELECT quote(\"id\") FROM \"authority_libraries\" ORDER BY 1",
        ),
        (
            "authority_principals",
            "SELECT quote(\"id\") FROM \"authority_principals\" ORDER BY 1",
        ),
        (
            "authority_provisioning",
            "SELECT quote(\"request_key\"),quote(\"principal_id\"),quote(\"library_id\") FROM \"authority_provisioning\" ORDER BY 1,2,3",
        ),
        (
            "catalogue_item_identities",
            "SELECT quote(\"id\"),quote(\"principal_id\"),quote(\"library_id\"),quote(\"namespace_key\"),quote(\"identifier\"),quote(\"item_id\"),quote(\"registered_at\") FROM \"catalogue_item_identities\" ORDER BY 1,2,3,4,5,6,7",
        ),
        (
            "catalogue_items",
            "SELECT quote(\"id\"),quote(\"principal_id\"),quote(\"library_id\"),quote(\"registered_at\") FROM \"catalogue_items\" ORDER BY 1,2,3,4",
        ),
        (
            "catalogue_source_items",
            "SELECT quote(\"source_id\"),quote(\"identity_id\"),quote(\"registered_at\") FROM \"catalogue_source_items\" ORDER BY 1,2,3",
        ),
        (
            "content_blobs",
            "SELECT quote(\"id\"),quote(\"sha256\"),quote(\"byte_length\") FROM \"content_blobs\" ORDER BY 1,2,3",
        ),
        (
            "content_locations",
            "SELECT quote(\"blob_id\"),quote(\"storage_id\"),quote(\"verified_at\") FROM \"content_locations\" ORDER BY 1,2,3",
        ),
        (
            "discovery_cycle_items",
            "SELECT quote(\"cycle_id\"),quote(\"item_key\"),quote(\"ordinal\"),quote(\"job_id\") FROM \"discovery_cycle_items\" ORDER BY 1,2,3,4",
        ),
        (
            "discovery_cycle_sources",
            "SELECT quote(\"cycle_id\"),quote(\"source_id\"),quote(\"alias_id\"),quote(\"alias_revision\"),quote(\"bound_at\") FROM \"discovery_cycle_sources\" ORDER BY 1,2,3,4,5",
        ),
        (
            "discovery_cycles",
            "SELECT quote(\"id\"),quote(\"principal_id\"),quote(\"library_id\"),quote(\"cycle_key\"),quote(\"item_limit\"),quote(\"admitted\"),quote(\"closed\"),quote(\"created_at\") FROM \"discovery_cycles\" ORDER BY 1,2,3,4,5,6,7,8",
        ),
        (
            "discovery_feed_configuration_heads",
            "SELECT quote(\"source_id\"),quote(\"current_revision\") FROM \"discovery_feed_configuration_heads\" ORDER BY 1,2",
        ),
        (
            "discovery_feed_configurations",
            "SELECT quote(\"source_id\"),quote(\"revision\"),quote(\"state_id\"),quote(\"kind\"),quote(\"max_bytes\"),quote(\"max_entries\"),quote(\"max_depth\"),quote(\"max_text_bytes\"),quote(\"max_representations\"),quote(\"body\"),quote(\"recorded_at\") FROM \"discovery_feed_configurations\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11",
        ),
        (
            "discovery_opds12_configuration_heads",
            "SELECT quote(\"source_id\"),quote(\"current_revision\") FROM \"discovery_opds12_configuration_heads\" ORDER BY 1,2",
        ),
        (
            "discovery_opds12_configurations",
            "SELECT quote(\"source_id\"),quote(\"revision\"),quote(\"state_id\"),quote(\"kind\"),quote(\"max_bytes\"),quote(\"max_entries\"),quote(\"max_depth\"),quote(\"max_text_bytes\"),quote(\"max_links\"),quote(\"max_events\"),quote(\"max_attributes\"),quote(\"max_namespaces\"),quote(\"body\"),quote(\"recorded_at\") FROM \"discovery_opds12_configurations\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12,13,14",
        ),
        (
            "discovery_opds12_document_completions",
            "SELECT quote(\"source_id\"),quote(\"revision\") FROM \"discovery_opds12_document_completions\" ORDER BY 1,2",
        ),
        (
            "discovery_opds12_document_heads",
            "SELECT quote(\"source_id\"),quote(\"current_revision\") FROM \"discovery_opds12_document_heads\" ORDER BY 1,2",
        ),
        (
            "discovery_opds12_document_parts",
            "SELECT quote(\"source_id\"),quote(\"revision\"),quote(\"ordinal\"),quote(\"raw_length\"),quote(\"body\") FROM \"discovery_opds12_document_parts\" ORDER BY 1,2,3,4,5",
        ),
        (
            "discovery_opds12_documents",
            "SELECT quote(\"source_id\"),quote(\"revision\"),quote(\"configuration_revision\"),quote(\"state_id\"),quote(\"origin\"),quote(\"byte_count\"),quote(\"part_count\"),quote(\"document_kind\"),quote(\"entries\"),quote(\"continuation\"),quote(\"body\"),quote(\"recorded_at\") FROM \"discovery_opds12_documents\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12",
        ),
        (
            "discovery_opds2_catalog_completions",
            "SELECT quote(\"source_id\"),quote(\"revision\") FROM \"discovery_opds2_catalog_completions\" ORDER BY 1,2",
        ),
        (
            "discovery_opds2_catalog_heads",
            "SELECT quote(\"source_id\"),quote(\"current_revision\") FROM \"discovery_opds2_catalog_heads\" ORDER BY 1,2",
        ),
        (
            "discovery_opds2_catalog_parts",
            "SELECT quote(\"source_id\"),quote(\"revision\"),quote(\"ordinal\"),quote(\"raw_length\"),quote(\"body\") FROM \"discovery_opds2_catalog_parts\" ORDER BY 1,2,3,4,5",
        ),
        (
            "discovery_opds2_catalogs",
            "SELECT quote(\"source_id\"),quote(\"revision\"),quote(\"configuration_revision\"),quote(\"state_id\"),quote(\"origin\"),quote(\"byte_count\"),quote(\"part_count\"),quote(\"root_publications\"),quote(\"publications\"),quote(\"groups\"),quote(\"continuation\"),quote(\"body\"),quote(\"recorded_at\") FROM \"discovery_opds2_catalogs\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12,13",
        ),
        (
            "discovery_opds2_collection_map_completions",
            "SELECT quote(\"source_id\"),quote(\"revision\") FROM \"discovery_opds2_collection_map_completions\" ORDER BY 1,2",
        ),
        (
            "discovery_opds2_collection_maps",
            "SELECT quote(\"source_id\"),quote(\"revision\") FROM \"discovery_opds2_collection_maps\" ORDER BY 1,2",
        ),
        (
            "discovery_opds2_collection_members",
            "SELECT quote(\"source_id\"),quote(\"revision\"),quote(\"ordinal\"),quote(\"publication_count\") FROM \"discovery_opds2_collection_members\" ORDER BY 1,2,3,4",
        ),
        (
            "discovery_opds2_configuration_heads",
            "SELECT quote(\"source_id\"),quote(\"current_revision\") FROM \"discovery_opds2_configuration_heads\" ORDER BY 1,2",
        ),
        (
            "discovery_opds2_configurations",
            "SELECT quote(\"source_id\"),quote(\"revision\"),quote(\"state_id\"),quote(\"kind\"),quote(\"max_bytes\"),quote(\"max_publications\"),quote(\"max_depth\"),quote(\"max_text_bytes\"),quote(\"max_links\"),quote(\"max_nodes\"),quote(\"body\"),quote(\"recorded_at\") FROM \"discovery_opds2_configurations\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12",
        ),
        (
            "discovery_page_entries",
            "SELECT quote(\"cycle_id\"),quote(\"sequence\"),quote(\"ordinal\"),quote(\"item_key\"),quote(\"eligibility\") FROM \"discovery_page_entries\" ORDER BY 1,2,3,4,5",
        ),
        (
            "discovery_page_heads",
            "SELECT quote(\"cycle_id\"),quote(\"last_sequence\") FROM \"discovery_page_heads\" ORDER BY 1,2",
        ),
        (
            "discovery_pages",
            "SELECT quote(\"cycle_id\"),quote(\"sequence\"),quote(\"page_key\"),quote(\"observed_at\"),quote(\"page_end\"),quote(\"item_count\") FROM \"discovery_pages\" ORDER BY 1,2,3,4,5,6",
        ),
        (
            "discovery_source_alias_revisions",
            "SELECT quote(\"alias_id\"),quote(\"revision\"),quote(\"target_source_id\"),quote(\"observed_at\") FROM \"discovery_source_alias_revisions\" ORDER BY 1,2,3,4",
        ),
        (
            "discovery_source_aliases",
            "SELECT quote(\"id\"),quote(\"principal_id\"),quote(\"library_id\"),quote(\"namespace_key\"),quote(\"alias_key\"),quote(\"head_revision\") FROM \"discovery_source_aliases\" ORDER BY 1,2,3,4,5,6",
        ),
        (
            "discovery_sources",
            "SELECT quote(\"id\"),quote(\"principal_id\"),quote(\"library_id\"),quote(\"namespace_key\"),quote(\"identifier\"),quote(\"created_at\") FROM \"discovery_sources\" ORDER BY 1,2,3,4,5,6",
        ),
        (
            "interval_occurrences",
            "SELECT quote(\"schedule_id\"),quote(\"revision\"),quote(\"tick\"),quote(\"previous_tick\"),quote(\"observed_at\"),quote(\"scheduled_for\"),quote(\"skipped_due\"),quote(\"cycle_id\") FROM \"interval_occurrences\" ORDER BY 1,2,3,4,5,6,7,8",
        ),
        (
            "interval_positions",
            "SELECT quote(\"schedule_id\"),quote(\"revision\"),quote(\"last_tick\") FROM \"interval_positions\" ORDER BY 1,2,3",
        ),
        (
            "interval_schedule_revisions",
            "SELECT quote(\"schedule_id\"),quote(\"revision\"),quote(\"anchor\"),quote(\"seconds\"),quote(\"catch_up\"),quote(\"item_limit\") FROM \"interval_schedule_revisions\" ORDER BY 1,2,3,4,5,6",
        ),
        (
            "interval_schedules",
            "SELECT quote(\"id\"),quote(\"principal_id\"),quote(\"library_id\"),quote(\"schedule_key\"),quote(\"head_revision\") FROM \"interval_schedules\" ORDER BY 1,2,3,4,5",
        ),
        (
            "local_authenticated_sessions",
            "SELECT quote(\"session_id\"),quote(\"principal_id\"),quote(\"credential_revision\"),quote(\"issued_at\"),quote(\"expires_at\") FROM \"local_authenticated_sessions\" ORDER BY 1,2,3,4,5",
        ),
        (
            "local_password_credentials",
            "SELECT quote(\"principal_id\"),quote(\"login_name\"),quote(\"revision\"),quote(\"hash_schema\"),quote(\"password_hash\") FROM \"local_password_credentials\" ORDER BY 1,2,3,4,5",
        ),
        (
            "local_profile_revisions",
            "SELECT quote(\"library_id\"),quote(\"profile_key\"),quote(\"revision\"),quote(\"schema_version\"),quote(\"parallelism\") FROM \"local_profile_revisions\" ORDER BY 1,2,3,4,5",
        ),
        (
            "native_cleanup_confirmations",
            "SELECT quote(\"stage_id\"),quote(\"observed_at\") FROM \"native_cleanup_confirmations\" ORDER BY 1,2",
        ),
        (
            "native_cleanup_intents",
            "SELECT quote(\"stage_id\"),quote(\"requested_at\") FROM \"native_cleanup_intents\" ORDER BY 1,2",
        ),
        (
            "native_stopped_attempts",
            "SELECT quote(\"job_id\"),quote(\"generation\"),quote(\"incarnation\"),quote(\"owner\"),quote(\"storage_id\"),quote(\"stage_id\"),quote(\"reservation_bytes\"),quote(\"disposition\"),quote(\"retry_at\"),quote(\"result_phase\"),quote(\"observed_at\") FROM \"native_stopped_attempts\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11",
        ),
        (
            "profile_revision_headers",
            "SELECT quote(\"library_id\"),quote(\"profile_key\"),quote(\"revision\"),quote(\"schema_version\") FROM \"profile_revision_headers\" ORDER BY 1,2,3,4",
        ),
        (
            "profile_revisions_v2",
            "SELECT quote(\"library_id\"),quote(\"profile_key\"),quote(\"revision\"),quote(\"schema_version\"),quote(\"parallelism\"),quote(\"parent_key\"),quote(\"parent_revision\") FROM \"profile_revisions_v2\" ORDER BY 1,2,3,4,5,6,7",
        ),
        (
            "profile_revisions_v3",
            "SELECT quote(\"library_id\"),quote(\"profile_key\"),quote(\"revision\"),quote(\"schema_version\"),quote(\"parallelism\"),quote(\"poll_seconds\"),quote(\"poll_catch_up\"),quote(\"recurring_item_limit\"),quote(\"backfill_kind\"),quote(\"backfill_admission_limit\"),quote(\"backfill_selection_limit\"),quote(\"candidate_order\"),quote(\"parent_key\"),quote(\"parent_revision\") FROM \"profile_revisions_v3\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12,13,14",
        ),
        (
            "recurring_candidates",
            "SELECT quote(\"id\"),quote(\"interest_id\"),quote(\"item_id\"),quote(\"first_observation_id\"),quote(\"last_observation_id\"),quote(\"eligibility\") FROM \"recurring_candidates\" ORDER BY 1,2,3,4,5,6",
        ),
        (
            "recurring_cycle_policies",
            "SELECT quote(\"cycle_id\"),quote(\"interest_id\"),quote(\"interest_revision\"),quote(\"purpose\"),quote(\"item_limit\"),quote(\"schema_version\"),quote(\"payload\"),quote(\"recorded_at\") FROM \"recurring_cycle_policies\" ORDER BY 1,2,3,4,5,6,7,8",
        ),
        (
            "recurring_feed_attempts",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"owner\"),quote(\"incarnation\"),quote(\"claimed_at\"),quote(\"observed_at\"),quote(\"lease_until\"),quote(\"dispatched_at\"),quote(\"dispatch_failure\"),quote(\"dispatch_retry_at\"),quote(\"stopped_at\"),quote(\"recovery_owner\"),quote(\"recovery_failure\"),quote(\"recovery_retry_at\"),quote(\"result_phase\"),quote(\"retry_at\"),quote(\"active_run_id\") FROM \"recurring_feed_attempts\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17",
        ),
        (
            "recurring_feed_cooldown_events",
            "SELECT quote(\"source_id\"),quote(\"run_id\"),quote(\"generation\"),quote(\"hop\"),quote(\"status\"),quote(\"key_id\"),quote(\"host_tag\"),quote(\"received_at\"),quote(\"not_before\"),quote(\"recorded_at\") FROM \"recurring_feed_cooldown_events\" ORDER BY 1,2,3,4,5,6,7,8,9,10",
        ),
        (
            "recurring_feed_cooldowns",
            "SELECT quote(\"source_id\"),quote(\"revision\"),quote(\"observed_at\"),quote(\"not_before\"),quote(\"last_run\"),quote(\"last_generation\"),quote(\"last_hop\"),quote(\"cleared\"),quote(\"cleared_at\") FROM \"recurring_feed_cooldowns\" ORDER BY 1,2,3,4,5,6,7,8,9",
        ),
        (
            "recurring_feed_host_cooldowns",
            "SELECT quote(\"id\"),quote(\"key_id\"),quote(\"principal_id\"),quote(\"library_id\"),quote(\"host_tag\"),quote(\"revision\"),quote(\"observed_at\"),quote(\"not_before\"),quote(\"last_source\"),quote(\"last_run\"),quote(\"last_generation\"),quote(\"last_hop\"),quote(\"cleared_at\") FROM \"recurring_feed_host_cooldowns\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12,13",
        ),
        (
            "recurring_feed_observation_links",
            "SELECT quote(\"cycle_id\"),quote(\"sequence\") FROM \"recurring_feed_observation_links\" ORDER BY 1,2",
        ),
        (
            "recurring_feed_observations",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"cycle_id\"),quote(\"sequence\"),quote(\"byte_length\"),quote(\"status\"),quote(\"redirects\"),quote(\"recorded_at\") FROM \"recurring_feed_observations\" ORDER BY 1,2,3,4,5,6,7,8",
        ),
        (
            "recurring_feed_occurrence_links",
            "SELECT quote(\"cycle_id\") FROM \"recurring_feed_occurrence_links\" ORDER BY 1",
        ),
        (
            "recurring_feed_pending_results",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"cycle_id\"),quote(\"admitted\"),quote(\"recorded_at\") FROM \"recurring_feed_pending_results\" ORDER BY 1,2,3,4,5",
        ),
        (
            "recurring_feed_runs",
            "SELECT quote(\"id\"),quote(\"cycle_id\"),quote(\"schedule_id\"),quote(\"schedule_revision\"),quote(\"previous_tick\"),quote(\"observed_at\"),quote(\"source_id\"),quote(\"configuration_revision\"),quote(\"adapter\"),quote(\"max_attempts\"),quote(\"attempts\"),quote(\"phase\"),quote(\"cancel_requested\"),quote(\"active_generation\"),quote(\"not_before\"),quote(\"recorded_at\"),quote(\"state_id\"),quote(\"mode\") FROM \"recurring_feed_runs\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18",
        ),
        (
            "recurring_feed_schedule_bindings",
            "SELECT quote(\"interest_id\"),quote(\"schedule_id\"),quote(\"source_id\"),quote(\"recorded_at\") FROM \"recurring_feed_schedule_bindings\" ORDER BY 1,2,3,4",
        ),
        (
            "recurring_identity_heads",
            "SELECT quote(\"interest_id\"),quote(\"identity_id\"),quote(\"item_id\"),quote(\"observation_id\") FROM \"recurring_identity_heads\" ORDER BY 1,2,3,4",
        ),
        (
            "recurring_interest_revisions",
            "SELECT quote(\"interest_id\"),quote(\"revision\"),quote(\"schema_version\"),quote(\"library_id\"),quote(\"enabled\"),quote(\"profile_key\"),quote(\"profile_revision\"),quote(\"poll_seconds\"),quote(\"poll_catch_up\"),quote(\"recurring_item_limit\"),quote(\"backfill_kind\"),quote(\"backfill_admission_limit\"),quote(\"backfill_selection_limit\"),quote(\"candidate_order\"),quote(\"registered_at\") FROM \"recurring_interest_revisions\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15",
        ),
        (
            "recurring_interests",
            "SELECT quote(\"id\"),quote(\"principal_id\"),quote(\"library_id\"),quote(\"interest_key\"),quote(\"source_id\"),quote(\"registered_at\") FROM \"recurring_interests\" ORDER BY 1,2,3,4,5,6",
        ),
        (
            "recurring_item_charges",
            "SELECT quote(\"interest_id\"),quote(\"item_id\"),quote(\"identity_id\"),quote(\"observation_id\"),quote(\"cycle_id\"),quote(\"item_key\"),quote(\"ordinal\"),quote(\"job_id\") FROM \"recurring_item_charges\" ORDER BY 1,2,3,4,5,6,7,8",
        ),
        (
            "recurring_observations",
            "SELECT quote(\"id\"),quote(\"cycle_id\"),quote(\"sequence\"),quote(\"ordinal\"),quote(\"interest_id\"),quote(\"item_id\"),quote(\"identity_id\"),quote(\"eligibility\"),quote(\"published_at\") FROM \"recurring_observations\" ORDER BY 1,2,3,4,5,6,7,8,9",
        ),
        (
            "recurring_opds12_attempts",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"owner\"),quote(\"incarnation\"),quote(\"claimed_at\"),quote(\"observed_at\"),quote(\"lease_until\"),quote(\"dispatched_at\"),quote(\"dispatch_failure\"),quote(\"dispatch_retry_at\"),quote(\"stopped_at\"),quote(\"recovery_owner\"),quote(\"recovery_failure\"),quote(\"recovery_retry_at\"),quote(\"result_phase\"),quote(\"retry_at\"),quote(\"active_run_id\") FROM \"recurring_opds12_attempts\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17",
        ),
        (
            "recurring_opds12_charges",
            "SELECT quote(\"interest_id\"),quote(\"item_id\"),quote(\"identity_id\"),quote(\"observation_id\"),quote(\"cycle_id\"),quote(\"job_id\"),quote(\"source_cycle_id\"),quote(\"source_sequence\"),quote(\"source_ordinal\"),quote(\"representation_ordinal\") FROM \"recurring_opds12_charges\" ORDER BY 1,2,3,4,5,6,7,8,9,10",
        ),
        (
            "recurring_opds12_cooldown_events",
            "SELECT quote(\"source_id\"),quote(\"run_id\"),quote(\"generation\"),quote(\"hop\"),quote(\"status\"),quote(\"key_id\"),quote(\"host_tag\"),quote(\"received_at\"),quote(\"not_before\"),quote(\"recorded_at\") FROM \"recurring_opds12_cooldown_events\" ORDER BY 1,2,3,4,5,6,7,8,9,10",
        ),
        (
            "recurring_opds12_cooldowns",
            "SELECT quote(\"source_id\"),quote(\"revision\"),quote(\"observed_at\"),quote(\"not_before\"),quote(\"last_run\"),quote(\"last_generation\"),quote(\"last_hop\"),quote(\"cleared\"),quote(\"cleared_at\") FROM \"recurring_opds12_cooldowns\" ORDER BY 1,2,3,4,5,6,7,8,9",
        ),
        (
            "recurring_opds12_dispatch_links",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"began_at\") FROM \"recurring_opds12_dispatch_links\" ORDER BY 1,2,3",
        ),
        (
            "recurring_opds12_dispatches",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"began_at\"),quote(\"failure\"),quote(\"retry_at\") FROM \"recurring_opds12_dispatches\" ORDER BY 1,2,3,4,5",
        ),
        (
            "recurring_opds12_host_cooldowns",
            "SELECT quote(\"id\"),quote(\"key_id\"),quote(\"principal_id\"),quote(\"library_id\"),quote(\"host_tag\"),quote(\"revision\"),quote(\"observed_at\"),quote(\"not_before\"),quote(\"last_source\"),quote(\"last_run\"),quote(\"last_generation\"),quote(\"last_hop\"),quote(\"cleared_at\") FROM \"recurring_opds12_host_cooldowns\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12,13",
        ),
        (
            "recurring_opds12_identity_reviews",
            "SELECT quote(\"run_id\"),quote(\"source_id\"),quote(\"revision\"),quote(\"entry\"),quote(\"original_kind\"),quote(\"identity_id\"),quote(\"recorded_at\") FROM \"recurring_opds12_identity_reviews\" ORDER BY 1,2,3,4,5,6,7",
        ),
        (
            "recurring_opds12_items",
            "SELECT quote(\"cycle_id\"),quote(\"sequence\"),quote(\"ordinal\"),quote(\"entry_kind\"),quote(\"representation_count\"),quote(\"publication_status\") FROM \"recurring_opds12_items\" ORDER BY 1,2,3,4,5,6",
        ),
        (
            "recurring_opds12_observation_links",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"result_phase\") FROM \"recurring_opds12_observation_links\" ORDER BY 1,2,3",
        ),
        (
            "recurring_opds12_observations",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"document_source\"),quote(\"document_revision\"),quote(\"byte_length\"),quote(\"status\"),quote(\"redirects\"),quote(\"recorded_at\") FROM \"recurring_opds12_observations\" ORDER BY 1,2,3,4,5,6,7,8",
        ),
        (
            "recurring_opds12_occurrence_links",
            "SELECT quote(\"cycle_id\") FROM \"recurring_opds12_occurrence_links\" ORDER BY 1",
        ),
        (
            "recurring_opds12_pages",
            "SELECT quote(\"cycle_id\"),quote(\"sequence\"),quote(\"interest_id\"),quote(\"document_source\"),quote(\"document_revision\"),quote(\"observation_count\"),quote(\"run_id\"),quote(\"recorded_at\") FROM \"recurring_opds12_pages\" ORDER BY 1,2,3,4,5,6,7,8",
        ),
        (
            "recurring_opds12_pending_charges",
            "SELECT quote(\"interest_id\"),quote(\"item_id\"),quote(\"identity_id\"),quote(\"observation_id\"),quote(\"cycle_id\"),quote(\"job_id\"),quote(\"source_cycle_id\"),quote(\"source_sequence\"),quote(\"source_ordinal\"),quote(\"representation_ordinal\") FROM \"recurring_opds12_pending_charges\" ORDER BY 1,2,3,4,5,6,7,8,9,10",
        ),
        (
            "recurring_opds12_pending_links",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"result_phase\") FROM \"recurring_opds12_pending_links\" ORDER BY 1,2,3",
        ),
        (
            "recurring_opds12_pending_modes",
            "SELECT quote(\"cycle_id\"),quote(\"run_id\"),quote(\"source_id\") FROM \"recurring_opds12_pending_modes\" ORDER BY 1,2,3",
        ),
        (
            "recurring_opds12_pending_results",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"cycle_id\"),quote(\"admitted\"),quote(\"recorded_at\") FROM \"recurring_opds12_pending_results\" ORDER BY 1,2,3,4,5",
        ),
        (
            "recurring_opds12_runs",
            "SELECT quote(\"id\"),quote(\"cycle_id\"),quote(\"schedule_id\"),quote(\"schedule_revision\"),quote(\"previous_tick\"),quote(\"observed_at\"),quote(\"source_id\"),quote(\"configuration_revision\"),quote(\"adapter\"),quote(\"max_attempts\"),quote(\"attempts\"),quote(\"phase\"),quote(\"cancel_requested\"),quote(\"active_generation\"),quote(\"not_before\"),quote(\"recorded_at\"),quote(\"state_id\"),quote(\"mode\") FROM \"recurring_opds12_runs\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18",
        ),
        (
            "recurring_opds12_schedule_bindings",
            "SELECT quote(\"interest_id\"),quote(\"schedule_id\"),quote(\"source_id\"),quote(\"recorded_at\") FROM \"recurring_opds12_schedule_bindings\" ORDER BY 1,2,3,4",
        ),
        (
            "recurring_opds2_attempts",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"owner\"),quote(\"incarnation\"),quote(\"claimed_at\"),quote(\"observed_at\"),quote(\"lease_until\"),quote(\"dispatched_at\"),quote(\"dispatch_failure\"),quote(\"dispatch_retry_at\"),quote(\"stopped_at\"),quote(\"recovery_owner\"),quote(\"recovery_failure\"),quote(\"recovery_retry_at\"),quote(\"result_phase\"),quote(\"retry_at\"),quote(\"active_run_id\") FROM \"recurring_opds2_attempts\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17",
        ),
        (
            "recurring_opds2_charges",
            "SELECT quote(\"interest_id\"),quote(\"item_id\"),quote(\"identity_id\"),quote(\"observation_id\"),quote(\"cycle_id\"),quote(\"job_id\"),quote(\"source_cycle_id\"),quote(\"source_sequence\"),quote(\"source_ordinal\"),quote(\"representation_ordinal\") FROM \"recurring_opds2_charges\" ORDER BY 1,2,3,4,5,6,7,8,9,10",
        ),
        (
            "recurring_opds2_collection_selections",
            "SELECT quote(\"cycle_id\"),quote(\"run_id\"),quote(\"source_id\"),quote(\"revision\"),quote(\"ordinal\") FROM \"recurring_opds2_collection_selections\" ORDER BY 1,2,3,4,5",
        ),
        (
            "recurring_opds2_cooldown_events",
            "SELECT quote(\"source_id\"),quote(\"run_id\"),quote(\"generation\"),quote(\"hop\"),quote(\"status\"),quote(\"key_id\"),quote(\"host_tag\"),quote(\"received_at\"),quote(\"not_before\"),quote(\"recorded_at\") FROM \"recurring_opds2_cooldown_events\" ORDER BY 1,2,3,4,5,6,7,8,9,10",
        ),
        (
            "recurring_opds2_cooldowns",
            "SELECT quote(\"source_id\"),quote(\"revision\"),quote(\"observed_at\"),quote(\"not_before\"),quote(\"last_run\"),quote(\"last_generation\"),quote(\"last_hop\"),quote(\"cleared\"),quote(\"cleared_at\") FROM \"recurring_opds2_cooldowns\" ORDER BY 1,2,3,4,5,6,7,8,9",
        ),
        (
            "recurring_opds2_dispatch_links",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"began_at\") FROM \"recurring_opds2_dispatch_links\" ORDER BY 1,2,3",
        ),
        (
            "recurring_opds2_dispatches",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"began_at\"),quote(\"failure\"),quote(\"retry_at\") FROM \"recurring_opds2_dispatches\" ORDER BY 1,2,3,4,5",
        ),
        (
            "recurring_opds2_host_cooldowns",
            "SELECT quote(\"id\"),quote(\"key_id\"),quote(\"principal_id\"),quote(\"library_id\"),quote(\"host_tag\"),quote(\"revision\"),quote(\"observed_at\"),quote(\"not_before\"),quote(\"last_source\"),quote(\"last_run\"),quote(\"last_generation\"),quote(\"last_hop\"),quote(\"cleared_at\") FROM \"recurring_opds2_host_cooldowns\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12,13",
        ),
        (
            "recurring_opds2_identity_reviews",
            "SELECT quote(\"run_id\"),quote(\"source_id\"),quote(\"revision\"),quote(\"collection\"),quote(\"publication\"),quote(\"original_kind\"),quote(\"identity_id\"),quote(\"recorded_at\") FROM \"recurring_opds2_identity_reviews\" ORDER BY 1,2,3,4,5,6,7,8",
        ),
        (
            "recurring_opds2_items",
            "SELECT quote(\"cycle_id\"),quote(\"sequence\"),quote(\"ordinal\"),quote(\"representation_count\"),quote(\"publication_status\") FROM \"recurring_opds2_items\" ORDER BY 1,2,3,4,5",
        ),
        (
            "recurring_opds2_modes",
            "SELECT quote(\"cycle_id\"),quote(\"source_id\"),quote(\"kind\"),quote(\"projected_cycle_id\"),quote(\"recorded_at\") FROM \"recurring_opds2_modes\" ORDER BY 1,2,3,4,5",
        ),
        (
            "recurring_opds2_observation_links",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"result_phase\") FROM \"recurring_opds2_observation_links\" ORDER BY 1,2,3",
        ),
        (
            "recurring_opds2_observations",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"catalog_source\"),quote(\"catalog_revision\"),quote(\"byte_length\"),quote(\"status\"),quote(\"redirects\"),quote(\"recorded_at\") FROM \"recurring_opds2_observations\" ORDER BY 1,2,3,4,5,6,7,8",
        ),
        (
            "recurring_opds2_occurrence_links",
            "SELECT quote(\"cycle_id\") FROM \"recurring_opds2_occurrence_links\" ORDER BY 1",
        ),
        (
            "recurring_opds2_pages",
            "SELECT quote(\"cycle_id\"),quote(\"sequence\"),quote(\"interest_id\"),quote(\"catalog_source_id\"),quote(\"catalog_revision\"),quote(\"observation_count\"),quote(\"recorded_at\") FROM \"recurring_opds2_pages\" ORDER BY 1,2,3,4,5,6,7",
        ),
        (
            "recurring_opds2_pending_links",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"result_phase\") FROM \"recurring_opds2_pending_links\" ORDER BY 1,2,3",
        ),
        (
            "recurring_opds2_pending_results",
            "SELECT quote(\"run_id\"),quote(\"generation\"),quote(\"cycle_id\"),quote(\"admitted\"),quote(\"recorded_at\") FROM \"recurring_opds2_pending_results\" ORDER BY 1,2,3,4,5",
        ),
        (
            "recurring_opds2_runs",
            "SELECT quote(\"id\"),quote(\"cycle_id\"),quote(\"schedule_id\"),quote(\"schedule_revision\"),quote(\"previous_tick\"),quote(\"observed_at\"),quote(\"source_id\"),quote(\"configuration_revision\"),quote(\"adapter\"),quote(\"max_attempts\"),quote(\"attempts\"),quote(\"phase\"),quote(\"cancel_requested\"),quote(\"active_generation\"),quote(\"not_before\"),quote(\"recorded_at\"),quote(\"state_id\"),quote(\"mode\") FROM \"recurring_opds2_runs\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18",
        ),
        (
            "recurring_opds2_schedule_bindings",
            "SELECT quote(\"interest_id\"),quote(\"schedule_id\"),quote(\"source_id\"),quote(\"recorded_at\") FROM \"recurring_opds2_schedule_bindings\" ORDER BY 1,2,3,4",
        ),
        (
            "recurring_pages",
            "SELECT quote(\"cycle_id\"),quote(\"sequence\"),quote(\"observation_count\"),quote(\"recorded_at\") FROM \"recurring_pages\" ORDER BY 1,2,3,4",
        ),
        (
            "recurring_selections",
            "SELECT quote(\"cycle_id\"),quote(\"lower_position\"),quote(\"upper_position\"),quote(\"recorded_at\") FROM \"recurring_selections\" ORDER BY 1,2,3,4",
        ),
        (
            "recurring_source_charges",
            "SELECT quote(\"interest_id\"),quote(\"item_id\"),quote(\"identity_id\"),quote(\"observation_id\"),quote(\"cycle_id\"),quote(\"job_id\"),quote(\"source_cycle_id\"),quote(\"source_sequence\"),quote(\"source_ordinal\"),quote(\"representation_ordinal\") FROM \"recurring_source_charges\" ORDER BY 1,2,3,4,5,6,7,8,9,10",
        ),
        (
            "recurring_source_items",
            "SELECT quote(\"cycle_id\"),quote(\"sequence\"),quote(\"ordinal\"),quote(\"representation_count\"),quote(\"publication_status\"),quote(\"body\") FROM \"recurring_source_items\" ORDER BY 1,2,3,4,5,6",
        ),
        (
            "recurring_source_modes",
            "SELECT quote(\"cycle_id\"),quote(\"state_id\"),quote(\"adapter_tag\"),quote(\"created_at\") FROM \"recurring_source_modes\" ORDER BY 1,2,3,4",
        ),
        (
            "recurring_source_pages",
            "SELECT quote(\"cycle_id\"),quote(\"sequence\"),quote(\"observation_count\"),quote(\"has_continuation\"),quote(\"body\") FROM \"recurring_source_pages\" ORDER BY 1,2,3,4,5",
        ),
        (
            "source_cooldown_keys",
            "SELECT quote(\"id\"),quote(\"material_id\"),quote(\"key_id\"),quote(\"sealed_key\") FROM \"source_cooldown_keys\" ORDER BY 1,2,3,4",
        ),
        (
            "source_cooldown_observations",
            "SELECT quote(\"job_id\"),quote(\"generation\"),quote(\"hop\"),quote(\"incarnation\"),quote(\"owner\"),quote(\"cooldown_id\"),quote(\"responding_host_tag\"),quote(\"status\"),quote(\"received_at\"),quote(\"not_before\") FROM \"source_cooldown_observations\" ORDER BY 1,2,3,4,5,6,7,8,9,10",
        ),
        (
            "source_cooldowns",
            "SELECT quote(\"id\"),quote(\"selector\"),quote(\"key_id\"),quote(\"principal_id\"),quote(\"library_id\"),quote(\"scope\"),quote(\"host_tag\"),quote(\"job_id\"),quote(\"revision\"),quote(\"observed_at\"),quote(\"not_before\"),quote(\"last_job\"),quote(\"last_generation\"),quote(\"last_status\") FROM \"source_cooldowns\" ORDER BY 1,2,3,4,5,6,7,8,9,10,11,12,13,14",
        ),
        (
            "sqlite_sequence",
            "SELECT quote(\"name\"),quote(\"seq\") FROM \"sqlite_sequence\" ORDER BY 1,2",
        ),
        (
            "storage_roots",
            "SELECT quote(\"id\"),quote(\"name\"),quote(\"identity\"),quote(\"kind\") FROM \"storage_roots\" ORDER BY 1,2,3,4",
        ),
    ];
    let mut out = Vec::new();
    for &(name, query) in QUERIES {
        let rows = sqlx::query(query).fetch_all(&mut *c).await.unwrap();
        let values = rows
            .into_iter()
            .map(|row| {
                (0..row.len())
                    .map(|i| row.try_get::<String, _>(i).unwrap())
                    .collect()
            })
            .collect();
        out.push((name, values));
    }
    out
}

pub(in crate::persistence) async fn schema(
    c: &mut sqlx::SqliteConnection,
) -> Vec<(String, String, String, Option<String>)> {
    sqlx::query_as(
        "SELECT type,name,tbl_name,sql FROM sqlite_schema ORDER BY type,name,tbl_name,sql",
    )
    .fetch_all(c)
    .await
    .unwrap()
}
