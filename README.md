# HTTP Workbench

Ferramenta desktop em Rust para construir, executar, analisar e salvar chamadas HTTP.

> **Estado atual: Etapas 1 a 6 concluídas.** Motor HTTP testado, aplicativo
> desktop (Tauri 2 + Svelte 5) para construir, executar e cancelar requisições,
> importador de comandos cURL, análise da resposta (status explicado em
> português, Pretty/Raw, busca, timeline, imagens, hex e download),
> pré-visualização isolada de HTML e PDF, e persistência local: coleções e
> modelos, ambientes com variáveis `{{nome}}`, histórico e cofre de segredos.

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
│       ├── status_codes.rs # base de status em português (data/status_codes.json)
│       ├── json_tree.rs  # parser JSON fiel: números como texto, ordem e chaves duplicadas
│       ├── inspect.rs    # tipo do corpo, visualização Pretty, imagem, hex, nome do arquivo
│       ├── format.rs     # reindentação de JSON/XML preservando os tokens
│       ├── preview.rs    # regras de segurança do preview HTML (CSP, sandbox, <base>)
│       ├── variables.rs  # {{variáveis}}: referências, resolução, ciclos e indefinidas
│       ├── diagnostics.rs # resultado do diagnóstico de conexão
│       ├── cookie_jar.rs # regras do pote de cookies (RFC 6265: domínio, caminho, expiração)
│       ├── sensitive.rs  # localiza todos os campos com credenciais de um HttpRequest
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
├── workbench-importer/   # trait Importer; curl/ (tokenize.rs: Bash/PowerShell/CMD, options.rs, mod.rs),
│                         # har.rs, normalize.rs (regras comuns) e export/ (cURL, HAR, tratamento de credenciais)
├── workbench-storage/    # persistência SQLite (rusqlite, migrações por user_version)
│   └── src/
│       ├── db.rs         # esquema e migrações
│       ├── vault.rs      # cofre: XChaCha20-Poly1305, chave no armazenamento seguro do SO
│       ├── seal.rs       # HttpRequest → JSON sem credenciais + referências ao cofre (e volta)
│       ├── collections.rs # coleções, pastas, modelos (criar, salvar, duplicar, mover, buscar)
│       ├── environments.rs # variáveis globais e por ambiente, ambiente ativo
│       ├── cookies.rs    # pote de cookies persistente por ambiente (valores no cofre)
│       └── history.rs    # histórico com retenção e privacidade configuráveis
├── workbench-cli/        # binário `workbench` para usar o motor sem interface
└── workbench-app/        # app Tauri 2: comandos finos (src/lib.rs, src/storage_cmds.rs) sobre
                          # src/api.rs, src/preview.rs, src/workspace.rs (execução + variáveis + histórico)
                          # e src/transfer.rs (exportar/importar coleções, HAR como coleção)
ui/                       # frontend Svelte 5 + TypeScript (Vite)
└── src/
    ├── lib/bindings/     # tipos TS GERADOS dos modelos Rust (ts-rs) — não editar
    ├── lib/api.ts        # chamadas tipadas aos comandos Tauri
    ├── lib/state.svelte.ts  # estado: a requisição é o próprio HttpRequest do core
    └── components/       # barra de requisição, abas Params/Headers/Auth/Body/Cookies/Settings, resposta
