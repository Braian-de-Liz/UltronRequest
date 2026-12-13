# Graph Report - UltronRequest  (2026-12-13)

## Corpus Check
- cluster-only mode — file stats not available

## Summary
- 3780 nodes · 9700 edges · 152 communities (132 shown, 20 thin omitted)
- Extraction: 97% EXTRACTED · 3% INFERRED · 0% AMBIGUOUS · INFERRED: 284 edges (avg confidence: 0.84)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `fb7142ea`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- StoreError
- json
- SessionState
- arc
- logging.rs
- bus.rs
- event.rs
- tests/native.rs
- src/acp.rs
- tests/core.rs
- tests/store.rs
- ultron-app
- 0001_init.sql
- sys.rs
- ultron-providers/tests/claude_code.rs
- ProviderResult
- src/voice_setup.rs
- sampling.ts
- fake-claude.rs
- agenda.rs
- path
- ultron-app/src/tools.rs
- UltronApp
- native_os.rs
- UiApprovalGate
- ultron-app/src/procedures.rs
- src/external_mcp.rs
- src/claude_code.rs
- recall.rs
- package.json
- ultron-win/src/lib.rs
- App.tsx
- src/server.rs
- src/app.rs
- useCoreStore.ts
- gateway.rs
- DesktopError
- main.rs
- AppTools
- loopback.rs
- uuid
- tests/acp.rs
- ScriptedAgent
- CoreError
- PolicyRequest
- RecordingAudit
- McpServer
- LlmEvent
- AppConfig
- src/http.rs
- PolicyConfig
- src/voice.rs
- ultron-desktop/src/lib.rs
- types.rs
- PolicyEngine
- src/system.rs
- hwnd
- NativeEngine<A>
- FakeOsOperator
- dto.rs
- invariants.rs
- VoiceError
- stub.rs
- backend.ts
- useDemoStore.ts
- browser.rs
- src/cli_anything.rs
- MemoryError
- disintegrate.ts
- src/memory.rs
- desktop.rs
- ultron-hook.rs
- ultron-core/src/lib.rs
- tauri.conf.json
- tests/chat.rs
- tests/system.rs
- ultron-voice/src/lib.rs
- acp_agents.rs
- tests/server.rs
- ultron-testkit/src/lib.rs
- pathbuf
- tts.rs
- ultron-testkit/src/llm.rs
- ultron-providers/src/lib.rs
- tests/external_mcp.rs
- duration
- tests/voice.rs
- src/native.rs
- windows.rs
- compilerOptions
- serialize
- PttState
- ToolCall
- src/knowledge.rs
- AcpConfig
- AgentEvent
- tests/cli_anything.rs
- timeline.rs
- tts_engine.rs
- tests/memory.rs
- failed
- tests/screen.rs
- live.rs
- VaultIndex
- acp_policy.rs
- .set_tts_engine
- ultron-bridge.rs
- markdown.rs
- tests/http.rs
- find_element
- recorder.ts
- super
- ToolError
- ultron-speak.py
- commands.rs
- ToolOutput
- LlmError
- redact_json
- SentenceStream
- AutonomyProfile
- ultron-mcp/src/tools.rs
- scripts
- Event
- ultron-memory/src/engine.rs
- OwnedHandle
- ultron-mcp/tests/ecosystem.rs
- graphify.rs
- quiet
- default.json
- vault.rs
- deterministic_ports
- Value
- launch.rs
- Repeat

## God Nodes (most connected - your core abstractions)
1. `DesktopError` - 102 edges
2. `UltronApp` - 76 edges
3. `AppTools` - 68 edges
4. `CoreError` - 65 edges
5. `UltronCore` - 52 edges
6. `Store` - 52 edges
7. `PolicyRequest` - 49 edges
8. `MemoryError` - 49 edges
9. `VoiceError` - 45 edges
10. `ProviderResult` - 43 edges

## Surprising Connections (you probably didn't know these)
- `ultron_invoke()` --references--> `UltronApp`  [EXTRACTED]
  apps/desktop/src-tauri/src/main.rs → crates/ultron-app/src/app.rs
- `ultron-desktop-app` --depends_on--> `ultron-app`  [EXTRACTED]
  apps/desktop/src-tauri/Cargo.toml → crates/ultron-app/Cargo.toml
- `delegated_agent_does_not_inherit_ultron_permissions_and_requires_verification()` --calls--> `epoch()`  [INFERRED]
  crates/ultron-core/tests/intelligence.rs → crates/ultron-testkit/src/lib.rs
- `vad_and_stt_ptbr_wer_threshold_empty_noise_and_long_audio()` --calls--> `word_error_rate()`  [INFERRED]
  crates/ultron-voice/tests/voice.rs → crates/ultron-voice/src/stt.rs
- `AgentMonitorPanelProps` --references--> `AuditEvent`  [EXTRACTED]
  apps/desktop/src/components/AgentMonitorPanel.tsx → apps/desktop/src/types/ultron.ts

## Import Cycles
- 1-file cycle: `crates/ultron-app/src/memory.rs -> crates/ultron-app/src/memory.rs`
- 1-file cycle: `crates/ultron-core/src/session.rs -> crates/ultron-core/src/session.rs`
- 2-file cycle: `crates/ultron-voice/src/error.rs -> crates/ultron-voice/src/ptt.rs -> crates/ultron-voice/src/error.rs`
- 2-file cycle: `crates/ultron-testkit/src/lib.rs -> crates/ultron-testkit/src/tools.rs -> crates/ultron-testkit/src/lib.rs`

