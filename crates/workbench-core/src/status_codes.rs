//! Base de referência de códigos de status HTTP, com explicações em português.
//!
//! Os dados ficam em `data/status_codes.json` (embutido no binário): códigos
//! registrados na IANA e códigos não oficiais comuns (nginx, Cloudflare,
//! Laravel...), marcados com `official = false` e a origem. Códigos não
//! cadastrados recebem uma explicação genérica da sua categoria.
//!
//! A explicação é independente da frase de status enviada pelo servidor
//! (regra 9): a interface mostra as duas separadamente.

use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusCategory {
    Informational,
    Success,
    Redirection,
    ClientError,
    ServerError,
    /// Fora das faixas 1xx–5xx.
    NonStandard,
}

impl StatusCategory {
    pub fn of(code: u16) -> Self {
        match code {
            100..=199 => Self::Informational,
            200..=299 => Self::Success,
            300..=399 => Self::Redirection,
            400..=499 => Self::ClientError,
            500..=599 => Self::ServerError,
            _ => Self::NonStandard,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Informational => "Informacional (1xx)",
            Self::Success => "Sucesso (2xx)",
            Self::Redirection => "Redirecionamento (3xx)",
            Self::ClientError => "Erro do cliente (4xx)",
            Self::ServerError => "Erro do servidor (5xx)",
            Self::NonStandard => "Fora do padrão",
        }
    }
}

/// Explicação de um código de status.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusInfo {
    pub code: u16,
    /// Nome oficial (em inglês, como na especificação) ou `None` se desconhecido.
    pub name: Option<String>,
    pub category: StatusCategory,
    pub category_label: String,
    /// `true` se o código está na base; `false` = explicação genérica da categoria.
    pub known: bool,
    /// `true` se registrado na IANA.
    pub official: bool,
    /// Origem de um código não oficial (ex.: "nginx").
    pub source: Option<String>,
    pub explanation: String,
    pub meaning: String,
    pub causes: Vec<String>,
    pub next_steps: Vec<String>,
}

#[derive(Deserialize)]
struct Entry {
    code: u16,
    name: String,
    official: bool,
    source: Option<String>,
    explanation: String,
    meaning: String,
    causes: Vec<String>,
    next_steps: Vec<String>,
}

static ENTRIES: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/status_codes.json")).expect("data/status_codes.json válido")
});

/// Explica um código de status. Nunca falha: códigos desconhecidos recebem a
/// explicação genérica da categoria.
pub fn explain(code: u16) -> StatusInfo {
    let category = StatusCategory::of(code);
    match ENTRIES.iter().find(|e| e.code == code) {
        Some(e) => StatusInfo {
            code,
            name: Some(e.name.clone()),
            category,
            category_label: category.label().into(),
            known: true,
            official: e.official,
            source: e.source.clone(),
            explanation: e.explanation.clone(),
            meaning: e.meaning.clone(),
            causes: e.causes.clone(),
            next_steps: e.next_steps.clone(),
        },
        None => generic(code, category),
    }
}

/// Todos os códigos cadastrados, em ordem.
pub fn all() -> Vec<StatusInfo> {
    ENTRIES.iter().map(|e| explain(e.code)).collect()
}

fn generic(code: u16, category: StatusCategory) -> StatusInfo {
    let (explanation, meaning, causes, steps): (&str, &str, &[&str], &[&str]) = match category {
        StatusCategory::Informational => (
            "Resposta informativa intermediária, não cadastrada na base.",
            "O servidor ainda deve enviar uma resposta final.",
            &["Extensão de protocolo específica do servidor."],
            &["Consulte a documentação do servidor ou da API."],
        ),
        StatusCategory::Success => (
            "Código de sucesso não cadastrado na base.",
            "A requisição provavelmente foi processada com sucesso.",
            &["Código específico da API ou do servidor."],
            &["Verifique o corpo e a documentação da API."],
        ),
        StatusCategory::Redirection => (
            "Código de redirecionamento não cadastrado na base.",
            "O cliente provavelmente precisa ir para outro endereço.",
            &["Código específico do servidor."],
            &["Confira o header Location e a documentação."],
        ),
        StatusCategory::ClientError => (
            "Erro do cliente não cadastrado na base.",
            "O servidor considera que há um problema na requisição.",
            &["Código específico da API, do proxy ou do WAF."],
            &["Leia a mensagem no corpo da resposta.", "Consulte a documentação da API."],
        ),
        StatusCategory::ServerError => (
            "Erro do servidor não cadastrado na base.",
            "O servidor, ou um intermediário, falhou ao processar a requisição.",
            &["Código específico do servidor, proxy ou CDN."],
            &["Tente novamente mais tarde.", "Consulte os responsáveis pelo serviço."],
        ),
        StatusCategory::NonStandard => (
            "Código fora das faixas definidas pelo HTTP (100–599).",
            "O servidor está usando um código fora do padrão; o significado depende dele.",
            &["Implementação não conforme ou código proprietário."],
            &["Consulte a documentação do servidor."],
        ),
    };
    StatusInfo {
        code,
        name: None,
        category,
        category_label: category.label().into(),
        known: false,
        official: false,
        source: None,
        explanation: explanation.into(),
        meaning: meaning.into(),
        causes: causes.iter().map(|s| s.to_string()).collect(),
        next_steps: steps.iter().map(|s| s.to_string()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_codes() {
        let i = explain(404);
        assert_eq!(i.name.as_deref(), Some("Not Found"));
        assert_eq!(i.category, StatusCategory::ClientError);
        assert!(i.known && i.official);
        assert!(i.causes.iter().any(|c| c.contains("Endpoint incorreto")));
        let i = explain(500);
        assert_eq!(i.category_label, "Erro do servidor (5xx)");
        assert!(!i.next_steps.is_empty());
        let i = explain(521);
        assert!(i.known && !i.official);
        assert_eq!(i.source.as_deref(), Some("Cloudflare"));
    }

    #[test]
    fn unknown_codes_get_generic_text() {
        let i = explain(299);
        assert!(!i.known && i.name.is_none());
        assert_eq!(i.category, StatusCategory::Success);
        assert_eq!(explain(799).category, StatusCategory::NonStandard);
    }

    #[test]
    fn every_iana_code_is_present_and_complete() {
        let iana = [
            100, 101, 102, 103, 200, 201, 202, 203, 204, 205, 206, 207, 208, 226, 300, 301, 302, 303, 304, 305, 307,
            308, 400, 401, 402, 403, 404, 405, 406, 407, 408, 409, 410, 411, 412, 413, 414, 415, 416, 417, 421, 422,
            423, 424, 425, 426, 428, 429, 431, 451, 500, 501, 502, 503, 504, 505, 506, 507, 508, 510, 511,
        ];
        for code in iana {
            let i = explain(code);
            assert!(i.known && i.official, "{code}");
        }
        for i in all() {
            assert!(!i.explanation.is_empty() && !i.meaning.is_empty(), "{}", i.code);
            assert!(!i.causes.is_empty() && !i.next_steps.is_empty(), "{}", i.code);
        }
    }
}
