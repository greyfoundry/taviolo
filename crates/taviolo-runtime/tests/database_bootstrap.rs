use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection};
use std::error::Error;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use taviolo_runtime::persistence::{
    DatabaseError, OwnershipError, StateAuthority, prepare_database,
};
use wait_timeout::ChildExt;

const SOURCE_ID: &str =
    "2026-10-16 14:45:20 555e07ef33f69a0957d24d8e555b702464a131d6f1607f4c3c1e4551e8e6ca76";
const DEADLINE: Duration = Duration::from_secs(20);
const LEDGER: &str = "CREATE TABLE _sqlx_migrations (
    version BIGINT PRIMARY KEY,
    description TEXT NOT NULL,
    installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
    success BOOLEAN NOT NULL,
    checksum BLOB NOT NULL,
    execution_time BIGINT NOT NULL
);";

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

fn fixture(root: &Path, sql: &'static str) {
    let authority = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut connection = SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .create_if_missing(true)
            .connect()
            .await
            .unwrap();
        sqlx::raw_sql(sql).execute(&mut connection).await.unwrap();
        connection.close().await.unwrap();
    });
}

fn value(root: &Path, sql: &'static str) -> String {
    let authority = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut connection = SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let value = sqlx::query_scalar(sql)
            .fetch_one(&mut connection)
            .await
            .unwrap();
        connection.close().await.unwrap();
        value
    })
}

