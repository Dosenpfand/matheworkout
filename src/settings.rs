//! The `settings` block of `config/*.yaml`.
use loco_rs::prelude::*;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct Settings {
    /// Address of the site as users see it, for links in e-mails and links to share
    pub base_url: String,
    /// Protects the registration; without it there is no captcha
    pub hcaptcha: Option<Hcaptcha>,
    /// Lets `content_import` take questions that nobody approved, in production too
    #[serde(default)]
    pub import_unapproved: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Hcaptcha {
    pub site_key: String,
    pub secret: String,
}

impl Settings {
    /// # Errors
    /// When the block is missing or malformed.
    pub fn load(ctx: &AppContext) -> Result<Self> {
        let settings = ctx.config.settings.clone().or_err("no settings")?;
        serde_json::from_value(settings).or_err("malformed settings")
    }

    /// `path` starts with a slash.
    #[must_use]
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url.trim_end_matches('/'))
    }
}
