// Os comandos do app exigem permissão explícita (allow-<comando>). Só a janela
// principal recebe essas permissões (capabilities/default.json); as janelas de
// pré-visualização não recebem nenhuma e, portanto, não alcançam o app.
const COMMANDS: &[&str] = &[
    "app_defaults",
    "import_curl",
    "looks_like_curl",
    "split_url",
    "join_url",
    "validate_request",
    "prepare_request",
    "format_body",
    "file_info",
    "execute_request",
    "cancel_request",
    "save_response_body",
    "status_codes",
    "create_preview",
    "open_preview_window",
    "pdf_bytes",
];

fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("falha ao gerar o manifesto de permissões do app");
}