#[test]
fn empty_directory_prepares_real_identity_and_history_then_releases() {
    let root = tempfile::tempdir().unwrap();
    let report = prepare_database(root.path()).unwrap();
    assert_eq!(report.sqlite_version, "3.54.1");
    assert_eq!(report.sqlite_source_id, SOURCE_ID);
    assert_eq!(report.schema_version, 48);
    assert!(report.compile_options.iter().any(|o| o == "ENABLE_FTS5"));
    assert!(report.compile_options.iter().any(|o| o == "THREADSAFE=1"));
    assert!(report.compile_options.windows(2).all(|w| w[0] <= w[1]));
    assert!(root.path().join("state.sqlite3").is_file());
    assert_eq!(value(root.path(), "PRAGMA journal_mode"), "wal");
    assert_eq!(
        value(
            root.path(),
            "SELECT CAST(application_id AS TEXT) FROM pragma_application_id"
        ),
        "1413568073"
    );
    assert_eq!(
        value(
            root.path(),
            "SELECT CAST(count(*) AS TEXT) FROM _sqlx_migrations WHERE version=1 AND success=1"
        ),
        "1"
    );
    assert_eq!(
        value(
            root.path(),
            "SELECT group_concat(name) FROM
             (SELECT name FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*' ORDER BY name)"
        ),
        "_sqlx_migrations,acquisition_attempt_deleted,acquisition_attempt_expiry,acquisition_attempt_fixed,acquisition_attempt_inserted,acquisition_attempt_job_transition,acquisition_attempt_matches_job,acquisition_attempt_monotonic,acquisition_attempt_no_replace,acquisition_attempts,acquisition_input_immutable,acquisition_inputs,acquisition_job_deleted,acquisition_job_immutable,acquisition_job_inserted,acquisition_job_terminal,acquisition_job_updated,acquisition_jobs,acquisition_jobs_due,acquisition_jobs_scope_id,acquisition_result_binding,acquisition_result_fixed,acquisition_results,acquisition_stage_identity,acquisition_stage_insert,acquisition_stage_transition,acquisition_stages,acquisition_stages_recovery,acquisition_state,acquisition_state_immutable,acquisition_state_no_delete,asset_fixed,assets,assets_library,authority_grants,authority_libraries,authority_principals,authority_provisioning,calendar_decision_advance,calendar_decision_fixed,calendar_decision_insert,calendar_decision_retained,calendar_decisions,calendar_position_advance,calendar_position_identity,calendar_position_insert,calendar_position_retained,calendar_positions,calendar_revision_added,calendar_revision_fixed,calendar_revision_insert,calendar_revision_retained,calendar_schedule_head,calendar_schedule_identity,calendar_schedule_insert,calendar_schedule_retained,calendar_schedule_revisions,calendar_schedules,calendar_source_binding_fixed,calendar_source_binding_insert,calendar_source_binding_retained,calendar_source_decision_reserved,catalogue_identity_fixed,catalogue_identity_insert,catalogue_identity_retained,catalogue_item_fixed,catalogue_item_identities,catalogue_item_identity_item,catalogue_item_insert,catalogue_item_retained,catalogue_items,catalogue_source_item_fixed,catalogue_source_item_identity,catalogue_source_item_insert,catalogue_source_item_retained,catalogue_source_items,content_blob_fixed,content_blobs,content_location_fixed,content_locations,discovery_alias_head,discovery_alias_identity,discovery_alias_insert,discovery_alias_retained,discovery_alias_revision_added,discovery_alias_revision_fixed,discovery_alias_revision_insert,discovery_alias_revision_retained,discovery_cycle_immutable,discovery_cycle_insert,discovery_cycle_items,discovery_cycle_no_delete,discovery_cycle_source_fixed,discovery_cycle_source_insert,discovery_cycle_source_retained,discovery_cycle_sources,discovery_cycle_transition,discovery_cycles,discovery_feed_configuration_heads,discovery_feed_configurations,discovery_item_count,discovery_item_immutable,discovery_item_insert,discovery_item_no_delete,discovery_opds12_configuration_heads,discovery_opds12_configurations,discovery_opds12_document_completions,discovery_opds12_document_heads,discovery_opds12_document_parts,discovery_opds12_documents,discovery_opds2_catalog_completions,discovery_opds2_catalog_heads,discovery_opds2_catalog_parts,discovery_opds2_catalogs,discovery_opds2_collection_map_completions,discovery_opds2_collection_maps,discovery_opds2_collection_members,discovery_opds2_configuration_heads,discovery_opds2_configurations,discovery_page_added,discovery_page_entries,discovery_page_entry_fixed,discovery_page_entry_insert,discovery_page_entry_retained,discovery_page_fixed,discovery_page_head_advance,discovery_page_head_identity,discovery_page_head_insert,discovery_page_head_retained,discovery_page_heads,discovery_page_insert,discovery_page_retained,discovery_pages,discovery_source_alias_revisions,discovery_source_aliases,discovery_source_fixed,discovery_source_insert,discovery_source_retained,discovery_sources,feed_attempt_insert,feed_attempt_result,feed_attempt_retained,feed_attempt_update,feed_calendar_binding_exclusive,feed_configuration_added,feed_configuration_head_advance,feed_configuration_head_insert,feed_configuration_head_retained,feed_configuration_immutable,feed_configuration_retained,feed_configuration_sequential,feed_cooldown_event_fixed,feed_cooldown_event_insert,feed_cooldown_event_project,feed_cooldown_event_retained,feed_cooldown_insert,feed_cooldown_retained,feed_cooldown_update,feed_feedback_mode,feed_host_event_project,feed_host_insert,feed_host_retained,feed_host_scope_id,feed_host_update,feed_observation_fixed,feed_observation_insert,feed_observation_link_fixed,feed_observation_link_insert,feed_observation_link_retained,feed_observation_mode,feed_observation_page,feed_observation_retained,feed_occurrence_link,feed_occurrence_link_fixed,feed_occurrence_link_insert,feed_occurrence_link_retained,feed_pending_result_fixed,feed_pending_result_insert,feed_pending_result_no_replace,feed_pending_result_retained,feed_pending_source_mode,feed_run_fixed,feed_run_insert,feed_run_mode_fixed,feed_run_ready,feed_run_retained,feed_run_source_ready,feed_schedule_binding_fixed,feed_schedule_binding_insert,feed_schedule_binding_retained,feed_schedule_opds12_guard,feed_schedule_opds2_guard,interval_occurrence_advance,interval_occurrence_fixed,interval_occurrence_insert,interval_occurrence_retained,interval_occurrences,interval_position_advance,interval_position_identity,interval_position_insert,interval_position_retained,interval_positions,interval_revision_added,interval_revision_fixed,interval_revision_insert,interval_revision_retained,interval_schedule_head,interval_schedule_identity,interval_schedule_insert,interval_schedule_retained,interval_schedule_revisions,interval_schedules,local_authenticated_sessions,local_password_credentials,local_password_credentials_initial,local_password_credentials_no_delete,local_password_credentials_transition,local_profile_revisions,local_profile_revisions_no_delete,local_profile_revisions_no_update,local_profile_revisions_sequential,local_sessions_expiry,local_sessions_immutable,local_sessions_principal_expiry,native_cleanup_confirmation_fixed,native_cleanup_confirmation_insert,native_cleanup_confirmation_retained,native_cleanup_confirmations,native_cleanup_intent_fixed,native_cleanup_intent_insert,native_cleanup_intent_retained,native_cleanup_intents,native_cleanup_release,native_stopped_attempts,native_stopped_charge,native_stopped_fixed,native_stopped_insert,native_stopped_retained,native_stopped_stage_fixed,opds12_attempt_dispatch_identity,opds12_attempt_insert,opds12_attempt_retained,opds12_attempt_update,opds12_calendar_binding_exclusive,opds12_configuration_added,opds12_configuration_head_advance,opds12_configuration_head_insert,opds12_configuration_head_retained,opds12_configuration_immutable,opds12_configuration_retained,opds12_configuration_sequential,opds12_cooldown_event_fixed,opds12_cooldown_event_insert,opds12_cooldown_event_project,opds12_cooldown_event_retained,opds12_cooldown_insert,opds12_cooldown_retained,opds12_cooldown_update,opds12_dispatch_ack,opds12_dispatch_fixed,opds12_dispatch_insert,opds12_dispatch_link_fixed,opds12_dispatch_link_insert,opds12_dispatch_link_retained,opds12_dispatch_retained,opds12_document_added,opds12_document_complete_guard,opds12_document_completion_immutable,opds12_document_completion_retained,opds12_document_head_advance,opds12_document_head_insert,opds12_document_head_retained,opds12_document_immutable,opds12_document_part_guard,opds12_document_part_immutable,opds12_document_part_retained,opds12_document_retained,opds12_document_sequential,opds12_feedback_mode,opds12_host_event_project,opds12_host_insert,opds12_host_retained,opds12_host_scope_id,opds12_host_update,opds12_identity_review_fixed,opds12_identity_review_insert,opds12_identity_review_retained,opds12_observation_ack,opds12_observation_fixed,opds12_observation_insert,opds12_observation_link_fixed,opds12_observation_link_insert,opds12_observation_link_retained,opds12_observation_retained,opds12_occurrence_link,opds12_occurrence_link_fixed,opds12_occurrence_link_insert,opds12_occurrence_link_retained,opds12_owned_dispatch_guard,opds12_owned_result_guard,opds12_ownership_no_capture,opds12_ownership_no_json_projection_mode,opds12_ownership_no_legacy_mode,opds12_ownership_no_page,opds12_pending_ack,opds12_pending_charge_fixed,opds12_pending_charge_insert,opds12_pending_charge_retained,opds12_pending_link_fixed,opds12_pending_link_insert,opds12_pending_link_retained,opds12_pending_mode_fixed,opds12_pending_mode_insert,opds12_pending_mode_retained,opds12_pending_result_fixed,opds12_pending_result_insert,opds12_pending_result_retained,opds12_projection_fixed,opds12_projection_insert,opds12_projection_item_fixed,opds12_projection_item_insert,opds12_projection_item_retained,opds12_projection_no_capture,opds12_projection_no_charge,opds12_projection_no_json,opds12_projection_no_legacy,opds12_projection_observation_complete,opds12_projection_page_complete,opds12_projection_retained,opds12_reviewed_observation_complete,opds12_run_fixed,opds12_run_insert,opds12_run_mode_fixed,opds12_run_ready,opds12_run_result_identity,opds12_run_retained,opds12_run_source_ready,opds12_schedule_binding_fixed,opds12_schedule_binding_insert,opds12_schedule_binding_retained,opds2_attempt_dispatch_identity,opds2_attempt_insert,opds2_attempt_retained,opds2_attempt_update,opds2_calendar_binding_exclusive,opds2_catalog_added,opds2_catalog_complete_guard,opds2_catalog_completion_immutable,opds2_catalog_completion_retained,opds2_catalog_head_advance,opds2_catalog_head_insert,opds2_catalog_head_retained,opds2_catalog_immutable,opds2_catalog_part_guard,opds2_catalog_part_immutable,opds2_catalog_part_retained,opds2_catalog_retained,opds2_catalog_sequential,opds2_collection_completion_fixed,opds2_collection_completion_retained,opds2_collection_map_complete,opds2_collection_map_fixed,opds2_collection_map_insert,opds2_collection_map_retained,opds2_collection_member_fixed,opds2_collection_member_insert,opds2_collection_member_retained,opds2_collection_selection_fixed,opds2_collection_selection_insert,opds2_collection_selection_retained,opds2_configuration_added,opds2_configuration_head_advance,opds2_configuration_head_insert,opds2_configuration_head_retained,opds2_configuration_immutable,opds2_configuration_retained,opds2_configuration_sequential,opds2_cooldown_event_fixed,opds2_cooldown_event_insert,opds2_cooldown_event_project,opds2_cooldown_event_retained,opds2_cooldown_insert,opds2_cooldown_retained,opds2_cooldown_update,opds2_dispatch_ack,opds2_dispatch_fixed,opds2_dispatch_insert,opds2_dispatch_link_fixed,opds2_dispatch_link_insert,opds2_dispatch_link_retained,opds2_dispatch_retained,opds2_feedback_mode,opds2_host_event_project,opds2_host_insert,opds2_host_retained,opds2_host_scope_id,opds2_host_update,opds2_identity_review_fixed,opds2_identity_review_insert,opds2_identity_review_retained,opds2_observation_ack,opds2_observation_fixed,opds2_observation_insert,opds2_observation_link_fixed,opds2_observation_link_insert,opds2_observation_link_retained,opds2_observation_retained,opds2_occurrence_link,opds2_occurrence_link_fixed,opds2_occurrence_link_insert,opds2_occurrence_link_retained,opds2_owned_capture,opds2_owned_dispatch_guard,opds2_owned_page,opds2_owned_projection_mode,opds2_owned_result_guard,opds2_ownership_no_legacy_mode,opds2_pending_ack,opds2_pending_link_fixed,opds2_pending_link_insert,opds2_pending_link_retained,opds2_pending_result_fixed,opds2_pending_result_insert,opds2_pending_result_retained,opds2_reviewed_observation_complete,opds2_run_fixed,opds2_run_insert,opds2_run_mode_fixed,opds2_run_ready,opds2_run_result_identity,opds2_run_retained,opds2_run_source_ready,opds2_schedule_binding_fixed,opds2_schedule_binding_insert,opds2_schedule_binding_retained,opds2_schedule_opds12_guard,profile_header_delete,profile_header_insert,profile_header_update,profile_legacy_head,profile_legacy_header,profile_revision_headers,profile_revisions_v2,profile_revisions_v3,profile_revisions_v4,profile_v2_delete,profile_v2_head,profile_v2_header,profile_v2_update,profile_v3_delete,profile_v3_head,profile_v3_header,profile_v3_update,profile_v4_delete,profile_v4_head,profile_v4_header,profile_v4_update,recurring_calendar_source_bindings,recurring_candidate_advance,recurring_candidate_eligible,recurring_candidate_insert,recurring_candidate_position,recurring_candidates,recurring_candidates_retained,recurring_charge_insert,recurring_cycle_initial_backfill,recurring_cycle_item_interface,recurring_cycle_page_interface,recurring_cycle_policies,recurring_cycle_policy_fixed,recurring_cycle_policy_insert,recurring_cycle_policy_interest,recurring_cycle_policy_retained,recurring_feed_attempts,recurring_feed_cooldown_events,recurring_feed_cooldowns,recurring_feed_host_cooldowns,recurring_feed_observation_links,recurring_feed_observations,recurring_feed_occurrence_links,recurring_feed_pending_results,recurring_feed_runs,recurring_feed_schedule_bindings,recurring_identity_head_advance,recurring_identity_head_insert,recurring_identity_head_item,recurring_identity_heads,recurring_identity_heads_retained,recurring_interest_fixed,recurring_interest_insert,recurring_interest_retained,recurring_interest_revision_fixed,recurring_interest_revision_insert,recurring_interest_revision_retained,recurring_interest_revisions,recurring_interest_source,recurring_interests,recurring_item_charges,recurring_item_charges_fixed,recurring_item_charges_retained,recurring_observation_identity,recurring_observation_insert,recurring_observation_item,recurring_observation_project,recurring_observations,recurring_observations_fixed,recurring_observations_retained,recurring_opds12_attempts,recurring_opds12_charge_immutable,recurring_opds12_charge_insert,recurring_opds12_charge_retained,recurring_opds12_charges,recurring_opds12_cooldown_events,recurring_opds12_cooldowns,recurring_opds12_dispatch_links,recurring_opds12_dispatches,recurring_opds12_host_cooldowns,recurring_opds12_identity_reviews,recurring_opds12_items,recurring_opds12_observation_links,recurring_opds12_observations,recurring_opds12_occurrence_links,recurring_opds12_pages,recurring_opds12_pending_charges,recurring_opds12_pending_links,recurring_opds12_pending_modes,recurring_opds12_pending_results,recurring_opds12_runs,recurring_opds12_schedule_bindings,recurring_opds2_attempts,recurring_opds2_charge_complete,recurring_opds2_charge_immutable,recurring_opds2_charge_insert,recurring_opds2_charge_retained,recurring_opds2_charges,recurring_opds2_collection_selections,recurring_opds2_cooldown_events,recurring_opds2_cooldowns,recurring_opds2_dispatch_links,recurring_opds2_dispatches,recurring_opds2_host_cooldowns,recurring_opds2_identity_reviews,recurring_opds2_item_immutable,recurring_opds2_item_insert,recurring_opds2_item_retained,recurring_opds2_items,recurring_opds2_legacy_mode_guard,recurring_opds2_mode_immutable,recurring_opds2_mode_insert,recurring_opds2_mode_retained,recurring_opds2_modes,recurring_opds2_observation_complete,recurring_opds2_observation_links,recurring_opds2_observations,recurring_opds2_occurrence_links,recurring_opds2_page_complete,recurring_opds2_page_immutable,recurring_opds2_page_insert,recurring_opds2_page_retained,recurring_opds2_pages,recurring_opds2_pending_links,recurring_opds2_pending_results,recurring_opds2_runs,recurring_opds2_schedule_bindings,recurring_page_insert,recurring_pages,recurring_pages_fixed,recurring_pages_retained,recurring_selection_insert,recurring_selections,recurring_selections_fixed,recurring_selections_retained,recurring_source_charge_complete,recurring_source_charge_immutable,recurring_source_charge_insert,recurring_source_charge_retained,recurring_source_charges,recurring_source_item_immutable,recurring_source_item_no_replace,recurring_source_item_range,recurring_source_item_retained,recurring_source_items,recurring_source_mode_empty,recurring_source_mode_immutable,recurring_source_mode_no_replace,recurring_source_mode_retained,recurring_source_modes,recurring_source_observation_complete,recurring_source_page_complete,recurring_source_page_immutable,recurring_source_page_no_replace,recurring_source_page_retained,recurring_source_pages,source_cooldown_keys,source_cooldown_keys_immutable,source_cooldown_keys_no_delete,source_cooldown_observations,source_cooldown_observations_immutable,source_cooldown_observations_no_delete,source_cooldown_observations_scope,source_cooldowns,source_cooldowns_identity_immutable,source_cooldowns_no_delete,source_cooldowns_revision,source_cooldowns_scope_insert,source_cooldowns_scope_update,storage_root_fixed,storage_roots"
    );
}

#[test]
fn repeated_preparation_is_idempotent_and_accepts_root_aliases() {
    let root = tempfile::tempdir().unwrap();
    let first = prepare_database(root.path()).unwrap();
    let second = prepare_database(&root.path().join(".")).unwrap();
    assert_eq!(first.sqlite_source_id, second.sqlite_source_id);
    assert_eq!(second.schema_version, 48);
    assert_eq!(
        value(
            root.path(),
            "SELECT CAST(count(*) AS TEXT) FROM _sqlx_migrations"
        ),
        "48"
    );
}

#[test]
fn compatible_database_preserves_fixture_rows() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    fixture(
        root.path(),
        "CREATE TABLE fixture(id INTEGER PRIMARY KEY, body TEXT NOT NULL);
         INSERT INTO fixture VALUES (1, 'preserved');",
    );
    prepare_database(root.path()).unwrap();
    assert_eq!(
        value(root.path(), "SELECT body FROM fixture WHERE id=1"),
        "preserved"
    );
}