```

**Regra fundamental:** o construtor visual, o importador cURL e os modelos salvos
usarão a mesma estrutura `workbench_core::HttpRequest`. `HttpRequest::prepare()` é o
único lugar que aplica autenticação, cookies, `Content-Type` e `User-Agent`, então a
interface e o motor mostram e enviam exatamente o mesmo.

## Compilar e testar

Requisitos: Rust stable ≥ 1.89. No Windows, Visual Studio Build Tools com C++.
O backend TLS (rustls com aws-lc-rs) compila código C; se a compilação falhar no
Windows, instale também CMake e NASM.

```bash
cargo build
cargo test          # testes Rust (unitários + integração com servidores locais)
cargo clippy --all-targets
npm run check && npm test   # tipos do frontend e testes TS
```

## Rodar o aplicativo

Requisitos adicionais: Node.js 20+ e os
[pré-requisitos do Tauri](https://v2.tauri.app/start/prerequisites/) (no Windows,
WebView2, que já vem no Windows 10/11).

```bash
npm install
npm run tauri dev          # desenvolvimento com recarga automática
npm run tauri build        # instalador em target/release/bundle
```

Ctrl+Enter envia; durante a execução o botão Send vira Cancelar.

**Tamanho dos painéis:** arraste a divisória entre a barra lateral e a área de
trabalho, ou entre a requisição e a resposta. Os diálogos (Importar, Exportar,
Diagnóstico, Preferências e formulários) mudam de tamanho pelas bordas direita e
inferior ou pelo canto. Com o foco numa divisória, as setas também ajustam. Duplo
clique restaura aquele tamanho; em Preferências (⚙) há um botão para restaurar todos.
Os tamanhos são lembrados ao reabrir o app.

Depois de alterar modelos no `workbench-core`, regenere os tipos do frontend com
`npm run bindings` e confira com `npm run check`.

## Analisar a resposta

* **Status:** o código vem com a explicação da base local (categoria, significado,
  causas comuns e o que fazer). A frase enviada pelo servidor aparece como veio e
  nunca é substituída; quando difere do nome padrão, isso é indicado. Códigos não
  oficiais (nginx, Cloudflare...) são marcados com a origem; códigos fora da base
  recebem a explicação genérica da categoria.
* **Pretty:** JSON vira uma árvore expansível montada por um parser próprio
  (`core::json_tree`): números ficam como foram escritos (sem perda de precisão),
  a ordem das chaves é mantida e chaves duplicadas são sinalizadas. Strings com
  escapes mostram o texto original e o decodificado. XML é reindentado. Corpos
  inválidos mostram o erro com linha e coluna; o Raw continua intacto.
* **Raw:** o texto exatamente como recebido, com números de linha.
* **Busca** (Pretty, Raw e hex): destaque de todas as ocorrências, Enter/Shift+Enter
  para navegar; na árvore, os nós recolhidos se abrem até a ocorrência.
* **Copiar bruto / formatado** e **Baixar**: o download grava o corpo completo,
  byte a byte, mesmo quando ele passou para arquivo temporário. As 20 respostas mais
  recentes ficam disponíveis para download.
* **Imagens** (PNG, JPEG, GIF, WebP, BMP, ICO, AVIF, SVG como `<img>`, sem scripts) e
  **binários** (dump hexadecimal dos primeiros 64 KB).
* **Timeline** em cascata com os eventos medidos pelo motor e os redirecionamentos.

As listas grandes são virtualizadas (só as linhas visíveis vão para o DOM).

## Pré-visualizar HTML e PDF

**HTML (aba Preview).** O documento é servido pelo protocolo próprio `preview://`
a partir de um token aleatório, com um CSP restritivo (`core::preview::csp`), e
exibido num `<iframe sandbox>` sem permissões. Por padrão:

* nenhum script roda (sandbox + `script-src 'none'`);
* formulários, pop-ups, frames, plugins e navegação ficam bloqueados (o CSP do app
  só aceita frames do `preview://`);
* nada é carregado da rede: imagens, CSS e fontes externas aparecem vazios.

A opção **Carregar recursos externos** libera imagens, CSS e fontes da internet e
insere um `<base href>` com a URL final, para os caminhos relativos funcionarem.
Esses recursos são buscados pelo WebView, não pelo motor HTTP: não usam o proxy,
os cookies nem as configurações TLS da requisição.

**JavaScript** só roda em **Abrir com JavaScript…**, após um aviso de risco, numa
janela separada:

* os comandos do app exigem permissão (`build.rs` → `AppManifest`), concedida só à
  janela principal (`capabilities/default.json`). A janela de preview não tem
  capability nenhuma: uma chamada ao app recebe "not allowed on window preview-…"
  (conferido com um script hostil);
* navegação para fora do `preview://` e novas janelas são negadas;
* o contexto do navegador é próprio (cookies e armazenamento separados da janela
  principal, apagados ao reiniciar o app);
* sem a opção de rede, a janela usa como proxy uma porta local que só fecha as
  conexões. Assim, nem as conexões antecipadas que o WebView abre ao clicar num link
  saem da máquina.

**PDF (aba PDF).** Renderizado com o pdf.js (pdfjs-dist 6) em canvas, página a
página conforme a rolagem, com zoom, seleção de texto e busca. JavaScript de PDF e
XFA não são executados. As fontes padrão, os mapas de caracteres e os decodificadores
são servidos localmente (`npm run pdfjs-assets`, executado por `dev` e `build`).

## Coleções, ambientes e histórico

Os dados ficam em `workbench.db` (SQLite) na pasta de dados do aplicativo
(`%APPDATA%\dev.httpworkbench.app` no Windows, `~/.local/share/dev.httpworkbench.app`
no Linux, `~/Library/Application Support/dev.httpworkbench.app` no macOS).

* **Modelos:** "Salvar como…" grava a requisição do construtor numa coleção ou pasta;
  "Salvar" (Ctrl+S) atualiza o modelo aberto. Editar o construtor **nunca** altera o
  modelo sozinho: um ● indica alterações não salvas, e abrir outro modelo pede
  confirmação. Coleções e pastas podem ser criadas, renomeadas e excluídas; modelos
  podem ser renomeados, duplicados, movidos, excluídos e buscados por nome, descrição,
  URL ou método.
* **Credenciais:** ao salvar, senhas, tokens, chaves de API, valores de headers e
  parâmetros sensíveis, cookies, campos de formulário sensíveis, senha do proxy e do
  PKCS#12 e a senha embutida na URL saem do JSON do modelo e vão para o cofre,
  cifrados com XChaCha20-Poly1305 (o id do segredo entra como dado autenticado). A
  chave de 256 bits fica no armazenamento seguro do sistema (Credential Manager,
  Keychain ou Secret Service), nunca no banco. Valores que são só `{{variável}}`
  ficam no modelo, pois não contêm o segredo.
* **Ambientes:** Desenvolvimento, Homologação e Produção são criados no primeiro uso.
  Variáveis globais valem sempre; as do ambiente ativo sobrescrevem as de mesmo
  nome. Variáveis marcadas com 🔒 vão para o cofre, nunca voltam para a tela (só
  podem ser substituídas) e seus valores são mascarados na URL final, nos headers
  enviados, nas mensagens de erro e no histórico. Variável indefinida ou ciclo
  (`a → b → a`) bloqueia o envio com a lista dos nomes.
* **Histórico:** cada execução é registrada com método, URL (credenciais
  mascaradas), status ou erro, duração, tamanho, modelo e ambiente. Por padrão:
  500 registros, 30 dias e **sem corpos** de requisição ou resposta. Guardar corpos
  é opção explícita, com aviso. Reabrir um item coloca a requisição no construtor
  como não salva.

## Autenticação: Digest e OAuth 2.0

* **Digest** (RFC 7616): MD5, MD5-sess, SHA-256 e SHA-256-sess, `qop=auth` ou sem
  qop, `userhash`. A primeira tentativa vai sem credenciais; ao receber `401` com o
  desafio, o motor calcula a resposta e reenvia (a timeline mostra as duas etapas).
  `-u user:senha --digest` do cURL é importado como Digest.