## Communities (152 total, 20 thin omitted)

### Community 0 - "StoreError"
Cohesion: 0.05
Nodes (53): from_record(), StoreError, InvalidData, InvalidMigrationList, Io, MigrationChecksumMismatch, Serialization, Sqlite (+45 more)

### Community 1 - "json"
Cohesion: 0.12
Nodes (6): CoreConfig, UltronCore, HookIngestor, Ports, EventBus, Store

### Community 2 - "SessionState"
Cohesion: 0.07
Nodes (18): command(), InvalidTransition, SessionCommand, .ALL, Complete, Fail, Interrupt, Resume (+10 more)

### Community 3 - "arc"
Cohesion: 0.26
Nodes (3): SessionManager, to_record(), Session

### Community 4 - "logging.rs"
Cohesion: 0.21
Nodes (6): Buffer, capture(), init(), json_subscriber(), log_lines_are_json_with_structured_fields(), secret_bait_never_reaches_the_log()

### Community 5 - "bus.rs"
Cohesion: 0.37
Nodes (8): dropped_subscriber_does_not_affect_others(), event(), panicking_consumer_does_not_bring_down_bus(), publish_without_subscribers_does_not_fail(), recv_returns_closed_after_bus_is_dropped(), slow_subscriber_does_not_block_producer(), subscriber_receives_published_events_in_order(), topic_subscriber_receives_only_its_topic_in_order()

### Community 6 - "event.rs"
Cohesion: 0.17
Nodes (13): caused_event_inherits_correlation_and_points_to_cause(), deserialization_without_correlation_id_fails(), EventSource, Core, Provider, SessionManager, System, Ui (+5 more)

### Community 7 - "tests/native.rs"
Cohesion: 0.13
Nodes (21): a5_approval_never_unlocks_a_denied_tool(), a5_approved_call_pauses_the_turn_then_executes_exactly_once(), a5_denied_or_unanswered_approval_never_executes(), a6_llm_error_mid_turn_keeps_what_was_streamed(), a7_native_turn_has_a_global_timeout(), a8_next_turn_sees_previous_tool_results_and_system_prompt(), cancellation_leaves_history_consistent(), denied_and_approval_tools_never_execute() (+13 more)

### Community 8 - "src/acp.rs"
Cohesion: 0.08
Nodes (27): deny(), ACP_PROTOCOL_VERSION, AcpPermissionDecision, Allow, Deny, AcpPermissionHandler, AcpPermissionRequest, AcpTransport (+19 more)

### Community 9 - "tests/core.rs"
Cohesion: 0.29
Nodes (13): active_session_is_interrupted_by_restart_and_can_resume(), concurrent_transitions_on_same_session_apply_once(), event_types(), failure_reason_is_recorded(), Harness, invalid_transition_is_rejected_without_side_effects(), lifecycle_events_are_persisted_in_order_with_session_correlation(), lifecycle_events_are_published_on_the_bus() (+5 more)

### Community 10 - "tests/store.rs"
Cohesion: 0.29
Nodes (13): backup_restores_identical_data(), data_survives_reopen(), duplicate_event_is_stored_once(), event(), event_round_trip_preserves_every_field(), events_are_filtered_by_correlation(), events_are_ordered_by_sequence_not_timestamp(), hundred_parallel_writers_produce_hundred_rows() (+5 more)

### Community 11 - "ultron-app"
Cohesion: 0.35
Nodes (13): ultron-app, ultron-core, ultron-desktop, ultron-desktop-app, ultron-events, ultron-mcp, ultron-memory, ultron-providers (+5 more)

### Community 12 - "0001_init.sql"
Cohesion: 0.36
Nodes (6): events, events_by_correlation, sessions, agent_sessions, messages, messages_by_session

### Community 13 - "sys.rs"
Cohesion: 0.01
Nodes (4): collect_window(), FIND_TIMEOUT, INVOKE_TIMEOUT, MAX_CAPTURE_SIDE

### Community 14 - "ultron-providers/tests/claude_code.rs"
Cohesion: 0.06
Nodes (64): acting_on_other_windows_always_requires_approval_even_in_sandbox(), claude_code_own_terminal_follows_the_ultron_profile(), claude_code_runs_in_the_project_with_ultron_hook_and_mcp(), conversations_and_facts_go_to_memory_without_a_vault(), folders_added_in_settings_apply_at_once_and_secrets_stay_protected(), llm_server(), mcp_post(), native_cannot_escape_the_project_root() (+56 more)

### Community 15 - "ProviderResult"
Cohesion: 0.12
Nodes (5): AcpProvider, wait(), AgentCapabilities, AgentProvider, ProviderResult

### Community 16 - "src/voice_setup.rs"
Cohesion: 0.08
Nodes (45): accented_data_folders_move_the_piper_files_to_an_ascii_path(), ascii_dir(), DEFAULT_VOICE, DEFAULT_VOICE_BASE_URL, find_program(), install(), program_dir(), program_names() (+37 more)

### Community 17 - "sampling.ts"
Cohesion: 0.08
Nodes (51): canCreateWebGL(), NeuralCoreScene(), NeuralCoreSceneProps, RibbonSpec, STATE_PALETTE, ACTIVITY_SHAPE, canCreateWebGL2(), COUNT_LABEL (+43 more)

