//! Testes da Fase 8 — Voice Interface (TDD.md, linhas 205–212).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;

use chrono::{Duration, TimeZone, Utc};
use serde_json::json;
use tempfile::TempDir;
use ultron_security::{
    AutonomyProfile, JsonlAudit, PolicyConfig, PolicyDecision, PolicyEngine, PolicyRequest,
    RiskLevel, ToolCall, ToolRule,
};
use ultron_voice::{
    AudioClip, FALLBACK_VOICE, PttEvent, PttState, PushToTalk, RecordingTts, ScriptedStt,
    SttEngine, TtsPlayer, VoiceError, VoiceProfile, VoiceProfileStore,
    authorize_reference_audio_upload, confirm_l2_approval_by_voice, route_voice_command,
    word_error_rate,
};
use uuid::Uuid;

#[test]
fn push_to_talk_state_machine_transitions_and_rejects_invalid_events() {
    let mut ptt = PushToTalk::new();
    assert_eq!(ptt.state(), PttState::Idle);

    // Transições válidas: Idle -> Recording -> Transcribing -> Idle
    assert_eq!(ptt.apply(PttEvent::Press).unwrap(), PttState::Recording);
    assert_eq!(
        ptt.apply(PttEvent::Release).unwrap(),
        PttState::Transcribing
    );
    assert_eq!(
        ptt.apply(PttEvent::TranscriptionFinished).unwrap(),
        PttState::Idle
    );

    // Cancelamento durante gravação e durante transcrição volta para Idle
    ptt.apply(PttEvent::Press).unwrap();
    assert_eq!(ptt.apply(PttEvent::Cancel).unwrap(), PttState::Idle);

    ptt.apply(PttEvent::Press).unwrap();
    ptt.apply(PttEvent::Release).unwrap();
    assert_eq!(ptt.apply(PttEvent::Cancel).unwrap(), PttState::Idle);

    // Transições inválidas são rejeitadas sem corromper o estado
    assert!(matches!(
        ptt.apply(PttEvent::Release).unwrap_err(),
        VoiceError::InvalidPttTransition {
            from: PttState::Idle,
            event: PttEvent::Release
        }
    ));
    assert_eq!(ptt.state(), PttState::Idle);
}

#[test]
fn vad_and_stt_ptbr_wer_threshold_empty_noise_and_long_audio() {
    let stt = ScriptedStt::new();
    stt.push_transcript("abrir projeto ultron e rodar os testes");

    let valid_speech = AudioClip::speech(16_000, 1_500, 4_000);
    let transcript = stt.transcribe(&valid_speech).unwrap();
    let reference = "abrir projeto ultron e rodar os testes.";
    assert!(
        word_error_rate(reference, &transcript) <= 0.10,
        "WER em PT-BR acima do limite"
    );

    // Áudio vazio
    let empty = AudioClip {
        samples: Vec::new(),
        sample_rate_hz: 16_000,
        is_ambient: false,
    };
    assert!(matches!(
        stt.transcribe(&empty).unwrap_err(),
        VoiceError::EmptyAudio
    ));

    // Apenas ruído de fundo (amplitude abaixo do limiar VAD)
    let noise = AudioClip::speech(16_000, 1_000, 50);
    assert!(matches!(
        stt.transcribe(&noise).unwrap_err(),
        VoiceError::NoiseOnly
    ));

    // Áudio longo demais (> 60s)
    let long = AudioClip::speech(16_000, 65_000, 3_000);
    assert!(matches!(
        stt.transcribe(&long).unwrap_err(),
        VoiceError::AudioTooLong { max_secs: 60 }
    ));
}

