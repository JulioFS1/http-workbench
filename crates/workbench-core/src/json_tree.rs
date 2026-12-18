//! Árvore JSON fiel ao texto recebido, usada pela visualização Pretty.
//!
//! Diferente de `serde_json::Value`, esta árvore:
//! - guarda números como o texto original (`12345678901234567890`, `1.0`, `1e3`),
//!   sem perda de precisão;
//! - mantém a ordem das chaves e as chaves duplicadas (marcadas em
//!   [`JsonEntry::duplicate`]);
//! - guarda o texto original das strings, com os escapes, além do valor decodificado.
//!
//! O parser segue a RFC 8259 de forma estrita e limita a profundidade para não
//! esgotar a pilha com entradas maliciosas.

use serde::Serialize;

/// Profundidade máxima de aninhamento aceita.
pub const MAX_DEPTH: usize = 512;

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum JsonNode {
    Object { entries: Vec<JsonEntry> },
    Array { items: Vec<JsonNode> },
    /// `raw` inclui as aspas e os escapes como vieram; `value` é o texto decodificado.
    String { raw: String, value: String },
    /// Texto original do número.
    Number { raw: String },
    Bool { value: bool },
    Null,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JsonEntry {
    /// Chave decodificada.
    pub key: String,
    /// Chave como veio (com aspas e escapes).
    pub key_raw: String,
    /// `true` se a mesma chave já apareceu antes neste objeto.
    pub duplicate: bool,
    pub value: JsonNode,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JsonParseError {
    pub message: String,
    /// Linha e coluna (a partir de 1) onde o erro foi encontrado.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub line: usize,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub column: usize,
}

impl std::fmt::Display for JsonParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "JSON inválido (linha {}, coluna {}): {}", self.line, self.column, self.message)
    }
}

impl std::error::Error for JsonParseError {}

/// Interpreta `input` como um único valor JSON (com espaços em volta permitidos).
pub fn parse(input: &str) -> Result<JsonNode, JsonParseError> {
    let mut p = Parser { src: input, bytes: input.as_bytes(), pos: 0 };
    // BOM UTF-8 é tolerado (alguns servidores o enviam).
    if input.starts_with('\u{feff}') {
        p.pos = 3;
    }
    p.ws();
    let node = p.value(0)?;
    p.ws();
    if p.pos < p.bytes.len() {
        return Err(p.err("conteúdo extra depois do valor JSON"));
    }
    Ok(node)
}

struct Parser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn err(&self, message: &str) -> JsonParseError {
        let before = &self.src[..self.pos.min(self.src.len())];
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().map(|l| l.chars().count()).unwrap_or(0) + 1;
        JsonParseError { message: message.to_string(), line, column }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn expect_literal(&mut self, lit: &str) -> Result<(), JsonParseError> {
        if self.src[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err(self.err("valor inesperado"))
        }
    }

    fn value(&mut self, depth: usize) -> Result<JsonNode, JsonParseError> {
        if depth > MAX_DEPTH {
            return Err(self.err(&format!("aninhamento acima de {MAX_DEPTH} níveis")));
        }
        match self.peek() {
            None => Err(self.err("fim inesperado do conteúdo")),
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => {
                let (raw, value) = self.string()?;
                Ok(JsonNode::String { raw, value })
            }
            Some(b't') => self.expect_literal("true").map(|_| JsonNode::Bool { value: true }),
            Some(b'f') => self.expect_literal("false").map(|_| JsonNode::Bool { value: false }),
            Some(b'n') => self.expect_literal("null").map(|_| JsonNode::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.err("valor inesperado")),
        }
    }

