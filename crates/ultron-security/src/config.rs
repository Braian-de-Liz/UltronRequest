use serde::{Deserialize, Serialize};

/// Nível de autorização de uma ação (Plano Diretor, 10.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RiskLevel {
    /// Permitido, sem efeito externo.
    #[serde(rename = "L0")]
    L0,
    /// Permitido com auditoria.
    #[serde(rename = "L1")]
    L1,
    /// Aprovação humana.
    #[serde(rename = "L2")]
    L2,
    /// Negado.
    #[serde(rename = "L3")]
    L3,
}

/// Perfil de autonomia (Plano Diretor, 10.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutonomyProfile {
    /// Observa e consulta; não executa ações no computador.
    Observer,
    /// Executa o simples e pede aprovação para o sensível.
    Assisted,
    /// Autonomia ampliada em projetos autorizados, com as restrições globais.
    TrustedProject,
    /// Executa dentro de um ambiente delimitado.
    AutonomousSandbox,
}

/// Regra de uma ferramenta. Sem regra, a ferramenta é negada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolRule {
    pub tool: String,
    pub risk: RiskLevel,
    /// Enviar, publicar, comprar, apagar: exige L2 em qualquer perfil.
    #[serde(default)]
    pub external_effect: bool,
}

/// Política do projeto. A tabela é a única fonte de permissão: não existe
/// "padrão permitido" e não existe campo para desligar a auditoria.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyConfig {
    pub profile: AutonomyProfile,
    #[serde(default)]
    pub rules: Vec<ToolRule>,
}

impl PolicyConfig {
    /// Regra da ferramenta. O nome exato vence; senão vale o curinga de
    /// prefixo mais longo (`mcp__*`), para ferramentas que só existem em
    /// tempo de execução (MCPs do usuário no agente externo).
    pub fn rule(&self, tool: &str) -> Option<&ToolRule> {
        if let Some(rule) = self.rules.iter().find(|rule| rule.tool == tool) {
            return Some(rule);
        }
        self.rules
            .iter()
            .filter_map(|rule| {
                let prefix = rule.tool.strip_suffix('*')?;
                tool.starts_with(prefix).then_some((prefix.len(), rule))
            })
            .max_by_key(|(len, _)| *len)
            .map(|(_, rule)| rule)
    }

    /// Rejeita configuração ambígua em vez de escolher silenciosamente.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let mut seen = std::collections::BTreeSet::new();
        for rule in &self.rules {
            if rule.tool.trim().is_empty() || rule.tool.trim() == "*" {
                return Err(ConfigError::EmptyTool);
            }
            if !seen.insert(rule.tool.as_str()) {
                return Err(ConfigError::DuplicateTool(rule.tool.clone()));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("regra sem nome de ferramenta (curinga total não é aceito)")]
    EmptyTool,
    #[error("ferramenta duplicada na política: {0}")]
    DuplicateTool(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(tool: &str, risk: RiskLevel) -> ToolRule {
        ToolRule {
            tool: tool.to_owned(),
            risk,
            external_effect: false,
        }
    }

    #[test]
    fn nome_exato_vence_o_curinga_e_o_prefixo_mais_longo_vence() {
        let config = PolicyConfig {
            profile: AutonomyProfile::Assisted,
            rules: vec![
                rule("mcp__*", RiskLevel::L2),
                rule("mcp__ultron__*", RiskLevel::L1),
                rule("mcp__ultron__list_windows", RiskLevel::L0),
            ],
        };
        assert_eq!(
            config.rule("mcp__ultron__list_windows").unwrap().risk,
            RiskLevel::L0
        );
        assert_eq!(
            config.rule("mcp__ultron__other").unwrap().risk,
            RiskLevel::L1
        );
        assert_eq!(
            config.rule("mcp__github__create_issue").unwrap().risk,
            RiskLevel::L2
        );
        assert!(config.rule("Bash").is_none());
    }

    #[test]
    fn curinga_total_e_rejeitado() {
        let config = PolicyConfig {
            profile: AutonomyProfile::Assisted,
            rules: vec![rule("*", RiskLevel::L0)],
        };
        assert_eq!(config.validate(), Err(ConfigError::EmptyTool));
    }
}
