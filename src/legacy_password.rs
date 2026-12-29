//! Passwords from the previous (Python) site, hashed by Werkzeug:
//! `scrypt:32768:8:1$salt$hex` or, older, `pbkdf2:sha256:260000$salt$hex`.
//! They are replaced at the next sign-in, see `users::Model::renew_password_hash`.
use sha2::Sha256;
use subtle::ConstantTimeEq;

/// How a password was hashed.
#[derive(Debug)]
enum Method {
    Scrypt(scrypt::Params),
    Pbkdf2 { rounds: u32 },
}

fn parse(stored: &str) -> Option<(Method, &str, Vec<u8>)> {
    let (method, rest) = stored.split_once('$')?;
    let (salt, hash) = rest.split_once('$')?;
    let hash = hex::decode(hash).ok().filter(|hash| !hash.is_empty())?;
    let method = match method.split(':').collect::<Vec<_>>()[..] {
        ["scrypt", n, r, p] => {
            let n: u32 = n.parse().ok().filter(|n: &u32| n.is_power_of_two())?;
            let log_n = u8::try_from(n.ilog2()).ok()?;
            let params =
                scrypt::Params::new(log_n, r.parse().ok()?, p.parse().ok()?, hash.len()).ok()?;
            Method::Scrypt(params)
        }
        ["pbkdf2", "sha256", rounds] => Method::Pbkdf2 {
            rounds: rounds.parse().ok().filter(|n| *n > 0)?,
        },
        _ => return None,
    };
    Some((method, salt, hash))
}

/// Whether this is such a hash.
#[must_use]
pub fn is_legacy(stored: &str) -> bool {
    parse(stored).is_some()
}

/// False for a wrong password, and for anything that is not such a hash.
#[must_use]
pub fn verify(password: &str, stored: &str) -> bool {
    let Some((method, salt, expected)) = parse(stored) else {
        return false;
    };
    let (password, salt) = (password.as_bytes(), salt.as_bytes());
    let mut actual = vec![0; expected.len()];
    match method {
        Method::Scrypt(params) => {
            if scrypt::scrypt(password, salt, &params, &mut actual).is_err() {
                return false;
            }
        }
        Method::Pbkdf2 { rounds } => {
            pbkdf2::pbkdf2_hmac::<Sha256>(password, salt, rounds, &mut actual);
        }
    }
    actual.ct_eq(&expected).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made with Werkzeug 3.1.9.
    const HASHES: [&str; 2] = [
        "scrypt:32768:8:1$uM2XuHN5QxRAU89K$33a0ae1b1dd0c97ceabe4075ccfdb0f2d57adf8d1fb99e00a79d8aa1092dec3e8124709bfffd135bb77274475ebb10859dc209698ad32e81d9b6dfc444a22894",
        "pbkdf2:sha256:1000$RVzVxvyswoShcW2P$9c1aec3bf415749e336f5d32c7faa27e921e977fff0a298917496a866333003e",
    ];

    #[test]
    fn old_passwords_work() {
        for hash in HASHES {
            assert!(is_legacy(hash));
            assert!(verify("sehr-geheim-ä1", hash), "{hash}");
            assert!(!verify("sehr-geheim-a1", hash), "{hash}");
        }
    }

    #[test]
    fn anything_else_opens_nothing() {
        for hash in [
            "",
            "!",
            "NO_PASSWORD_IMPORTED_USER",
            "$argon2id$v=19$m=19456,t=2,p=1$abc$def",
            "scrypt:32768:8:1$salt$",
            "scrypt:3:8:1$salt$00",
            "scrypt:0:8:1$salt$00",
            "pbkdf2:sha256:0$salt$00",
            "pbkdf2:sha1:1000$salt$00",
            "pbkdf2:sha256:1000$salt$xyz",
        ] {
            assert!(!is_legacy(hash) && !verify("", hash), "{hash}");
        }
    }
}