#[test]
fn foreign_databases_are_refused_before_wal_or_format_stamping() {
    for sql in [
        "PRAGMA application_id=123; CREATE TABLE fixture(body TEXT); INSERT INTO fixture VALUES ('preserved');",
        "CREATE TABLE fixture(body TEXT); INSERT INTO fixture VALUES ('preserved');",
    ] {
        let root = tempfile::tempdir().unwrap();
        fixture(root.path(), sql);
        let original_id = value(
            root.path(),
            "SELECT CAST(application_id AS TEXT) FROM pragma_application_id",
        );
        assert!(matches!(
            prepare_database(root.path()),
            Err(DatabaseError::ForeignDatabase)
        ));
        assert_eq!(value(root.path(), "PRAGMA journal_mode"), "delete");
        assert_eq!(value(root.path(), "SELECT body FROM fixture"), "preserved");
        assert_eq!(
            value(
                root.path(),
                "SELECT CAST(application_id AS TEXT) FROM pragma_application_id"
            ),
            original_id
        );
        assert_eq!(
            value(
                root.path(),
                "SELECT CAST(count(*) AS TEXT) FROM sqlite_schema WHERE name='_sqlx_migrations'"
            ),
            "0"
        );
    }
}

#[test]
fn known_empty_ledger_can_recover_an_unapplied_first_migration() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path(), LEDGER);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    assert_eq!(
        value(
            root.path(),
            "SELECT CAST(count(*) AS TEXT) FROM _sqlx_migrations"
        ),
        "48"
    );
}

