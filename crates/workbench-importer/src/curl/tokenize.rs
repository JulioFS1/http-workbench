//! Divisão de uma linha de comando em argumentos, como o shell faria, sem
//! executar nada (sem expansão de variáveis, globbing ou substituição de
//! comandos; esses casos geram avisos).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum Dialect {
    /// Detectar pelo texto.
    #[default]
    Auto,
    /// Bash/zsh/sh (também o "Copy as cURL (bash)" dos navegadores).
    Bash,
    PowerShell,
    /// Windows CMD (também o "Copy as cURL (cmd)" do Chrome).
    Cmd,
}

impl Dialect {
    pub fn name(self) -> &'static str {
        match self {
            Dialect::Auto => "auto",
            Dialect::Bash => "bash",
            Dialect::PowerShell => "powershell",
            Dialect::Cmd => "cmd",
        }
    }
}

/// Resultado da tokenização.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tokens {
    pub args: Vec<String>,
    pub dialect: Dialect,
    /// Avisos sobre construções de shell que não foram interpretadas.
    pub notes: Vec<String>,
}

/// Escolhe o dialeto pelo texto: continuação com `^` ou `^"` indicam CMD;
/// continuação com crase ou `curl.exe` indicam PowerShell; senão, Bash.
pub fn detect(input: &str) -> Dialect {
    let lines: Vec<&str> = input.lines().map(str::trim_end).collect();
    if input.contains("^\"") || lines.iter().any(|l| l.ends_with('^')) {
        return Dialect::Cmd;
    }
    let first = input.trim_start().to_ascii_lowercase();
    if lines.iter().any(|l| l.ends_with('`')) || first.starts_with("curl.exe") || first.starts_with("& curl") {
        return Dialect::PowerShell;
    }
    Dialect::Bash
}

pub fn tokenize(input: &str, dialect: Dialect) -> Result<Tokens, String> {
    let dialect = if dialect == Dialect::Auto { detect(input) } else { dialect };
    let mut notes = Vec::new();
    let args = match dialect {
        Dialect::Bash | Dialect::Auto => bash(input, &mut notes)?,
        Dialect::PowerShell => powershell(input, &mut notes)?,
        Dialect::Cmd => {
            let unescaped = cmd_carets(input, &mut notes);
            msvcrt_argv(&unescaped)
        }
    };
    Ok(Tokens { args, dialect, notes })
}

/// Acumula um argumento; `started` distingue argumento vazio (`''`) de nenhum.
struct Acc {
    args: Vec<String>,
    cur: String,
    started: bool,
}

impl Acc {
    fn new() -> Self {
        Self { args: Vec::new(), cur: String::new(), started: false }
    }
    fn push(&mut self, c: char) {
        self.cur.push(c);
        self.started = true;
    }
    fn start(&mut self) {
        self.started = true;
    }
    fn end(&mut self) {
        if self.started {
            self.args.push(std::mem::take(&mut self.cur));
            self.started = false;
        }
    }
}

fn note_once(notes: &mut Vec<String>, msg: &str) {
    if !notes.iter().any(|n| n == msg) {
        notes.push(msg.to_string());
    }
}

const VAR_NOTE: &str = "O comando contém variáveis de shell ($VAR); elas não foram expandidas e aparecem literalmente.";
const SUBST_NOTE: &str = "O comando contém substituição de comandos ($(...) ou crases); ela não foi executada e aparece literalmente.";

