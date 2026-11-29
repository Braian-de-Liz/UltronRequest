//! Segredos que não vazam por `Debug`, `Display` ou serialização
//! (Plano Diretor, seção 10.5; invariante 8 do Policy Engine).

use std::fmt;

/// Valor secreto. Não implementa `Serialize` de propósito. O único acesso
/// ao conteúdo é `expose`, que deixa o uso explícito no código.
#[derive(Clone)]
pub struct Secret<T>(T);

impl<T> Secret<T> {
    pub fn new(value: T) -> Self {
        Self(value)
    }

    pub fn expose(&self) -> &T {
        &self.0
    }
}

impl<T> fmt::Debug for Secret<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([REDACTED])")
    }
}

impl<T> fmt::Display for Secret<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAIT: &str = "sk-ant-ISCA-0123456789";

    #[test]
    fn debug_and_display_are_redacted() {
        let secret = Secret::new(BAIT.to_string());
        assert!(!format!("{secret:?}").contains(BAIT));
        assert!(!format!("{secret}").contains(BAIT));
        assert!(!format!("{:?}", Some(&secret)).contains(BAIT));
        assert_eq!(secret.expose(), BAIT);
    }
}