#[test]
fn malformed_ledger_is_refused_without_repair() {
    let root = tempfile::tempdir().unwrap();
    fixture(
        root.path(),
        "PRAGMA application_id=1413568073;
         CREATE TABLE _sqlx_migrations(version INTEGER PRIMARY KEY);",
    );
    assert!(prepare_database(root.path()).is_err());
    assert_eq!(value(root.path(), "PRAGMA journal_mode"), "delete");
    assert_eq!(
        value(
            root.path(),
            "SELECT CAST(count(*) AS TEXT) FROM pragma_table_info('_sqlx_migrations')"
        ),
        "1"
    );
}

#[test]
fn lookalike_ledger_constraints_are_refused_before_wal() {
    for sql in [
        "CREATE TABLE _sqlx_migrations (
        version BIGINT PRIMARY KEY,
        description TEXT NOT NULL,
        installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
        success BOOLEAN NOT NULL,
        checksum BLOB NOT NULL,
        execution_time BIGINT NOT NULL CHECK(execution_time >= 0)
    );",
        "CREATE TABLE _sqlx_migrations (
        version BIGINT PRIMARYKEY,
        description TEXT NOT NULL,
        installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
        success BOOLEAN NOT NULL,
        checksum BLOB NOT NULL,
        execution_time BIGINT NOT NULL
    );",
        "CREATE TABLE _sqlx_migrations (
        version BIGINT PRIMARY KEY,
        description TEXTNOTNULL,
        installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
        success BOOLEAN NOT NULL,
        checksum BLOB NOT NULL,
        execution_time BIGINT NOT NULL
    );",
    ] {
        let root = tempfile::tempdir().unwrap();
        fixture(root.path(), sql);
        assert!(
            matches!(prepare_database(root.path()), Err(DatabaseError::Integrity)),
            "lookalike ledger was admitted: {sql}"
        );
        assert_eq!(value(root.path(), "PRAGMA journal_mode"), "delete");
        assert_eq!(
            value(
                root.path(),
                "SELECT CAST(count(*) AS TEXT) FROM _sqlx_migrations"
            ),
            "0"
        );
    }
}

