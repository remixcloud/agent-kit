//! Where the sign-in and the plan key live on this machine.
//!
//! The sign-in goes to the system keychain where `remix` has one (macOS, Windows), otherwise to
//! `login.json` in the config folder, readable by its user only. `REMIXCLOUD_LOGIN` overrides both,
//! and `REMIXCLOUD_CONFIG_DIR` moves the folder and keeps everything in it, keychain included.

use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, anyhow};
use directories::ProjectDirs;
use remix_core::oidc::random_text;
use remix_core::plan::{PlanKey, now};
use serde::{Deserialize, Serialize};

/// The environment variable that holds a sign-in written by `remix login --save-to`.
pub const LOGIN_VARIABLE: &str = "REMIXCLOUD_LOGIN";

/// The environment variable that moves the config folder.
const FOLDER_VARIABLE: &str = "REMIXCLOUD_CONFIG_DIR";

/// The sign-in file's name in the config folder.
const LOGIN_FILE: &str = "login.json";

/// The plan key's file name in the config folder.
const PLAN_FILE: &str = "plan.key";

/// A sign-in: where the platform answers and the tokens to reach it.
#[derive(Clone, Serialize, Deserialize)]
pub struct Login {
    pub issuer: String,
    pub client: String,
    pub refresh_token: String,
    pub cluster: String,
    /// The cluster's certificate authority, as PEM text or base64 of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster_ca: Option<String>,
    pub portal: String,
    pub panel: String,
    /// The last access token, kept so each run need not refresh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<Access>,
}

/// An access token and when it expires, in seconds since the Unix epoch.
#[derive(Clone, Serialize, Deserialize)]
pub struct Access {
    pub token: String,
    pub expires_at: u64,
}

impl Login {
    /// The access token while it has more than a minute left.
    pub fn fresh_token(&self) -> Option<&str> {
        self.access
            .as_ref()
            .filter(|access| now() + 60 < access.expires_at)
            .map(|access| access.token.as_str())
    }

    /// The sign-in without its access token, as JSON for a CI secret.
    pub fn export(&self) -> anyhow::Result<String> {
        let mut login = self.clone();
        login.access = None;
        Ok(serde_json::to_string_pretty(&login)?)
    }
}

impl fmt::Debug for Login {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Login")
            .field("issuer", &self.issuer)
            .field("client", &self.client)
            .field("cluster", &self.cluster)
            .field("portal", &self.portal)
            .field("panel", &self.panel)
            .finish_non_exhaustive()
    }
}

/// Where a sign-in was read from, and so where a refreshed one goes back to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// `REMIXCLOUD_LOGIN`, which `remix` cannot change.
    Environment,
    /// The system keychain.
    Keychain,
    /// A file readable by its user only.
    File(PathBuf),
}

impl fmt::Display for Origin {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Origin::Environment => formatter.write_str(LOGIN_VARIABLE),
            Origin::Keychain => formatter.write_str("the system keychain"),
            Origin::File(path) => write!(formatter, "{}", path.display()),
        }
    }
}

