//! A dedicated OpenPGP certificate for agent commits. Git invokes this
//! executable as its GPG program for a single command. Only the provider
//! has the secret key. Neither side runs gpg or accesses GNUPGHOME.

use {
    crate::{GpgKey, ssh::quoted},
    base64::{Engine as _, engine::general_purpose::STANDARD},
    pgp::{
        composed::{
            Deserializable, DetachedSignature, KeyType, SecretKeyParamsBuilder, SignedPublicKey,
            SignedSecretKey,
        },
        crypto::hash::HashAlgorithm,
        packet::{SignatureConfig, SignatureType, Subpacket, SubpacketData},
        ser::Serialize as _,
        types::{KeyDetails as _, Password, Timestamp},
    },
    secrecy::{ExposeSecret as _, SecretString, zeroize::Zeroizing},
    serde_json::{Value, json},
    std::{io::Read, path::Path, process::ExitCode},
};

pub(crate) const REVIEW: std::time::Duration = std::time::Duration::from_secs(180);
const MAX_COMMIT: usize = 512 * 1024;

pub(crate) fn valid_email(email: &str) -> bool {
    email.len() <= 254
        && email.split_once('@').is_some_and(|(user, domain)| {
            !user.is_empty() && !domain.is_empty() && !domain.contains('@')
        })
        && email
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"@.+_-".contains(&b))
}

