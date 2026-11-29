use std::collections::BTreeSet;

/// Escopo de um projeto: quais ferramentas o agente pode ver e chamar.
///
/// A lista é uma permissão explícita. Uma ferramenta fora dela não aparece em
/// `tools/list` e `tools/call` é rejeitado, mesmo que esteja registrada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectScope {
    project: String,
    allowed: BTreeSet<String>,
}

impl ProjectScope {
    pub fn new<S, I>(project: impl Into<String>, allowed: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            project: project.into(),
            allowed: allowed.into_iter().map(Into::into).collect(),
        }
    }

    pub fn project(&self) -> &str {
        &self.project
    }

    pub fn allows(&self, tool: &str) -> bool {
        self.allowed.contains(tool)
    }

    /// Nomes em ordem estável (para respostas determinísticas).
    pub fn allowed_tools(&self) -> impl Iterator<Item = &str> {
        self.allowed.iter().map(String::as_str)
    }

    pub fn allow(mut self, tool: impl Into<String>) -> Self {
        self.allowed.insert(tool.into());
        self
    }
}
