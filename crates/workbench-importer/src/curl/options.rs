//! Tabela de opções do cURL reconhecidas pelo importador e separação dos
//! argumentos em opções e URLs.

/// O que o importador faz com a opção.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Convertida para a requisição.
    Mapped,
    /// Só afeta a saída do terminal (progresso, arquivo de saída...): ignorada com
    /// uma nota informativa.
    Output,
    /// Reconhecida, mas sem equivalente no Workbench: ignorada com aviso.
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Spec {
    pub long: &'static str,
    pub short: Option<char>,
    pub takes_arg: bool,
    pub kind: Kind,
}

const fn m(long: &'static str, short: Option<char>, takes_arg: bool) -> Spec {
    Spec { long, short, takes_arg, kind: Kind::Mapped }
}
const fn o(long: &'static str, short: Option<char>, takes_arg: bool) -> Spec {
    Spec { long, short, takes_arg, kind: Kind::Output }
}
const fn u(long: &'static str, short: Option<char>, takes_arg: bool) -> Spec {
    Spec { long, short, takes_arg, kind: Kind::Unsupported }
}

pub(crate) const SPECS: &[Spec] = &[
    // Requisição
    m("url", None, true),
    m("request", Some('X'), true),
    m("header", Some('H'), true),
    m("user-agent", Some('A'), true),
    m("referer", Some('e'), true),
    m("cookie", Some('b'), true),
    m("user", Some('u'), true),
    m("oauth2-bearer", None, true),
    m("basic", None, false),
    m("digest", None, false),
    m("ntlm", None, false),
    m("negotiate", None, false),
    m("anyauth", None, false),
    m("data", Some('d'), true),
    m("data-ascii", None, true),
    m("data-raw", None, true),
    m("data-binary", None, true),
    m("data-urlencode", None, true),
    m("json", None, true),
    m("get", Some('G'), false),
    m("form", Some('F'), true),
    m("form-string", None, true),
    m("upload-file", Some('T'), true),
    m("head", Some('I'), false),
    m("url-query", None, true),
    // Redirecionamentos, timeouts e protocolo
    m("location", Some('L'), false),
    m("location-trusted", None, false),
    m("max-redirs", None, true),
    m("connect-timeout", None, true),
    m("max-time", Some('m'), true),
    m("compressed", None, false),
    m("http1.0", Some('0'), false),
    m("http1.1", None, false),
    m("http2", None, false),
    m("http2-prior-knowledge", None, false),
    m("http3", None, false),
    m("http3-only", None, false),
    m("retry", None, true),
    m("retry-delay", None, true),
    m("retry-all-errors", None, false),
    m("retry-connrefused", None, false),
    // TLS
    m("insecure", Some('k'), false),
    m("cacert", None, true),
    m("cert", Some('E'), true),
    m("cert-type", None, true),
    m("key", None, true),
    // Proxy
    m("proxy", Some('x'), true),
    m("proxy-user", Some('U'), true),
    m("noproxy", None, true),
    m("socks4", None, true),
    m("socks4a", None, true),
    m("socks5", None, true),
    m("socks5-hostname", None, true),
    m("globoff", Some('g'), false),
    // Saída do terminal
    o("silent", Some('s'), false),
    o("show-error", Some('S'), false),
    o("verbose", Some('v'), false),
    o("include", Some('i'), false),
    o("output", Some('o'), true),
    o("remote-name", Some('O'), false),
    o("remote-header-name", Some('J'), false),
    o("write-out", Some('w'), true),
    o("fail", Some('f'), false),
    o("fail-with-body", None, false),
    o("progress-bar", Some('#'), false),
    o("no-progress-meter", None, false),
    o("trace", None, true),
    o("trace-ascii", None, true),
    o("trace-time", None, false),
    o("dump-header", Some('D'), true),
    o("stderr", None, true),
    o("create-dirs", None, false),
    o("remote-time", Some('R'), false),
    o("styled-output", None, false),
    o("no-styled-output", None, false),
    o("no-buffer", Some('N'), false),
    // Reconhecidas, sem equivalente
    u("cookie-jar", Some('c'), true),
    u("key-type", None, true),
    u("pass", None, true),
    u("capath", None, true),
    u("proxy-insecure", None, false),
    u("proxy-cacert", None, true),
    u("proxy-basic", None, false),
    u("proxy-digest", None, false),
    u("proxy-ntlm", None, false),
    u("path-as-is", None, false),
    u("request-target", None, true),
    u("resolve", None, true),
    u("connect-to", None, true),
    u("netrc", Some('n'), false),
    u("netrc-optional", None, false),
    u("netrc-file", None, true),
    u("config", Some('K'), true),
    u("limit-rate", None, true),
    u("ipv4", Some('4'), false),
    u("ipv6", Some('6'), false),
    u("interface", None, true),
    u("unix-socket", None, true),
    u("abstract-unix-socket", None, true),
    u("tlsv1", Some('1'), false),
    u("tlsv1.0", None, false),
    u("tlsv1.1", None, false),
    u("tlsv1.2", None, false),
    u("tlsv1.3", None, false),
    u("tls-max", None, true),
    u("ciphers", None, true),
    u("cert-status", None, false),
    u("keepalive-time", None, true),
    u("no-keepalive", None, false),
    u("max-filesize", None, true),
    u("raw", None, false),
    u("tr-encoding", None, false),
    u("ignore-content-length", None, false),
    u("http0.9", None, false),
    u("expect100-timeout", None, true),
    u("retry-max-time", None, true),
    u("ssl-no-revoke", None, false),
    u("parallel", Some('Z'), false),
    u("next", Some(':'), false),
];

