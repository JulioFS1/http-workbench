//! Resultado do diagnóstico de conexão: tempos separados de DNS, TCP e TLS, dados
//! da sessão TLS e a cadeia de certificados do servidor. O diagnóstico é uma ação
//! à parte (o motor HTTP não expõe essas etapas) e não envia nenhuma requisição
//! HTTP: abre a conexão, negocia o TLS e fecha.

use crate::ExecutionError;
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagStepKind {
    Dns,
    Tcp,
    Tls,
}

/// Uma etapa medida.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiagStep {
    pub kind: DiagStepKind,
    /// `None` quando a etapa não se aplica (ex.: DNS para um IP).
    pub duration_ms: Option<f64>,
    pub ok: bool,
    /// Resumo em português (endereços encontrados, endereço conectado, versão TLS).
    pub detail: String,
    pub error: Option<ExecutionError>,
}

/// Um certificado da cadeia apresentada pelo servidor.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CertInfo {
    pub subject: String,
    pub issuer: String,
    pub serial: String,
    /// Datas em ISO 8601 (UTC).
    pub not_before: String,
    pub not_after: String,
    /// Dias até expirar (negativo se já expirou).
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub days_left: i64,
    pub dns_names: Vec<String>,
    pub ip_addresses: Vec<String>,
    pub signature_algorithm: String,
    /// Ex.: "RSA 2048 bits", "EC P-256".
    pub public_key: String,
    pub sha256: String,
    pub is_ca: bool,
    pub self_signed: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TlsInfo {
    /// Ex.: "TLS 1.3".
    pub version: String,
    pub cipher_suite: String,
    /// Protocolo negociado por ALPN ("h2", "http/1.1") ou `None`.
    pub alpn: Option<String>,
    /// ALPN oferecido pelo cliente, conforme a versão HTTP escolhida.
    pub alpn_offered: Vec<String>,
    /// `true` se a cadeia é confiável para o nome do host.
    pub verified: bool,
    /// Explicação quando não é confiável ou quando a validação está desligada.
    pub verification_message: Option<String>,
    /// Cadeia na ordem enviada pelo servidor (o primeiro é o do próprio servidor).
    pub chain: Vec<CertInfo>,
    /// Se um certificado de cliente foi oferecido.
    pub client_certificate: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectionDiagnosis {
    pub host: String,
    pub port: u16,
    pub steps: Vec<DiagStep>,
    /// Endereços retornados pela resolução, na ordem.
    pub addresses: Vec<String>,
    pub connected_to: Option<String>,
    pub tls: Option<TlsInfo>,
    pub notes: Vec<String>,
    pub total_ms: f64,
}

impl ConnectionDiagnosis {
    /// Todas as etapas tiveram sucesso.
    pub fn ok(&self) -> bool {
        self.steps.iter().all(|s| s.ok)
    }
}