fn bash(input: &str, notes: &mut Vec<String>) -> Result<Vec<String>, String> {
    let mut acc = Acc::new();
    let mut it = input.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            ' ' | '\t' | '\r' | '\n' => acc.end(),
            '\\' => match it.next() {
                Some('\n') => {}
                Some('\r') => {
                    if it.peek() == Some(&'\n') {
                        it.next();
                    }
                }
                Some(n) => acc.push(n),
                None => {}
            },
            '\'' => {
                acc.start();
                loop {
                    match it.next() {
                        Some('\'') => break,
                        Some(ch) => acc.push(ch),
                        None => return Err("Aspas simples sem fechamento.".into()),
                    }
                }
            }
            '"' => {
                acc.start();
                loop {
                    match it.next() {
                        Some('"') => break,
                        Some('\\') => match it.next() {
                            Some(e @ ('$' | '`' | '"' | '\\')) => acc.push(e),
                            Some('\n') => {}
                            Some(other) => {
                                acc.push('\\');
                                acc.push(other);
                            }
                            None => return Err("Aspas duplas sem fechamento.".into()),
                        },
                        Some('$') => {
                            if matches!(it.peek(), Some(ch) if ch.is_ascii_alphabetic() || *ch == '{' || *ch == '_') {
                                note_once(notes, VAR_NOTE);
                            } else if it.peek() == Some(&'(') {
                                note_once(notes, SUBST_NOTE);
                            }
                            acc.push('$');
                        }
                        Some('`') => {
                            note_once(notes, SUBST_NOTE);
                            acc.push('`');
                        }
                        Some(ch) => acc.push(ch),
                        None => return Err("Aspas duplas sem fechamento.".into()),
                    }
                }
            }
            '$' if it.peek() == Some(&'\'') => {
                it.next();
                acc.start();
                ansi_c(&mut it, &mut acc)?;
            }
            '$' => {
                if matches!(it.peek(), Some(ch) if ch.is_ascii_alphabetic() || *ch == '{' || *ch == '_') {
                    note_once(notes, VAR_NOTE);
                } else if it.peek() == Some(&'(') {
                    note_once(notes, SUBST_NOTE);
                }
                acc.push('$');
            }
            '#' if !acc.started => {
                // Comentário até o fim da linha.
                for ch in it.by_ref() {
                    if ch == '\n' {
                        break;
                    }
                }
            }
            '|' | ';' | '&' | '>' | '<' if !acc.started => {
                return Err(format!(
                    "O texto contém '{c}' fora de aspas (pipe, redirecionamento ou mais de um comando). Importe apenas o comando curl."
                ));
            }
            '&' => {
                note_once(notes, "Há '&' fora de aspas (comum em URLs coladas sem aspas). No Bash isso encerraria o comando; aqui foi tratado como parte do argumento.");
                acc.push('&');
            }
            other => acc.push(other),
        }
    }
    acc.end();
    Ok(acc.args)
}

/// `$'...'` do Bash.
fn ansi_c(it: &mut std::iter::Peekable<std::str::Chars<'_>>, acc: &mut Acc) -> Result<(), String> {
    loop {
        match it.next() {
            Some('\'') => return Ok(()),
            Some('\\') => {
                let e = it.next().ok_or("Sequência $'...' sem fechamento.")?;
                match e {
                    'n' => acc.push('\n'),
                    't' => acc.push('\t'),
                    'r' => acc.push('\r'),
                    'a' => acc.push('\x07'),
                    'b' => acc.push('\x08'),
                    'e' | 'E' => acc.push('\x1b'),
                    'f' => acc.push('\x0c'),
                    'v' => acc.push('\x0b'),
                    '0'..='7' => {
                        let mut v = e.to_digit(8).unwrap_or(0);
                        for _ in 0..2 {
                            match it.peek().and_then(|c| c.to_digit(8)) {
                                Some(d) => {
                                    v = v * 8 + d;
                                    it.next();
                                }
                                None => break,
                            }
                        }
                        acc.push(char::from_u32(v).unwrap_or('\u{fffd}'));
                    }
                    'x' | 'u' | 'U' => {
                        let max = match e {
                            'x' => 2,
                            'u' => 4,
                            _ => 8,
                        };
                        let mut hex = String::new();
                        while hex.len() < max {
                            match it.peek() {
                                Some(c) if c.is_ascii_hexdigit() => {
                                    hex.push(*c);
                                    it.next();
                                }
                                _ => break,
                            }
                        }
                        match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                            Some(c) => acc.push(c),
                            None => {
                                acc.push('\\');
                                acc.push(e);
                                hex.chars().for_each(|c| acc.push(c));
                            }
                        }
                    }
                    other => acc.push(other), // \\ \' \" \?
                }
            }
            Some(ch) => acc.push(ch),
            None => return Err("Sequência $'...' sem fechamento.".into()),
        }
    }
}

