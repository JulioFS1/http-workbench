//! Autenticação HTTP Digest (RFC 7616, compatível com RFC 2617/2069).
//!
//! Digest exige um desafio do servidor (`401` com `WWW-Authenticate: Digest ...`),
//! então o executor envia a requisição, lê o desafio e reenvia com o header
//! calculado aqui. Este módulo é puro (sem rede): interpreta o desafio e calcula
//! a resposta.
//!
//! Suporte: algoritmos MD5, MD5-sess, SHA-256 e SHA-256-sess; `qop=auth` ou sem
//! `qop` (RFC 2069); `userhash`. `qop=auth-int` (hash do corpo) não é suportado e
//! gera um erro explícito. SHA-512-256 também não.

use md5::Md5;
use sha2::{Digest as _, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DigestAlgorithm {
    Md5,
    Sha256,
}

/// Desafio `Digest` enviado pelo servidor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestChallenge {
    pub realm: String,
    pub nonce: String,
    pub opaque: Option<String>,
    /// Valores de `qop` oferecidos (vazio = estilo RFC 2069).
    pub qop: Vec<String>,
    pub algorithm: DigestAlgorithm,
    /// Variante `-sess`.
    pub session: bool,
    pub userhash: bool,
    /// Nome do algoritmo exatamente como veio (ecoado na resposta).
    pub algorithm_name: Option<String>,
}

/// Erro ao interpretar o desafio ou calcular a resposta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestError(pub String);

impl std::fmt::Display for DigestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Divide `a=b, c="d, e"` respeitando aspas. Para no primeiro item sem `=`
/// (início de outro esquema, ex.: `Basic realm=...`).
fn auth_params(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = s.trim_start();
    while !rest.is_empty() {
        let Some(eq) = rest.find('=') else { break };
        let name = rest[..eq].trim();
        if name.is_empty() || name.contains(|c: char| c.is_whitespace() || c == ',') {
            break; // outro esquema começa aqui
        }
        rest = rest[eq + 1..].trim_start();
        let value;
        if let Some(stripped) = rest.strip_prefix('"') {
            let mut v = String::new();
            let mut chars = stripped.char_indices();
            let mut end = stripped.len();
            while let Some((i, c)) = chars.next() {
                match c {
                    '\\' => {
                        if let Some((_, n)) = chars.next() {
                            v.push(n);
                        }
                    }
                    '"' => {
                        end = i + 1;
                        break;
                    }
                    c => v.push(c),
                }
            }
            value = v;
            rest = &stripped[end.min(stripped.len())..];
        } else {
            let end = rest.find(',').unwrap_or(rest.len());
            value = rest[..end].trim().to_string();
            rest = &rest[end..];
        }
        out.push((name.to_ascii_lowercase(), value));
        rest = rest.trim_start().strip_prefix(',').unwrap_or(rest).trim_start();
    }
    out
}

