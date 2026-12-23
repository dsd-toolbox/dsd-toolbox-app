//! HTTP digest authentication (RFC 2617, MD5, `qop=auth`), which MusicBrainz asks for on every
//! write. Only the client side, and only what that service uses.

use crate::musicbrainz::{Credentials, MbError};

fn md5_hex(s: &str) -> String {
    format!("{:x}", md5::compute(s.as_bytes()))
}

/// The `response` value of RFC 2617, 3.2.2.1.
#[allow(clippy::too_many_arguments)]
pub fn response(
    auth: &Credentials,
    realm: &str,
    method: &str,
    uri: &str,
    nonce: &str,
    qop: Option<&str>,
    nc: &str,
    cnonce: &str,
) -> String {
    let ha1 = md5_hex(&format!("{}:{realm}:{}", auth.user, auth.password));
    let ha2 = md5_hex(&format!("{method}:{uri}"));
    match qop {
        Some(q) => md5_hex(&format!("{ha1}:{nonce}:{nc}:{cnonce}:{q}:{ha2}")),
        None => md5_hex(&format!("{ha1}:{nonce}:{ha2}")),
    }
}

/// The parameters of a `WWW-Authenticate: Digest ...` header: names lower-cased, quotes removed.
pub fn parse_challenge(header: &str) -> Option<Vec<(String, String)>> {
    let rest = header.trim_start();
    let (scheme, rest) = rest.split_at(rest.find(char::is_whitespace).unwrap_or(rest.len()));
    if !scheme.eq_ignore_ascii_case("digest") {
        return None;
    }
    let mut out = Vec::new();
    let mut chars = rest.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace() || *c == ',') {
            chars.next();
        }
        let mut name = String::new();
        while let Some(&c) = chars.peek() {
            if c == '=' || c == ',' {
                break;
            }
            name.push(c);
            chars.next();
        }
        if name.is_empty() && chars.peek().is_none() {
            break;
        }
        let mut value = String::new();
        if chars.peek() == Some(&'=') {
            chars.next();
            if chars.peek() == Some(&'"') {
                chars.next();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => value.extend(chars.next()),
                        c => value.push(c),
                    }
                }
            } else {
                while let Some(&c) = chars.peek() {
                    if c == ',' {
                        break;
                    }
                    value.push(c);
                    chars.next();
                }
            }
        }
        out.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }
    Some(out)
}

fn quote(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn cnonce() -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    md5_hex(&format!("{t}:{}", std::process::id()))[..16].to_string()
}

/// The `Authorization` header answering `challenge` for a request `method` `uri` (path and query).
pub fn authorization(challenge: &str, auth: &Credentials, method: &str, uri: &str) -> Result<String, MbError> {
    authorization_with(challenge, auth, method, uri, &cnonce())
}

pub fn authorization_with(challenge: &str, auth: &Credentials, method: &str, uri: &str, cnonce: &str) -> Result<String, MbError> {
    let bad = |m: &str| Err(MbError::Msg(format!("MusicBrainz login: {m}")));
    let Some(params) = parse_challenge(challenge) else {
        return bad("the server does not offer digest authentication");
    };
    let get = |k: &str| params.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let (Some(realm), Some(nonce)) = (get("realm"), get("nonce")) else {
        return bad("the challenge has no realm or nonce");
    };
    if get("algorithm").is_some_and(|a| !a.eq_ignore_ascii_case("md5")) {
        return bad("the server asks for a digest algorithm that is not supported");
    }
    let qop = match get("qop") {
        Some(q) if q.split(',').any(|x| x.trim().eq_ignore_ascii_case("auth")) => Some("auth"),
        Some(_) => return bad("the server asks for a quality of protection that is not supported"),
        None => None,
    };
    let nc = "00000001";
    let resp = response(auth, realm, method, uri, nonce, qop, nc, cnonce);
    let mut h = format!(
        "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", algorithm=MD5, response=\"{resp}\"",
        quote(&auth.user),
        quote(realm),
        quote(nonce),
        quote(uri)
    );
    if qop.is_some() {
        h.push_str(&format!(", qop=auth, nc={nc}, cnonce=\"{cnonce}\""));
    }
    if let Some(o) = get("opaque") {
        h.push_str(&format!(", opaque=\"{}\"", quote(o)));
    }
    Ok(h)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mufasa() -> Credentials {
        Credentials {
            user: "Mufasa".into(),
            password: "Circle Of Life".into(),
        }
    }

    #[test]
    fn rfc_2617_vector() {
        let r = response(
            &mufasa(),
            "testrealm@host.com",
            "GET",
            "/dir/index.html",
            "dcd98b7102dd2f0e8b11d0f600bfb0c093",
            Some("auth"),
            "00000001",
            "0a4f113b",
        );
        assert_eq!(r, "6629fae49393a05397450978507c4ef1");
    }

    #[test]
    fn header_from_challenge() {
        let ch = "Digest realm=\"testrealm@host.com\", qop=\"auth,auth-int\", nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\", opaque=\"5ccc069c403ebaf9f0171e9517f40e41\"";
        let h = authorization_with(ch, &mufasa(), "GET", "/dir/index.html", "0a4f113b").unwrap();
        assert!(h.contains("response=\"6629fae49393a05397450978507c4ef1\""), "{h}");
        assert!(h.contains("opaque=\"5ccc069c403ebaf9f0171e9517f40e41\""));
        assert!(h.contains("nc=00000001, cnonce=\"0a4f113b\""));
    }

    #[test]
    fn refuses_other_schemes_and_algorithms() {
        assert!(authorization_with("Basic realm=\"x\"", &mufasa(), "POST", "/", "c").is_err());
        assert!(authorization_with("Digest realm=\"x\", nonce=\"n\", algorithm=SHA-256", &mufasa(), "POST", "/", "c").is_err());
        assert!(authorization_with("Digest realm=\"x\"", &mufasa(), "POST", "/", "c").is_err());
    }
}