### Community 18 - "fake-claude.rs"
Cohesion: 0.20
Nodes (9): fill_session_id(), find_pretooluse_hook(), handle_pretooluse(), HookCommand, Invocation, main(), run(), run_pretooluse_hook() (+1 more)

### Community 19 - "agenda.rs"
Cohesion: 0.09
Nodes (20): add_local_days(), Agenda, AGENDA_FILE, AgendaItem, AgendaKind, Reminder, Task, cancel_by_short_id() (+12 more)

### Community 20 - "path"
Cohesion: 0.07
Nodes (42): arquivo_de_escopo_e_trocado_inteiro(), build_scope(), pessoal_e_extras_liberados_segredos_e_dados_protegidos(), PROTECTED_IN_HOME, SCOPE_FILE, validate_extra(), write_scope_file(), component_eq() (+34 more)

### Community 21 - "ultron-app/src/tools.rs"
Cohesion: 0.03
Nodes (56): CANCEL_SCHEDULE, CLI_HELP, CLI_HELP_TIMEOUT, CLI_LIST, CLI_RUN, CLI_RUN_TIMEOUT, CLICK_ELEMENT, CLIPBOARD_READ (+48 more)

### Community 22 - "UltronApp"
Cohesion: 0.09
Nodes (7): AppError, Core, Invalid, Io, Native, Unavailable, UltronApp

### Community 23 - "native_os.rs"
Cohesion: 0.08
Nodes (29): ambiguous_window_titles_list_the_candidates(), ATSPI_CLICK, capture_commands(), capture_programs_match_the_display_server(), find_window(), HELPER_TIMEOUT, helpers_that_hang_are_killed(), key_specs_translate_to_xdotool() (+21 more)

### Community 24 - "UiApprovalGate"
Cohesion: 0.08
Nodes (23): ask_human(), constant_time_eq(), emit(), handle(), MAX_BODY, respond(), abandoned_request_is_removed(), Cleanup (+15 more)

### Community 25 - "ultron-app/src/procedures.rs"
Cohesion: 0.09
Nodes (20): is_step(), load(), MAX_OUTPUT, MAX_STEPS, NOT_STEPS, Procedures, PROCEDURES_DIR, ProceduresDto (+12 more)

### Community 26 - "src/external_mcp.rs"
Cohesion: 0.06
Nodes (33): McpServerSettings, acha_a_resposta_no_sse(), CALL_TIMEOUT, connect_one(), CONNECT_TIMEOUT, expand_env(), expande_variaveis_do_ambiente(), EXTERNAL_PREFIX (+25 more)

### Community 27 - "src/claude_code.rs"
Cohesion: 0.09
Nodes (18): event_channel(), CLAUDE_CODE_ID, ClaudeCodeConfig, ClaudeCodeProvider, content_blocks(), default_config_uses_the_official_binary(), drain_stderr(), finish() (+10 more)

### Community 28 - "recall.rs"
Cohesion: 0.06
Nodes (31): clip(), ConversationMemory, DEFAULT_IDLE, extractive(), extractive_summary_lists_requests(), fact_lines(), fact_lines_strip_dates(), facts_context() (+23 more)

### Community 29 - "package.json"
Cohesion: 0.06
Nodes (38): @tauri-apps/api@^2.13.0, devDependencies, global-jsdom@26.0.0, jsdom@^26.0.0, @tauri-apps/cli@^2.5.0, @testing-library/jest-dom@6.9.1, @testing-library/react@^16.2.0, @testing-library/user-event@^14.6.1 (+30 more)

### Community 30 - "ultron-win/src/lib.rs"
Cohesion: 0.07
Nodes (41): best_match(), click_point(), close(), element_choice_prefers_exact_and_visible(), focus(), format_id(), ids_round_trip(), key_vk() (+33 more)

### Community 31 - "App.tsx"
Cohesion: 0.08
Nodes (34): dependencies, lucide-react@^0.475.0, react@^19.0.0, react-dom@^19.0.0, three@^0.174.0, App(), CORE_PROMPTS, DEMO_PROMPTS (+26 more)

### Community 32 - "src/server.rs"
Cohesion: 0.12
Nodes (13): BUILTIN_TOOLS, INVALID_PARAMS, INVALID_REQUEST, MAX_MESSAGE_BYTES, METHOD_NOT_FOUND, PARSE_ERROR, PROTOCOL_VERSION, SUPPORTED_PROTOCOL_VERSIONS (+5 more)

### Community 33 - "src/app.rs"
Cohesion: 0.05
Nodes (23): AcpHandler, AGENDA_IDLE_CHECK, APPROVAL_WAIT_SECS, CHROME_ASK_TOOLS, CHROME_FREE_TOOLS, CHROME_PREFIX, DEFAULT_VAULT_DIR, EVENT_PIPER_DONE (+15 more)

### Community 34 - "useCoreStore.ts"
Cohesion: 0.13
Nodes (36): AgendaPanelProps, NewAgendaItem, REPEATS, KnowledgeGraph3DProps, NewMcpServer, TimelinePanelProps, AgendaItemDto, AppStatusDto (+28 more)

### Community 35 - "gateway.rs"
Cohesion: 0.13
Nodes (17): ActiveTurns, answer(), consulta_passa_e_acao_espera_o_modal_do_ultron(), gateway_tools(), GatewayTool, GatewayTool<A>, o_turno_some_quando_acaba(), perfil_observador_nega_sem_perguntar() (+9 more)