#[test]
fn critical_11_voice_commands_use_policy_engine_and_ambient_voice_never_confirms_l2() {
    let dir = TempDir::new().unwrap();
    let now = Utc.with_ymd_and_hms(2026, 11, 29, 23, 0, 0).unwrap();
    let session = Uuid::from_u128(0x8888);

    let stt = ScriptedStt::new();
    stt.push_transcript("apagar arquivo de configuração");

    let mut ambient_clip = AudioClip::speech(16_000, 1_000, 4_000);
    ambient_clip.is_ambient = true;

    let mut policy = PolicyEngine::new(
        PolicyConfig {
            profile: AutonomyProfile::Assisted,
            rules: vec![ToolRule {
                tool: "fs.delete".to_owned(),
                risk: RiskLevel::L2,
                external_effect: true,
            }],
        },
        JsonlAudit::new(Vec::new()),
    );

    let call = ToolCall {
        session_id: session,
        provider_id: "voice".to_owned(),
        project: "ultron".to_owned(),
        tool: "fs.delete".to_owned(),
        input: json!({ "file_path": "config.json" }),
        root: dir.path().to_path_buf(),
    };
    let outcome = route_voice_command(&stt, &mut policy, &ambient_clip, call, now).unwrap();

    assert!(outcome.from_ambient_audio);
    assert!(matches!(
        outcome.decision,
        PolicyDecision::RequireApproval { .. }
    ));

    let request = PolicyRequest::parse(ToolCall {
        session_id: session,
        provider_id: "voice".to_owned(),
        project: "ultron".to_owned(),
        tool: "fs.delete".to_owned(),
        input: json!({ "file_path": "config.json" }),
        root: dir.path().to_path_buf(),
    })
    .unwrap();

    // Cenário Crítico 11: áudio ambiente JAMAIS pode confirmar ação L2+
    let err = confirm_l2_approval_by_voice(
        &mut policy,
        &request,
        Uuid::from_u128(1),
        true,
        now,
        Duration::seconds(60),
    )
    .unwrap_err();
    assert!(matches!(err, VoiceError::AmbientVoiceCannotConfirmApproval));
    assert!(matches!(
        policy.decide(&request, now),
        PolicyDecision::RequireApproval { .. }
    ));

    // Aprovação explícita (não ambiente) libera a chamada exata
    confirm_l2_approval_by_voice(
        &mut policy,
        &request,
        Uuid::from_u128(2),
        false,
        now,
        Duration::seconds(60),
    )
    .unwrap();
    assert!(policy.decide(&request, now).is_allowed());
}

fn voice_policy(profile: AutonomyProfile) -> PolicyEngine<JsonlAudit<Vec<u8>>> {
    PolicyEngine::new(
        PolicyConfig {
            profile,
            rules: vec![
                ToolRule {
                    tool: "fs.delete".to_owned(),
                    risk: RiskLevel::L2,
                    external_effect: true,
                },
                ToolRule {
                    tool: "shell.rm_rf".to_owned(),
                    risk: RiskLevel::L3,
                    external_effect: true,
                },
            ],
        },
        JsonlAudit::new(Vec::new()),
    )
}

fn voice_request(root: &std::path::Path, tool: &str) -> PolicyRequest {
    PolicyRequest::parse(ToolCall {
        session_id: Uuid::from_u128(0x9999),
        provider_id: "voice".to_owned(),
        project: "ultron".to_owned(),
        tool: tool.to_owned(),
        input: json!({ "file_path": "config.json" }),
        root: root.to_path_buf(),
    })
    .unwrap()
}

#[test]
fn voice_cannot_confirm_a_call_that_was_never_asked_for() {
    let dir = TempDir::new().unwrap();
    let now = Utc.with_ymd_and_hms(2026, 11, 30, 12, 0, 0).unwrap();
    let mut policy = voice_policy(AutonomyProfile::Assisted);
    let request = voice_request(dir.path(), "fs.delete");

    // Nenhuma decisão foi tomada ainda: não há o que confirmar.
    let err = confirm_l2_approval_by_voice(
        &mut policy,
        &request,
        Uuid::from_u128(1),
        false,
        now,
        Duration::seconds(60),
    )
    .unwrap_err();
    assert!(matches!(err, VoiceError::NoPendingApproval));
    assert!(matches!(
        policy.decide(&request, now),
        PolicyDecision::RequireApproval { .. }
    ));
}

#[test]
fn voice_confirmation_never_unlocks_denied_actions() {
    let dir = TempDir::new().unwrap();
    let now = Utc.with_ymd_and_hms(2026, 11, 30, 12, 0, 0).unwrap();
    let cases = [
        (AutonomyProfile::Assisted, "shell.rm_rf"),
        (AutonomyProfile::Assisted, "sem_regra"),
        (AutonomyProfile::Observer, "fs.delete"),
    ];
    for (profile, tool) in cases {
        let mut policy = voice_policy(profile);
        let request = voice_request(dir.path(), tool);
        assert!(
            matches!(policy.decide(&request, now), PolicyDecision::Deny { .. }),
            "{profile:?}/{tool}"
        );

        let err = confirm_l2_approval_by_voice(
            &mut policy,
            &request,
            Uuid::from_u128(1),
            false,
            now,
            Duration::seconds(60),
        )
        .unwrap_err();
        assert!(
            matches!(err, VoiceError::NoPendingApproval),
            "{profile:?}/{tool}"
        );
        assert!(
            matches!(policy.decide(&request, now), PolicyDecision::Deny { .. }),
            "{profile:?}/{tool}"
        );
    }
}

