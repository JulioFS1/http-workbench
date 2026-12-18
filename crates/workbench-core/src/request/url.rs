//! URL e parâmetros de consulta.
//!
//! A URL é armazenada em duas partes: a URL-base (esquema, host, porta, caminho) e a
//! lista ordenada de [`QueryParam`]. Os parâmetros guardam o texto **exatamente como
//! aparece na URL** (já codificado), o que garante fidelidade ao importar: `a=1%2B2`
//! e `a=1+2` continuam distintos, parâmetros repetidos e parâmetros sem `=` são
//! preservados.
//!
//! Para inserir valores digitados "em claro" (ex.: no editor de parâmetros), use
//! [`QueryParam::from_decoded`], que aplica a codificação percentual completa.

use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};
use serde::{Deserialize, Serialize};

/// Caracteres codificados ao converter um nome/valor em claro para a forma de URL.
const COMPONENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'&')
    .add(b'+')
    .add(b'<')
    .add(b'=')
    .add(b'>')
    .add(b'`')
    .add(b'{')
    .add(b'}');

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryParam {
    /// Nome na forma codificada, como aparece na URL.
    pub name: String,
    /// Valor na forma codificada. `None` representa um parâmetro sem `=` (`?flag`).
    pub value: Option<String>,
    #[serde(default = "super::default_true")]
    pub enabled: bool,
}

impl QueryParam {
    /// Cria um parâmetro a partir de texto já codificado (sem alterações).
    pub fn raw(name: impl Into<String>, value: Option<&str>) -> Self {
        Self { name: name.into(), value: value.map(str::to_string), enabled: true }
    }

    /// Cria um parâmetro a partir de texto em claro, aplicando codificação percentual.
    pub fn from_decoded(name: &str, value: &str) -> Self {
        Self {
            name: utf8_percent_encode(name, COMPONENT).to_string(),
            value: Some(utf8_percent_encode(value, COMPONENT).to_string()),
            enabled: true,
        }
    }

    /// Nome decodificado, para exibição.
    pub fn decoded_name(&self) -> String {
        decode(&self.name)
    }

    /// Valor decodificado, para exibição.
    pub fn decoded_value(&self) -> Option<String> {
        self.value.as_deref().map(decode)
    }

    fn render(&self) -> String {
        match &self.value {
            Some(v) => format!("{}={}", self.name, v),
            None => self.name.clone(),
        }
    }
}

fn decode(s: &str) -> String {
    percent_decode_str(s).decode_utf8_lossy().into_owned()
}

/// Resultado de [`split_url`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitUrl {
    pub base: String,
    pub query: Vec<QueryParam>,
    /// Fragmento (`#...`). Fragmentos não são enviados ao servidor.
    pub fragment: Option<String>,
}

/// Separa uma URL completa em base, parâmetros e fragmento, sem normalizar nada.
/// Funciona também com URLs que contêm variáveis (`{{base_url}}/x?y=1`).
pub fn split_url(input: &str) -> SplitUrl {
    let input = input.trim();
    let (before_fragment, fragment) = match input.split_once('#') {
        Some((a, f)) => (a, Some(f.to_string())),
        None => (input, None),
    };
    let (base, query) = match before_fragment.split_once('?') {
        Some((b, q)) => (b, parse_query(q)),
        None => (before_fragment, Vec::new()),
    };
    SplitUrl { base: base.to_string(), query, fragment }
}

/// Divide uma query string em parâmetros, preservando ordem, repetições e
/// segmentos vazios.
pub fn parse_query(query: &str) -> Vec<QueryParam> {
    if query.is_empty() {
        return Vec::new();
    }
    query
        .split('&')
        .map(|segment| match segment.split_once('=') {
            Some((n, v)) => QueryParam::raw(n, Some(v)),
            None => QueryParam::raw(segment, None),
        })
        .collect()
}

/// Monta a URL final a partir da base e dos parâmetros **ativos**.
pub fn join_url<'a>(base: &str, params: impl IntoIterator<Item = &'a QueryParam>) -> String {
    let rendered: Vec<String> = params.into_iter().filter(|p| p.enabled).map(QueryParam::render).collect();
    if rendered.is_empty() {
        return base.to_string();
    }
    // A base pode já conter '?' se o usuário editou o texto bruto; nesse caso
    // apenas concatenamos com '&'.
    let sep = if base.contains('?') { '&' } else { '?' };
    format!("{base}{sep}{}", rendered.join("&"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_join_are_lossless() {
        let cases = [
            "https://x.test/a?b=1&b=2&flag&c=%20+x&&d=",
            "https://x.test/a",
            "{{base_url}}/clientes?id={{cliente_id}}",
            "http://x.test/?q=a%2Bb",
        ];
        for case in cases {
            let s = split_url(case);
            assert_eq!(join_url(&s.base, &s.query), case, "case {case}");
        }
    }

    #[test]
    fn repeated_and_flag_params() {
        let s = split_url("http://h/p?a=1&a=2&flag#frag");
        assert_eq!(s.query.len(), 3);
        assert_eq!(s.query[2], QueryParam::raw("flag", None));
        assert_eq!(s.fragment.as_deref(), Some("frag"));
    }

    #[test]
    fn disabled_params_are_skipped() {
        let mut p = vec![QueryParam::raw("a", Some("1")), QueryParam::raw("b", Some("2"))];
        p[0].enabled = false;
        assert_eq!(join_url("http://h/", &p), "http://h/?b=2");
    }

    #[test]
    fn decoded_input_is_encoded() {
        let p = QueryParam::from_decoded("nome completo", "João & Maria=1+1");
        assert_eq!(p.name, "nome%20completo");
        assert_eq!(p.value.as_deref(), Some("Jo%C3%A3o%20%26%20Maria%3D1%2B1"));
        assert_eq!(p.decoded_value().as_deref(), Some("João & Maria=1+1"));
    }
}