pub(crate) fn by_long(name: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|s| s.long == name)
}

pub(crate) fn by_short(c: char) -> Option<&'static Spec> {
    SPECS.iter().find(|s| s.short == Some(c))
}

/// Uma opção encontrada na linha de comando.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Parsed {
    pub spec: &'static Spec,
    /// Como foi escrita (`-H`, `--header`), para mensagens.
    pub written: String,
    pub value: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Split {
    pub options: Vec<Parsed>,
    pub urls: Vec<String>,
    /// Opções desconhecidas, como escritas.
    pub unknown: Vec<String>,
}

/// Separa os argumentos (sem o `curl` inicial).
pub(crate) fn split(args: &[String]) -> Result<Split, String> {
    let mut out = Split::default();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if let Some(name) = arg.strip_prefix("--") {
            if name.is_empty() {
                continue;
            }
            // `--no-<opção>` desliga opções booleanas (ex.: --no-compressed).
            let (spec, negated) = match by_long(name) {
                Some(s) => (Some(s), false),
                None => match name.strip_prefix("no-").and_then(by_long) {
                    Some(s) if !s.takes_arg => (Some(s), true),
                    _ => (None, false),
                },
            };
            let Some(spec) = spec else {
                out.unknown.push(arg.clone());
                continue;
            };
            if negated {
                // Remove ocorrências anteriores da opção.
                out.options.retain(|p| p.spec.long != spec.long);
                continue;
            }
            let value = if spec.takes_arg {
                let v = args.get(i).ok_or_else(|| format!("A opção {arg} exige um valor."))?;
                i += 1;
                Some(v.clone())
            } else {
                None
            };
            out.options.push(Parsed { spec, written: arg.clone(), value });
        } else if arg.len() > 1 && arg.starts_with('-') {
            // Grupo de opções curtas: -sSL, -XPOST, -H valor.
            let chars: Vec<char> = arg.chars().skip(1).collect();
            let mut j = 0;
            while j < chars.len() {
                let c = chars[j];
                j += 1;
                let Some(spec) = by_short(c) else {
                    out.unknown.push(format!("-{c}"));
                    continue;
                };
                let value = if spec.takes_arg {
                    if j < chars.len() {
                        let v: String = chars[j..].iter().collect();
                        j = chars.len();
                        Some(v)
                    } else {
                        let v = args.get(i).ok_or_else(|| format!("A opção -{c} exige um valor."))?;
                        i += 1;
                        Some(v.clone())
                    }
                } else {
                    None
                };
                out.options.push(Parsed { spec, written: format!("-{c}"), value });
            }
        } else {
            out.urls.push(arg.clone());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn short_clusters_and_attached_values() {
        let r = split(&s(&["-sSLXPOST", "-H", "A: 1", "-HB: 2", "http://x", "--weird", "-z"])).unwrap();
        let names: Vec<_> = r.options.iter().map(|p| (p.spec.long, p.value.clone())).collect();
        assert_eq!(
            names,
            vec![
                ("silent", None),
                ("show-error", None),
                ("location", None),
                ("request", Some("POST".into())),
                ("header", Some("A: 1".into())),
                ("header", Some("B: 2".into())),
            ]
        );
        assert_eq!(r.urls, vec!["http://x"]);
        assert_eq!(r.unknown, vec!["--weird", "-z"]);
    }

    #[test]
    fn negation_and_missing_value() {
        let r = split(&s(&["--compressed", "--no-compressed", "x"])).unwrap();
        assert!(r.options.is_empty());
        assert!(split(&s(&["-H"])).is_err());
    }

    #[test]
    fn short_letters_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for spec in SPECS {
            if let Some(c) = spec.short {
                assert!(seen.insert(c), "letra -{c} duplicada");
            }
        }
    }
}