fn powershell(input: &str, notes: &mut Vec<String>) -> Result<Vec<String>, String> {
    let mut acc = Acc::new();
    let mut it = input.trim_start().trim_start_matches('&').chars().peekable();
    while let Some(c) = it.next() {
        match c {
            ' ' | '\t' | '\r' | '\n' => acc.end(),
            '`' => match it.next() {
                Some('\n') => {}
                Some('\r') => {
                    if it.peek() == Some(&'\n') {
                        it.next();
                    }
                }
                Some(n) => acc.push(n),
                None => {}
            },
            '\'' => {
                acc.start();
                loop {
                    match it.next() {
                        Some('\'') if it.peek() == Some(&'\'') => {
                            it.next();
                            acc.push('\'');
                        }
                        Some('\'') => break,
                        Some(ch) => acc.push(ch),
                        None => return Err("Aspas simples sem fechamento.".into()),
                    }
                }
            }
            '"' => {
                acc.start();
                loop {
                    match it.next() {
                        Some('"') if it.peek() == Some(&'"') => {
                            it.next();
                            acc.push('"');
                        }
                        Some('"') => break,
                        Some('`') => match it.next() {
                            Some('n') => acc.push('\n'),
                            Some('t') => acc.push('\t'),
                            Some('r') => acc.push('\r'),
                            Some('0') => acc.push('\0'),
                            Some(ch) => acc.push(ch),
                            None => return Err("Aspas duplas sem fechamento.".into()),
                        },
                        Some('$') => {
                            if matches!(it.peek(), Some(ch) if ch.is_ascii_alphabetic() || *ch == '{' || *ch == '(') {
                                note_once(notes, VAR_NOTE);
                            }
                            acc.push('$');
                        }
                        Some(ch) => acc.push(ch),
                        None => return Err("Aspas duplas sem fechamento.".into()),
                    }
                }
            }
            '$' => {
                if matches!(it.peek(), Some(ch) if ch.is_ascii_alphabetic() || *ch == '{' || *ch == '(') {
                    note_once(notes, VAR_NOTE);
                }
                acc.push('$');
            }
            '|' | ';' if !acc.started => {
                return Err(format!("O texto contém '{c}' fora de aspas (pipe ou mais de um comando). Importe apenas o comando curl."));
            }
            other => acc.push(other),
        }
    }
    acc.end();
    Ok(acc.args)
}

/// Primeira camada do CMD: `^` escapa o próximo caractere fora de aspas, e `^` no
/// fim da linha continua o comando.
fn cmd_carets(input: &str, notes: &mut Vec<String>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_quotes = false;
    let mut it = input.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '^' if !in_quotes => match it.next() {
                Some('\r') => {
                    if it.peek() == Some(&'\n') {
                        it.next();
                    }
                }
                Some('\n') => {}
                Some(n) => out.push(n),
                None => {}
            },
            '"' => {
                in_quotes = !in_quotes;
                out.push(c);
            }
            '%' => {
                // %VAR% é expandido pelo CMD; "%%" e "%" isolado ficam literais.
                let rest: String = it.clone().take_while(|ch| *ch != '%' && *ch != '\n').collect();
                if !rest.is_empty() && rest.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') && it.clone().nth(rest.len()) == Some('%') {
                    note_once(notes, "O comando contém variáveis do CMD (%VAR%); elas não foram expandidas e aparecem literalmente.");
                }
                out.push(c);
            }
            other => out.push(other),
        }
    }
    out
}

