-- Per-source live due-run inspection must not scan other sources or native modes.
CREATE INDEX feed_run_source_ready ON recurring_feed_runs(source_id,mode,not_before,id) WHERE phase=0;
CREATE INDEX opds2_run_source_ready ON recurring_opds2_runs(source_id,mode,not_before,id) WHERE phase=0;
CREATE INDEX opds12_run_source_ready ON recurring_opds12_runs(source_id,mode,not_before,id) WHERE phase=0;