pub(crate) fn valid_fingerprint(id: &str) -> bool {
    id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

impl GpgKey {
    pub(crate) fn generate(
        email: &str,
        within: Option<String>,
    ) -> Result<(Self, SecretString), String> {
        if !valid_email(email) {
            return Err("Enter the email address Git uses for commits".into());
        }
        // v4 EdDSA for compatibility with GnuPG 2.2.
        let params = SecretKeyParamsBuilder::default()
            .key_type(KeyType::Ed25519Legacy)
            .can_certify(true)
            .can_sign(true)
            .primary_user_id(format!("Moonframe agents <{email}>"))
            .build()
            .map_err(|_| "Invalid signing key parameters")?;
        let key = params
            .generate(&mut rand::rng())
            .map_err(|_| "Could not generate the signing key")?;
        let fingerprint = format!("{:X}", key.fingerprint());
        let public = certificate(&key)?;
        let bytes = Zeroizing::new(
            key.to_bytes()
                .map_err(|_| "Could not encode the signing key")?,
        );
        let revoke = revoked(&key).map_err(|_| "Could not make a revocation certificate")?;
        let mut payload = STANDARD.encode(bytes.as_slice());
        payload.push('\n');
        payload.push_str(&revoke);
        let secret = SecretString::from(payload);
        Ok((
            Self {
                fingerprint,
                public,
                email: email.to_owned(),
                within,
            },
            secret,
        ))
    }

    /// The fingerprint in fours, as `gpg` prints it and Settings shows it.
    pub(crate) fn shown(&self) -> String {
        let fours: Vec<_> = self
            .fingerprint
            .as_bytes()
            .chunks(4)
            .map(String::from_utf8_lossy)
            .collect();
        fours.join(" ")
    }

    pub(crate) fn name(&self) -> String {
        format!("gpg {}", self.fingerprint)
    }

    pub(crate) fn sign(&self, kept: &SecretString, data: &[u8]) -> Result<String, String> {
        if !commit(data, &self.email) {
            return Err(
                "Expected an unsigned Git commit with the signing key's committer email".into(),
            );
        }
        let (private, _) = unpack(kept)?;
        let damaged = "The signing key does not match its public certificate";
        let bytes = Zeroizing::new(STANDARD.decode(private).map_err(|_| damaged)?);
        let key = SignedSecretKey::from_bytes(bytes.as_slice()).map_err(|_| damaged)?;
        if format!("{:X}", key.fingerprint()) != self.fingerprint
            || certificate(&key)? != self.public
        {
            return Err(damaged.into());
        }
        let sig = DetachedSignature::sign_binary_data(
            &mut rand::rng(),
            &key.primary_key,
            &Password::empty(),
            HashAlgorithm::Sha256,
            data,
        )
        .map_err(|_| "Could not sign the commit")?;
        let armor = sig
            .to_armored_string(Default::default())
            .map_err(|_| "Could not encode the signature")?;
        Ok(json!({"public":self.public,"signature":armor}).to_string())
    }
}

fn unpack(kept: &SecretString) -> Result<(&str, &str), String> {
    kept.expose_secret()
        .split_once('\n')
        .ok_or_else(|| "Invalid key record".into())
}

/// The only part Settings may export. Never return arbitrary trailing data
/// from a damaged secret record.
pub(crate) fn revocation(kept: &SecretString, fingerprint: &str) -> Result<String, String> {
    let (_, revoked) = unpack(kept)?;
    let key = verified_public(revoked, fingerprint)?;
    if key.details.revocation_signatures.is_empty() {
        return Err("No revocation certificate".into());
    }
    key.to_armored_string(Default::default())
        .map_err(|_| "Cannot export revocation".into())
}

fn revoked(key: &SignedSecretKey) -> pgp::errors::Result<String> {
    let mut public = key.to_public_key();
    let primary = &public.primary_key;
    let mut config = SignatureConfig::v4(
        SignatureType::KeyRevocation,
        primary.algorithm(),
        HashAlgorithm::Sha256,
    );
    config.hashed_subpackets = vec![
        Subpacket::regular(SubpacketData::IssuerFingerprint(primary.fingerprint()))?,
        Subpacket::regular(SubpacketData::SignatureCreationTime(Timestamp::now()))?,
    ];
    config.unhashed_subpackets = vec![Subpacket::regular(SubpacketData::IssuerKeyId(
        primary.legacy_key_id(),
    ))?];
    let signature = config.sign_key(&key.primary_key, &Password::empty(), primary)?;
    public.details.revocation_signatures.push(signature);
    public.verify_bindings()?;
    public.to_armored_string(Default::default())
}

fn verified_public(armor: &str, fingerprint: &str) -> Result<SignedPublicKey, String> {
    let invalid = "Wrong signing certificate";
    let (key, _) = SignedPublicKey::from_armor_single(armor.as_bytes()).map_err(|_| invalid)?;
    if format!("{:X}", key.fingerprint()) != fingerprint {
        return Err(invalid.into());
    }
    key.verify_bindings().map_err(|_| invalid)?;
    Ok(key)
}

fn certificate(key: &SignedSecretKey) -> Result<String, String> {
    key.to_public_key()
        .to_armored_string(Default::default())
        .map_err(|_| "Could not encode the public key".into())
}

// Check the exact bytes to be signed. Commit objects don't identify their
// repository. Scope limits the chat, not the tree or the commit message.
pub(crate) fn commit(data: &[u8], email: &str) -> bool {
    if data.len() > MAX_COMMIT || data.contains(&0) {
        return false;
    }
    let Some(end) = data.windows(2).position(|w| w == b"\n\n") else {
        return false;
    };
    // Author names and messages can use the declared commit encoding.
    // Headers are checked here, the original bytes are signed unchanged.
    let headers = String::from_utf8_lossy(&data[..end]);
    let mut lines = headers.split('\n').peekable();
    let Some(tree) = lines.next().and_then(|line| line.strip_prefix("tree ")) else {
        return false;
    };
    let oid = |id: &str| id.len() == tree.len() && id.bytes().all(|b| b.is_ascii_hexdigit());
    if !matches!(tree.len(), 40 | 64) || !oid(tree) {
        return false;
    }
    while let Some(parent) = lines.next_if(|s| s.starts_with("parent ")) {
        if !oid(&parent["parent ".len()..]) {
            return false;
        }
    }
    let Some(author) = lines.next().and_then(|s| s.strip_prefix("author ")) else {
        return false;
    };
    let Some(committer) = lines.next().and_then(|s| s.strip_prefix("committer ")) else {
        return false;
    };
    if identity(author).is_none() || identity(committer) != Some(email) {
        return false;
    }
    let Some(extra) = lines.next() else {
        return true;
    };
    lines.next().is_none()
        && extra.strip_prefix("encoding ").is_some_and(|label| {
            (1..=64).contains(&label.len())
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
}

/// The tree and the parents of a commit [`commit`] took.
pub(crate) fn objects(data: &[u8]) -> Option<(String, Vec<String>)> {
    let end = data.windows(2).position(|w| w == b"\n\n")?;
    let headers = String::from_utf8_lossy(&data[..end]);
    let mut lines = headers.split('\n');
    let tree = lines.next()?.strip_prefix("tree ")?.to_owned();
    let parents = lines
        .map_while(|line| line.strip_prefix("parent "))
        .map(str::to_owned)
        .collect();
    Some((tree, parents))
}

fn identity(line: &str) -> Option<&str> {
    let (name, rest) = line.split_once(" <")?;
    let (mail, date) = rest.split_once("> ")?;
    let (time, zone) = date.split_once(' ')?;
    if name.is_empty()
        || name.contains(['<', '>'])
        || mail.contains(['<', '>'])
        || line.contains('\r')
        || time.parse::<u64>().is_err()
        || zone.len() != 5
        || !zone.starts_with(['+', '-'])
        || !zone[1..].bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some(mail)
}

pub(crate) fn instructions(key: &GpgKey, token: &str, socket: &Path, exe: &Path) -> String {
    format!(
        "Tell the user to open Settings → Security and review the pending commit when Git waits (3 minutes). Start this command within 10 minutes, adding your commit arguments:\n\
        MOONFRAME_GPG_SOCKET={} MOONFRAME_GPG_TOKEN={token} git -c gpg.format=openpgp -c gpg.openpgp.program={} commit -S{}\n\
        The Git committer email must already be {}. If it differs or signing fails, stop and tell the user. Never bypass signing or change their identity. Call gpg_key again for another commit.",
        quoted(socket),
        quoted(exe),
        key.fingerprint,
        key.email
    )
}

/// Git's GPG invocation. Dispatch before the GUI, logging or app startup.
pub fn git_signer() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    if args.next()?.to_str()? != "--status-fd=2" {
        return None;
    }
    let result = sign_input(args, std::io::stdin().lock());
    match result {
        Ok((status, signature)) => {
            eprintln!("{status}");
            print!("{signature}");
            Some(ExitCode::SUCCESS)
        },
        Err(error) => {
            eprintln!("Commit signing failed: {error}");
            Some(ExitCode::FAILURE)
        },
    }
}

fn sign_input(
    mut args: impl Iterator<Item = std::ffi::OsString>,
    input: impl Read,
) -> Result<(String, String), String> {
    let wrong = "Expected Git's detached signature request";
    let flag = args.next().ok_or(wrong)?;
    let flag = flag.to_str().ok_or(wrong)?;
    if flag != "-bsau" {
        return Err(wrong.into());
    }
    let key = args.next().ok_or(wrong)?;
    let fingerprint = key.to_str().ok_or(wrong)?;
    if !valid_fingerprint(fingerprint) || args.next().is_some() {
        return Err(wrong.into());
    }
    let missing = "Call gpg_key in this chat first";
    let path = std::env::var_os("MOONFRAME_GPG_SOCKET").ok_or(missing)?;
    let token = std::env::var("MOONFRAME_GPG_TOKEN").map_err(|_| missing)?;
    let mut data = Vec::new();
    input
        .take(MAX_COMMIT as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() > MAX_COMMIT {
        return Err("Commit exceeds 512 KiB".into());
    }
    let line =
        json!({"sign_commit": STANDARD.encode(&data), "fingerprint": fingerprint, "token": token});
    let reply = request(Path::new(&path), &line.to_string())?;
    let answer: Value = serde_json::from_str(&reply).map_err(|_| "Invalid signing response")?;
    let text = answer["text"].as_str().ok_or_else(|| {
        answer["error"]
            .as_str()
            .unwrap_or("No signature")
            .to_owned()
    })?;
    verify(text, fingerprint, &data)
}

#[cfg(unix)]
fn request(path: &Path, line: &str) -> Result<String, String> {
    moonframe_providers::mcp::socket::ask_bounded(
        path,
        line,
        REVIEW + std::time::Duration::from_secs(30),
        16 * 1024,
    )
    .map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn request(_: &Path, _: &str) -> Result<String, String> {
    Err("Signing requires a Unix socket".into())
}

/// Git trusts SIG_CREATED. Only generate it here after checking the
/// signature against both the requested fingerprint and the original bytes.
pub(crate) fn verify(
    text: &str,
    fingerprint: &str,
    data: &[u8],
) -> Result<(String, String), String> {
    let invalid = "Invalid commit signature";
    let answer: Value = serde_json::from_str(text).map_err(|_| invalid)?;
    let key = verified_public(answer["public"].as_str().ok_or(invalid)?, fingerprint)?;
    let armor = answer["signature"].as_str().ok_or(invalid)?;
    let (sig, _) = DetachedSignature::from_armor_single(armor.as_bytes()).map_err(|_| invalid)?;
    if sig.signature.typ() != Some(SignatureType::Binary)
        || sig.signature.hash_alg() != Some(HashAlgorithm::Sha256)
        || !key.details.revocation_signatures.is_empty()
    {
        return Err(invalid.into());
    }
    sig.verify(&key, data).map_err(|_| invalid)?;
    let time = sig.signature.created().ok_or(invalid)?.as_secs();
    let armor = sig
        .to_armored_string(Default::default())
        .map_err(|_| invalid)?;
    Ok((
        format!("[GNUPG:] SIG_CREATED D 22 8 00 {time} {fingerprint}"),
        armor,
    ))
}