/// Interpreta um valor de `WWW-Authenticate`. Retorna `None` se não houver
/// desafio Digest; `Some(Err)` se houver, mas não for suportado.
pub fn parse_challenge(header_value: &str) -> Option<Result<DigestChallenge, DigestError>> {
    let lower = header_value.to_ascii_lowercase();
    let mut search = 0;
    let start = loop {
        let i = lower[search..].find("digest")? + search;
        let before_ok = i == 0 || matches!(lower.as_bytes()[i - 1], b' ' | b',');
        let after_ok = lower.as_bytes().get(i + 6).is_some_and(|b| *b == b' ');
        if before_ok && after_ok {
            break i + 6;
        }
        search = i + 6;
    };
    let params = auth_params(&header_value[start..]);
    let get = |n: &str| params.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    Some((|| {
        let realm = get("realm").unwrap_or_default();
        let nonce = get("nonce").ok_or_else(|| DigestError("O desafio Digest não tem nonce.".into()))?;
        let algorithm_name = get("algorithm");
        let alg = algorithm_name.clone().unwrap_or_else(|| "MD5".into()).to_ascii_uppercase();
        let (algorithm, session) = match alg.as_str() {
            "MD5" => (DigestAlgorithm::Md5, false),
            "MD5-SESS" => (DigestAlgorithm::Md5, true),
            "SHA-256" => (DigestAlgorithm::Sha256, false),
            "SHA-256-SESS" => (DigestAlgorithm::Sha256, true),
            other => return Err(DigestError(format!("Algoritmo Digest não suportado: {other}."))),
        };
        let qop = get("qop")
            .map(|q| q.split(',').map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        let userhash = get("userhash").is_some_and(|v| v.eq_ignore_ascii_case("true"));
        Ok(DigestChallenge { realm, nonce, opaque: get("opaque"), qop, algorithm, session, userhash, algorithm_name })
    })())
}

/// Escolhe o desafio mais forte entre vários `WWW-Authenticate` (SHA-256 antes de
/// MD5). Erros só são retornados se nenhum desafio for utilizável.
pub fn best_challenge<'a>(values: impl IntoIterator<Item = &'a str>) -> Option<Result<DigestChallenge, DigestError>> {
    let mut best: Option<DigestChallenge> = None;
    let mut error = None;
    for v in values {
        match parse_challenge(v) {
            Some(Ok(c)) => {
                if best.as_ref().is_none_or(|b| b.algorithm == DigestAlgorithm::Md5 && c.algorithm == DigestAlgorithm::Sha256) {
                    best = Some(c);
                }
            }
            Some(Err(e)) => error = Some(e),
            None => {}
        }
    }
    match (best, error) {
        (Some(c), _) => Some(Ok(c)),
        (None, Some(e)) => Some(Err(e)),
        (None, None) => None,
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn h(alg: DigestAlgorithm, data: &str) -> String {
    match alg {
        DigestAlgorithm::Md5 => hex(&Md5::digest(data.as_bytes())),
        DigestAlgorithm::Sha256 => hex(&Sha256::digest(data.as_bytes())),
    }
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Calcula o valor do header `Authorization` para o desafio.
///
/// `uri` é o alvo da requisição (caminho + query), `cnonce` deve ser aleatório
/// e `nc` é o contador de uso do nonce (1 na primeira resposta).
pub fn authorization(
    ch: &DigestChallenge,
    method: &str,
    uri: &str,
    username: &str,
    password: &str,
    cnonce: &str,
    nc: u32,
) -> Result<String, DigestError> {
    let qop = if ch.qop.is_empty() {
        None
    } else if ch.qop.iter().any(|q| q == "auth") {
        Some("auth")
    } else {
        return Err(DigestError(format!(
            "O servidor exige qop={} (proteção do corpo), que não é suportado; só qop=auth.",
            ch.qop.join(",")
        )));
    };
    let alg = ch.algorithm;
    let mut ha1 = h(alg, &format!("{username}:{}:{password}", ch.realm));
    if ch.session {
        ha1 = h(alg, &format!("{ha1}:{}:{cnonce}", ch.nonce));
    }
    let ha2 = h(alg, &format!("{method}:{uri}"));
    let nc = format!("{nc:08x}");
    let response = match qop {
        Some(q) => h(alg, &format!("{ha1}:{}:{nc}:{cnonce}:{q}:{ha2}", ch.nonce)),
        None => h(alg, &format!("{ha1}:{}:{ha2}", ch.nonce)),
    };
    let user = if ch.userhash { h(alg, &format!("{username}:{}", ch.realm)) } else { username.to_string() };

    let mut parts = vec![
        format!("username={}", quote(&user)),
        format!("realm={}", quote(&ch.realm)),
        format!("nonce={}", quote(&ch.nonce)),
        format!("uri={}", quote(uri)),
    ];
    if let Some(name) = &ch.algorithm_name {
        parts.push(format!("algorithm={name}"));
    }
    parts.push(format!("response={}", quote(&response)));
    if let Some(o) = &ch.opaque {
        parts.push(format!("opaque={}", quote(o)));
    }
    if let Some(q) = qop {
        parts.push(format!("qop={q}"));
        parts.push(format!("nc={nc}"));
        parts.push(format!("cnonce={}", quote(cnonce)));
    }
    if ch.userhash {
        parts.push("userhash=true".into());
    }
    Ok(format!("Digest {}", parts.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RFC7616: &str = r#"Digest realm="http-auth@example.org", qop="auth, auth-int", algorithm=SHA-256, nonce="7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v", opaque="FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS""#;
    const CNONCE: &str = "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ";

    fn response_of(header: &str) -> String {
        let i = header.find("response=\"").unwrap() + 10;
        header[i..i + header[i..].find('"').unwrap()].to_string()
    }

    #[test]
    fn rfc7616_sha256_example() {
        let ch = parse_challenge(RFC7616).unwrap().unwrap();
        assert_eq!(ch.algorithm, DigestAlgorithm::Sha256);
        assert_eq!(ch.qop, vec!["auth", "auth-int"]);
        let a = authorization(&ch, "GET", "/dir/index.html", "Mufasa", "Circle of Life", CNONCE, 1).unwrap();
        assert_eq!(response_of(&a), "753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1");
        assert!(a.contains("qop=auth, nc=00000001") && a.contains("opaque=\"FQhe"));
    }

    #[test]
    fn rfc7616_md5_example() {
        let ch = parse_challenge(&RFC7616.replace("SHA-256", "MD5")).unwrap().unwrap();
        let a = authorization(&ch, "GET", "/dir/index.html", "Mufasa", "Circle of Life", CNONCE, 1).unwrap();
        assert_eq!(response_of(&a), "8ca523f5e9506fed4657c9700eebdbec");
    }

    #[test]
    fn rfc2617_example_and_legacy() {
        // RFC 2617, seção 3.5.
        let ch = parse_challenge(r#"Digest realm="testrealm@host.com", qop="auth,auth-int", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", opaque="5ccc069c403ebaf9f0171e9517f40e41""#)
            .unwrap()
            .unwrap();
        let a = authorization(&ch, "GET", "/dir/index.html", "Mufasa", "Circle Of Life", "0a4f113b", 1).unwrap();
        assert_eq!(response_of(&a), "6629fae49393a05397450978507c4ef1");
        // Sem qop (RFC 2069): sem nc/cnonce.
        let legacy = DigestChallenge { qop: vec![], ..ch };
        let a = authorization(&legacy, "GET", "/", "u", "p", "c", 1).unwrap();
        assert!(!a.contains("nc=") && !a.contains("cnonce"));
    }

    #[test]
    fn picks_strongest_and_ignores_other_schemes() {
        let values = [r#"Basic realm="x""#, r#"Digest realm="r", nonce="n", algorithm=MD5"#, r#"Digest realm="r", nonce="n2", algorithm=SHA-256, qop="auth""#];
        let ch = best_challenge(values).unwrap().unwrap();
        assert_eq!((ch.algorithm, ch.nonce.as_str()), (DigestAlgorithm::Sha256, "n2"));
        let mixed = parse_challenge(r#"Bearer realm="a", Digest realm="b, c", nonce="x\"y""#).unwrap().unwrap();
        assert_eq!((mixed.realm.as_str(), mixed.nonce.as_str()), ("b, c", "x\"y"));
        assert!(parse_challenge(r#"Basic realm="digest area""#).is_none());
    }

    #[test]
    fn unsupported_variants_are_explicit_errors() {
        let e = parse_challenge(r#"Digest realm="r", nonce="n", algorithm=SHA-512-256"#).unwrap().unwrap_err();
        assert!(e.0.contains("SHA-512-256"));
        let ch = parse_challenge(r#"Digest realm="r", nonce="n", qop="auth-int""#).unwrap().unwrap();
        assert!(authorization(&ch, "POST", "/", "u", "p", "c", 1).unwrap_err().0.contains("auth-int"));
        assert!(parse_challenge(r#"Digest realm="r""#).unwrap().is_err(), "sem nonce");
    }
}