* **OAuth 2.0**: Client Credentials e Authorization Code com PKCE (S256), além de
  renovação por refresh token. "Obter token" é sempre uma ação explícita: no
  Authorization Code, o navegador do sistema abre a página do provedor e o código
  volta para `http://127.0.0.1:<porta>/callback` (porta aleatória ou fixa, conforme o
  cadastro no provedor); o `state` é conferido e a espera pode ser cancelada (limite
  de 5 minutos). A chamada ao endpoint de token usa o mesmo motor e herda TLS, proxy
  e timeouts da requisição. O token vai em `Authorization: Bearer` e é guardado no
  cofre ao salvar o modelo, junto com o client secret e o refresh token. Erros do
  provedor (`invalid_client`, `invalid_grant`...) aparecem explicados.

## Cookies persistentes

Na aba Cookies, "Manter cookies entre requisições" liga o pote (desligado por
padrão). Com ele ligado, os `Set-Cookie` da resposta são guardados e reenviados nas
próximas requisições conforme domínio, caminho, `Secure` e expiração (RFC 6265).
Há um pote por ambiente (e um para "sem ambiente"); excluir o ambiente leva junto
os cookies. Os valores ficam no cofre e só são lidos quando a requisição é enviada
ou quando o usuário clica para ver. Dá para editar o valor, excluir um cookie ou
limpar o pote. Cookies de sessão (sem `Expires`/`Max-Age`) somem ao fechar o app.
Os cookies da tabela manual têm prioridade sobre os do pote com o mesmo nome, e um
header `Cookie` escrito à mão desliga o pote naquela requisição. As notas do
"Enviado" dizem quais cookies foram enviados, guardados, removidos ou recusados. O
histórico guarda a requisição do construtor, sem os cookies do pote.

## Importar cURL

Clique em **Importar** ou cole um `curl ...` na barra de URL. O comando é apenas
interpretado (nunca executado). A requisição vai para o construtor com a lista de
avisos, para revisão antes do envio. São aceitas as sintaxes Bash, PowerShell
(`curl.exe`, crase) e Windows CMD (`^`, inclusive o "Copy as cURL (cmd)" do Chrome).

Regras de fidelidade: os padrões do cURL valem (sem `-L` não segue
redirecionamentos, sem `--compressed` não envia `Accept-Encoding`, `-d` usa
`application/x-www-form-urlencoded`); headers repetidos e a query original são
preservados; o corpo é mantido byte a byte. Um `Authorization: Bearer/Basic` único
é movido para a aba Auth e um header `Cookie` para a aba Cookies, com nota.
Opções desconhecidas ou sem equivalente (`--ntlm`, `--resolve`, `--cookie-jar`,
arquivos `@arquivo` que precisariam ser lidos...) geram avisos; opções de saída
do terminal (`-s`, `-v`, `-o`...) geram uma nota. Os avisos nunca mostram senhas
ou tokens.

## Importar HAR e coleções

O mesmo diálogo **Importar** aceita um HAR (colado ou por **Abrir arquivo…**) e
lista as entradas, com valores de parâmetros sensíveis mascarados. Uma entrada vai
para o construtor, ou **Importar todas como coleção** cria uma coleção nova. A URL é
usada como gravada (codificação original), pseudo-headers do HTTP/2 (`:authority`...)
e headers gerados pelo motor (`Host`, `Content-Length`) saem com nota, e as regras de
Authorization e Cookie são as mesmas do cURL. Entradas `data:`, `blob:` e CONNECT
não são importáveis. O diálogo também reconhece uma coleção exportada pelo Workbench.

## Exportar

* **Requisição** (botão **Exportar…**): cURL para Bash ou PowerShell (`curl.exe`) e
  HAR 1.2. O comando reproduz o que o motor envia: autenticação, cookies,
  `Content-Type`, corpo byte a byte, `-L`/`--max-redirs`, `--compressed`, `-k`,
  versão HTTP, proxy, CA, certificado de cliente e timeouts. O que não tem
  equivalente vira nota. Basic e Digest saem como `-u`.