#[test]
fn dirty_and_future_history_are_refused_without_repair() {
    for sql in [
        "UPDATE _sqlx_migrations SET success=0 WHERE version=1;",
        "INSERT INTO _sqlx_migrations(version,description,success,checksum,execution_time)
         SELECT 49,'future fixture',1,checksum,0 FROM _sqlx_migrations WHERE version=1;",
    ] {
        let root = tempfile::tempdir().unwrap();
        prepare_database(root.path()).unwrap();
        fixture(root.path(), sql);
        let before = value(
            root.path(),
            "SELECT group_concat(version || ':' || success) FROM _sqlx_migrations ORDER BY version",
        );
        assert!(matches!(
            prepare_database(root.path()),
            Err(DatabaseError::Migration(_))
        ));
        assert_eq!(
            value(
                root.path(),
                "SELECT group_concat(version || ':' || success) FROM _sqlx_migrations ORDER BY version"
            ),
            before
        );
    }
}

#[test]
fn empty_or_triggered_known_history_is_refused() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    fixture(root.path(), "DELETE FROM _sqlx_migrations;");
    assert!(matches!(
        prepare_database(root.path()),
        Err(DatabaseError::Integrity)
    ));
    assert_eq!(
        value(
            root.path(),
            "SELECT CAST(count(*) AS TEXT) FROM _sqlx_migrations"
        ),
        "0"
    );

    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    fixture(
        root.path(),
        "CREATE TRIGGER fixture_trigger AFTER UPDATE ON _sqlx_migrations BEGIN SELECT 1; END;",
    );
    assert!(matches!(
        prepare_database(root.path()),
        Err(DatabaseError::Integrity)
    ));
    assert_eq!(
        value(
            root.path(),
            "SELECT CAST(count(*) AS TEXT) FROM _sqlx_migrations"
        ),
        "48"
    );
}

