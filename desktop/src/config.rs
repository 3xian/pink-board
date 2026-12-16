//! A server address is a preference. Its bearer credential belongs in Keychain.
use std::{
    env, fs,
    io::{self, Write},
    net::IpAddr,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use reqwest::Url;
use security_framework::passwords::{get_generic_password, set_generic_password};
use serde::Deserialize;
use tempfile::NamedTempFile;

use crate::feed::Status;

pub const LOCAL: &str = "http://127.0.0.1:8787";
#[cfg(not(feature = "visual-test"))]
const SERVICE: &str = "app.pinkboard.desktop.token";
#[cfg(feature = "visual-test")]
const SERVICE: &str = "app.pinkboard.desktop.fixture";
const ADDRESS: &str = "server";

#[derive(Clone)]
pub struct Config {
    pub url: String,
    // None means load only from the Keychain entry for this exact origin.
    token: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Legacy {
    url: Option<String>,
    token: String,
}

pub fn environment_override() -> bool {
    env::var_os("PINK_BOARD_TOKEN").is_some() || env::var_os("PINK_BOARD_URL").is_some()
}

pub(crate) fn folder() -> Result<PathBuf, Status> {
    Ok(PathBuf::from(
        env::var_os(if cfg!(feature = "visual-test") {
            "PINK_BOARD_TEST_HOME"
        } else {
            "HOME"
        })
        .ok_or(Status::Storage)?,
    )
    .join("Library/Application Support/Pink Board"))
}

pub(crate) fn read_private(path: &Path) -> Result<String, Status> {
    let metadata = fs::symlink_metadata(path).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => Status::Setup,
        _ => Status::BadConfig,
    })?;
    if !metadata.is_file() || metadata.permissions().mode() & 0o077 != 0 || metadata.len() > 8192 {
        return Err(Status::BadConfig);
    }
    fs::read_to_string(path).map_err(|_| Status::BadConfig)
}

fn checked_url(base: &str) -> Result<Url, Status> {
    let url = Url::parse(base).map_err(|_| Status::BadConfig)?;
    let host = url.host_str().ok_or(Status::BadConfig)?;
    let local = host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if !(url.scheme() == "https" || (url.scheme() == "http" && local))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || base.contains(['\\', '@'])
        || base.chars().any(char::is_whitespace)
    {
        return Err(Status::BadConfig);
    }
    Ok(url)
}

fn origin(base: &str) -> Result<String, Status> {
    let url = checked_url(base)?;
    if base.len() > 2048 || url.path() != "/" || !base.contains("://") {
        return Err(Status::BadConfig);
    }
    Ok(url.origin().ascii_serialization())
}

fn valid_token(value: &str) -> bool {
    !value.is_empty() && value.len() <= 512 && value.bytes().all(|b| b.is_ascii_graphic())
}

impl Config {
    pub fn load() -> Result<Self, Status> {
        // Never pair a credential from a different source with an overridden URL.
        if environment_override() {
            let url = env::var_os("PINK_BOARD_URL")
                .map(|v| v.into_string().map_err(|_| Status::BadConfig))
                .transpose()?
                .unwrap_or_else(|| LOCAL.into());
            return Self::existing(
                url,
                env::var("PINK_BOARD_TOKEN").map_err(|_| Status::Setup)?,
            );
        }
        Self::from_folder(&folder()?)
    }

    fn from_folder(dir: &Path) -> Result<Self, Status> {
        match read_private(&dir.join(ADDRESS)) {
            Ok(url) => Ok(Self {
                url: origin(&url)?,
                token: None,
            }),
            Err(Status::Setup) => {
                let legacy: Legacy = serde_json::from_str(&read_private(&dir.join("config.json"))?)
                    .map_err(|_| Status::BadConfig)?;
                Self::existing(legacy.url.unwrap_or_else(|| LOCAL.into()), legacy.token)
            }
            Err(status) => Err(status),
        }
    }

    fn existing(url: String, token: String) -> Result<Self, Status> {
        checked_url(&url)?;
        if !valid_token(&token) {
            return Err(Status::BadConfig);
        }
        Ok(Self {
            url,
            token: Some(token),
        })
    }

