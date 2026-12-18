//! Montagem do corpo da requisição e armazenamento do corpo da resposta.

use crate::local_file_error;
use std::path::Path;
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use workbench_core::{Body, ErrorKind, ExecutionError, MultipartValue, Phase, ResponseBody};

/// Corpo pronto para o reqwest.
pub(crate) enum OutgoingBody {
    None,
    /// Corpo com tamanho conhecido.
    Bytes(Vec<u8>),
    /// Arquivo transmitido em streaming, com tamanho conhecido.
    File { body: reqwest::Body, len: u64 },
    Multipart(reqwest::multipart::Form),
}

pub(crate) async fn build(body: &Body) -> Result<OutgoingBody, ExecutionError> {
    if body.is_none() {
        return Ok(OutgoingBody::None);
    }
    if let Some(bytes) = body.inline_bytes() {
        return Ok(OutgoingBody::Bytes(bytes));
    }
    match body {
        Body::Binary { path, .. } => {
            let file = open(path, "arquivo do corpo").await?;
            let len = file
                .metadata()
                .await
                .map_err(|e| local_file_error("arquivo do corpo", path, &e))?
                .len();
            Ok(OutgoingBody::File { body: reqwest::Body::from(file), len })
        }
        Body::Multipart { fields } => {
            let mut form = reqwest::multipart::Form::new();
            for field in fields.iter().filter(|f| f.enabled) {
                let part = match &field.value {
                    MultipartValue::Text { value, content_type } => {
                        let part = reqwest::multipart::Part::text(value.clone());
                        with_mime(part, content_type.as_deref(), &field.name)?
                    }
                    MultipartValue::File { path, file_name, content_type } => {
                        let file = open(path, "arquivo do multipart").await?;
                        let len = file
                            .metadata()
                            .await
                            .map_err(|e| local_file_error("arquivo do multipart", path, &e))?
                            .len();
                        let name = file_name.clone().unwrap_or_else(|| {
                            path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into())
                        });
                        let guessed = content_type.clone().unwrap_or_else(|| guess_mime(path));
                        let part = reqwest::multipart::Part::stream_with_length(file, len).file_name(name);
                        with_mime(part, Some(&guessed), &field.name)?
                    }
                };
                form = form.part(field.name.clone(), part);
            }
            Ok(OutgoingBody::Multipart(form))
        }
        _ => unreachable!("corpos textuais são tratados por inline_bytes"),
    }
}

fn with_mime(
    part: reqwest::multipart::Part,
    mime: Option<&str>,
    field: &str,
) -> Result<reqwest::multipart::Part, ExecutionError> {
    match mime {
        None => Ok(part),
        Some(m) => part.mime_str(m).map_err(|_| {
            ExecutionError::new(
                ErrorKind::Validation,
                Phase::Prepare,
                format!("Content-Type inválido no campo multipart '{field}': '{m}'."),
            )
        }),
    }
}

async fn open(path: &Path, what: &str) -> Result<tokio::fs::File, ExecutionError> {
    tokio::fs::File::open(path).await.map_err(|e| local_file_error(what, path, &e))
}

/// Tipo MIME pela extensão (lista curta e explícita; o usuário pode sobrescrever).
fn guess_mime(path: &Path) -> String {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "json" => "application/json",
        "xml" => "application/xml",
        "txt" | "log" => "text/plain",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        _ => "application/octet-stream",
    }
    .to_string()
}

/// Destino do corpo da resposta: memória até `limit`, arquivo temporário depois.
pub(crate) struct BodySink {
    limit: u64,
    head: Vec<u8>,
    file: Option<(tokio::fs::File, tempfile::TempPath)>,
    size: u64,
}

impl BodySink {
    pub(crate) fn new(limit: u64) -> Self {
        Self { limit, head: Vec::new(), file: None, size: 0 }
    }

    pub(crate) async fn write(&mut self, chunk: &[u8]) -> Result<(), ExecutionError> {
        self.size += chunk.len() as u64;
        if self.file.is_none() && self.size > self.limit {
            let tmp = tempfile::Builder::new()
                .prefix("http-workbench-")
                .suffix(".body")
                .tempfile()
                .map_err(sink_error)?;
            let (std_file, path) = tmp.into_parts();
            let mut file = tokio::fs::File::from_std(std_file);
            file.write_all(&self.head).await.map_err(sink_error)?;
            self.file = Some((file, path));
        }
        match &mut self.file {
            Some((file, _)) => {
                let room = self.limit.saturating_sub(self.head.len() as u64) as usize;
                self.head.extend_from_slice(&chunk[..room.min(chunk.len())]);
                file.write_all(chunk).await.map_err(sink_error)
            }
            None => {
                self.head.extend_from_slice(chunk);
                Ok(())
            }
        }
    }

    pub(crate) async fn finish(self) -> Result<ResponseBody, ExecutionError> {
        match self.file {
            None => Ok(ResponseBody::in_memory(self.head)),
            Some((mut file, path)) => {
                file.flush().await.map_err(sink_error)?;
                drop(file);
                Ok(ResponseBody {
                    size: self.size,
                    head: self.head,
                    complete_in_memory: false,
                    file: Some(path.to_path_buf()),
                    file_guard: Some(Arc::new(path)),
                })
            }
        }
    }
}

fn sink_error(e: std::io::Error) -> ExecutionError {
    ExecutionError::new(
        ErrorKind::Internal,
        Phase::ReceiveBody,
        "Falha ao gravar o corpo da resposta em arquivo temporário.",
    )
    .with_details(vec![e.to_string()])
}