### Community 36 - "DesktopError"
Cohesion: 0.08
Nodes (17): DesktopError, AmbiguousTarget, Failed, InvalidParams, Io, Memory, PolicyBlocked, ReplayDivergence (+9 more)

### Community 37 - "main.rs"
Cohesion: 0.10
Nodes (14): build_tray(), COMPANION_SIZE, EVENT_NAME, find_hook(), FULL_SIZE, main(), main_window(), MINIMIZED_ARG (+6 more)

### Community 38 - "AppTools"
Cohesion: 0.14
Nodes (4): Harness, AppTools, str_field(), string_array()

### Community 39 - "loopback.rs"
Cohesion: 0.21
Nodes (9): constant_time_eq(), handle_connection(), LoopbackError, EmptyToken, Io, NonLoopbackAddress, LoopbackMcpServer, MAX_HTTP_BODY_BYTES (+1 more)

### Community 40 - "uuid"
Cohesion: 0.09
Nodes (12): AuditDecision, Allow, Deny, RequireApproval, AuditEntry, AuditError, AuditSink, JsonlAudit (+4 more)

### Community 41 - "tests/acp.rs"
Cohesion: 0.23
Nodes (21): AgentSession, agente_que_morre_fecha_a_sessao_e_sobe_de_novo(), cancelar_com_aprovacao_pendente_responde_cancelado_ao_agente(), cancelar_encerra_o_turno(), collect(), contract(), fake(), LIMIT (+13 more)

### Community 42 - "ScriptedAgent"
Cohesion: 0.15
Nodes (13): AgentMessage, SessionConfig, config(), die_after_closes_the_channel(), exhausted_script_is_a_protocol_error(), Inner, msg(), replays_turn_events_in_order() (+5 more)

### Community 43 - "CoreError"
Cohesion: 0.10
Nodes (27): ActiveTurn, ActiveTurn<'a>, ChatMessage, ChatService, Inner, LiveSession, RegisteredAgent, Role (+19 more)

### Community 44 - "PolicyRequest"
Cohesion: 0.11
Nodes (10): Approval, ApprovalGrant, ApprovalStore, PolicyDecision, Allow, Deny, RequireApproval, PolicyEngine<A> (+2 more)

### Community 45 - "RecordingAudit"
Cohesion: 0.17
Nodes (4): ManualClockSleeper, RecordingAudit, ScriptedApprovals, ScriptedApprovalsInner

### Community 46 - "McpServer"
Cohesion: 0.15
Nodes (3): ProjectScope, McpServer, Tool

### Community 47 - "LlmEvent"
Cohesion: 0.13
Nodes (25): LlmEvent, Done, Error, TextDelta, ThinkingDelta, ToolUse, LlmResult, StopReason (+17 more)

### Community 48 - "AppConfig"
Cohesion: 0.11
Nodes (20): agentes_acp_por_arquivo_e_por_variavel(), anthropic_key_alone_enables_native_without_storing_the_key(), AntigravitySettings, AppConfig, .FILE_NAME, ClaudeSettings, ConfigError, Parse (+12 more)

### Community 49 - "src/http.rs"
Cohesion: 0.12
Nodes (18): anthropic_body(), anthropic_puts_images_inside_the_tool_result(), debug_never_shows_the_key(), HttpApi, Anthropic, OpenAiCompatible, HttpLlmConfig, HttpLlmProvider (+10 more)

### Community 50 - "PolicyConfig"
Cohesion: 0.07
Nodes (37): DelegationError, AgentFailed, Cancelled, InvalidPolicy, Provider, VerificationFailed, DelegationOutcome, DelegationSpec (+29 more)

### Community 51 - "src/voice.rs"
Cohesion: 0.15
Nodes (16): a_failed_synthesis_is_an_error_not_silence(), CommandTts, detect_tts(), piper_command(), piper_gets_the_sentence_on_stdin_and_the_wav_path_as_a_placeholder(), piper_tts(), script(), speak_blocking() (+8 more)

### Community 52 - "ultron-desktop/src/lib.rs"
Cohesion: 0.12
Nodes (20): capture_with_tools(), base64(), base64_padrao(), bgra_vira_png_reduzido_e_legivel(), downscale(), encode(), entrada_curta_e_recusada(), fit() (+12 more)

### Community 53 - "types.rs"
Cohesion: 0.07
Nodes (29): AGENT_DIED, AGENT_PROCESS_EXITED, AGENT_PROCESS_STARTED, AGENT_SESSION_CREATED, AGENT_SESSION_RESUMED, AGENT_TEXT_DELTA, AGENT_TOOL_COMPLETED, AGENT_TOOL_ROUND (+21 more)

### Community 54 - "PolicyEngine"
Cohesion: 0.21
Nodes (5): NativeConfig, NativeEngine, Sleeper, TokioSleeper, PolicyEngine

### Community 55 - "src/system.rs"
Cohesion: 0.14
Nodes (8): run_env(), which(), describe_volume(), le_o_volume_do_wpctl(), NativeSystemControl, parse_wpctl(), powershell(), unsupported()

### Community 56 - "hwnd"
Cohesion: 0.12
Nodes (34): click_element(), automate_click(), bring_to_front(), click_element(), click_point(), click_screen(), close(), Com (+26 more)

### Community 57 - "NativeEngine<A>"
Cohesion: 0.23
Nodes (9): NativeEngine<A>, NativeError, Cancelled, Core, CycleDetected, Llm, MaxIterationsReached, TimedOut (+1 more)

