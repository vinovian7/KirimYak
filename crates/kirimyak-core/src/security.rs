use std::{
    collections::HashMap,
    net::IpAddr,
    sync::Mutex,
    time::{Duration, Instant},
};

use axum_server::tls_rustls::RustlsConfig;
use rand::{rngs::OsRng, Rng, RngCore};
use rcgen::{CertificateParams, DnType, KeyPair, SanType};

use crate::error::KirimYakError;

const MAX_AUTH_ATTEMPTS: u32 = 5;
const AUTH_WINDOW: Duration = Duration::from_secs(60);
const LOCKOUT_DURATION: Duration = Duration::from_secs(60);

/// Holds per-session credentials (128-bit token + optional 4-digit PIN).
#[derive(Debug, Clone)]
pub struct SessionAuth {
    pub token: String,
    pub pin: Option<String>,
}

impl SessionAuth {
    /// Generates a fresh 128-bit cryptographically random token and optional 4-digit PIN.
    pub fn generate(enable_pin: bool, custom_pin: Option<String>) -> Self {
        let mut bytes = [0u8; 16];
        OsRng.fill_bytes(&mut bytes);
        let token = hex::encode(bytes);

        let pin = if enable_pin {
            let p = custom_pin
                .filter(|s| s.len() == 4 && s.chars().all(|c| c.is_ascii_digit()))
                .unwrap_or_else(|| format!("{:04}", OsRng.gen_range(0..10_000u32)));
            Some(p)
        } else {
            None
        };

        Self { token, pin }
    }

    /// Constant-time-like byte comparison for tokens and PINs to prevent timing leaks.
    fn constant_time_eq(a: &str, b: &str) -> bool {
        if a.len() != b.len() {
            return false;
        }
        let mut diff = 0u8;
        for (x, y) in a.bytes().zip(b.bytes()) {
            diff |= x ^ y;
        }
        diff == 0
    }

    /// Validates an already authenticated session token.
    pub fn verify_token(&self, candidate: &str) -> bool {
        Self::constant_time_eq(&self.token, candidate.trim())
    }

    /// Validates initial login with token and/or PIN.
    /// - If `pin` is configured, either a matching `(token + pin)` or matching `pin` alone
    ///   (for manual mDNS entry) is accepted when `token` is either omitted or valid.
    /// - If `token` is provided and does not match, it is always rejected.
    pub fn verify_login(&self, token_opt: Option<&str>, pin_opt: Option<&str>) -> bool {
        if let Some(tok) = token_opt {
            let trimmed = tok.trim();
            if !trimmed.is_empty() && !Self::constant_time_eq(&self.token, trimmed) {
                return false;
            }
        }

        match &self.pin {
            Some(expected_pin) => {
                let Some(pin_candidate) = pin_opt else {
                    return false;
                };
                Self::constant_time_eq(expected_pin, pin_candidate.trim())
            }
            None => match token_opt {
                Some(tok) if !tok.trim().is_empty() => {
                    Self::constant_time_eq(&self.token, tok.trim())
                }
                _ => false,
            },
        }
    }
}

#[derive(Debug)]
struct AttemptRecord {
    failures: u32,
    window_start: Instant,
    locked_until: Option<Instant>,
}

/// Sliding-window authentication rate limiter per client IP address.
#[derive(Debug, Default)]
pub struct RateLimiter {
    attempts: Mutex<HashMap<IpAddr, AttemptRecord>>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Checks whether the IP is currently locked out.
    pub fn check(&self, ip: IpAddr) -> Result<(), KirimYakError> {
        let mut guard = self
            .attempts
            .lock()
            .map_err(|_| KirimYakError::Internal("Rate limiter lock poisoned".into()))?;
        let now = Instant::now();

        if let Some(rec) = guard.get_mut(&ip) {
            if let Some(until) = rec.locked_until {
                if now < until {
                    let remaining = (until - now).as_secs().max(1);
                    return Err(KirimYakError::RateLimited {
                        retry_after_secs: remaining,
                    });
                }
                rec.locked_until = None;
                rec.failures = 0;
                rec.window_start = now;
            }
        }
        Ok(())
    }

