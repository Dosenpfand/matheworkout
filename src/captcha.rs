//! hCaptcha, against automated registrations.
use std::time::Duration;

use loco_rs::prelude::*;
use serde::Deserialize;

use crate::settings::Hcaptcha;

const VERIFY_URL: &str = "https://hcaptcha.com/siteverify";

#[derive(Deserialize)]
struct Verdict {
    success: bool,
}

impl Hcaptcha {
    /// Asks hCaptcha whether the visitor solved it. `token` comes with the form.
    ///
    /// # Errors
    /// When hCaptcha cannot be reached.
    pub async fn verify(&self, token: &str) -> Result<bool> {
        if token.is_empty() {
            return Ok(false);
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .or_err("http client")?;
        let verdict: Verdict = client
            .post(VERIFY_URL)
            .form(&[("secret", self.secret.as_str()), ("response", token)])
            .send()
            .await
            .or_err("hCaptcha is not reachable")?
            .json()
            .await
            .or_err("unexpected answer from hCaptcha")?;
        Ok(verdict.success)
    }
}