### Community 58 - "FakeOsOperator"
Cohesion: 0.08
Nodes (7): FakeOsOperator, FakeOsState, OsOperator, ProcessInfo, SystemOsOperator, validate_system_tool_call(), WindowInfo

### Community 59 - "dto.rs"
Cohesion: 0.13
Nodes (16): ApprovalDto, AppStatus, AuditDto, FoldersDto, GrantDto, GraphDto, GraphEdgeDto, GraphNodeDto (+8 more)

### Community 60 - "invariants.rs"
Cohesion: 0.25
Nodes (21): approval_does_not_cross_sessions(), approval_is_bound_to_the_exact_call(), approval_is_not_consumed_by_calls_that_do_not_need_it(), approval_is_single_use_and_expires(), approval_never_turns_a_deny_into_allow(), at(), audit_cannot_be_disabled_by_a_tool(), config() (+13 more)

### Community 61 - "VoiceError"
Cohesion: 0.11
Nodes (18): VoiceError, AmbientVoiceCannotConfirmApproval, AudioTooLong, EmptyAudio, Interrupted, InvalidPttTransition, Io, Json (+10 more)

### Community 62 - "stub.rs"
Cohesion: 0.13
Nodes (25): Chord, list_processes(), Placement, Process, ShowState, Maximize, Minimize, Restore (+17 more)

### Community 63 - "backend.ts"
Cohesion: 0.12
Nodes (16): FakeBackend, ApprovalDto, AuditDto, Backend, bridgeBackend(), bridgeFromEnvironment(), detectBackend(), GraphDto (+8 more)

### Community 64 - "useDemoStore.ts"
Cohesion: 0.14
Nodes (20): bezierPoint(), canCreateWebGL(), KnowledgeGraph3D(), makeGlowTexture(), mulberry32(), SOURCE_COLORS, buildSimulatedResponse(), computeCallHash() (+12 more)

### Community 65 - "browser.rs"
Cohesion: 0.12
Nodes (14): BrowserAction, Click, Delete, Fill, Publish, Purchase, Read, Send (+6 more)

### Community 66 - "src/cli_anything.rs"
Cohesion: 0.15
Nodes (16): argumentos_conferidos(), check_args(), discover(), enabled_by_env(), ENV_SWITCH, harness_name(), interruptor_por_variavel_de_ambiente(), is_executable() (+8 more)

### Community 67 - "MemoryError"
Cohesion: 0.13
Nodes (19): MemoryError, CorruptedGraphFile, EmptyGraphFile, HeadingNotFound, InvalidPath, Io, NoteNotFound, Sqlite (+11 more)

### Community 68 - "disintegrate.ts"
Cohesion: 0.14
Nodes (22): Batch, batches, colorCache, colorString(), disintegrate(), DisintegrateOptions, EMBER, ensureOverlay() (+14 more)

### Community 69 - "src/memory.rs"
Cohesion: 0.10
Nodes (14): now_line(), ClaudeMcpConfig, keywords(), keywords_drop_filler_words(), lock(), McpHandle, open_vault(), SharedVault (+6 more)

### Community 70 - "desktop.rs"
Cohesion: 0.11
Nodes (21): browser_tool_rules(), ActionObjective, DesktopGuiInteraction, FileOperation, ProcessOrApp, StructuredServiceCall, WebInteraction, ActionRung (+13 more)

### Community 71 - "ultron-hook.rs"
Cohesion: 0.15
Nodes (20): APPROVAL_TIMEOUT_ENV, APPROVAL_TOKEN_ENV, APPROVAL_URL_ENV, Args, ask_app(), decide(), DEFAULT_APPROVAL_TIMEOUT_SECS, DEFAULT_TIMEOUT_MS (+12 more)

### Community 72 - "ultron-core/src/lib.rs"
Cohesion: 0.24
Nodes (6): INTERRUPTED_MARKER, interrupted_reply(), Clock, Ids, SystemClock, UuidV7Ids

### Community 73 - "tauri.conf.json"
Cohesion: 0.08
Nodes (23): app, security, windows, build, beforeBuildCommand, beforeDevCommand, devUrl, frontendDist (+15 more)

### Community 74 - "tests/chat.rs"
Cohesion: 0.22
Nodes (19): a6_reported_failure_keeps_the_partial_reply_in_history(), a7_stuck_agent_times_out_cancels_and_keeps_partial_reply(), AGENT, agent_events_are_caused_by_the_user_message_and_carry_provider(), cancel_without_active_turn_is_ok_and_unknown_provider_is_rejected(), cancelled_turn_interrupts_session_and_records_the_event(), closed_session_does_not_accept_messages(), critical_1_agent_dying_mid_turn_interrupts_session_and_next_message_recovers() (+11 more)

### Community 75 - "tests/system.rs"
Cohesion: 0.18
Nodes (7): area_de_transferencia_ida_e_volta(), call(), desfazer_volta_o_conteudo_e_apaga_o_que_era_novo(), energia_so_com_acao_conhecida(), lixeira_dentro_das_pastas_liberadas_e_nunca_a_raiz(), setup(), volume_valida_a_faixa()

### Community 76 - "ultron-voice/src/lib.rs"
Cohesion: 0.13
Nodes (14): CommandStt, decode_wav(), encode_wav(), silence_never_reaches_the_stt_command(), stt_command_receives_the_wav_and_returns_stdout(), wav_roundtrip_and_stereo_downmix(), AudioClip, DEFAULT_MAX_AUDIO_SECS (+6 more)

