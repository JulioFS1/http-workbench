//! Formatação (indentação) de conteúdo estruturado, usada pelo editor de corpo e,
//! na Etapa 4, pela visualização Pretty da resposta.

/// Reindenta JSON com 2 espaços. Opera sobre os tokens originais: a ordem das
/// chaves, a grafia dos números (`1.0`, `1e3`) e os escapes das strings ficam
/// exatamente como foram escritos.
pub fn format_json(input: &str) -> Result<String, String> {
    serde_json::from_str::<serde::de::IgnoredAny>(input)
        .map_err(|e| format!("JSON inválido (linha {}, coluna {}): {e}", e.line(), e.column()))?;
    let mut out = String::with_capacity(input.len() * 2);
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut chars = input.chars().peekable();
    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n("  ", depth));
    };
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                // Mantém `{}` e `[]` vazios compactos.
                while chars.peek().is_some_and(|n| n.is_whitespace()) {
                    chars.next();
                }
                if matches!(chars.peek(), Some('}') | Some(']')) {
                    out.push(chars.next().unwrap_or(' '));
                } else {
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    Ok(out)
}

/// Reindenta XML com 2 espaços. Texto e atributos são preservados; espaços em
/// branco entre elementos são normalizados.
pub fn format_xml(input: &str) -> Result<String, String> {
    use quick_xml::events::Event;
    crate::validation::check_xml(input)?;
    let mut reader = quick_xml::Reader::from_str(input);
    reader.config_mut().trim_text(true);
    let mut writer = quick_xml::Writer::new_with_indent(Vec::new(), b' ', 2);
    loop {
        match reader.read_event() {
            Ok(Event::Eof) => break,
            Ok(ev) => writer.write_event(ev).map_err(|e| e.to_string())?,
            Err(e) => return Err(e.to_string()),
        }
    }
    String::from_utf8(writer.into_inner()).map_err(|e| e.to_string())
}

/// Data ISO 8601 em UTC a partir de milissegundos desde a época.
pub fn iso8601(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Algoritmo civil_from_days (H. Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3600, rem % 3600 / 60, rem % 60, ms.rem_euclid(1000))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_dates() {
        assert_eq!(iso8601(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso8601(951_782_400_000), "2000-02-29T00:00:00.000Z");
        assert_eq!(iso8601(-1), "1969-12-31T23:59:59.999Z");
    }

    #[test]
    fn json_keeps_key_order_numbers_and_escapes() {
        assert_eq!(format_json(r#"{"b":1.0,"a":[1e3, {}],"s":"x\"y, {z}"}"#).unwrap(),
            "{\n  \"b\": 1.0,\n  \"a\": [\n    1e3,\n    {}\n  ],\n  \"s\": \"x\\\"y, {z}\"\n}");
        assert!(format_json("{").is_err());
    }

    #[test]
    fn xml_is_indented() {
        let out = format_xml(r#"<?xml version="1.0"?><a x="1"><b>texto</b><c/></a>"#).unwrap();
        assert_eq!(out, "<?xml version=\"1.0\"?>\n<a x=\"1\">\n  <b>texto</b>\n  <c/>\n</a>");
        assert!(format_xml("<a><b></a>").is_err());
    }
}
