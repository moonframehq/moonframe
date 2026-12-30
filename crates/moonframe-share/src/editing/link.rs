//! A single-use native invitation. The relay verifies a dial signature.
//! Independently, both tunnel endpoints pin a fresh identity for this grant.
//! No account, device keys, document name or document contents go in the link.

use {
    crate::{Relay, editing::Error},
    base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64},
    p256::ecdsa::SigningKey,
    secrecy::{ExposeSecret, ExposeSecretMut, SecretSlice, SecretString, zeroize::Zeroizing},
    sheprd_relay::{Endpoint, RouteId},
    sheprd_tunnel::{Identity, Keys},
};

// Keep the /share/# marker so Simple's streaming transcript redactor
// covers these credentials too. Never hand this scheme to the v0 viewer.
const PREFIX: &str = "simple://edit/v1/share/#";
const MAX_LINK: usize = 4096;

pub(super) fn signing_key() -> Result<SigningKey, Error> {
    loop {
        let mut secret = secrecy::SecretBox::new(Box::new([0u8; 32]));
        getrandom::fill(secret.expose_secret_mut()).map_err(|_| Error::Setup)?;
        if let Ok(key) = SigningKey::from_slice(secret.expose_secret()) {
            return Ok(key);
        }
    }
}

pub(super) struct Offer {
    pub route: RouteId,
    pub host: Identity,
    pub dial: SigningKey,
    pub guest: Keys,
}

impl Offer {
    pub fn encode(&self, endpoint: &Endpoint) -> Result<SecretString, Error> {
        self.encode_for(endpoint, PREFIX)
    }

    pub fn encode_for(&self, endpoint: &Endpoint, prefix: &str) -> Result<SecretString, Error> {
        let (x, seed) = self.guest.secrets();
        let dial = Zeroizing::new(self.dial.to_bytes());
        let mut credentials = Vec::with_capacity(128);
        credentials.extend_from_slice(&dial);
        credentials.extend_from_slice(&*x);
        credentials.extend_from_slice(&*seed);
        let credentials = SecretSlice::from(credentials);
        let mut link = format!(
            "{prefix}{}.{}.{}.",
            B64.encode(endpoint.to_string()),
            self.route,
            B64.encode(self.host.to_bytes())
        );
        B64.encode_string(credentials.expose_secret(), &mut link);
        let link = SecretString::from(link);
        if link.expose_secret().len() > MAX_LINK {
            return Err(Error::Invitation);
        }
        Ok(link)
    }

    pub fn decode<'a>(text: &str, trusted: &'a [Relay]) -> Result<(Self, &'a Relay), Error> {
        Self::decode_for(text, trusted, PREFIX)
    }

    pub fn decode_for<'a>(
        text: &str,
        trusted: &'a [Relay],
        prefix: &str,
    ) -> Result<(Self, &'a Relay), Error> {
        if text.len() > MAX_LINK {
            return Err(Error::Invitation);
        }
        let mut fields = text
            .strip_prefix(prefix)
            .ok_or(Error::Invitation)?
            .split('.');
        let endpoint = fields.next().ok_or(Error::Invitation)?;
        // Select only among relays already configured here. Never resolve a
        // hostname or accept a certificate pin supplied by the invitation.
        let relay = trusted
            .iter()
            .find(|r| B64.encode(r.endpoint.to_string()) == endpoint)
            .ok_or(Error::Invitation)?;
        let route = fields
            .next()
            .and_then(RouteId::parse)
            .ok_or(Error::Invitation)?;
        let mut read = || {
            B64.decode(fields.next().ok_or(Error::Invitation)?)
                .map_err(|_| Error::Invitation)
        };
        let host = Identity::from_bytes(&read()?).map_err(|_| Error::Invitation)?;
        let credentials = SecretSlice::from(read()?);
        let bytes = credentials.expose_secret();
        if bytes.len() != 128 || fields.next().is_some() {
            return Err(Error::Invitation);
        }
        let dial = SigningKey::from_slice(&bytes[..32]).map_err(|_| Error::Invitation)?;
        let x: Zeroizing<[u8; 32]> =
            Zeroizing::new(bytes[32..64].try_into().map_err(|_| Error::Invitation)?);
        let seed: Zeroizing<[u8; 64]> =
            Zeroizing::new(bytes[64..].try_into().map_err(|_| Error::Invitation)?);
        let guest = Keys::from_secrets(*x, *seed);
        Ok((
            Self {
                route,
                host,
                dial,
                guest,
            },
            relay,
        ))
    }
}