* **Coleção** (⇩ na coleção): arquivo JSON com pastas e modelos, que pode ser
  importado de volta.
* **Credenciais**: trocar por `{{variável}}` (padrão; a lista de variáveis acompanha a
  exportação), remover ou mascarar (`********`). Para uma requisição também é possível
  manter os valores reais, com aviso; coleções nunca saem com credenciais. Os campos
  tratados são os mesmos que vão para o cofre.

## Diagnóstico de conexão

O botão **Diagnosticar** mede separadamente a resolução DNS, a conexão TCP e a
negociação TLS do servidor da requisição (com as variáveis do ambiente resolvidas)
e mostra a versão TLS, a cifra, o ALPN oferecido e negociado, se a cadeia é
confiável para o host e cada certificado (assunto, emissor, validade, nomes, chave,
série e SHA-256). Nenhuma requisição HTTP é enviada: a conexão é aberta, o TLS é
negociado e a conexão é fechada. Respeita o timeout de conexão, as CAs adicionais,
a opção de CAs do sistema, a validação TLS e o certificado de cliente da requisição.
A cadeia aparece mesmo quando não é confiável (com o motivo); com certificado de
cliente configurado, uma cadeia não confiável interrompe a negociação antes de o
certificado ser enviado. Não entra no histórico.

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
| Cookies | envio manual; leitura de `Set-Cookie` na resposta; pote persistente por ambiente (opcional) |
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
  redirecionamentos; os tempos separados vêm do **Diagnosticar**, que abre uma
  conexão própria (os números podem diferir um pouco dos da execução).
* **Diagnóstico:** conecta direto ao servidor, sem proxy (há nota quando a requisição
  usa proxy). Usa o resolvedor do sistema e tenta os endereços na ordem retornada,
  sem "Happy Eyeballs". Para detectar a recusa do certificado de cliente no TLS 1.3,
  espera até 300 ms por um alerta após a negociação (fora do tempo medido).
* **CONNECT** é enviado, mas não abre um túnel utilizável (aviso na validação).
* **HTTP/3**: o suporte do reqwest ainda é instável (na 0.13.5 continua exigindo
  `--cfg reqwest_unstable`), então a validação recusa e explica o motivo.
* **PFX/P12**: o rustls não lê PKCS#12, então o arquivo é convertido para PEM em
  memória (`p12-keystore`, Rust puro: PBES2/AES e os legados 3DES/RC2). Nada vai
  para o disco. Chaves aceitas: RSA, ECDSA P-256/P-384 e Ed25519. Chaves PEM
  protegidas por senha continuam sem suporte (use PEM sem senha ou PFX).
* **Digest:** `qop=auth-int` (hash do corpo) e SHA-512-256 não são suportados e
  geram erro explícito. Com Digest, um corpo é enviado duas vezes (na tentativa que
  recebe o desafio e na autenticada), pois o nonce só existe depois do primeiro 401.
* **OAuth 2.0:** o token não é renovado automaticamente; quando expira, a validação
  avisa e o botão "Renovar token" faz a troca. Fluxos implícito e de senha (ambos
  desaconselhados pela especificação atual) e device code não estão disponíveis; um
  token obtido por fora pode ser colado no campo do token. As chamadas ao endpoint de
  token não entram no histórico.
* **Proxy global:** as requisições com proxy "Proxy global" usam o proxy das
  Preferências (⚙ na barra lateral; padrão: proxy do sistema). A senha fica no cofre.