    /// Records a failed authentication attempt for the given IP.
    pub fn record_failure(&self, ip: IpAddr) {
        if let Ok(mut guard) = self.attempts.lock() {
            let now = Instant::now();
            let rec = guard.entry(ip).or_insert_with(|| AttemptRecord {
                failures: 0,
                window_start: now,
                locked_until: None,
            });

            if now.duration_since(rec.window_start) > AUTH_WINDOW {
                rec.failures = 0;
                rec.window_start = now;
            }

            rec.failures += 1;
            if rec.failures >= MAX_AUTH_ATTEMPTS {
                rec.locked_until = Some(now + LOCKOUT_DURATION);
            }
        }
    }

    /// Clears failure history after successful authentication.
    pub fn record_success(&self, ip: IpAddr) {
        if let Ok(mut guard) = self.attempts.lock() {
            guard.remove(&ip);
        }
    }
}

/// Ensures rustls's ring CryptoProvider is installed once across the process.
pub fn ensure_rustls_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// Ephemeral self-signed TLS certificate material held only in memory for one session.
#[derive(Clone)]
pub struct EphemeralTls {
    pub cert_der: Vec<u8>,
    pub key_der: Vec<u8>,
    pub cert_pem: String,
    pub fingerprint_sha256: String,
}

impl EphemeralTls {
    /// Generates a new ECDSA P-256 self-signed certificate covering localhost, mDNS, and local IPs.
    pub fn generate(san_ips: &[IpAddr]) -> Result<Self, KirimYakError> {
        ensure_rustls_provider();

        let mut params = CertificateParams::new(vec![
            "localhost".to_string(),
            "kirimyak.local".to_string(),
        ])
        .map_err(|e| KirimYakError::Tls(e.to_string()))?;

        params
            .distinguished_name
            .push(DnType::CommonName, "KirimYak Ephemeral Session");
        params
            .distinguished_name
            .push(DnType::OrganizationName, "KirimYak Local");

        for ip in san_ips {
            params.subject_alt_names.push(SanType::IpAddress(*ip));
        }
        // Always include loopback IPs.
        if !san_ips.contains(&IpAddr::from([127, 0, 0, 1])) {
            params
                .subject_alt_names
                .push(SanType::IpAddress(IpAddr::from([127, 0, 0, 1])));
        }

        let key_pair = KeyPair::generate().map_err(|e| KirimYakError::Tls(e.to_string()))?;
        let cert = params
            .self_signed(&key_pair)
            .map_err(|e| KirimYakError::Tls(e.to_string()))?;

        let cert_der = cert.der().to_vec();
        let key_der = key_pair.serialize_der();
        let cert_pem = cert.pem();

        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(&cert_der);
        let fingerprint_sha256 = hex::encode(digest);

        Ok(Self {
            cert_der,
            key_der,
            cert_pem,
            fingerprint_sha256,
        })
    }

    /// Converts the in-memory DER keypair into an `axum_server::tls_rustls::RustlsConfig`.
    pub async fn to_rustls_config(&self) -> Result<RustlsConfig, KirimYakError> {
        RustlsConfig::from_der(vec![self.cert_der.clone()], self.key_der.clone())
            .await
            .map_err(|e| KirimYakError::Tls(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn token_and_pin_verification() {
        let auth = SessionAuth::generate(true, Some("4291".into()));
        assert_eq!(auth.token.len(), 32);
        assert!(auth.verify_token(&auth.token));
        assert!(auth.verify_login(Some(&auth.token), Some("4291")));
        assert!(auth.verify_login(None, Some("4291")));
        assert!(!auth.verify_login(Some(&auth.token), Some("0000")));
        assert!(!auth.verify_login(Some("wrong_token"), Some("4291")));

        let no_pin = SessionAuth::generate(false, None);
        assert!(no_pin.verify_login(Some(&no_pin.token), None));
        assert!(!no_pin.verify_login(None, None));
    }

    #[test]
    fn rate_limiter_locks_after_five_failures() {
        let limiter = RateLimiter::new();
        let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50));

        for _ in 0..5 {
            assert!(limiter.check(ip).is_ok());
            limiter.record_failure(ip);
        }

        let blocked = limiter.check(ip);
        assert!(matches!(blocked, Err(KirimYakError::RateLimited { .. })));

        limiter.record_success(ip);
        assert!(limiter.check(ip).is_ok());
    }

    #[test]
    fn ephemeral_tls_generates_valid_cert() {
        let tls = EphemeralTls::generate(&[IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10))]).unwrap();
        assert!(!tls.cert_der.is_empty());
        assert!(!tls.key_der.is_empty());
        assert_eq!(tls.fingerprint_sha256.len(), 64);
    }
}