#[test]
fn zero_identity_with_nonempty_ledger_is_not_stamped() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    fixture(root.path(), "PRAGMA application_id=0;");
    assert!(matches!(
        prepare_database(root.path()),
        Err(DatabaseError::ForeignDatabase)
    ));
    assert_eq!(
        value(
            root.path(),
            "SELECT CAST(application_id AS TEXT) FROM pragma_application_id"
        ),
        "0"
    );
}

#[test]
fn foreign_key_postcheck_failure_closes_and_preserves_fixture_data() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    fixture(
        root.path(),
        "PRAGMA foreign_keys=OFF;
        CREATE TABLE fixture_parent(id INTEGER PRIMARY KEY);
        CREATE TABLE fixture_child(parent_id INTEGER REFERENCES fixture_parent(id));
        INSERT INTO fixture_child VALUES(999);",
    );
    assert!(matches!(
        prepare_database(root.path()),
        Err(DatabaseError::Integrity)
    ));
    assert_eq!(
        value(
            root.path(),
            "SELECT CAST(parent_id AS TEXT) FROM fixture_child"
        ),
        "999"
    );
}

#[test]
fn competing_writer_returns_classified_busy_within_process_deadline() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    // Leave a legitimate pending second migration, rather than a read-only no-op.
    fixture(
        root.path(),
        "DROP TRIGGER feed_calendar_binding_exclusive; DROP TRIGGER opds2_calendar_binding_exclusive; DROP TRIGGER opds12_calendar_binding_exclusive; DROP TRIGGER calendar_source_decision_reserved; DROP TABLE recurring_calendar_source_bindings; DROP TABLE calendar_decisions; DROP TABLE calendar_positions; DROP TABLE calendar_schedule_revisions; DROP TABLE calendar_schedules; DROP TABLE recurring_opds12_pending_charges; DROP TABLE recurring_opds12_pending_modes; DROP TABLE recurring_opds12_pending_links; DROP TABLE recurring_opds12_pending_results; DROP TABLE recurring_opds12_identity_reviews; DROP TABLE recurring_opds12_charges; DROP TABLE recurring_opds12_items; DROP TABLE recurring_opds12_pages; DROP TABLE recurring_opds12_host_cooldowns; DROP TABLE recurring_opds12_cooldowns; DROP TABLE recurring_opds12_cooldown_events; DROP TABLE recurring_opds12_observation_links; DROP TABLE recurring_opds12_observations; DROP TABLE recurring_opds12_dispatch_links; DROP TABLE recurring_opds12_dispatches; DROP TABLE recurring_opds12_attempts; DROP TABLE recurring_opds12_occurrence_links; DROP TABLE recurring_opds12_runs; DROP TABLE recurring_opds12_schedule_bindings; DROP TABLE discovery_opds12_document_heads; DROP TABLE discovery_opds12_document_completions; DROP TABLE discovery_opds12_document_parts; DROP TABLE discovery_opds12_documents; DROP TABLE discovery_opds12_configuration_heads; DROP TABLE discovery_opds12_configurations; DROP TABLE recurring_opds2_identity_reviews; DROP TABLE recurring_opds2_collection_selections; DROP TABLE discovery_opds2_collection_map_completions; DROP TABLE discovery_opds2_collection_members; DROP TABLE discovery_opds2_collection_maps; DROP TABLE recurring_opds2_pending_links; DROP TABLE recurring_opds2_pending_results; DROP TABLE recurring_opds2_observation_links; DROP TABLE recurring_opds2_observations; DROP TABLE recurring_opds2_dispatch_links; DROP TABLE recurring_opds2_dispatches; DROP TABLE recurring_opds2_host_cooldowns; DROP TABLE recurring_opds2_cooldowns; DROP TABLE recurring_opds2_cooldown_events; DROP TABLE recurring_opds2_attempts; DROP TABLE recurring_opds2_runs; DROP TABLE recurring_opds2_occurrence_links; DROP TABLE recurring_opds2_schedule_bindings; DROP TABLE recurring_opds2_charges; DROP TABLE recurring_opds2_items; DROP TABLE recurring_opds2_pages; DROP TABLE recurring_opds2_modes; DROP TABLE discovery_opds2_catalog_heads; DROP TABLE discovery_opds2_catalog_completions; DROP TABLE discovery_opds2_catalog_parts; DROP TABLE discovery_opds2_catalogs; DROP TABLE discovery_opds2_configuration_heads; DROP TABLE discovery_opds2_configurations; DROP TABLE recurring_feed_host_cooldowns; DROP TABLE recurring_feed_cooldowns; DROP TABLE recurring_feed_cooldown_events; DROP TABLE recurring_feed_observation_links; DROP TABLE recurring_feed_observations; DROP TABLE recurring_feed_pending_results; DROP TABLE recurring_feed_attempts; DROP TABLE recurring_feed_runs; DROP TABLE recurring_feed_occurrence_links; DROP TABLE recurring_feed_schedule_bindings; DROP TABLE discovery_feed_configuration_heads; DROP TABLE discovery_feed_configurations; DROP TABLE recurring_source_charges; DROP TABLE recurring_source_items; DROP TABLE recurring_source_pages; DROP TABLE recurring_source_modes; DROP TABLE recurring_item_charges; DROP TABLE recurring_selections; DROP TABLE recurring_identity_heads; DROP TABLE recurring_candidates; DROP TABLE recurring_observations; DROP TABLE recurring_pages; DROP TABLE recurring_cycle_policies; DROP TABLE recurring_interest_revisions; DROP TABLE recurring_interests; DROP TABLE catalogue_source_items; DROP TABLE catalogue_item_identities; DROP TABLE catalogue_items; DROP TABLE discovery_page_entries; DROP TABLE discovery_pages; DROP TABLE discovery_page_heads; DROP TABLE discovery_cycle_sources; DROP TABLE discovery_source_alias_revisions; DROP TABLE discovery_source_aliases; DROP TABLE discovery_sources; DROP TABLE interval_occurrences; DROP TABLE interval_positions; DROP TABLE interval_schedule_revisions; DROP TABLE interval_schedules; DROP TABLE discovery_cycle_items; DROP TABLE discovery_cycles; DROP TABLE profile_revisions_v4; DROP TABLE profile_revisions_v3; DROP TABLE profile_revisions_v2; DROP TABLE profile_revision_headers; DROP TABLE source_cooldown_observations; DROP TABLE source_cooldowns; DROP TABLE source_cooldown_keys; DROP TABLE native_cleanup_confirmations; DROP TABLE native_cleanup_intents; DROP TABLE native_stopped_attempts; DROP TABLE acquisition_results; DROP TABLE acquisition_stages; DROP TABLE assets; DROP TABLE content_locations; DROP TABLE content_blobs; DROP TABLE storage_roots; DROP TABLE acquisition_attempts; DROP TABLE acquisition_inputs; DROP TABLE acquisition_jobs; DROP TABLE acquisition_state; DROP TABLE local_authenticated_sessions; DROP TABLE local_password_credentials; DROP TABLE local_profile_revisions; DROP TABLE authority_provisioning; DROP TABLE authority_grants;
         DROP TABLE authority_libraries; DROP TABLE authority_principals;
         DELETE FROM _sqlx_migrations WHERE version>=2;",
    );
    let mut writer = BootstrapChild::start(root.path(), "hold_write");
    writer.expect("READY");
    let mut contender = BootstrapChild::start(root.path(), "prepare_busy");
    contender.expect("BUSY");
    contender.reap(true);
    writer.finish(false);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
}

