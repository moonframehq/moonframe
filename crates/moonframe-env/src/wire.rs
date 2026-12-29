//! SSH's own way to write numbers and strings, and what of its agent's
//! protocol the app answers: which key there is, and a signature to log in
//! with. Nothing in it gives a private key away.

use crate::key::KIND;

const FAILURE: u8 = 5;
const SUCCESS: u8 = 6;
const LIST: u8 = 11;
const LISTED: u8 = 12;
const SIGN: u8 = 13;
const SIGNED: u8 = 14;
const EXTENSION: u8 = 27;
/// What a login's signature is over starts with, after the session.
const USERAUTH: u8 = 50;

pub(crate) struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }

    fn number(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }

    pub(crate) fn string(&mut self) -> Option<&'a [u8]> {
        let length = self.number()?;
        self.take(usize::try_from(length).ok()?)
    }
}

pub(crate) fn string(out: &mut Vec<u8>, text: &[u8]) {
    let length = u32::try_from(text.len()).unwrap_or(u32::MAX);
    out.extend(length.to_be_bytes());
    out.extend(text);
}

/// One program's connection.
#[derive(Default)]
pub(crate) struct Talk {
    /// The SSH session it said it signs for, which it can't change.
    session: Option<Vec<u8>>,
    /// It passes on what a host asks: that host could log in elsewhere.
    forwarded: bool,
}

impl Talk {
    /// The answer to `asked`, about the key `blob`; `sign` gives a login's
    /// signature, or none when the key is no longer this chat's.
    pub(crate) fn answer(
        &mut self,
        asked: &[u8],
        blob: &[u8],
        sign: impl FnOnce(&[u8]) -> Option<Vec<u8>>,
    ) -> Vec<u8> {
        let mut asked = Reader(asked);
        let answer = match asked.byte() {
            Some(LIST) if !self.forwarded => {
                let mut listed = vec![LISTED, 0, 0, 0, 1];
                string(&mut listed, blob);
                string(&mut listed, b"moonframe agents");
                Some(listed)
            },
            Some(SIGN) => self.login(asked, blob).and_then(sign).map(|signature| {
                let mut signed = vec![SIGNED];
                string(&mut signed, &signature);
                signed
            }),
            Some(EXTENSION) => self.bind(asked).map(|()| vec![SUCCESS]),
            _ => None,
        };
        answer.unwrap_or_else(|| vec![FAILURE])
    }

    /// What to sign, if it is a login with this key and nothing else: a
    /// signature of a file, say, is never given.
    fn login<'a>(&self, mut asked: Reader<'a>, blob: &[u8]) -> Option<&'a [u8]> {
        if self.forwarded || asked.string()? != blob {
            return None;
        }
        let data = asked.string()?;
        let mut login = Reader(data);
        let session = login.string()?;
        if self.session.as_ref().is_some_and(|own| own != session) {
            return None;
        }
        let userauth = login.byte()? == USERAUTH;
        let _user = login.string()?;
        let connection = login.string()? == b"ssh-connection";
        let method = login.string()?;
        let signed = login.byte()? == 1;
        let kind = login.string()? == KIND.as_bytes();
        let own = login.string()? == blob;
        match method {
            b"publickey" => {},
            // Also names the host's key.
            b"publickey-hostbound-v00@openssh.com" => {
                login.string()?;
            },
            _ => return None,
        }
        (userauth && connection && signed && kind && own && login.0.is_empty()).then_some(data)
    }

    /// `session-bind@openssh.com`: which session it signs for, and whether it
    /// passes on another's questions.
    fn bind(&mut self, mut asked: Reader) -> Option<()> {
        if asked.string()? != b"session-bind@openssh.com" {
            return None;
        }
        let _host = asked.string()?;
        let session = asked.string()?;
        let _signature = asked.string()?;
        if asked.byte()? != 0 {
            self.forwarded = true;
        }
        if self.forwarded || self.session.is_some() {
            return None;
        }
        self.session = Some(session.to_vec());
        Some(())
    }
}