    pub fn entered(address: &str, token: &str) -> Result<Self, &'static str> {
        let url =
            origin(address.trim()).map_err(|_| "Use an HTTPS server address without a path.")?;
        let token = token.trim();
        if token.is_empty() {
            return Err("Enter the token for this server.");
        }
        if !valid_token(token) {
            return Err("Use 1–512 printable ASCII characters without spaces.");
        }
        Ok(Self {
            url,
            token: Some(token.into()),
        })
    }

    pub fn endpoint(&self) -> Result<Url, Status> {
        let mut url = checked_url(&self.url)?;
        url.set_path(&format!("{}/v1/events", url.path().trim_end_matches('/')));
        Ok(url)
    }

    pub fn credential(self) -> Result<String, Status> {
        if let Some(token) = self.token {
            return Ok(token);
        }
        let bytes = get_generic_password(SERVICE, &self.url).map_err(|_| Status::Storage)?;
        let token = String::from_utf8(bytes).map_err(|_| Status::Storage)?;
        valid_token(&token).then_some(token).ok_or(Status::Storage)
    }

    // Called only after the newly submitted token received an authenticated snapshot.
    pub fn save(&self) -> Result<(), Status> {
        self.save_in(&folder()?, SERVICE)
    }

    fn save_in(&self, dir: &Path, service: &str) -> Result<(), Status> {
        let token = self.token.as_ref().ok_or(Status::Storage)?;
        let account = origin(&self.url)?;
        fs::create_dir_all(dir).map_err(|_| Status::Storage)?;
        let mut address = NamedTempFile::new_in(dir).map_err(|_| Status::Storage)?;
        address
            .write_all(account.as_bytes())
            .map_err(|_| Status::Storage)?;
        set_generic_password(service, &account, token.as_bytes()).map_err(|_| Status::Storage)?;
        address
            .persist(dir.join(ADDRESS))
            .map_err(|_| Status::Storage)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_and_credential_are_strictly_scoped() {
        assert_eq!(
            origin("https://BOARD.Example:443/").unwrap(),
            "https://board.example"
        );
        assert_ne!(
            origin("https://board.example:444"),
            origin("https://board.example")
        );
        for bad in [
            "http://public.example",
            "https://user@example.org",
            "https://example.org/path",
            "https://example.org?token=no",
            "https://example.org#fragment",
            "https://ex\nample.org",
        ] {
            assert!(Config::entered(bad, "test").is_err());
        }
        for bad in [" ", "a b", "a\u{7f}", &"a".repeat(513)] {
            assert!(Config::entered(LOCAL, bad).is_err());
        }
        assert!(Config::entered("http://[::1]:8787", "test").is_ok());
        assert_eq!(
            Config::existing("https://example.org/pink/".into(), "test".into())
                .unwrap()
                .endpoint()
                .unwrap()
                .as_str(),
            "https://example.org/pink/v1/events"
        );
    }

    #[test]
    fn a_saved_address_never_inherits_a_legacy_secret() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        fs::write(&path, r#"{"token":"test"}"#).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(Config::from_folder(dir.path()).unwrap().url, LOCAL);
        let address = dir.path().join(ADDRESS);
        let saved_url = "https://board.example";
        fs::write(&address, saved_url).unwrap();
        fs::set_permissions(&address, fs::Permissions::from_mode(0o600)).unwrap();
        let config = Config::from_folder(dir.path()).unwrap();
        assert_eq!(config.url, saved_url);
        assert!(config.token.is_none());
    }

    #[test]
    #[ignore = "exercises an isolated macOS Keychain service"]
    fn keychain_roundtrip() {
        use security_framework::passwords::delete_generic_password;
        let dir = tempfile::tempdir().unwrap();
        let service = format!(
            "{SERVICE}.test.{}",
            dir.path().file_name().unwrap().to_string_lossy()
        );
        let account = "http://127.0.0.1:48783";
        let result = std::panic::catch_unwind(|| {
            for token in ["synthetic-one", "synthetic-two"] {
                Config::entered(account, token)
                    .unwrap()
                    .save_in(dir.path(), &service)
                    .unwrap();
                assert_eq!(read_private(&dir.path().join(ADDRESS)).unwrap(), account);
                assert!(get_generic_password(&service, account).unwrap() == token.as_bytes());
                assert!(get_generic_password(&service, LOCAL).is_err());
            }
        });
        delete_generic_password(&service, account).unwrap();
        result.unwrap();
    }
}
