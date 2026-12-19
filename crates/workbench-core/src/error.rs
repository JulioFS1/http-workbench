//! Taxonomia de erros de execução (RNF05).
//!
//! Erros de transporte são distintos de respostas HTTP de erro: um 500 é uma
//! [`crate::HttpResponse`], enquanto uma conexão recusada é um [`ExecutionError`].

use serde::{Deserialize, Serialize};
use std::fmt;

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// A requisição é inválida e nem foi enviada.
    Validation,
    /// Falha ao ler um arquivo local (upload, certificado).
    LocalFile,
    Dns,
    Connection,
    Tls,
    Proxy,
    Timeout,
    /// Violação de protocolo (resposta malformada, erro HTTP/2...).
    Protocol,
    /// Falha ao receber o corpo da resposta.
    Receive,
    /// Limite de redirecionamentos excedido ou redirecionamento inválido.
    Redirect,
    Cancelled,
    /// Recurso não suportado pelo motor HTTP atual.
    Unsupported,
    /// Falha ao obter credenciais (OAuth 2.0: endpoint de token ou autorização).
    Authentication,
    Internal,
}

impl ErrorKind {
    pub fn title(self) -> &'static str {
        match self {
            ErrorKind::Validation => "Erro de validação da requisição",
            ErrorKind::LocalFile => "Erro ao ler arquivo local",
            ErrorKind::Dns => "Erro de resolução DNS",
            ErrorKind::Connection => "Erro de conexão",
            ErrorKind::Tls => "Erro de certificado / TLS",
            ErrorKind::Authentication => "Falha de autenticação",
            ErrorKind::Proxy => "Erro de proxy",
            ErrorKind::Timeout => "Tempo esgotado",
            ErrorKind::Protocol => "Erro de protocolo",
            ErrorKind::Receive => "Erro durante o recebimento",
            ErrorKind::Redirect => "Erro de redirecionamento",
            ErrorKind::Cancelled => "Requisição cancelada",
            ErrorKind::Unsupported => "Recurso não suportado",
            ErrorKind::Internal => "Erro interno da aplicação",
        }
    }
}

/// Etapa da execução em que a falha ocorreu (RF04).
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Prepare,
    Connect,
    TlsHandshake,
    Send,
    /// Aguardando/recebendo status e headers.
    AwaitResponse,
    ReceiveBody,
    Process,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Phase::Prepare => "preparação",
            Phase::Connect => "conexão",
            Phase::TlsHandshake => "negociação TLS",
            Phase::Send => "envio",
            Phase::AwaitResponse => "espera da resposta",
            Phase::ReceiveBody => "recebimento do corpo",
            Phase::Process => "processamento da resposta",
        }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub struct ExecutionError {
    pub kind: ErrorKind,
    pub phase: Phase,
    /// Mensagem em português, para o usuário.
    pub message: String,
    /// Cadeia de erros técnicos, da mais externa para a causa raiz.
    pub details: Vec<String>,
    /// Tentativas realizadas antes da falha.
    pub attempts: u32,
}

impl ExecutionError {
    pub fn new(kind: ErrorKind, phase: Phase, message: impl Into<String>) -> Self {
        Self { kind, phase, message: message.into(), details: Vec::new(), attempts: 1 }
    }

    pub fn with_details(mut self, details: Vec<String>) -> Self {
        self.details = details;
        self
    }
}

impl fmt::Display for ExecutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (durante {}): {}", self.kind.title(), self.phase.label(), self.message)
    }
}
