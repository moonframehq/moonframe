//! Check the engine's current paths before making changes that can break another seed.
use {
    crate::qbit::{Client, Failure},
    serde_json::Value,
    std::path::{Component, Path, PathBuf},
};

pub(crate) fn invalid(reason: &str) -> Failure {
    Failure::Refused(409, reason.to_owned())
}

pub(crate) fn folder(path: &str) -> Result<(), Failure> {
    if !Path::new(path).is_absolute()
        || path.contains('\0')
        || Path::new(path)
            .components()
            .any(|c| c == Component::ParentDir)
    {
        return Err(invalid("Choose an absolute folder on the download server"));
    }
    Ok(())
}

pub(crate) fn relative(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['\0', '\\'])
        && Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

pub(crate) fn key(path: &Path, local: bool) -> PathBuf {
    let real = if local {
        path.canonicalize().ok()
    } else {
        None
    };
    PathBuf::from(
        real.as_deref()
            .unwrap_or(path)
            .to_string_lossy()
            .to_lowercase(),
    )
}

pub(crate) fn shared() -> Failure {
    invalid("Another torrent uses this content. Keep the files to preserve the other seed.")
}

fn check_roots(info: &Value, hashes: &[String], local: bool) -> Result<(), Failure> {
    let missing =
        || invalid("Cannot verify file ownership. Refresh or remove without deleting files.");
    let mut roots = Vec::new();
    for row in info.as_array().ok_or_else(missing)? {
        let hash = row["hash"].as_str().ok_or_else(missing)?;
        let Some(path) = row["content_path"].as_str().filter(|p| !p.is_empty()) else {
            if row["has_metadata"] == false && !hashes.iter().any(|h| h == hash) {
                continue;
            }
            return Err(missing());
        };
        folder(path)?;
        roots.push((hash, key(Path::new(path), local)));
    }
    for hash in hashes {
        let (_, root) = roots
            .iter()
            .find(|(id, _)| *id == hash)
            .ok_or_else(missing)?;
        if roots
            .iter()
            .any(|(id, other)| *id != hash && (root.starts_with(other) || other.starts_with(root)))
        {
            return Err(shared());
        }
    }
    Ok(())
}

pub(crate) fn check_remote(client: &mut Client, hashes: &[String]) -> Result<(), Failure> {
    match client {
        Client::Remote(remote) => {
            let info = remote.get_json("torrents/info")?;
            check_roots(&info, hashes, local(remote.url()))
        },
        #[cfg(feature = "native")]
        Client::Native(_) => Ok(()), // The native API checks each actual file, including renames.
    }
}

pub(crate) fn local(url: &str) -> bool {
    url == "native"
        || url
            .parse::<ureq::http::Uri>()
            .ok()
            .and_then(|uri| uri.host().map(str::to_owned))
            .is_some_and(|host| {
                host == "localhost"
                    || host
                        .trim_matches(['[', ']'])
                        .parse::<std::net::IpAddr>()
                        .is_ok_and(|ip| ip.is_loopback())
            })
}

pub(crate) fn manage(client: &mut Client, request: &Value) -> Result<String, Failure> {
    let text = |k: &str| request[k].as_str().unwrap_or("").trim();
    let ids: Vec<String> = request["hashes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    let Some(hash) = ids.first() else {
        return Err(invalid("Select a torrent first"));
    };
    if ids
        .iter()
        .any(|h| h.len() != 40 || !h.bytes().all(|c| c.is_ascii_hexdigit()))
    {
        return Err(invalid("Invalid torrent ID"));
    }
    let value = text("value");
    match text("kind") {
        "export" if ids.len() == 1 => {
            use std::{fs::OpenOptions, io::Write};
            folder(value)?;
            let bytes = client.export(hash)?;
            if crate::metainfo::read(&bytes).map_err(|e| invalid(&e))?.hash != *hash {
                return Err(invalid(
                    "The exported torrent did not match the selected hash",
                ));
            }
            let path = Path::new(value).join(format!("{hash}.torrent"));
            let mut options = OpenOptions::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|e| invalid(&e.to_string()))?;
            file.write_all(&bytes)
                .map_err(|e| invalid(&e.to_string()))?;
            Ok(format!("Saved {hash}.torrent"))
        },
        "move" => {
            folder(value)?;
            check_remote(client, &ids)?;
            client.post_form("torrents/setLocation", &[
                ("hashes", &ids.join("|")),
                ("location", value),
            ])?;
            Ok("Move requested".to_owned())
        },
        "rename" if ids.len() == 1 => {
            let old = text("old");
            if !relative(old) || !relative(value) || value.contains('/') {
                return Err(invalid("Enter a file name without directories"));
            }
            let next = Path::new(old).with_file_name(value);
            let next = next.to_str().ok_or_else(|| invalid("Invalid name"))?;
            check_remote(client, &ids)?;
            client.post_form("torrents/renameFile", &[
                ("hash", hash),
                ("oldPath", old),
                ("newPath", next),
            ])?;
            Ok("Rename requested".to_owned())
        },
        "reveal" if ids.len() == 1 && local(client.url()) => {
            let rows = client.get_json(&format!("torrents/info?hashes={hash}"))?;
            let path = rows[0]["save_path"]
                .as_str()
                .ok_or_else(|| invalid("No download folder"))?;
            folder(path)?;
            if !Path::new(path).is_dir() {
                return Err(invalid("Download folder not found"));
            }
            let command = if cfg!(target_os = "macos") {
                "open"
            } else if cfg!(windows) {
                "explorer"
            } else {
                "xdg-open"
            };
            std::process::Command::new(command)
                .arg(path)
                .status()
                .map_err(|e| invalid(&e.to_string()))?
                .success()
                .then(|| "Opened folder".to_owned())
                .ok_or_else(|| invalid("Could not open the folder"))
        },
        _ => Err(invalid("Choose one local torrent")),
    }
}

#[cfg(test)]
mod tests {
    use {
        crate::storage::{check_roots, folder, local, relative},
        serde_json::json,
    };
    #[test]
    fn storage_rejects_shared_nested_and_unknown_paths() {
        let mut rows = json!([{"hash":"a","content_path":"/data/Show"},{"hash":"b","content_path":"/data/show/video"}]);
        let ids = ["a".to_owned()];
        assert!(check_roots(&rows, &ids, false).is_err());
        rows[1]["content_path"] = json!("/data/Show");
        assert!(check_roots(&rows, &ids, false).is_err());
        rows[1]["content_path"] = json!("/data/Showcase");
        assert!(check_roots(&rows, &ids, false).is_ok());
        rows[0]["content_path"] = json!("");
        assert!(check_roots(&rows, &ids, false).is_err());
    }
    #[test]
    fn storage_accepts_only_local_hosts_and_safe_paths() {
        assert!(local("http://[::1]:8080"));
        assert!(!local("http://127.example.com"));
        assert!(folder("/media/videos").is_ok());
        assert!(folder("/data/../private").is_err());
        assert!(relative("a/video.mp4"));
        for bad in ["", "..", "/tmp/a", "a/../b", "a\\b"] {
            assert!(!relative(bad));
        }
    }
}