#[test]
fn nonregular_database_path_fails_before_open_and_releases() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("state.sqlite3")).unwrap();
    let error = prepare_database(root.path()).unwrap_err();
    assert_eq!(error.to_string(), "database I/O or query failed");
    let _next = StateAuthority::try_acquire(root.path()).unwrap();
    assert!(root.path().join("state.sqlite3").is_dir());
}

#[test]
fn displayed_errors_are_fixed_and_sources_remain_available() {
    let detail = "fixture path, SQL and configuration must not appear";
    for (error, message, source) in [
        (
            DatabaseError::Ownership(OwnershipError::Io(std::io::Error::other(detail))),
            "database ownership failed",
            true,
        ),
        (
            DatabaseError::HostThread(std::io::Error::other(detail)),
            "database owner initialization failed",
            true,
        ),
        (
            DatabaseError::NativeMismatch,
            "database native runtime mismatch",
            false,
        ),
        (
            DatabaseError::ConfigurationMismatch,
            "database connection policy mismatch",
            false,
        ),
        (
            DatabaseError::ForeignDatabase,
            "database belongs to an unknown format",
            false,
        ),
        (
            DatabaseError::Migration(sqlx::migrate::MigrateError::Source(
                std::io::Error::other(detail).into(),
            )),
            "database migration or history check failed",
            true,
        ),
        (
            DatabaseError::Integrity,
            "database integrity check failed",
            false,
        ),
        (
            DatabaseError::Sqlite(sqlx::Error::Io(std::io::Error::other(detail))),
            "database I/O or query failed",
            true,
        ),
        (
            DatabaseError::ShutdownUnconfirmed,
            "database shutdown unconfirmed; process restart required",
            false,
        ),
        (
            DatabaseError::WorkerPanicked,
            "database worker panicked; process restart may be required",
            false,
        ),
    ] {
        assert_eq!(error.to_string(), message);
        assert_eq!(error.source().is_some(), source);
        assert!(!error.to_string().contains(detail));
    }
}

#[test]
fn independent_process_authority_prevents_database_creation() {
    let root = tempfile::tempdir().unwrap();
    let mut child = BootstrapChild::start(root.path(), "hold");
    child.expect("READY");
    let result = prepare_database(&root.path().join("."));
    assert!(matches!(
        result,
        Err(DatabaseError::Ownership(OwnershipError::AlreadyOwned))
    ));
    assert!(!root.path().join("state.sqlite3").exists());
    child.finish(false);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
}

