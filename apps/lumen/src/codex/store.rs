//! Private Unix credential storage for SSH hosts without a desktop keyring.
//! Only the login worker and the non-interactive logout command touch disk.
use {
    super::*,
    moonkit_provider_setup::Error,
    rustix::fs::{AtFlags, Mode, OFlags, openat, renameat, unlinkat},
    std::{
        fs::{DirBuilder, File},
        io::{Read, Write},
        os::unix::fs::{DirBuilderExt, MetadataExt},
        path::Path,
    },
};

const NAME: &str = "codex.json";
const TEMP: &str = ".codex.tmp";
const LIMIT: u64 = 128 * 1024;
const PRIVATE: &str = "Need a private ~/.lumen (mode 700)";
const UNSAFE: &str = "Check ~/.lumen/codex.json (mode 600)";
const WRITE: &str = "Cannot save ~/.lumen/codex.json";
const RESET: &str = "Reset login with lm --codex --logout";

pub(super) struct Store(File);

impl Store {
    pub(super) fn open() -> Result<Self> {
        let home = std::env::home_dir()
            .filter(|p| p.is_absolute())
            .ok_or(PRIVATE)?;
        Self::lock(&home.join(".lumen"))
    }

    // Serialize the entire read/refresh/replace transaction. Never follow a
    // substituted directory or reopen by pathname after checking its owner.
    pub(super) fn lock(path: &Path) -> Result<Self> {
        match DirBuilder::new().mode(0o700).create(path) {
            Ok(()) => {},
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {},
            Err(_) => return Err(PRIVATE),
        }
        let dir = File::from(
            rustix::fs::open(
                path,
                OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|_| PRIVATE)?,
        );
        let meta = dir.metadata().map_err(|_| PRIVATE)?;
        if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o077 != 0 {
            return Err(PRIVATE);
        }
        dir.try_lock()
            .map_err(|_| "Codex login busy or lock unavailable")?;
        Ok(Self(dir))
    }

    fn load(&self) -> Result<Option<OAuthTokens>> {
        let file = match openat(
            &self.0,
            NAME,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        ) {
            Ok(fd) => File::from(fd),
            Err(rustix::io::Errno::NOENT) => return Ok(None),
            Err(_) => return Err(UNSAFE),
        };
        let meta = file.metadata().map_err(|_| UNSAFE)?;
        if !meta.is_file()
            || meta.nlink() != 1
            || meta.mode() & 0o077 != 0
            || meta.uid() != rustix::process::geteuid().as_raw()
        {
            return Err(UNSAFE);
        }
        let mut secret = String::new();
        file.take(LIMIT + 1)
            .read_to_string(&mut secret)
            .map_err(|_| RESET)?;
        if secret.len() as u64 > LIMIT {
            return Err(RESET);
        }
        OAuthTokens::decode_secret(&secret)
            .map(Some)
            .map_err(|_| RESET)
    }

    fn remove(&self, name: &str) -> Result<()> {
        match unlinkat(&self.0, name, AtFlags::empty()) {
            Ok(()) | Err(rustix::io::Errno::NOENT) => Ok(()),
            Err(_) => Err("Cannot remove saved Codex login"),
        }
    }

    pub(super) fn logout(&self) -> Result<()> {
        self.remove(TEMP)?;
        self.remove(NAME)?;
        self.0.sync_all().map_err(|_| "Could not sync logout")
    }

    fn save(&self, tokens: &OAuthTokens) -> Result<()> {
        let secret = tokens.encode_secret().map_err(|_| WRITE)?;
        if secret.len() as u64 > LIMIT {
            return Err(WRITE);
        }
        self.remove(TEMP)?;
        let mut file = File::from(
            openat(
                &self.0,
                TEMP,
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW,
                Mode::RUSR | Mode::WUSR,
            )
            .map_err(|_| WRITE)?,
        );
        let result = file
            .write_all(secret.as_bytes())
            .and_then(|()| file.sync_all())
            .and_then(|()| Ok(renameat(&self.0, TEMP, &self.0, NAME)?))
            .and_then(|()| self.0.sync_all());
        if result.is_err() {
            let _ = self.remove(TEMP);
            return Err(WRITE);
        }
        Ok(())
    }

    async fn resume(&self, oauth: &OAuthClient) -> Result<Option<OAuthTokens>> {
        let Some(saved) = self.load()? else {
            return Ok(None);
        };
        match oauth
            .refresh_if_needed(&saved, &CancellationToken::new())
            .await
        {
            Ok(None) => Ok(Some(saved)),
            Ok(Some(rotated)) => {
                self.save(&rotated)?;
                Ok(Some(rotated))
            },
            Err(Error::LoginRequired | Error::Expired | Error::AccessDenied) => Ok(None),
            Err(Error::WrongDestination) => Err(RESET),
            Err(_) => Err("Cannot refresh saved Codex login"),
        }
    }

    pub(super) async fn login(
        &self,
        issuer: &str,
        show: impl FnOnce(String) -> bool,
    ) -> Result<Account> {
        let client = client()?;
        let oauth = OAuthClient::new("openai-codex", None).map_err(|_| NETWORK)?;
        if let Some(saved) = self.resume(&oauth).await? {
            return account(client, &saved);
        }
        let tokens = authorize(&client, issuer, show).await?;
        let connected = account(client, &tokens)?;
        self.save(&tokens)?;
        Ok(connected)
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        crate::codex::tests::reply,
        std::{
            fs,
            os::unix::fs::{PermissionsExt, symlink},
        },
        tokio::net::TcpListener,
    };