### Community 77 - "acp_agents.rs"
Cohesion: 0.22
Nodes (10): antigravity_aparece_disponivel_e_conversa_na_pasta_do_projeto(), capacidades_proprias_do_agente_seguem_ligadas_sob_a_politica_do_ultron(), click(), config(), ferramenta_do_ultron_pelo_mcp_vai_para_o_gateway_sem_perguntar_duas_vezes(), o_agente_recebe_a_identidade_e_o_mcp_do_ultron(), sem_o_binario_fica_indisponivel_com_o_motivo(), start() (+2 more)

### Community 78 - "tests/server.rs"
Cohesion: 0.28
Nodes (18): agent_session_status_for_an_unknown_session_is_a_tool_error(), agent_session_status_returns_messages_and_agents(), at(), call(), calling_a_tool_outside_the_scope_is_rejected(), fixture(), initialize_negotiates_a_supported_protocol_version(), invalid_arguments_are_protocol_errors() (+10 more)

### Community 79 - "ultron-testkit/src/lib.rs"
Cohesion: 0.34
Nodes (3): epoch(), manual_clock_only_moves_when_told(), ManualClock

### Community 80 - "pathbuf"
Cohesion: 0.17
Nodes (18): Args, main(), run(), usage(), allowed_tool_returns_allow_and_writes_audit(), approval_required_tool_returns_ask_with_reason(), assisted_config(), denied_tool_returns_deny_with_reason_and_writes_audit() (+10 more)

### Community 81 - "tts.rs"
Cohesion: 0.11
Nodes (9): ABBREVIATIONS, FALLBACK_VOICE, PlaybackReport, RecordingTts, split_sentences(), TtsEngine, TtsPlayer, TtsPlayer<'a, T> (+1 more)

### Community 82 - "ultron-testkit/src/llm.rs"
Cohesion: 0.10
Nodes (10): LlmProvider, ModelCapabilities, SseFixtureProvider, forbid_calls_rejects_and_counts_any_invocation(), replays_scripted_llm_events_and_errors(), req(), ScriptedLlm, ScriptedStep (+2 more)

### Community 83 - "ultron-providers/src/lib.rs"
Cohesion: 0.12
Nodes (13): def(), llm_event_channel(), LlmEventSender, LlmEventStream, LlmImage, LlmMessage, LlmRole, Assistant (+5 more)

### Community 84 - "tests/external_mcp.rs"
Cohesion: 0.18
Nodes (10): configuracoes_adicionam_e_mostram_os_servidores(), ferramentas_do_servidor_stdio_entram_com_politica_restritiva(), http_server(), servidor_http_com_token_em_json_e_sse(), stdio_server(), a_tampered_model_is_rejected(), config(), downloads_the_model_finds_the_program_and_turns_listening_on() (+2 more)

### Community 85 - "duration"
Cohesion: 0.21
Nodes (4): at(), binary_serves_stdio_and_denies_tools_by_default(), seed(), tool_names()

### Community 86 - "tests/voice.rs"
Cohesion: 0.21
Nodes (10): confirm_l2_approval_by_voice(), route_voice_command(), VoiceCommandOutcome, critical_11_voice_commands_use_policy_engine_and_ambient_voice_never_confirms_l2(), vad_and_stt_ptbr_wer_threshold_empty_noise_and_long_audio(), voice_cannot_confirm_a_call_that_was_never_asked_for(), voice_confirmation_is_single_use(), voice_confirmation_never_unlocks_denied_actions() (+2 more)

### Community 87 - "src/native.rs"
Cohesion: 0.15
Nodes (5): MAX_HISTORY_TOOL_BYTES, ToolRound, ToolRoundResult, truncate_utf8(), wait_cancelled()

### Community 88 - "windows.rs"
Cohesion: 0.12
Nodes (7): ErrorKind, Blocked, Failed, NotFound, Unsupported, janela_do_proprio_processo_e_recusada_sem_agir(), own_hidden_window()

### Community 89 - "compilerOptions"
Cohesion: 0.11
Nodes (18): compilerOptions, allowImportingTsExtensions, isolatedModules, jsx, lib, module, moduleDetection, moduleResolution (+10 more)

### Community 90 - "serialize"
Cohesion: 0.14
Nodes (9): HookEvent, Notification, PostToolUse, PreToolUse, SessionEnd, SessionStart, Stop, parse_hook_payload() (+1 more)

### Community 91 - "PttState"
Cohesion: 0.14
Nodes (10): PttEvent, Cancel, Press, Release, TranscriptionFinished, PttState, Idle, Recording (+2 more)

### Community 92 - "ToolCall"
Cohesion: 0.16
Nodes (9): collect_paths(), PATH_KEYS, RequestError, Empty, InvalidRoot, NotAnObject, Path, to_hex() (+1 more)

### Community 93 - "src/knowledge.rs"
Cohesion: 0.22
Nodes (6): ConsolidationRecord, InboxProposal, sanitize_slug(), ULTRON_OWNED_DIRS, VaultWriter, yaml_quote()

### Community 94 - "AcpConfig"
Cohesion: 0.11
Nodes (7): AcpConfig, AcpMcpServer, AcpStdioServer, ProviderMode, Connected, Managed, Observed

### Community 95 - "AgentEvent"
Cohesion: 0.09
Nodes (21): AgentEvent, Cancelled, Failed, TextDelta, ToolCompleted, ToolStarted, TurnCompleted, AgentEventSender (+13 more)

