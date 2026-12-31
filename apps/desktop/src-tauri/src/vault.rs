use keyring::Entry;
use opendive_core::os_traits::*;
use std::time::Duration;

pub struct Credentials;
fn entry(name: &str) -> Result<Entry> {
    Entry::new("com.opendive.desktop", name).map_err(|_| Error::Vault)
}
impl Vault for Credentials {
    fn read(&self, name: &str) -> Result<Option<String>> {
        match entry(name)?.get_password() {
            Ok(key) => Ok(Some(key)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(Error::Vault),
        }
    }
    fn write(&self, name: &str, key: &str) -> Result<()> {
        entry(name)?.set_password(key).map_err(|_| Error::Vault)
    }
}

async fn validate(key: &str) -> Result<()> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| Error::Network)?;
    let mut auth = reqwest::header::HeaderValue::from_str(key).map_err(|_| Error::Invalid)?;
    auth.set_sensitive(true);
    let res = client
        .get("https://generativelanguage.googleapis.com/v1beta/models?pageSize=1")
        .header("x-goog-api-key", auth)
        .send()
        .await
        .map_err(|_| Error::Network)?;
    match res.status().as_u16() {
        200 => Ok(()),
        400..=403 => Err(Error::Invalid),
        _ => Err(Error::Network),
    }
}
#[tauri::command]
pub async fn setup_key(
    window: tauri::WebviewWindow,
    key: String,
    ollama: bool,
) -> std::result::Result<(), String> {
    super::hud(&window)?;
    let key = key.trim();
    enroll(&Credentials, key, ollama, validate(key))
        .await
        .map_err(|e| e.to_string())
}
