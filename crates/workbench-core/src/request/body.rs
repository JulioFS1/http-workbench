//! Corpo da requisição.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Body {
    /// Sem corpo.
    #[default]
    None,
    /// Conteúdo livre. O `Content-Type` só é definido se informado aqui ou nos headers.
    Raw {
        content: String,
        #[serde(default)]
        content_type: Option<String>,
    },
    Json { content: String },
    Xml { content: String },
    Text { content: String },
    Html { content: String },
    /// `application/x-www-form-urlencoded`. Campos repetidos são preservados.
    FormUrlEncoded { fields: Vec<FormField> },
    /// `multipart/form-data`, com campos de texto e arquivos misturados.
    Multipart { fields: Vec<MultipartField> },
    /// Conteúdo binário lido de um arquivo do computador, enviado em streaming
    /// (o arquivo não é carregado inteiro na memória).
    Binary {
        path: PathBuf,
        #[serde(default)]
        content_type: Option<String>,
    },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormField {
    pub name: String,
    pub value: String,
    #[serde(default = "super::default_true")]
    pub enabled: bool,
}

impl FormField {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self { name: name.into(), value: value.into(), enabled: true }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultipartField {
    pub name: String,
    pub value: MultipartValue,
    #[serde(default = "super::default_true")]
    pub enabled: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MultipartValue {
    Text {
        value: String,
        #[serde(default)]
        content_type: Option<String>,
    },
    File {
        path: PathBuf,
        /// Nome enviado no `Content-Disposition`; padrão: nome do arquivo.
        #[serde(default)]
        file_name: Option<String>,
        /// Padrão: deduzido pela extensão.
        #[serde(default)]
        content_type: Option<String>,
    },
}

impl MultipartField {
    pub fn text(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: MultipartValue::Text { value: value.into(), content_type: None },
            enabled: true,
        }
    }

    pub fn file(name: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            name: name.into(),
            value: MultipartValue::File { path: path.into(), file_name: None, content_type: None },
            enabled: true,
        }
    }
}

impl Body {
    pub fn is_none(&self) -> bool {
        matches!(self, Body::None)
    }

    /// Nome curto do tipo de corpo, para mensagens.
    pub fn kind_name(&self) -> &'static str {
        match self {
            Body::None => "none",
            Body::Raw { .. } => "raw",
            Body::Json { .. } => "json",
            Body::Xml { .. } => "xml",
            Body::Text { .. } => "text",
            Body::Html { .. } => "html",
            Body::FormUrlEncoded { .. } => "form-urlencoded",
            Body::Multipart { .. } => "multipart",
            Body::Binary { .. } => "binary",
        }
    }

    /// `Content-Type` aplicado quando o usuário não definiu um header próprio.
    /// Para multipart retorna `None`: o motor gera o valor com o *boundary*.
    pub fn default_content_type(&self) -> Option<String> {
        match self {
            Body::None | Body::Multipart { .. } => None,
            Body::Raw { content_type, .. } => content_type.clone(),
            Body::Json { .. } => Some("application/json".into()),
            Body::Xml { .. } => Some("application/xml".into()),
            Body::Text { .. } => Some("text/plain; charset=utf-8".into()),
            Body::Html { .. } => Some("text/html; charset=utf-8".into()),
            Body::FormUrlEncoded { .. } => Some("application/x-www-form-urlencoded".into()),
            Body::Binary { content_type, .. } => {
                Some(content_type.clone().unwrap_or_else(|| "application/octet-stream".into()))
            }
        }
    }

    /// Para corpos textuais, o conteúdo em bytes já pronto para envio.
    /// Retorna `None` para multipart e binário (montados pelo motor em streaming).
    pub fn inline_bytes(&self) -> Option<Vec<u8>> {
        match self {
            Body::None => Some(Vec::new()),
            Body::Raw { content, .. }
            | Body::Json { content }
            | Body::Xml { content }
            | Body::Text { content }
            | Body::Html { content } => Some(content.as_bytes().to_vec()),
            Body::FormUrlEncoded { fields } => {
                let mut s = url::form_urlencoded::Serializer::new(String::new());
                for f in fields.iter().filter(|f| f.enabled) {
                    s.append_pair(&f.name, &f.value);
                }
                Some(s.finish().into_bytes())
            }
            Body::Multipart { .. } | Body::Binary { .. } => None,
        }
    }

    /// Caminhos de arquivo referenciados pelo corpo (ativos).
    pub fn file_paths(&self) -> Vec<&PathBuf> {
        match self {
            Body::Binary { path, .. } => vec![path],
            Body::Multipart { fields } => fields
                .iter()
                .filter(|f| f.enabled)
                .filter_map(|f| match &f.value {
                    MultipartValue::File { path, .. } => Some(path),
                    MultipartValue::Text { .. } => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_encoding_keeps_repeats_and_skips_disabled() {
        let mut off = FormField::new("x", "y");
        off.enabled = false;
        let body = Body::FormUrlEncoded {
            fields: vec![FormField::new("a", "1 2"), FormField::new("a", "&"), off],
        };
        assert_eq!(body.inline_bytes().unwrap(), b"a=1+2&a=%26");
    }

    #[test]
    fn serde_shape_is_tagged() {
        let b = Body::Json { content: "{}".into() };
        assert_eq!(serde_json::to_string(&b).unwrap(), r#"{"type":"json","content":"{}"}"#);
    }
}
