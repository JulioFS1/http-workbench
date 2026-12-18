# HTTP Workbench

Ferramenta desktop em Rust para construir, executar, analisar e salvar chamadas HTTP.

> **Estado atual: Etapa 1 (núcleo HTTP) concluída.** Há motor HTTP funcional e
> testado, utilizável por uma CLI mínima. A interface gráfica (Tauri 2) vem na Etapa 2.

## Estrutura

```
crates/
├── workbench-core/       # Domínio puro, sem UI e sem motor HTTP
│   └── src/
│       ├── http/         # Method (aberto a métodos personalizados), Header
│       ├── request/      # HttpRequest: url+query, auth, body, settings, prepare()
│       ├── response.rs   # HttpResponse, ResponseBody, Timeline, RedirectHop, SentRequest
│       ├── error.rs      # ExecutionError { kind, phase, message, details }
│       ├── validation.rs # erros (bloqueiam) e avisos (informam)
│       └── secret.rs     # Secret: nunca aparece em Debug/Display/logs
├── workbench-executor/   # Motor: reqwest 0.13 + rustls + tokio
│   └── src/
│       ├── lib.rs        # Executor::execute (assíncrono, cancelável, com retry opcional)
│       ├── body.rs       # corpo de saída (streaming de arquivos) e de entrada (memória → arquivo)
│       ├── classify.rs   # erro do motor → DNS / conexão / TLS / proxy / timeout / protocolo...
│       ├── tls.rs        # CAs extras, mTLS (PEM), desativação explícita da validação
│       ├── proxy.rs      # direto / sistema / personalizado (HTTP, HTTPS, SOCKS5) com auth
│       ├── redirect.rs   # política com registro da cadeia de redirecionamentos
│       └── cookies.rs    # leitura de Set-Cookie
└── workbench-cli/        # binário `workbench` para usar o motor sem interface
```

**Regra fundamental:** o construtor visual, o importador cURL e os modelos salvos
usarão a mesma estrutura `workbench_core::HttpRequest`. `HttpRequest::prepare()` é o
único lugar que aplica autenticação, cookies, `Content-Type` e `User-Agent`, então a
interface e o motor mostram e enviam exatamente o mesmo.

## Compilar e testar

Requisitos: Rust stable ≥ 1.85. No Windows, Visual Studio Build Tools com C++.
O backend TLS (rustls com aws-lc-rs) compila código C; se a compilação falhar no
Windows, instale também CMake e NASM.

```bash
cargo build
cargo test          # 52 testes (unitários + integração com servidores locais)
cargo clippy --all-targets
```

## Usar pela CLI

```bash
cargo run -p workbench-cli -- exemplo > req.json     # modelo de requisição em JSON
cargo run -p workbench-cli -- validar req.json
cargo run -p workbench-cli -- executar req.json [--corpo-completo] [--salvar resposta.bin]
```

Ctrl+C cancela a execução. Tokens e senhas aparecem mascarados na saída.

## O que a Etapa 1 cobre

| Área | Situação |
|---|---|
| Métodos | 9 padrão + qualquer token personalizado (`PURGE`, `PROPFIND`, `get`...) |
| URL / query | parâmetros ordenados, repetidos, sem `=`, ativáveis; texto original preservado |
| Headers | lista ordenada, repetidos, ativáveis, validação contra injeção CR/LF |
| Auth | None, Basic, Bearer, API Key (header ou query), personalizada (headers/query) |
| Cookies | envio manual; leitura de `Set-Cookie` na resposta |
| Body | none, raw, JSON, XML, text, HTML, form-urlencoded, multipart (texto + arquivos), binário de arquivo (streaming) |
| Validação | JSON/XML sintático, corpo em GET/HEAD/TRACE (aviso, nunca descarta), arquivos inexistentes, TLS desligado, sem timeout... |
| Execução | assíncrona, cancelável em qualquer fase, timeouts de conexão/leitura/total, retry desligado por padrão e nunca automático para métodos não idempotentes |
| Protocolo | Automático, HTTP/1.1, HTTP/2 (inclusive h2c) |
| TLS | validação ligada por padrão, CAs extras (PEM/DER), certificado de cliente PEM |
| Proxy | por requisição ou global: direto, sistema, HTTP/HTTPS/SOCKS5 com autenticação |
| Redirecionamentos | seguir/não seguir, limite, cadeia registrada |
| Resposta | status, frase do servidor (separada), versão, headers, cookies, tempo, tamanho, URL final, timeline; corpo grande vai para arquivo temporário |
| Erros | validação, arquivo local, DNS, conexão, TLS, proxy, timeout, protocolo, recebimento, redirecionamento, cancelamento, não suportado, interno; sempre com fase e detalhes técnicos |

## Limitações técnicas reais (informadas ao usuário)

* **Grafia dos headers:** o motor normaliza nomes para minúsculas. Em HTTP/1.1 dá
  para enviar em Title-Case (`http1_title_case_headers`), mas não a grafia exata
  de cada um. Em HTTP/2 o próprio protocolo exige minúsculas.
* **Ordem de headers intercalados:** `A, B, A` é enviado como `A, A, B` (limitação
  do `http::HeaderMap`). A ordem entre valores repetidos é mantida e uma nota é
  registrada em `SentRequest::notes`.
* **Headers adicionados pelo motor:** `Host`, `Accept: */*` (se ausente),
  `Accept-Encoding` (se a descompressão estiver ativa) e `Content-Length`. Todos
  ficam listados nas notas.
* **Timeline:** o reqwest não expõe tempos separados de DNS, TCP e TLS. A timeline
  mostra preparação, envio, headers recebidos, primeiro byte, fim do corpo e
  redirecionamentos.
* **CONNECT** é enviado, mas não abre um túnel utilizável (aviso na validação).
* **HTTP/3**: o suporte do reqwest ainda é instável (exige `--cfg reqwest_unstable`),
  então a validação recusa e explica o motivo.
* **PFX/P12**: o backend rustls não carrega PKCS#12. A mensagem orienta a converter
  para PEM.
* Cada execução cria um cliente novo, então não há reaproveitamento de conexão
  entre execuções.
* **Segredos e serialização:** `Secret` serializa o valor real, porque o modelo
  trafega entre o motor e a interface. A gravação em disco (Etapa 6) vai trocar os
  segredos por referências ao cofre do sistema.

## Próximas etapas

2. Interface Tauri 2 (construtor, Send/Cancel) · 3. Importador cURL ·
4. Base de status HTTP em português e formatação · 5. Preview HTML isolado ·
6. SQLite, coleções, ambientes/variáveis, histórico, cofre de segredos ·
7. OAuth 2.0, Digest, mTLS testado ponta a ponta, HAR, exportação.
