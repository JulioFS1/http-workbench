//! Ajustes comuns a todos os importadores, para que credenciais e cookies cheguem
//! sempre no mesmo lugar do [`HttpRequest`](workbench_core::HttpRequest): um único
//! `Authorization` Basic/Bearer vai para a aba Auth (mascarado e, ao salvar, no
//! cofre) e um único header `Cookie` vira a tabela de cookies.

use base64::Engine as _;
use workbench_core::{Auth, Body, Header, RequestCookie, Secret};

/// Escolhe o tipo de corpo pelo `Content-Type` (para ter formatação e validação no
/// editor), mantendo o conteúdo exatamente como veio. Sem `Content-Type`, o corpo
/// fica bruto com `default_type`.
pub fn text_body(content_type: Option<&str>, content: String, default_type: &str) -> Body {
    match content_type.map(str::to_ascii_lowercase) {
        Some(ct) if ct.contains("json") => Body::Json { content },
        Some(ct) if ct.contains("xml") => Body::Xml { content },
        Some(ct) if ct.starts_with("text/html") => Body::Html { content },
        Some(ct) if ct.starts_with("text/plain") => Body::Text { content },
        Some(_) => Body::Raw { content, content_type: None },
        None => Body::Raw { content, content_type: Some(default_type.to_string()) },
    }
}

/// Move um único `Authorization: Bearer|Basic ...` para [`Auth`]. Devolve a
/// configuração e a mensagem para o usuário; com zero, vários ou outro esquema, o
/// header fica onde está.
pub fn auth_from_headers(headers: &mut Vec<Header>) -> Option<(Auth, String)> {
    let idx: Vec<usize> = headers.iter().enumerate().filter(|(_, h)| h.is("authorization")).map(|(i, _)| i).collect();
    let [i] = idx.as_slice() else { return None };
    let value = headers[*i].value.trim().to_string();
    let (scheme, cred) = value.split_once(' ')?;
    let cred = cred.trim();
    let auth = if scheme.eq_ignore_ascii_case("bearer") && !cred.is_empty() {
        Auth::Bearer { token: Secret::new(cred), prefix: (scheme != "Bearer").then(|| scheme.to_string()) }
    } else if scheme.eq_ignore_ascii_case("basic") {
        let (u, p) = base64::engine::general_purpose::STANDARD
            .decode(cred)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|s| s.split_once(':').map(|(u, p)| (u.to_string(), p.to_string())))?;
        Auth::Basic { username: u, password: Secret::new(p) }
    } else {
        return None;
    };
    headers.remove(*i);
    Some((auth, format!("O header Authorization ({scheme}) foi movido para a aba Auth, onde fica mascarado.")))
}

/// Converte um único header `Cookie` em cookies da aba Cookies. Formatos
/// inesperados mantêm o header original.
pub fn cookies_from_headers(headers: &mut Vec<Header>) -> Option<(Vec<RequestCookie>, String)> {
    let idx: Vec<usize> = headers.iter().enumerate().filter(|(_, h)| h.is("cookie")).map(|(i, _)| i).collect();
    let [i] = idx.as_slice() else { return None };
    let value = headers[*i].value.clone();
    let pairs = parse_cookie_pairs(&value);
    if pairs.is_empty() || value.split(';').filter(|s| !s.trim().is_empty()).count() != pairs.len() {
        return None;
    }
    headers.remove(*i);
    Some((pairs, "O header Cookie foi convertido para a aba Cookies.".into()))
}

/// `a=1; b=2` → cookies (pares sem `=` são descartados).
pub fn parse_cookie_pairs(v: &str) -> Vec<RequestCookie> {
    v.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|pair| pair.split_once('=').map(|(n, val)| RequestCookie::new(n.trim(), val.trim())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_single_authorization_and_cookie() {
        let mut h = vec![Header::new("Authorization", "Basic dTpw"), Header::new("Cookie", "a=1; b=2"), Header::new("X", "y")];
        let (auth, _) = auth_from_headers(&mut h).unwrap();
        assert!(matches!(auth, Auth::Basic { ref username, .. } if username == "u"));
        let (c, _) = cookies_from_headers(&mut h).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(h.len(), 1);

        let mut two = vec![Header::new("Authorization", "Bearer a"), Header::new("authorization", "Bearer b")];
        assert!(auth_from_headers(&mut two).is_none() && two.len() == 2);
        let mut odd = vec![Header::new("Cookie", "a=1; solto")];
        assert!(cookies_from_headers(&mut odd).is_none() && odd.len() == 1);
    }
}