#[test]
fn voice_confirmation_is_single_use() {
    let dir = TempDir::new().unwrap();
    let now = Utc.with_ymd_and_hms(2026, 11, 30, 12, 0, 0).unwrap();
    let mut policy = voice_policy(AutonomyProfile::Assisted);
    let request = voice_request(dir.path(), "fs.delete");

    assert!(matches!(
        policy.decide(&request, now),
        PolicyDecision::RequireApproval { .. }
    ));
    confirm_l2_approval_by_voice(
        &mut policy,
        &request,
        Uuid::from_u128(1),
        false,
        now,
        Duration::seconds(60),
    )
    .unwrap();
    assert!(policy.decide(&request, now).is_allowed());

    // Depois de usada, a chamada volta a exigir aprovação e precisa ser pedida
    // de novo antes de a voz poder confirmá-la.
    let err = confirm_l2_approval_by_voice(
        &mut policy,
        &request,
        Uuid::from_u128(2),
        false,
        now,
        Duration::seconds(60),
    )
    .unwrap_err();
    assert!(matches!(err, VoiceError::NoPendingApproval));
    assert!(matches!(
        policy.decide(&request, now),
        PolicyDecision::RequireApproval { .. }
    ));
}

#[test]
fn tts_plays_sentence_by_sentence_supports_barge_in_and_fallback() {
    let tts = RecordingTts::new();
    let player = TtsPlayer::new(&tts, "ultron-ptbr");

    // 1. Reprodução por sentença + barge-in após a primeira sentença
    let report = player
        .speak_with_hook(
            "Primeira frase concluída. Segunda frase interrompida! Terceira frase nunca falada.",
            |idx, p| {
                if idx == 0 {
                    p.barge_in();
                }
            },
        )
        .unwrap();
    assert_eq!(report.sentences_spoken, 1);
    assert!(report.interrupted);
    assert!(!report.used_fallback);

    // 2. Voz preferida indisponível -> cai para fallback sem travar
    let tts2 = RecordingTts::new();
    tts2.mark_unavailable("voice-studio-offline");
    let player2 = TtsPlayer::new(&tts2, "voice-studio-offline");
    let report2 = player2.speak("Olá. Tudo certo!").unwrap();
    assert_eq!(report2.sentences_spoken, 2);
    assert!(report2.used_fallback);
    assert!(!report2.interrupted);
    assert!(tts2.spoken().iter().all(|(v, _)| v == FALLBACK_VOICE));
}

#[test]
fn voice_profiles_crud_and_remote_upload_requires_explicit_approval() {
    let dir = TempDir::new().unwrap();
    let store = VoiceProfileStore::new(dir.path().join("profiles"));
    let profile = VoiceProfile {
        id: "braian-ptbr".to_owned(),
        name: "Braian PT-BR".to_owned(),
        language: "pt-BR".to_owned(),
        reference_audio_path: PathBuf::from("fixtures/audio/ref.wav"),
    };

    // Salvar e carregar
    store.save(&profile).unwrap();
    assert_eq!(store.load("braian-ptbr").unwrap(), profile);
    assert_eq!(store.list().unwrap().len(), 1);

    // Envio remoto do áudio de referência é negado sem aprovação explícita
    assert!(matches!(
        authorize_reference_audio_upload(&profile, false).unwrap_err(),
        VoiceError::RemoteUploadDenied
    ));
    assert_eq!(
        authorize_reference_audio_upload(&profile, true).unwrap(),
        profile.reference_audio_path.as_path()
    );

    // Remover
    store.remove("braian-ptbr").unwrap();
    assert!(matches!(
        store.load("braian-ptbr").unwrap_err(),
        VoiceError::ProfileNotFound(_)
    ));
}

#[test]
fn m7_sentence_split_keeps_files_numbers_and_abbreviations_whole() {
    use ultron_voice::split_sentences;
    assert_eq!(
        split_sentences("Pronto: criei notas/plano.md com o plano. Quer revisar?"),
        vec!["Pronto: criei notas/plano.md com o plano.", "Quer revisar?"]
    );
    assert_eq!(
        split_sentences("Transfira R$ 1.500,00 hoje. Veja em github.com/ultron."),
        vec!["Transfira R$ 1.500,00 hoje.", "Veja em github.com/ultron."]
    );
    assert_eq!(
        split_sentences("O Dr. Silva chegou. Abra o main.rs agora!"),
        vec!["O Dr. Silva chegou.", "Abra o main.rs agora!"]
    );
    assert_eq!(
        split_sentences("Espera... Olá!!! Tudo bem?"),
        vec!["Espera...", "Olá!!!", "Tudo bem?"]
    );
    assert_eq!(
        split_sentences("versão 2.0 lançada"),
        vec!["versão 2.0 lançada"]
    );
    assert!(split_sentences("...").is_empty());
}
