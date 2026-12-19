//! Classificação de erros do motor na taxonomia de [`workbench_core::ErrorKind`].
//!
//! O reqwest expõe apenas categorias amplas (`is_connect`, `is_timeout`...). Para
//! distinguir DNS, TLS e protocolo, a cadeia de causas (`source()`) é percorrida em
//! busca de `rustls::Error`, `hyper::Error` e `std::io::Error`. A mensagem técnica
//! completa é sempre preservada em `details`.

use crate::proxy::ProxyUse;
use std::error::Error as StdError;
use workbench_core::{ErrorKind, ExecutionError, Phase};

/// Cadeia de mensagens, da mais externa à causa raiz. Inclui o erro interno de
/// `io::Error` personalizados (que `source()` não expõe).
pub(crate) fn chain(err: &(dyn StdError + 'static)) -> Vec<String> {
    let mut out = Vec::new();
    for e in causes(err) {
        let msg = e.to_string();
        if out.last() != Some(&msg) {
            out.push(msg);
        }
    }
    out
}

fn causes<'a>(err: &'a (dyn StdError + 'static)) -> Vec<&'a (dyn StdError + 'static)> {
    let mut out = Vec::new();
    let mut cur = Some(err);
    while let Some(e) = cur {
        out.push(e);
        if let Some(io) = e.downcast_ref::<std::io::Error>()
            && let Some(inner) = io.get_ref() {
                let inner: &(dyn StdError + 'static) = inner;
                cur = Some(inner);
                continue;
            }
        cur = e.source();
    }
    out
}

fn find<'a, T: StdError + 'static>(list: &[&'a (dyn StdError + 'static)]) -> Option<&'a T> {
    list.iter().find_map(|e| e.downcast_ref::<T>())
}

pub(crate) fn classify(err: &reqwest::Error, phase_hint: Phase, proxy: &ProxyUse) -> ExecutionError {
    let list = causes(err);
    let details = chain(err);
    let text = details.join(" | ").to_ascii_lowercase();
    let mk = |kind, phase, msg: String| ExecutionError::new(kind, phase, msg).with_details(details.clone());

    if err.is_timeout() {
        let phase = if err.is_connect() { Phase::Connect } else { phase_hint };
        let msg = match phase {
            Phase::Connect => "O servidor não aceitou a conexão dentro do timeout de conexão.".to_string(),
            Phase::ReceiveBody => "O recebimento do corpo excedeu o timeout configurado.".to_string(),
            _ => "O servidor não respondeu dentro do timeout configurado.".to_string(),
        };
        return mk(ErrorKind::Timeout, phase, msg);
    }

    if let Some(tls) = find::<rustls::Error>(&list) {
        return mk(ErrorKind::Tls, Phase::TlsHandshake, describe_tls(tls));
    }
    if text.contains("invalid peer certificate") || text.contains("received corrupt message") || text.contains("tls handshake") {
        return mk(ErrorKind::Tls, Phase::TlsHandshake, "Falha na negociação TLS.".into());
    }

    if err.is_redirect() {
        return mk(ErrorKind::Redirect, Phase::AwaitResponse, "O redirecionamento não pôde ser seguido (limite excedido ou destino inválido).".into());
    }

    let io = find::<std::io::Error>(&list);

    if err.is_connect() {
        if let Some(p) = proxy.describe() {
            return mk(
                ErrorKind::Proxy,
                Phase::Connect,
                format!("Falha ao conectar através do {p}: {}", connect_reason(io, &text)),
            );
        }
        if is_dns(&text) {
            return mk(ErrorKind::Dns, Phase::Connect, "Não foi possível resolver o nome do host (DNS). Verifique o endereço e a conexão de rede.".into());
        }
        return mk(ErrorKind::Connection, Phase::Connect, connect_reason(io, &text));
    }

    if let Some(h) = find::<hyper::Error>(&list) {
        if h.is_parse() || h.is_parse_status() {
            return mk(ErrorKind::Protocol, Phase::AwaitResponse, "O servidor enviou uma resposta HTTP malformada.".into());
        }
        if h.is_incomplete_message() {
            return mk(ErrorKind::Receive, phase_hint, "O servidor fechou a conexão antes de completar a resposta.".into());
        }
        if h.is_user() {
            return mk(ErrorKind::Protocol, Phase::Send, "O motor HTTP recusou a requisição por incompatibilidade com o protocolo.".into());
        }
    }

    // O reqwest embrulha falhas de leitura da conexão em erros de "decode" quando há
    // um decodificador de corpo; a causa raiz diz se foi a conexão.
    if text.contains("error reading a body from connection") || text.contains("end of file before message length") {
        let msg = if text.contains("end of file") {
            "O servidor encerrou a conexão antes de enviar o corpo completo (Content-Length maior que o recebido)."
        } else {
            "Falha de conexão durante o recebimento do corpo da resposta."
        };
        return mk(ErrorKind::Receive, Phase::ReceiveBody, msg.into());
    }
    if err.is_decode() {
        return mk(ErrorKind::Receive, Phase::Process, "Falha ao decodificar/descompactar o corpo da resposta.".into());
    }
    if err.is_body() {
        let phase = if phase_hint == Phase::ReceiveBody { Phase::ReceiveBody } else { Phase::Send };
        let msg = if phase == Phase::Send { "Falha ao enviar o corpo da requisição." } else { "Falha ao receber o corpo da resposta." };
        return mk(ErrorKind::Receive, phase, msg.into());
    }
    if err.is_builder() {
        return mk(ErrorKind::Validation, Phase::Prepare, "A requisição não pôde ser montada pelo motor HTTP.".into());
    }
    if text.contains("h2") || text.contains("http2") || text.contains("protocol") {
        return mk(ErrorKind::Protocol, phase_hint, "Erro de protocolo HTTP.".into());
    }
    if let Some(io) = io {
        use std::io::ErrorKind as K;
        if matches!(io.kind(), K::ConnectionReset | K::ConnectionAborted | K::BrokenPipe | K::UnexpectedEof) {
            return mk(ErrorKind::Receive, phase_hint, "A conexão foi encerrada pelo servidor durante a troca de dados.".into());
        }
    }
    if err.is_request() {
        return mk(ErrorKind::Connection, phase_hint, "Falha ao enviar a requisição.".into());
    }
    mk(ErrorKind::Internal, phase_hint, "Erro inesperado no motor HTTP.".into())
}

fn is_dns(text: &str) -> bool {
    [
        "dns error",
        "failed to lookup address",
        "name or service not known",
        "no such host is known",
        "nodename nor servname",
        "temporary failure in name resolution",
        "no address associated",
    ]
    .iter()
    .any(|p| text.contains(p))
}

pub(crate) fn connect_reason(io: Option<&std::io::Error>, text: &str) -> String {
    use std::io::ErrorKind as K;
    if is_dns(text) {
        return "não foi possível resolver o nome do host (DNS).".into();
    }
    match io.map(|e| e.kind()) {
        Some(K::ConnectionRefused) => "conexão recusada (não há serviço escutando nesse endereço/porta).".into(),
        Some(K::ConnectionReset) => "a conexão foi reiniciada pelo destino.".into(),
        Some(K::TimedOut) => "o destino não respondeu à tentativa de conexão.".into(),
        Some(K::HostUnreachable) | Some(K::NetworkUnreachable) => "destino inalcançável pela rede.".into(),
        Some(K::AddrNotAvailable) => "endereço indisponível.".into(),
        Some(K::PermissionDenied) => "conexão bloqueada pelo sistema (firewall ou permissão).".into(),
        _ => "não foi possível estabelecer a conexão.".into(),
    }
}

pub(crate) fn describe_tls(e: &rustls::Error) -> String {
    use rustls::{CertificateError as C, Error as E};
    match e {
        E::InvalidCertificate(c) => match c {
            C::UnknownIssuer => "Certificado do servidor emitido por uma autoridade desconhecida (autoassinado ou CA não confiável). Adicione a CA nas configurações TLS.".into(),
            C::Expired | C::ExpiredContext { .. } => "O certificado do servidor está expirado.".into(),
            C::NotValidYet | C::NotValidYetContext { .. } => "O certificado do servidor ainda não é válido (verifique o relógio do sistema).".into(),
            C::NotValidForName | C::NotValidForNameContext { .. } => "O certificado do servidor não é válido para este nome de host.".into(),
            C::Revoked => "O certificado do servidor foi revogado.".into(),
            C::BadSignature => "A assinatura do certificado do servidor é inválida.".into(),
            C::Other(o) if format!("{o:?}").contains("CaUsedAsEndEntity") => {
                "O servidor apresentou um certificado de autoridade (CA) como certificado final, típico de certificado autoassinado gerado com CA:TRUE. Gere o certificado do servidor sem CA:TRUE, assinado por uma CA de teste que você adiciona nas configurações TLS.".into()
            }
            other => format!("Certificado do servidor rejeitado: {other:?}."),
        },
        E::InvalidMessage(_) => "O servidor não respondeu com TLS válido (o endereço pode ser http:// em vez de https://).".into(),
        E::AlertReceived(alert) => {
            let a = format!("{alert:?}");
            if a.contains("Certificate") {
                format!("O servidor recusou a negociação TLS ({a}); ele pode exigir um certificado de cliente (mTLS) válido.")
            } else {
                format!("O servidor encerrou a negociação TLS com o alerta {a}.")
            }
        }
        E::NoCertificatesPresented => "O servidor não apresentou certificado.".into(),
        E::PeerIncompatible(p) => format!("Servidor incompatível com as versões/cifras TLS suportadas: {p:?}."),
        other => format!("Falha na negociação TLS: {other}."),
    }
}