/// Segunda camada no Windows: regras do runtime C (CommandLineToArgvW) que o
/// curl.exe usa para separar os argumentos.
fn msvcrt_argv(line: &str) -> Vec<String> {
    let mut acc = Acc::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut in_quotes = false;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' => {
                let start = i;
                while i < chars.len() && chars[i] == '\\' {
                    i += 1;
                }
                let n = i - start;
                if i < chars.len() && chars[i] == '"' {
                    (0..n / 2).for_each(|_| acc.push('\\'));
                    if n % 2 == 1 {
                        acc.push('"');
                        i += 1;
                    }
                } else {
                    (0..n).for_each(|_| acc.push('\\'));
                }
                continue;
            }
            '"' => {
                acc.start();
                if in_quotes && chars.get(i + 1) == Some(&'"') {
                    acc.push('"');
                    i += 1;
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ' ' | '\t' | '\r' | '\n' if !in_quotes => acc.end(),
            other => acc.push(other),
        }
        i += 1;
    }
    acc.end();
    acc.args
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(input: &str, d: Dialect) -> Vec<String> {
        tokenize(input, d).unwrap().args
    }

    #[test]
    fn bash_quotes_and_continuations() {
        let a = args("curl --location 'https://x/a b' \\\n  -H \"X: \\\"q\\\" \\$HOME\" -d $'a\\nb\\x41\\'' '' end", Dialect::Bash);
        assert_eq!(a, vec!["curl", "--location", "https://x/a b", "-H", "X: \"q\" $HOME", "-d", "a\nbA'", "", "end"]);
    }

    #[test]
    fn bash_rejects_pipes_and_notes_variables() {
        assert!(tokenize("curl x | jq", Dialect::Bash).is_err());
        let t = tokenize("curl -H \"Authorization: Bearer $TOKEN\" x", Dialect::Bash).unwrap();
        assert_eq!(t.args[2], "Authorization: Bearer $TOKEN");
        assert_eq!(t.notes.len(), 1);
    }

    #[test]
    fn powershell_backticks_and_quotes() {
        let a = args("curl.exe -X POST `\n  -H 'X: it''s' `\r\n  -d \"{`\"a`\":1}\" https://x", Dialect::PowerShell);
        assert_eq!(a, vec!["curl.exe", "-X", "POST", "-H", "X: it's", "-d", "{\"a\":1}", "https://x"]);
    }

    #[test]
    fn cmd_chrome_style() {
        let input = "curl ^\"https://x/api?a=1^&b=2^\" ^\n  -H ^\"accept: */*^\" ^\n  --data-raw ^\"^{^\\^\"nome^\\^\":^\\^\"Jo^%^C3^\\^\"^}^\"";
        let a = args(input, Dialect::Cmd);
        assert_eq!(a, vec!["curl", "https://x/api?a=1&b=2", "-H", "accept: */*", "--data-raw", "{\"nome\":\"Jo%C3\"}"]);
    }

    #[test]
    fn cmd_plain_quotes() {
        let a = args("curl -H \"X: a \\\"b\\\"\" -d \"{\"\"k\"\":1}\" http://x", Dialect::Cmd);
        assert_eq!(a, vec!["curl", "-H", "X: a \"b\"", "-d", "{\"k\":1}", "http://x"]);
    }

    #[test]
    fn detection() {
        assert_eq!(detect("curl ^\"http://x^\""), Dialect::Cmd);
        assert_eq!(detect("curl http://x ^\n -v"), Dialect::Cmd);
        assert_eq!(detect("curl.exe http://x"), Dialect::PowerShell);
        assert_eq!(detect("curl http://x `\n -v"), Dialect::PowerShell);
        assert_eq!(detect("curl 'http://x' \\\n -v"), Dialect::Bash);
    }
}