#[test]
fn failed_real_connect_retains_authority_until_process_exit() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("state.sqlite3"), b"not a SQLite database").unwrap();
    let mut child = BootstrapChild::start(root.path(), "failed_open");
    child.expect("RETAINED");
    assert!(child.child.try_wait().unwrap().is_none());
    assert!(matches!(
        StateAuthority::try_acquire(root.path()),
        Err(OwnershipError::AlreadyOwned)
    ));
    child.finish(true);
    let _next = StateAuthority::try_acquire(root.path()).unwrap();
    assert_eq!(
        std::fs::read(root.path().join("state.sqlite3")).unwrap(),
        b"not a SQLite database"
    );
}

#[test]
#[ignore = "IPC entry point explicitly executed by bootstrap parent tests"]
fn bootstrap_child() {
    let root = std::env::var_os("TAVIOLO_BOOTSTRAP_TEST_ROOT").unwrap();
    let mode = std::env::var("TAVIOLO_BOOTSTRAP_TEST_MODE").unwrap();
    if mode == "hold_write" {
        // This fixture deliberately bypasses authority to inject SQLite contention.
        block_on(async {
            let mut connection = SqliteConnectOptions::new()
                .filename(Path::new(&root).join("state.sqlite3"))
                .connect()
                .await
                .unwrap();
            sqlx::query("BEGIN IMMEDIATE")
                .execute(&mut connection)
                .await
                .unwrap();
            println!("READY");
            std::io::stdout().flush().unwrap();
            let mut command = [0_u8; 1];
            std::io::stdin().read_exact(&mut command).unwrap();
            assert_eq!(command, *b"R");
            sqlx::query("ROLLBACK")
                .execute(&mut connection)
                .await
                .unwrap();
            connection.close().await.unwrap();
        });
        return;
    }
    if mode == "prepare_busy" {
        let error = prepare_database(Path::new(&root)).unwrap_err();
        let mut source: &(dyn Error + 'static) = &error;
        let mut busy = false;
        loop {
            if let Some(error) = source.downcast_ref::<sqlx::Error>() {
                busy |= error
                    .as_database_error()
                    .and_then(|error| error.code())
                    .is_some_and(|code| code.parse::<i32>().is_ok_and(|code| code & 255 == 5));
            }
            match source.source() {
                Some(next) => source = next,
                None => break,
            }
        }
        assert!(busy, "expected a classified SQLite busy source: {error:?}");
        let _next = StateAuthority::try_acquire(Path::new(&root)).unwrap();
        println!("BUSY");
        std::io::stdout().flush().unwrap();
        return;
    }
    let _authority = if mode == "hold" {
        let guard = StateAuthority::try_acquire(Path::new(&root)).unwrap();
        println!("READY");
        Some(guard)
    } else {
        assert_eq!(mode, "failed_open");
        let error = prepare_database(Path::new(&root)).unwrap_err();
        assert!(matches!(error, DatabaseError::ShutdownUnconfirmed));
        assert_eq!(
            error.to_string(),
            "database shutdown unconfirmed; process restart required"
        );
        println!("RETAINED");
        None
    };
    std::io::stdout().flush().unwrap();
    let mut command = [0_u8; 1];
    std::io::stdin().read_exact(&mut command).unwrap();
    assert_eq!(command, *b"R");
}

struct BootstrapChild {
    child: Child,
    lines: mpsc::Receiver<String>,
    reader: Option<JoinHandle<()>>,
    reaped: bool,
}

impl BootstrapChild {
    fn start(root: &Path, mode: &str) -> Self {
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "bootstrap_child",
                "--ignored",
                "--nocapture",
                "--quiet",
            ])
            .env("TAVIOLO_BOOTSTRAP_TEST_ROOT", root)
            .env("TAVIOLO_BOOTSTRAP_TEST_MODE", mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let (send, lines) = mpsc::channel();
        let mut fixture = Self {
            child,
            lines,
            reader: None,
            reaped: false,
        };
        let stdout = fixture.child.stdout.take().unwrap();
        fixture.reader = Some(thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                match line {
                    Ok(line) if matches!(line.as_str(), "READY" | "RETAINED" | "BUSY") => {
                        if send.send(line).is_err() {
                            return;
                        }
                    }
                    Ok(_) => {}
                    Err(_) => return,
                }
            }
        }));
        fixture
    }

    fn expect(&self, message: &str) {
        assert_eq!(
            self.lines
                .recv_timeout(DEADLINE)
                .expect("bootstrap child acknowledgement deadline"),
            message
        );
    }

    fn finish(&mut self, kill: bool) {
        if kill {
            self.child.kill().unwrap();
        } else {
            let input = self.child.stdin.as_mut().unwrap();
            input.write_all(b"R").unwrap();
            input.flush().unwrap();
        }
        self.reap(!kill);
    }

    fn reap(&mut self, success: bool) {
        let status = self
            .child
            .wait_timeout(DEADLINE)
            .unwrap()
            .expect("bootstrap child exit deadline");
        self.reaped = true;
        assert_eq!(status.success(), success);
        self.reader.take().unwrap().join().unwrap();
    }
}

impl Drop for BootstrapChild {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}
