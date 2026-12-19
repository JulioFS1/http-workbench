//! Interpretação de `Set-Cookie`.

use workbench_core::ResponseCookie;

pub(crate) fn parse(raw: &str) -> ResponseCookie {
    match cookie::Cookie::parse(raw.to_string()) {
        Ok(c) => ResponseCookie {
            name: c.name().to_string(),
            value: c.value().to_string(),
            domain: c.domain().map(str::to_string),
            path: c.path().map(str::to_string),
            expires: c.expires_datetime().map(|d| d.to_string()),
            expires_at_ms: c.expires_datetime().map(|d| (d.unix_timestamp_nanos() / 1_000_000) as i64),
            max_age_secs: c.max_age().map(|d| d.whole_seconds()),
            secure: c.secure().unwrap_or(false),
            http_only: c.http_only().unwrap_or(false),
            same_site: c.same_site().map(|s| s.to_string()),
            raw: raw.to_string(),
            parse_error: None,
        },
        Err(e) => ResponseCookie {
            name: String::new(),
            value: String::new(),
            domain: None,
            path: None,
            expires: None,
            expires_at_ms: None,
            max_age_secs: None,
            secure: false,
            http_only: false,
            same_site: None,
            raw: raw.to_string(),
            parse_error: Some(e.to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_attributes() {
        let c = super::parse("sid=abc; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=60");
        assert_eq!((c.name.as_str(), c.value.as_str()), ("sid", "abc"));
        assert!(c.http_only && c.secure);
        assert_eq!(c.max_age_secs, Some(60));
        assert_eq!(c.same_site.as_deref(), Some("Lax"));
    }

    #[test]
    fn keeps_raw_when_invalid() {
        let c = super::parse("");
        assert!(c.parse_error.is_some());
    }
}