### Community 96 - "tests/cli_anything.rs"
Cohesion: 0.13
Nodes (16): default_tool_rules(), opening_and_reversible_file_changes_skip_approval_but_acting_elsewhere_does_not(), ajuda_lista_e_recusas(), call(), codigo_de_saida_e_stderr_chegam_ao_modelo(), decide(), descobre_so_executaveis_com_o_prefixo_e_o_primeiro_do_path_vence(), ECHO_ARGS (+8 more)

### Community 98 - "timeline.rs"
Cohesion: 0.23
Nodes (13): build(), clip(), ev(), EVENT_MEMORY_SAVED, MAX_ENTRIES, provider_of(), target(), tells_the_day_in_plain_words() (+5 more)

### Community 99 - "tts_engine.rs"
Cohesion: 0.27
Nodes (12): a_saved_piper_choice_comes_back_on_the_next_start(), an_explicit_tts_command_wins_and_blocks_the_switch(), choosing_piper_when_installed_switches_now_and_is_remembered(), config(), Env, env(), fake_piper_install(), invoke() (+4 more)

### Community 100 - "tests/memory.rs"
Cohesion: 0.18
Nodes (13): external_edit_during_indexing_converges_to_final_version(), incremental_create_edit_move_delete_reflects_in_fts5(), indexing_and_querying_performance_within_budget(), natural_language_search_and_notes_by_title_still_find_the_vault(), op_strategy(), search_handles_ptbr_accents_case_and_fts5_special_characters_with_stable_order(), vault_outline_and_vault_read_enforce_size_limits(), VaultOp (+5 more)

### Community 101 - "failed"
Cohesion: 0.23
Nodes (9): Capture, capture_screen(), capture_window(), Canvas, capture_screen(), capture_window(), check_size(), failed() (+1 more)

### Community 102 - "tests/screen.rs"
Cohesion: 0.50
Nodes (5): call(), captura_da_tela_vem_como_png_para_o_modelo(), clique_usa_coordenadas_da_captura_reduzida(), sem_captura_as_coordenadas_sao_da_janela(), setup()

### Community 103 - "live.rs"
Cohesion: 0.60
Nodes (4): NATIVE_ID, claude_code_real_cli_answers_inside_the_project_with_ultron_hook(), native_real_model_reads_a_file_with_a_tool_and_answers(), project_with_marker()

### Community 104 - "VaultIndex"
Cohesion: 0.18
Nodes (4): MemoryEngine, truncate_chars(), VaultExcerpt, VaultIndex

### Community 105 - "acp_policy.rs"
Cohesion: 0.16
Nodes (10): ACP_KINDS, acp_tool(), acp_tool_rules(), AcpPolicy, AcpPolicy<A>, capacidades_proprias_do_agente_seguem_a_politica_do_ultron(), chamadas_ao_mcp_do_ultron_sao_reconhecidas_sem_brecha_para_terminal(), is_ultron_tool_call() (+2 more)

### Community 107 - "ultron-bridge.rs"
Cohesion: 0.32
Nodes (11): constant_time_eq(), cors(), handle(), main(), MAX_BODY, parse_args(), read_request(), Request (+3 more)

### Community 108 - "markdown.rs"
Cohesion: 0.42
Nodes (8): content_hash(), extract_wikilinks(), Frontmatter, parse_frontmatter(), parse_heading_line(), parse_inline_list(), parse_markdown(), unquote()

### Community 109 - "tests/http.rs"
Cohesion: 0.31
Nodes (10): ANTHROPIC_SSE, anthropic_streams_text_and_tool_use_from_fragmented_chunks(), Captured, collect(), http_errors_become_typed_errors(), openai_compatible_streams_and_sends_tool_history(), request_with_history(), serve_once() (+2 more)

### Community 110 - "find_element"
Cohesion: 0.33
Nodes (3): element_name(), find_element(), pattern()

### Community 111 - "recorder.ts"
Cohesion: 0.18
Nodes (4): ListenOptions, Recording, startRecording(), VoiceActivity

### Community 112 - "super"
Cohesion: 0.22
Nodes (4): BAIT, debug_and_display_are_redacted(), Secret, Secret<T>

### Community 113 - "ToolError"
Cohesion: 0.33
Nodes (6): parse_args(), ToolError, Failed, InvalidArguments, NotFound, ToolOutput

### Community 114 - "ultron-speak.py"
Cohesion: 0.14
Nodes (5): walk(), main(), play(), synthesize(), system_voice()

### Community 115 - "commands.rs"
Cohesion: 0.35
Nodes (7): parse_profile(), arg(), base64_decodes_with_and_without_padding(), COMMANDS, decode_base64(), invoke(), to_value()

### Community 116 - "ToolOutput"
Cohesion: 0.22
Nodes (4): ToolExecution, ToolOutput, ToolRuntime, FakeTools

### Community 117 - "LlmError"
Cohesion: 0.20
Nodes (9): LlmError, ContextLengthExceeded, EmptyResponse, InvalidToolJson, Protocol, RateLimited, ServerError, StreamTruncated (+1 more)

### Community 118 - "redact_json"
Cohesion: 0.27
Nodes (6): is_sensitive_key(), redact_bearer(), redact_json(), redact_sk(), redact_text(), SENSITIVE_KEYS

### Community 119 - "SentenceStream"
Cohesion: 0.33
Nodes (4): findBoundary(), SentenceStream, speakable(), wakeCommand()