* **Pote de cookies:** sem a Public Suffix List, um `Domain` é aceito quando casa
  com o host e tem um ponto (recusa `Domain=com`, mas aceitaria `Domain=co.uk` vindo
  de `x.co.uk`). Só os `Set-Cookie` da resposta final são guardados: os recebidos em
  respostas intermediárias de redirecionamento não são capturados, e os cookies do
  pote não são recalculados para o destino de um redirecionamento (o `Cookie` da
  primeira requisição segue enquanto o host for o mesmo). Sem cofre disponível,
  nenhum cookie é guardado e a nota explica. `SameSite` é guardado e exibido, mas não
  filtra o envio (não há "site de origem" numa ferramenta de requisições).
* **Exportação:** as variáveis `{{nome}}` da requisição não são resolvidas (o texto
  sai com `{{nome}}`). O HAR exportado leva só a requisição (resposta com `status: 0`)
  e, em multipart ou corpo de arquivo, só o nome do arquivo. Credenciais dentro de
  corpos livres (JSON, texto) não são detectadas, como no cofre. O cURL aceita um só
  `--cacert`, não tem timeout de leitura equivalente e usa as variáveis de ambiente
  no lugar do proxy do sistema (há nota em cada caso). No Windows PowerShell 5.1,
  aspas duplas em argumentos de programas externos são removidas: para JSON, use o
  PowerShell 7.3+ ou o formato Bash.
* **HAR importado:** o HAR não guarda o conteúdo de arquivos enviados em multipart
  (o campo é criado e o arquivo precisa ser escolhido) nem corpos binários.
* Cada execução cria um cliente novo, então não há reaproveitamento de conexão
  entre execuções.
* **Limites de visualização:** a interface recebe até 2 MiB de texto do corpo. Acima
  disso o Raw mostra o início e a Pretty não formata (formatar só o começo geraria
  um documento incompleto); o download continua completo. A árvore JSON vai até
  200 mil nós; acima disso a Pretty mostra o texto reindentado. Imagens até 10 MiB.
* **Preview:** HTML até 20 MiB e PDF até 50 MiB; acima disso, use Baixar. O
  isolamento da janela com JavaScript foi conferido no WebKitGTK (Linux). No Windows
  (WebView2) a configuração é a mesma (permissões, pasta de dados e proxy próprios),
  mas ainda não foi testada lá.
* **Preview com recursos externos** no painel usa a rede do WebView da janela
  principal (sem o proxy e o TLS da requisição), e o servidor fica sabendo que o
  documento foi aberto. Por isso a opção vem desligada e mostra um aviso.
* **Segredos e serialização:** `Secret` serializa o valor real, porque o modelo
  trafega entre o motor e a interface (só em memória). Em disco, os segredos viram
  referências ao cofre.
* **Cofre indisponível:** se o armazenamento seguro do sistema não responder (no
  Linux, é preciso um serviço Secret Service ativo, como GNOME Keyring ou KWallet),
  o app avisa e salva os modelos **sem** as credenciais, listando quais ficaram de
  fora. Nada é gravado em texto puro. Se a chave do sistema for apagada, os segredos
  já gravados não podem mais ser lidos (o app avisa e os campos ficam vazios).
* **Credenciais dentro de corpos livres** (JSON, XML ou texto) não são detectadas
  automaticamente. Use uma variável secreta (`{{senha}}`) no corpo para que o valor
  vá para o cofre. Por isso o histórico não guarda corpos por padrão.
* **Mascaramento na exibição:** valores secretos com menos de 4 caracteres não são
  mascarados nos textos exibidos (mascarar todo "1" deixaria a tela ilegível).
* **Variáveis em parâmetros de query:** o valor é codificado para a URL, exceto `%`,
  que é mantido para não codificar duas vezes um valor já codificado.
* **Banco local não cifrado:** URLs, nomes e corpos (se ativados) ficam em texto no
  SQLite; só as credenciais são cifradas.

## Situação das etapas

7. Concluída: certificados PFX/P12, proxy global, Digest, OAuth 2.0, cookies
   persistentes, importação de HAR, exportação e diagnóstico de conexão. HTTP/3 segue
   indisponível até o reqwest estabilizá-lo.
