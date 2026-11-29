# Graph Report - UltronRequest  (2026-11-29)

## Corpus Check
- cluster-only mode — file stats not available

## Summary
- 337 nodes · 775 edges · 13 communities
- Extraction: 98% EXTRACTED · 2% INFERRED · 0% AMBIGUOUS · INFERRED: 18 edges (avg confidence: 0.85)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `3a9aaf8e`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- Community 0
- Community 1
- Community 2
- Community 3
- Community 4
- Community 5
- Community 6
- Community 7
- Community 8
- Community 9
- Community 10
- Community 11
- Community 12

## God Nodes (most connected - your core abstractions)
1. `StoreError` - 31 edges
2. `CoreError` - 27 edges
3. `Store` - 23 edges
4. `SessionManager` - 21 edges
5. `Event` - 19 edges
6. `Session` - 18 edges
7. `UltronCore` - 17 edges
8. `SessionState` - 17 edges
9. `migrate()` - 16 edges
10. `SessionRecord` - 15 edges

## Surprising Connections (you probably didn't know these)
- `lifecycle_events_are_persisted_in_order_with_session_correlation()` --calls--> `epoch()`  [INFERRED]
  crates/ultron-core/tests/core.rs → crates/ultron-testkit/src/lib.rs
- `migrate()` --references--> `StoreError`  [EXTRACTED]
  crates/ultron-storage/src/migrations.rs → crates/ultron-storage/src/error.rs
- `validate_list()` --references--> `StoreError`  [EXTRACTED]
  crates/ultron-storage/src/migrations.rs → crates/ultron-storage/src/error.rs
- `from_record()` --references--> `SessionRecord`  [EXTRACTED]
  crates/ultron-core/src/manager.rs → crates/ultron-storage/src/records.rs
- `to_record()` --references--> `SessionRecord`  [EXTRACTED]
  crates/ultron-core/src/manager.rs → crates/ultron-storage/src/records.rs

## Import Cycles
- 1-file cycle: `crates/ultron-core/src/session.rs -> crates/ultron-core/src/session.rs`

## Communities (13 total, 0 thin omitted)

### Community 0 - "Community 0"
Cohesion: 0.08
Nodes (22): StoreError, InvalidData, InvalidMigrationList, Io, MigrationChecksumMismatch, Serialization, Sqlite, UnknownMigration (+14 more)

### Community 1 - "Community 1"
Cohesion: 0.08
Nodes (14): CoreConfig, UltronCore, Clock, Ids, Ports, SystemClock, UuidV7Ids, SESSION_COMPLETED (+6 more)

### Community 2 - "Community 2"
Cohesion: 0.07
Nodes (18): command(), InvalidTransition, SessionCommand, .ALL, Complete, Fail, Interrupt, Resume (+10 more)

### Community 3 - "Community 3"
Cohesion: 0.20
Nodes (10): CoreError, InvalidData, InvalidTransition, Io, SessionNotFound, Store, from_record(), SessionManager (+2 more)

### Community 4 - "Community 4"
Cohesion: 0.10
Nodes (10): Buffer, capture(), init(), json_subscriber(), log_lines_are_json_with_structured_fields(), secret_bait_never_reaches_the_log(), BAIT, debug_and_display_are_redacted() (+2 more)

### Community 5 - "Community 5"
Cohesion: 0.19
Nodes (14): dropped_subscriber_does_not_affect_others(), event(), EventBus, panicking_consumer_does_not_bring_down_bus(), publish_without_subscribers_does_not_fail(), recv_returns_closed_after_bus_is_dropped(), RecvError, Closed (+6 more)

### Community 6 - "Community 6"
Cohesion: 0.14
Nodes (13): caused_event_inherits_correlation_and_points_to_cause(), deserialization_without_correlation_id_fails(), EventSource, Core, Provider, SessionManager, System, Ui (+5 more)

### Community 7 - "Community 7"
Cohesion: 0.18
Nodes (6): deterministic_ports(), epoch(), manual_clock_only_moves_when_told(), ManualClock, sequential_ids_are_predictable(), SequentialIds

### Community 8 - "Community 8"
Cohesion: 0.24
Nodes (20): applied_versions(), applies_all_migrations_on_empty_database(), checksum(), checksum_is_sha256_hex(), conn(), database_newer_than_code_is_rejected(), failing_migration_leaves_no_partial_changes(), migrate() (+12 more)

### Community 9 - "Community 9"
Cohesion: 0.23
Nodes (13): active_session_is_interrupted_by_restart_and_can_resume(), concurrent_transitions_on_same_session_apply_once(), event_types(), failure_reason_is_recorded(), Harness, invalid_transition_is_rejected_without_side_effects(), lifecycle_events_are_persisted_in_order_with_session_correlation(), lifecycle_events_are_published_on_the_bus() (+5 more)

### Community 10 - "Community 10"
Cohesion: 0.26
Nodes (13): backup_restores_identical_data(), data_survives_reopen(), duplicate_event_is_stored_once(), event(), event_round_trip_preserves_every_field(), events_are_filtered_by_correlation(), events_are_ordered_by_sequence_not_timestamp(), hundred_parallel_writers_produce_hundred_rows() (+5 more)

### Community 11 - "Community 11"
Cohesion: 0.67
Nodes (4): ultron-core, ultron-events, ultron-storage, ultron-testkit

### Community 12 - "Community 12"
Cohesion: 0.67
Nodes (3): events, events_by_correlation, sessions

## Knowledge Gaps
- **30 isolated node(s):** `InvalidData`, `InvalidMigrationList`, `Io`, `MigrationChecksumMismatch`, `Serialization` (+25 more)
  These have ≤1 connection - possible missing edges. (Counts symbols only; 85 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `Store` connect `Community 0` to `Community 1`, `Community 10`, `Community 3`?**
  _High betweenness centrality (0.140) - this node is a cross-community bridge._
- **What connects `InvalidData`, `InvalidMigrationList`, `Io` to the rest of the system?**
  _30 weakly-connected nodes found - possible missing edges._
- **Should `Community 0` be split into smaller, more focused modules?**
  _Cohesion score 0.07597402597402597 - nodes in this community are weakly interconnected._
- **Why does `Event` connect `Community 5` to `Community 0`, `Community 1`, `Community 3`, `Community 6`, `Community 10`?**
  _High betweenness centrality (0.121) - this node is a cross-community bridge._
- **Should `Community 1` be split into smaller, more focused modules?**
  _Cohesion score 0.08076923076923077 - nodes in this community are weakly interconnected._
- **Why does `StoreError` connect `Community 0` to `Community 8`?**
  _High betweenness centrality (0.079) - this node is a cross-community bridge._
- **Should `Community 2` be split into smaller, more focused modules?**
  _Cohesion score 0.06756756756756757 - nodes in this community are weakly interconnected._