    fn object(&mut self, depth: usize) -> Result<JsonNode, JsonParseError> {
        self.pos += 1;
        let mut entries: Vec<JsonEntry> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        self.ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonNode::Object { entries });
        }
        loop {
            self.ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("esperava uma chave entre aspas"));
            }
            let (key_raw, key) = self.string()?;
            self.ws();
            if self.peek() != Some(b':') {
                return Err(self.err("esperava ':' depois da chave"));
            }
            self.pos += 1;
            self.ws();
            let value = self.value(depth + 1)?;
            let duplicate = !seen.insert(key.clone());
            entries.push(JsonEntry { key, key_raw, duplicate, value });
            self.ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonNode::Object { entries });
                }
                _ => return Err(self.err("esperava ',' ou '}'")),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<JsonNode, JsonParseError> {
        self.pos += 1;
        let mut items = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonNode::Array { items });
        }
        loop {
            self.ws();
            items.push(self.value(depth + 1)?);
            self.ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonNode::Array { items });
                }
                _ => return Err(self.err("esperava ',' ou ']'")),
            }
        }
    }

    fn hex4(&mut self) -> Result<u16, JsonParseError> {
        let digits = self.src.get(self.pos..self.pos + 4).ok_or_else(|| self.err("escape \\u incompleto"))?;
        let v = u16::from_str_radix(digits, 16).map_err(|_| self.err("escape \\u inválido"))?;
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(self.err("escape \\u inválido"));
        }
        self.pos += 4;
        Ok(v)
    }

    /// Lê uma string; retorna (texto original com aspas, valor decodificado).
    fn string(&mut self) -> Result<(String, String), JsonParseError> {
        let start = self.pos;
        self.pos += 1;
        let mut value = String::new();
        loop {
            let Some(b) = self.peek() else {
                return Err(self.err("string sem aspas de fechamento"));
            };
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok((self.src[start..self.pos].to_string(), value));
                }
                b'\\' => {
                    self.pos += 1;
                    let Some(e) = self.peek() else {
                        return Err(self.err("escape incompleto"));
                    };
                    self.pos += 1;
                    match e {
                        b'"' => value.push('"'),
                        b'\\' => value.push('\\'),
                        b'/' => value.push('/'),
                        b'b' => value.push('\u{8}'),
                        b'f' => value.push('\u{c}'),
                        b'n' => value.push('\n'),
                        b'r' => value.push('\r'),
                        b't' => value.push('\t'),
                        b'u' => {
                            let hi = self.hex4()?;
                            let c = if (0xD800..0xDC00).contains(&hi) {
                                // Par substituto: precisa de um \uDC00–\uDFFF em seguida.
                                if self.src[self.pos..].starts_with("\\u") {
                                    self.pos += 2;
                                    let lo = self.hex4()?;
                                    if (0xDC00..0xE000).contains(&lo) {
                                        char::from_u32(0x10000 + (((hi as u32) - 0xD800) << 10) + ((lo as u32) - 0xDC00))
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                }
                            } else {
                                char::from_u32(hi as u32)
                            };
                            // Substituto isolado é JSON válido, mas não é texto Unicode:
                            // o valor exibido usa U+FFFD e o texto original fica em `raw`.
                            value.push(c.unwrap_or('\u{fffd}'));
                        }
                        _ => return Err(self.err("escape inválido")),
                    }
                }
                0x00..=0x1f => return Err(self.err("caractere de controle sem escape dentro da string")),
                _ => {
                    // Avança um caractere UTF-8 inteiro.
                    let ch = self.src[self.pos..].chars().next().unwrap_or('\u{fffd}');
                    value.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
    }

    fn digits(&mut self) -> usize {
        let s = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        self.pos - s
    }

    fn number(&mut self) -> Result<JsonNode, JsonParseError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(self.err("número com zero à esquerda"));
                }
            }
            Some(b'1'..=b'9') => {
                self.digits();
            }
            _ => return Err(self.err("número inválido")),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if self.digits() == 0 {
                return Err(self.err("número inválido: faltam dígitos depois do ponto"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if self.digits() == 0 {
                return Err(self.err("número inválido: expoente sem dígitos"));
            }
        }
        Ok(JsonNode::Number { raw: self.src[start..self.pos].to_string() })
    }
}

