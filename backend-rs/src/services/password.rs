use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use hmac::{Hmac, Mac};
use rand::Rng;
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

const ALGO: &str = "pbkdf2-sha256";
const ITERATIONS: u32 = 210_000;
const SALT_LEN: usize = 16;
const KEY_LEN: usize = 32;

fn derive(password: &str, salt: &[u8], iterations: u32) -> [u8; KEY_LEN] {
    let mut mac = HmacSha256::new_from_slice(password.as_bytes()).expect("hmac accepts any key");
    mac.update(salt);
    mac.update(&1u32.to_be_bytes());
    let mut block: [u8; KEY_LEN] = mac.finalize().into_bytes().into();
    let mut out = block;
    for _ in 1..iterations {
        let mut mac =
            HmacSha256::new_from_slice(password.as_bytes()).expect("hmac accepts any key");
        mac.update(&block);
        block = mac.finalize().into_bytes().into();
        for (slot, byte) in out.iter_mut().zip(block.iter()) {
            *slot ^= byte;
        }
    }
    out
}

pub fn hash_password(password: &str) -> String {
    let mut salt = [0u8; SALT_LEN];
    rand::thread_rng().fill(&mut salt);
    let key = derive(password, &salt, ITERATIONS);
    format!(
        "{ALGO}${ITERATIONS}${}${}",
        STANDARD_NO_PAD.encode(salt),
        STANDARD_NO_PAD.encode(key)
    )
}

pub fn verify_password(stored: &str, password: &str) -> bool {
    let parts: Vec<&str> = stored.split('$').collect();
    let [algo, iterations, salt, key] = parts.as_slice() else {
        return false;
    };
    if *algo != ALGO {
        return false;
    }
    let Ok(iterations) = iterations.parse::<u32>() else {
        return false;
    };
    let (Ok(salt), Ok(key)) = (STANDARD_NO_PAD.decode(salt), STANDARD_NO_PAD.decode(key)) else {
        return false;
    };
    if key.len() != KEY_LEN || iterations == 0 {
        return false;
    }
    let candidate = derive(password, &salt, iterations);
    let mut diff = 0u8;
    for (a, b) in candidate.iter().zip(key.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

pub fn validate(password: &str) -> Result<(), &'static str> {
    if password.chars().count() < 8 {
        return Err("password must be at least 8 characters");
    }
    if password.chars().count() > 200 {
        return Err("password is too long");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let stored = hash_password("correct horse battery");
        assert!(verify_password(&stored, "correct horse battery"));
        assert!(!verify_password(&stored, "correct horse batterY"));
        assert!(!verify_password("garbage", "correct horse battery"));
    }
}