### Community 120 - "AutonomyProfile"
Cohesion: 0.13
Nodes (10): claude_tool_rules(), grantable_tools(), hook_protocol(), piper_base(), profile_str(), write_claude_policy(), browsing_and_clicking_in_chrome_do_not_ask(), other_user_mcps_keep_the_modal() (+2 more)

### Community 121 - "ultron-mcp/src/tools.rs"
Cohesion: 0.22
Nodes (6): AgentSessionStatusArgs, AgentSessionStatusOutput, AgentSummary, ProjectContextArgs, ProjectContextOutput, SessionSummary

### Community 122 - "scripts"
Cohesion: 0.22
Nodes (9): scripts, build, dev, installer, installer:windows, preview, tauri, test (+1 more)

### Community 123 - "Event"
Cohesion: 0.31
Nodes (5): RecvError, Closed, Lagged, Subscriber, Event

### Community 124 - "ultron-memory/src/engine.rs"
Cohesion: 0.36
Nodes (5): ContextItem, ContextResult, ContextSource, Operational, Vault

### Community 125 - "OwnedHandle"
Cohesion: 0.29
Nodes (5): elevated(), open_process(), OwnedHandle, process_name(), take_com_string()

### Community 127 - "graphify.rs"
Cohesion: 0.27
Nodes (5): GraphifyImportStats, GraphNeighbor, import_graphify_json(), query_graph_neighbors(), SUPPORTED_VERSIONS

### Community 128 - "quiet"
Cohesion: 0.29
Nodes (6): drain(), kill_tree(), run(), kill_tree(), own_group(), quiet()

### Community 129 - "default.json"
Cohesion: 0.33
Nodes (5): description, identifier, permissions, $schema, windows

### Community 130 - "vault.rs"
Cohesion: 0.21
Nodes (10): ParsedHeading, ParsedNote, escape_fts5_query(), escape_fts5_query_any(), IndexSnapshot, NoteLinks, NoteSummary, SCHEMA_SQL (+2 more)

### Community 136 - "deterministic_ports"
Cohesion: 0.22
Nodes (6): hook_ingestor_converts_each_hook_type_and_discards_malformed_payloads(), process_observer_emits_started_and_exited_events_for_real_child(), critical_2_inaccessible_vault_still_returns_sqlite_sessions_and_events(), deterministic_ports(), sequential_ids_are_predictable(), SequentialIds

### Community 137 - "Value"
Cohesion: 0.36
Nodes (4): error(), success(), tool_failure(), write_response()

### Community 138 - "launch.rs"
Cohesion: 0.36
Nodes (8): atalho_npm_de_binario_nativo_roda_o_exe(), atalho_npm_de_script_vira_node_com_o_script(), command_for(), is_batch(), launch_target(), NPM_JS_SHIM, npm_shim_target(), outros_executaveis_e_cmd_desconhecido_ficam_como_estao()

### Community 139 - "Repeat"
Cohesion: 0.25
Nodes (6): Repeat, Daily, Hourly, Never, Weekdays, Weekly

## Knowledge Gaps
- **219 isolated node(s):** `InvalidData`, `InvalidMigrationList`, `Io`, `MigrationChecksumMismatch`, `Serialization` (+214 more)
  These have ≤1 connection - possible missing edges. (Counts symbols only; 1013 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **20 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `UltronApp` connect `UltronApp` to `src/app.rs`, `tts_engine.rs`, `main.rs`, `live.rs`, `dto.rs`, `.set_tts_engine`, `ultron-bridge.rs`, `acp_agents.rs`, `ultron-providers/tests/claude_code.rs`, `commands.rs`, `tests/external_mcp.rs`, `AutonomyProfile`, `Event`?**
  _High betweenness centrality (0.039) - this node is a cross-community bridge._
- **What connects `InvalidData`, `InvalidMigrationList`, `Io` to the rest of the system?**
  _219 weakly-connected nodes found - possible missing edges._
- **Should `StoreError` be split into smaller, more focused modules?**
  _Cohesion score 0.053763440860215055 - nodes in this community are weakly interconnected._
- **Why does `CoreError` connect `CoreError` to `StoreError`, `src/app.rs`, `json`, `SessionState`, `arc`, `ultron-core/src/lib.rs`, `tests/core.rs`, `tests/chat.rs`, `ultron-providers/tests/claude_code.rs`, `ProviderResult`, `UltronApp`, `src/native.rs`, `NativeEngine<A>`, `serialize`, `AgentEvent`?**
  _High betweenness centrality (0.028) - this node is a cross-community bridge._
- **Should `json` be split into smaller, more focused modules?**
  _Cohesion score 0.12315270935960591 - nodes in this community are weakly interconnected._
- **Why does `AppTools` connect `AppTools` to `tests/cli_anything.rs`, `src/app.rs`, `gateway.rs`, `.fmt`, `DesktopError`, `FakeOsOperator`, `tests/screen.rs`, `VaultIndex`, `tests/system.rs`, `agenda.rs`, `ultron-providers/src/lib.rs`, `ultron-app/src/tools.rs`, `path`, `ToolOutput`, `tests/external_mcp.rs`, `ultron-app/src/procedures.rs`, `src/external_mcp.rs`, `recall.rs`?**
  _High betweenness centrality (0.022) - this node is a cross-community bridge._
- **Should `SessionState` be split into smaller, more focused modules?**
  _Cohesion score 0.06984126984126984 - nodes in this community are weakly interconnected._