/// The sign-in from the environment, the keychain or the file, in that order.
pub fn load() -> anyhow::Result<Option<(Login, Origin)>> {
    if let Some(text) = std::env::var_os(LOGIN_VARIABLE) {
        let login = serde_json::from_str(&text.to_string_lossy()).map_err(|_| {
            anyhow!("{LOGIN_VARIABLE} does not hold a sign-in; make one with `remix login --device --save-to <file>`")
        })?;
        return Ok(Some((login, Origin::Environment)));
    }
    if allows_keychain()
        && let Some(text) = keychain::read()?
    {
        return Ok(Some((serde_json::from_str(&text)?, Origin::Keychain)));
    }
    let path = find_folder()?.join(LOGIN_FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some((serde_json::from_str(&text)?, Origin::File(path)))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Keeps a new sign-in in the keychain, or in the file when there is no keychain.
pub fn save(login: &Login) -> anyhow::Result<Origin> {
    let text = serde_json::to_string(login)?;
    if allows_keychain() && keychain::write(&text).is_ok() {
        remove_file(&find_folder()?.join(LOGIN_FILE))?;
        return Ok(Origin::Keychain);
    }
    let path = find_folder()?.join(LOGIN_FILE);
    write_private(&path, text.as_bytes())?;
    Ok(Origin::File(path))
}

/// Writes a refreshed sign-in back where it came from.
pub fn keep(login: &Login, origin: &Origin) -> anyhow::Result<()> {
    match origin {
        Origin::Environment => Ok(()),
        Origin::Keychain => save(login).map(|_| ()),
        Origin::File(path) => write_private(path, serde_json::to_string(login)?.as_bytes()),
    }
}

/// Forgets the sign-in on this machine.
pub fn forget() -> anyhow::Result<()> {
    if allows_keychain() {
        keychain::delete()?;
    }
    remove_file(&find_folder()?.join(LOGIN_FILE))
}

/// The key this machine signs plans with, made on first use.
pub fn load_key() -> anyhow::Result<PlanKey> {
    let path = find_folder()?.join(PLAN_FILE);
    if let Some(key) = read_key(&path)? {
        return Ok(key);
    }
    let key = PlanKey::generate();
    write_private(&path, key.bytes())?;
    Ok(key)
}

/// Writes a file only its user can read, replacing it whole.
///
/// The bytes go to a draft beside it, under a name nobody can guess, that
/// must not exist yet. So nobody else in a shared folder can open it first.
pub fn write_private(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    std::fs::create_dir_all(parent)
        .with_context(|| format!("cannot make the folder {}", parent.display()))?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    let draft = parent.join(format!(".{name}.{}", random_text(12)));
    let written = fill_draft(&draft, bytes).and_then(|()| std::fs::rename(&draft, path));
    if written.is_err() {
        // The draft may hold a token, so it never outlives a failed write.
        let _ = std::fs::remove_file(&draft);
    }
    written.with_context(|| format!("cannot write {}", path.display()))
}

/// Makes the draft, which must be new, and writes the bytes through to the disk.
fn fill_draft(draft: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = open_private(draft)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// The config folder: `REMIXCLOUD_CONFIG_DIR`, or the system's folder for `remix`.
fn find_folder() -> anyhow::Result<PathBuf> {
    if let Some(folder) = std::env::var_os(FOLDER_VARIABLE) {
        return Ok(PathBuf::from(folder));
    }
    ProjectDirs::from("com", "remixcloud", "remix")
        .map(|project| project.config_dir().to_path_buf())
        .ok_or_else(|| anyhow!("cannot find a config folder; set {FOLDER_VARIABLE}"))
}

/// True when the sign-in may go to the system keychain.
fn allows_keychain() -> bool {
    keychain::EXISTS && std::env::var_os(FOLDER_VARIABLE).is_none()
}

/// Reads a 32-byte key, or nothing when the file is missing or damaged.
fn read_key(path: &Path) -> anyhow::Result<Option<PlanKey>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(<[u8; 32]>::try_from(bytes.as_slice())
            .ok()
            .map(PlanKey::from_bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Deletes a file that may not exist.
fn remove_file(path: &Path) -> anyhow::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Makes a new file with mode 0600. Fails when anything, even a link, has that name.
#[cfg(unix)]
fn open_private(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// Makes a new file. Fails when anything has that name.
#[cfg(not(unix))]
fn open_private(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

/// The system keychain through the `keyring` crate.
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod keychain {
    use keyring::{Entry, Error};

    /// This system has a keychain.
    pub const EXISTS: bool = true;

    const SERVICE: &str = "com.remixcloud.remix";
    const ACCOUNT: &str = "login";

    /// The sign-in's JSON, or nothing when none is kept.
    pub fn read() -> anyhow::Result<Option<String>> {
        match Entry::new(SERVICE, ACCOUNT)?.get_password() {
            Ok(text) => Ok(Some(text)),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Keeps the sign-in's JSON.
    pub fn write(text: &str) -> anyhow::Result<()> {
        Ok(Entry::new(SERVICE, ACCOUNT)?.set_password(text)?)
    }

    /// Deletes the kept sign-in, if any.
    pub fn delete() -> anyhow::Result<()> {
        match Entry::new(SERVICE, ACCOUNT)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

/// No keychain on this system: the sign-in lives in the file.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod keychain {
    use anyhow::bail;

    /// This system has no keychain `remix` uses.
    pub const EXISTS: bool = false;

    /// Nothing is ever kept here.
    pub fn read() -> anyhow::Result<Option<String>> {
        Ok(None)
    }

    /// Refuses, so the sign-in goes to the file.
    pub fn write(_text: &str) -> anyhow::Result<()> {
        bail!("no keychain")
    }

    /// Nothing to delete.
    pub fn delete() -> anyhow::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_login() -> Login {
        Login {
            issuer: "https://id.example/realms/example".into(),
            client: "remixcloud-cli".into(),
            refresh_token: "refresh-value".into(),
            cluster: "https://api.example:6443".into(),
            cluster_ca: None,
            portal: "https://app.example/api".into(),
            panel: "https://app.example".into(),
            access: Some(Access {
                token: "access-value".into(),
                expires_at: now() + 600,
            }),
        }
    }

    #[test]
    fn debug_never_shows_tokens() {
        let text = format!("{:?}", make_login());
        assert!(!text.contains("refresh-value"));
        assert!(!text.contains("access-value"));
    }

    #[test]
    fn the_export_drops_the_access_token() {
        let text = make_login().export().unwrap();
        assert!(text.contains("refresh-value"));
        assert!(!text.contains("access-value"));
        let back: Login = serde_json::from_str(&text).unwrap();
        assert!(back.fresh_token().is_none());
        assert_eq!(make_login().fresh_token(), Some("access-value"));
    }

    #[cfg(unix)]
    #[test]
    fn private_files_are_for_their_user_only() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("deep").join("login.json");
        write_private(&path, b"{}").unwrap();
        write_private(&path, b"{\"a\":1}").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"a\":1}");
    }

    #[test]
    fn a_draft_is_never_a_file_that_exists() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("draft");
        open_private(&path).unwrap();
        let again = open_private(&path).unwrap_err();
        assert_eq!(again.kind(), std::io::ErrorKind::AlreadyExists);
    }

    #[cfg(unix)]
    #[test]
    fn a_draft_never_follows_a_link() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("theirs");
        let link = folder.path().join("draft");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(open_private(&link).is_err());
        assert!(!target.exists());
    }

    #[test]
    fn a_write_leaves_only_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("login.json");
        write_private(&path, b"one").unwrap();
        write_private(&path, b"two").unwrap();
        let names: Vec<_> = std::fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["login.json"]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
        let blocked = folder.path().join("login.json").join("below");
        assert!(write_private(&blocked, b"three").is_err());
    }

    #[test]
    fn reads_a_key_only_when_it_is_whole() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("plan.key");
        assert!(read_key(&path).unwrap().is_none());
        std::fs::write(&path, [7u8; 31]).unwrap();
        assert!(read_key(&path).unwrap().is_none());
        std::fs::write(&path, [7u8; 32]).unwrap();
        assert_eq!(read_key(&path).unwrap().unwrap().bytes(), &[7u8; 32]);
    }
}
