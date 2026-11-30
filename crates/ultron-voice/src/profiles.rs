//! Perfis de voz locais: salvar, carregar, remover e proteção contra envio
//! externo de áudio de referência sem aprovação (TDD.md, Fase 8).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::VoiceError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceProfile {
    pub id: String,
    pub name: String,
    pub language: String,
    pub reference_audio_path: PathBuf,
}

/// Armazenamento local de perfis de voz.
#[derive(Debug, Clone)]
pub struct VoiceProfileStore {
    dir: PathBuf,
}

impl VoiceProfileStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn path_for(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    pub fn save(&self, profile: &VoiceProfile) -> Result<(), VoiceError> {
        fs::create_dir_all(&self.dir)?;
        let raw = serde_json::to_string_pretty(profile)?;
        fs::write(self.path_for(&profile.id), raw)?;
        Ok(())
    }

    pub fn load(&self, id: &str) -> Result<VoiceProfile, VoiceError> {
        let path = self.path_for(id);
        if !path.is_file() {
            return Err(VoiceError::ProfileNotFound(id.to_owned()));
        }
        let raw = fs::read_to_string(path)?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn remove(&self, id: &str) -> Result<(), VoiceError> {
        let path = self.path_for(id);
        if !path.is_file() {
            return Err(VoiceError::ProfileNotFound(id.to_owned()));
        }
        fs::remove_file(path)?;
        Ok(())
    }

    pub fn list(&self) -> Result<Vec<VoiceProfile>, VoiceError> {
        if !self.dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut profiles: Vec<VoiceProfile> = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            let path = entry?.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json") {
                let raw = fs::read_to_string(&path)?;
                profiles.push(serde_json::from_str(&raw)?);
            }
        }
        profiles.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(profiles)
    }
}

/// Gate obrigatório antes de qualquer envio remoto de áudio de referência de um
/// perfil de voz: exige aprovação explícita do usuário.
pub fn authorize_reference_audio_upload(
    profile: &VoiceProfile,
    explicit_user_approval: bool,
) -> Result<&Path, VoiceError> {
    if !explicit_user_approval {
        return Err(VoiceError::RemoteUploadDenied);
    }
    Ok(&profile.reference_audio_path)
}
