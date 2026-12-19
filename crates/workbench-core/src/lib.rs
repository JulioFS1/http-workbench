//! # workbench-core
//!
//! Núcleo de domínio do HTTP Workbench. Este crate define a **estrutura interna única
//! de requisição** ([`HttpRequest`]) usada pelo construtor visual, pelo importador
//! cURL e pelos modelos salvos, além do modelo de resposta ([`HttpResponse`]), da
//! taxonomia de erros de execução ([`ExecutionError`]) e da validação
//! ([`validation::validate`]).
//!
//! O crate não depende de interface gráfica nem do motor HTTP: ele descreve *o que*
//! deve ser enviado. O crate `workbench-executor` decide *como* enviar.

pub mod cookie_jar;
pub mod diagnostics;
pub mod digest_auth;
pub mod error;
pub mod format;
pub mod http;
pub mod inspect;
pub mod json_tree;
pub mod preview;
pub mod request;
pub mod response;
pub mod secret;
pub mod sensitive;
pub mod status_codes;
pub mod validation;
pub mod variables;

pub use error::{ErrorKind, ExecutionError, Phase};
pub use http::headers::{Header, is_sensitive_header};
pub use http::method::Method;
pub use request::{HttpRequest, PreparedRequest, RequestCookie};
pub use request::auth::{ApiKeyLocation, Auth, OAuth2ClientAuth, OAuth2Config, OAuth2Grant};
pub use request::body::{Body, FormField, MultipartField, MultipartValue};
pub use request::settings::{
    ClientIdentity, HttpVersionPref, ProxyAuth, ProxyConfig, ProxyMode, RedirectSettings,
    RequestSettings, RetryPolicy, Timeouts, TlsSettings,
};
pub use request::url::QueryParam;
pub use response::{
    HttpResponse, RedirectHop, ResponseBody, ResponseCookie, ResponseHeader, SentRequest,
    Timeline, TimelineEvent,
};
pub use secret::Secret;
pub use validation::{Issue, IssueCode, Severity, ValidationReport};