/// Conta os nós da árvore (usado para limitar o que é enviado à interface).
pub fn count_nodes(node: &JsonNode) -> usize {
    1 + match node {
        JsonNode::Object { entries } => entries.iter().map(|e| count_nodes(&e.value)).sum(),
        JsonNode::Array { items } => items.iter().map(count_nodes).sum(),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_precision_order_and_duplicates() {
        let n = parse(r#"{"z":12345678901234567890123,"a":1.0,"a":-0.5e-3}"#).unwrap();
        let JsonNode::Object { entries } = n else { panic!() };
        let keys: Vec<_> = entries.iter().map(|e| (e.key.as_str(), e.duplicate)).collect();
        assert_eq!(keys, vec![("z", false), ("a", false), ("a", true)]);
        assert_eq!(entries[0].value, JsonNode::Number { raw: "12345678901234567890123".into() });
        assert_eq!(entries[1].value, JsonNode::Number { raw: "1.0".into() });
        assert_eq!(entries[2].value, JsonNode::Number { raw: "-0.5e-3".into() });
    }

    #[test]
    fn strings_keep_raw_and_decode_escapes() {
        let n = parse(r#"["a\"b\u00e9\ud83d\ude00\n", "olá"]"#).unwrap();
        let JsonNode::Array { items } = n else { panic!() };
        assert_eq!(items[0], JsonNode::String { raw: r#""a\"b\u00e9\ud83d\ude00\n""#.into(), value: "a\"bé😀\n".into() });
        assert_eq!(items[1], JsonNode::String { raw: "\"olá\"".into(), value: "olá".into() });
        let lone = parse(r#""\ud800""#).unwrap();
        assert_eq!(lone, JsonNode::String { raw: r#""\ud800""#.into(), value: "\u{fffd}".into() });
    }

    #[test]
    fn literals_and_empty_containers() {
        assert_eq!(parse(" null ").unwrap(), JsonNode::Null);
        assert_eq!(parse("true").unwrap(), JsonNode::Bool { value: true });
        assert_eq!(parse("{}").unwrap(), JsonNode::Object { entries: vec![] });
        assert_eq!(parse("[ ]").unwrap(), JsonNode::Array { items: vec![] });
        assert_eq!(parse("\u{feff}[1]").unwrap(), JsonNode::Array { items: vec![JsonNode::Number { raw: "1".into() }] });
        assert_eq!(count_nodes(&parse(r#"{"a":[1,2],"b":null}"#).unwrap()), 5);
    }

    #[test]
    fn rejects_invalid_json_with_position() {
        for bad in ["", "{", "[1,]", "{\"a\" 1}", "01", "1.", "1e", "\"a\nb\"", "tru", "[1] x", "\"\\x\"", "{1:2}", "NaN"] {
            assert!(parse(bad).is_err(), "deveria rejeitar {bad:?}");
        }
        let e = parse("{\n  \"a\": x\n}").unwrap_err();
        assert_eq!((e.line, e.column), (2, 8));
        assert!(e.to_string().starts_with("JSON inválido (linha 2, coluna 8)"));
    }

    #[test]
    fn limits_depth() {
        let deep = "[".repeat(MAX_DEPTH + 2) + &"]".repeat(MAX_DEPTH + 2);
        assert!(parse(&deep).unwrap_err().message.contains("aninhamento"));
        let ok = "[".repeat(100) + &"]".repeat(100);
        assert!(parse(&ok).is_ok());
    }

    #[test]
    fn agrees_with_serde_json_on_validity() {
        let samples = [r#"{"a":[1,2,{"b":null}],"c":"d"}"#, "-0", "1E+2", r#""\/""#, "[1 2]", "{\"a\":}", "\"\\u12\""];
        for s in samples {
            assert_eq!(parse(s).is_ok(), serde_json::from_str::<serde::de::IgnoredAny>(s).is_ok(), "{s}");
        }
    }
}