    #[tokio::test]
    async fn device_login_survives_reopen_and_logout_removes_it() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(".lumen");
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let issuer = format!("http://{}", server.local_addr().unwrap());
        let fixture = async {
            reply(
                &server,
                "/api/accounts/deviceauth/usercode",
                "200 OK",
                json!({"device_auth_id":"fixture","user_code":"TEST-ONLY","interval":1}),
            )
            .await;
            reply(
                &server,
                "/api/accounts/deviceauth/token",
                "200 OK",
                json!({"authorization_code":"fixture","code_verifier":"fixture"}),
            )
            .await;
            reply(&server, "/oauth/token", "200 OK",
                json!({"account_id":"fixture","access_token":"test-only","refresh_token":"secret-fixture"})).await;
        };
        let store = Store::lock(&path).unwrap();
        let login = store.login(&issuer, |code| code == "TEST-ONLY");
        let (result, ()) = timeout(Duration::from_secs(6), async {
            tokio::join!(login, fixture)
        })
        .await
        .unwrap();
        result.unwrap();
        assert!(Store::lock(&path).is_err());
        assert_eq!(path.metadata().unwrap().mode() & 0o777, 0o700);
        assert_eq!(path.join(NAME).metadata().unwrap().mode() & 0o777, 0o600);
        drop(store);
        drop(server);
        let reopened = Store::lock(&path).unwrap();
        reopened
            .login(&issuer, |_| panic!("asked for a second code"))
            .await
            .unwrap();
        assert_eq!(
            reopened.load().unwrap().unwrap().access_token(),
            "test-only"
        );
        reopened.logout().unwrap();
        assert!(reopened.load().unwrap().is_none());
        reopened.logout().unwrap();
    }

    #[tokio::test]
    async fn refresh_replaces_the_saved_grant_and_checks_its_destination() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(".lumen");
        let store = Store::lock(&path).unwrap();
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut config = OAuthClient::defaults("openai-codex").unwrap();
        config.token_url = format!("http://{}/token", server.local_addr().unwrap());
        let tokens = OAuthTokens::import_codex(
            &json!({"tokens":{
                "account_id":"fixture", "access_token":"old", "refresh_token":"original"
            }})
            .to_string(),
        )
        .unwrap();
        let mut data: Value = serde_json::from_str(&tokens.encode_secret().unwrap()).unwrap();
        data["expires_at"] = json!(1);
        data["token_url"] = json!(config.token_url);
        store
            .save(&OAuthTokens::decode_secret(&data.to_string()).unwrap())
            .unwrap();
        let real_binding = OAuthClient::new("openai-codex", None).unwrap();
        assert_eq!(store.resume(&real_binding).await.err(), Some(RESET));
        let oauth =
            OAuthClient::with_config("openai-codex", None, config, Client::builder().no_proxy())
                .unwrap();
        let unavailable = reply(&server, "/token", "503 Unavailable", json!({}));
        let (failed, _) = tokio::join!(store.resume(&oauth), unavailable);
        assert!(failed.is_err());
        assert_eq!(store.load().unwrap().unwrap().access_token(), "old");
        let fixture = reply(
            &server,
            "/token",
            "200 OK",
            json!({
                "access_token":"renewed","refresh_token":"rotated","expires_in":3600
            }),
        );
        let (result, form) = timeout(Duration::from_secs(5), async {
            tokio::join!(store.resume(&oauth), fixture)
        })
        .await
        .unwrap();
        assert!(form.contains("refresh_token=original"));
        assert_eq!(result.unwrap().unwrap().access_token(), "renewed");
        drop(store);
        drop(server);
        let reopened = Store::lock(&path).unwrap();
        let saved = reopened.resume(&oauth).await.unwrap().unwrap();
        assert_eq!(saved.access_token(), "renewed");
        assert_eq!(saved.account_id(), Some("fixture"));
        let data: Value = serde_json::from_str(&saved.encode_secret().unwrap()).unwrap();
        assert_eq!(data["refresh_token"], "rotated");
    }

    #[test]
    fn refuse_shared_directories_credential_links_and_loose_permissions() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(".lumen");
        let store = Store::lock(&path).unwrap();
        let outside = home.path().join("outside");
        fs::write(&outside, "untouched").unwrap();
        symlink(&outside, path.join(NAME)).unwrap();
        assert_eq!(store.load().err(), Some(UNSAFE));
        store.logout().unwrap();
        assert_eq!(fs::read_to_string(&outside).unwrap(), "untouched");
        fs::write(path.join(NAME), "insecure").unwrap();
        fs::set_permissions(path.join(NAME), fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(store.load().err(), Some(UNSAFE));
        drop(store);
        let link = home.path().join("link");
        symlink(&path, &link).unwrap();
        assert_eq!(Store::lock(&link).err(), Some(PRIVATE));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(Store::lock(&path).err(), Some(PRIVATE));
    }
}
