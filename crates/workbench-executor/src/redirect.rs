//! Política de redirecionamento com registro da cadeia de saltos.

use std::sync::{Arc, Mutex};
use std::time::Instant;
use workbench_core::{RedirectHop, RedirectSettings};

#[derive(Clone)]
pub(crate) struct RedirectRecorder {
    hops: Arc<Mutex<Vec<RedirectHop>>>,
    start: Instant,
}

impl RedirectRecorder {
    pub(crate) fn new(start: Instant) -> Self {
        Self { hops: Arc::default(), start }
    }

    pub(crate) fn hops(&self) -> Vec<RedirectHop> {
        self.hops.lock().map(|h| h.clone()).unwrap_or_default()
    }

    pub(crate) fn policy(&self, settings: &RedirectSettings) -> reqwest::redirect::Policy {
        if !settings.follow {
            return reqwest::redirect::Policy::none();
        }
        let max = settings.max as usize;
        let rec = self.clone();
        reqwest::redirect::Policy::custom(move |attempt| {
            let from = attempt.previous().last().map(|u| u.to_string()).unwrap_or_default();
            if let Ok(mut hops) = rec.hops.lock() {
                hops.push(RedirectHop {
                    status: attempt.status().as_u16(),
                    from,
                    to: attempt.url().to_string(),
                    at_ms: crate::ms_since(rec.start),
                });
            }
            // `previous()` inclui a URL original; o número de redirecionamentos já
            // seguidos é `previous().len() - 1`.
            if attempt.previous().len() > max {
                attempt.error(TooManyRedirects(max))
            } else {
                attempt.follow()
            }
        })
    }
}

#[derive(Debug)]
pub(crate) struct TooManyRedirects(pub usize);

impl std::fmt::Display for TooManyRedirects {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "limite de {} redirecionamentos excedido", self.0)
    }
}

impl std::error::Error for TooManyRedirects {}
