//! # workbench-importer
//!
//! Converte requisições escritas em outros formatos para a estrutura única
//! [`workbench_core::HttpRequest`]. Nada é executado: o texto é apenas
//! interpretado por parsers próprios.
//!
//! Formatos: cURL (Bash, PowerShell e Windows CMD) e HAR 1.2 ([`har`], que tem
//! várias entradas). Novos formatos implementam [`Importer`] (ou, se tiverem várias
//! requisições, seguem o modelo de [`har`]) e reaproveitam [`ImportOutcome`].

pub mod curl;
pub mod export;
pub mod har;
pub mod normalize;

use serde::{Deserialize, Serialize};
use workbench_core::HttpRequest;

/// Um formato de importação.
pub trait Importer {
    /// Nome do formato, para mensagens.
    fn name(&self) -> &'static str;
    fn import(&self, input: &str) -> Result<ImportOutcome, ImportError>;
}

/// Resultado de uma importação: a requisição e tudo o que precisa de atenção.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct ImportOutcome {
    pub request: HttpRequest,
    pub issues: Vec<ImportIssue>,
    /// Variante de sintaxe reconhecida (ex.: "bash", "powershell", "cmd").
    pub dialect: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct ImportIssue {
    pub severity: ImportSeverity,
    /// Opção de origem (ex.: `--digest`), quando houver.
    pub option: Option<String>,
    /// Mensagem em português. Nunca contém valores de senhas ou tokens.
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum ImportSeverity {
    /// Conversão feita com alguma adaptação que o usuário deve conhecer.
    Info,
    /// Algo não pôde ser reproduzido fielmente ou foi ignorado.
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct ImportError {
    pub message: String,
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ImportError {}

impl ImportError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }
}
