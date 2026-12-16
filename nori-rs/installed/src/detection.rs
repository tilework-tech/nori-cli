//! Install source and client ID detection
//!
//! Provides functions to detect how the CLI was installed and generate
//! a privacy-protecting client identifier.

use crate::state::InstallSource;
use sha2::Digest;
use sha2::Sha256;

/// Environment variable set by nori.js when installed via Bun
const NORI_MANAGED_BY_BUN: &str = "NORI_MANAGED_BY_BUN";

/// Environment variable set by nori.js when installed via npm
const NORI_MANAGED_BY_NPM: &str = "NORI_MANAGED_BY_NPM";

/// Detect the install source from environment variables
///
/// The nori.js wrapper sets `NORI_MANAGED_BY_BUN=1` or `NORI_MANAGED_BY_NPM=1`
/// depending on which package manager was used.
pub fn detect_install_source() -> InstallSource {
    if std::env::var(NORI_MANAGED_BY_BUN).as_deref() == Ok("1") {
        InstallSource::Bun
    } else if std::env::var(NORI_MANAGED_BY_NPM).as_deref() == Ok("1") {
        InstallSource::Npm
    } else {
        InstallSource::Unknown
    }
}

/// Generate a privacy-protecting client identifier
///
/// Creates a deterministic UUID from a salted hash of the hostname, the
/// username, and the operating system's install ID when one exists. The ID:
/// - Is stable across sessions and reinstalls on the same machine
/// - Cannot be reversed to recover the original values
/// - Is suitable for analytics without PII exposure
///
/// The OS install ID (`/etc/machine-id` on Linux, `MachineGuid` on Windows)
/// is a random value the OS writes at install time, not a hardware serial.
/// It separates machines that share a hostname and username, such as cloud
/// VMs booted from one image. Where it is unavailable (macOS, most
/// containers), the ID falls back to hostname and username alone.
pub fn generate_client_id() -> String {
    client_id_from(
        &get_hostname(),
        &get_username(),
        get_os_install_id().as_deref(),
    )
}

/// Format: UUID v8 from SHA256("nori_salt:<hostname>:<username>[:<os install id>]").
fn client_id_from(hostname: &str, username: &str, os_install_id: Option<&str>) -> String {
    let input = match os_install_id {
        Some(os_install_id) => format!("nori_salt:{hostname}:{username}:{os_install_id}"),
        None => format!("nori_salt:{hostname}:{username}"),
    };
    let hash = Sha256::digest(input.as_bytes());

    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&hash[..16]);
    // RFC 9562 version 8: the analytics ingress accepts only real UUIDs.
    uuid::Builder::from_custom_bytes(bytes)
        .into_uuid()
        .to_string()
}

/// Read the random ID the OS assigned at install time, if any.
#[cfg(target_os = "linux")]
fn get_os_install_id() -> Option<String> {
    ["/etc/machine-id", "/var/lib/dbus/machine-id"]
        .iter()
        .find_map(|path| std::fs::read_to_string(path).ok())
        .and_then(|raw| normalize_os_install_id(&raw))
}

#[cfg(windows)]
fn get_os_install_id() -> Option<String> {
    use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    use windows_sys::Win32::System::Registry::RRF_RT_REG_SZ;
    use windows_sys::Win32::System::Registry::RRF_SUBKEY_WOW6464KEY;
    use windows_sys::Win32::System::Registry::RegGetValueW;

    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let subkey = wide("SOFTWARE\\Microsoft\\Cryptography");
    let value = wide("MachineGuid");
    let mut buf = [0u16; 64];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: all pointers reference live, correctly sized buffers.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    normalize_os_install_id(&String::from_utf16_lossy(&buf[..len]))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn get_os_install_id() -> Option<String> {
    None
}

/// Trim and reject the placeholder values systemd writes before first boot.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
fn normalize_os_install_id(raw: &str) -> Option<String> {
    let id = raw.trim().to_ascii_lowercase();
    if id.is_empty() || id == "uninitialized" || id.chars().all(|c| c == '0' || c == '-') {
        None
    } else {
        Some(id)
    }
}

/// Get the system hostname
fn get_hostname() -> String {
    get_hostname_impl().unwrap_or_else(|| "unknown".to_string())
}

/// Get the current username
fn get_username() -> String {
    // Try environment variables first (most portable)
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_else(|_| "unknown".to_string())
}

#[cfg(unix)]
fn get_hostname_impl() -> Option<String> {
    // Use libc::gethostname on Unix
    let mut buf = vec![0u8; 256];
    let result = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
    if result == 0 {
        // Find the null terminator
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf8(buf[..len].to_vec()).ok()
    } else {
        None
    }
}

#[cfg(windows)]
fn get_hostname_impl() -> Option<String> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    let mut buf = [0u16; 256];
    let mut size = buf.len() as u32;

    let result = unsafe {
        windows_sys::Win32::System::SystemInformation::GetComputerNameW(buf.as_mut_ptr(), &mut size)
    };

    if result != 0 {
        let os_str = OsString::from_wide(&buf[..size as usize]);
        os_str.into_string().ok()
    } else {
        None
    }
}

#[cfg(not(any(unix, windows)))]
fn get_hostname_impl() -> Option<String> {
    // Fallback for unsupported platforms
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::sync::Mutex;
    use std::sync::MutexGuard;
    use uuid::Uuid;

    static ENV_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn test_detect_install_source_bun() {
        let _guard = lock_env();
        // Save original values
        let orig_bun = env::var(NORI_MANAGED_BY_BUN).ok();
        let orig_npm = env::var(NORI_MANAGED_BY_NPM).ok();

        // Set Bun env var
        // SAFETY: ENV_TEST_LOCK serializes environment mutations.
        unsafe {
            env::set_var(NORI_MANAGED_BY_BUN, "1");
            env::remove_var(NORI_MANAGED_BY_NPM);
        }

        let source = detect_install_source();
        assert_eq!(source, InstallSource::Bun);

        // Restore
        restore_env(NORI_MANAGED_BY_BUN, orig_bun);
        restore_env(NORI_MANAGED_BY_NPM, orig_npm);
    }

    #[test]
    fn test_detect_install_source_npm() {
        let _guard = lock_env();
        let orig_bun = env::var(NORI_MANAGED_BY_BUN).ok();
        let orig_npm = env::var(NORI_MANAGED_BY_NPM).ok();

        // SAFETY: ENV_TEST_LOCK serializes environment mutations.
        unsafe {
            env::remove_var(NORI_MANAGED_BY_BUN);
            env::set_var(NORI_MANAGED_BY_NPM, "1");
        }

        let source = detect_install_source();
        assert_eq!(source, InstallSource::Npm);

        restore_env(NORI_MANAGED_BY_BUN, orig_bun);
        restore_env(NORI_MANAGED_BY_NPM, orig_npm);
    }

    #[test]
    fn test_detect_install_source_unknown() {
        let _guard = lock_env();
        let orig_bun = env::var(NORI_MANAGED_BY_BUN).ok();
        let orig_npm = env::var(NORI_MANAGED_BY_NPM).ok();

        // SAFETY: ENV_TEST_LOCK serializes environment mutations.
        unsafe {
            env::remove_var(NORI_MANAGED_BY_BUN);
            env::remove_var(NORI_MANAGED_BY_NPM);
        }

        let source = detect_install_source();
        assert_eq!(source, InstallSource::Unknown);

        restore_env(NORI_MANAGED_BY_BUN, orig_bun);
        restore_env(NORI_MANAGED_BY_NPM, orig_npm);
    }

    #[test]
    fn test_detect_install_source_bun_takes_precedence() {
        let _guard = lock_env();
        let orig_bun = env::var(NORI_MANAGED_BY_BUN).ok();
        let orig_npm = env::var(NORI_MANAGED_BY_NPM).ok();

        // Both set - Bun should take precedence
        // SAFETY: ENV_TEST_LOCK serializes environment mutations.
        unsafe {
            env::set_var(NORI_MANAGED_BY_BUN, "1");
            env::set_var(NORI_MANAGED_BY_NPM, "1");
        }

        let source = detect_install_source();
        assert_eq!(source, InstallSource::Bun);

        restore_env(NORI_MANAGED_BY_BUN, orig_bun);
        restore_env(NORI_MANAGED_BY_NPM, orig_npm);
    }

    #[test]
    fn test_generate_client_id_format() {
        let client_id = generate_client_id();
        assert!(
            Uuid::parse_str(&client_id).is_ok(),
            "client_id should be a valid UUID"
        );
    }

    #[test]
    fn test_generate_client_id_deterministic() {
        // Same machine should always produce the same ID
        let id1 = generate_client_id();
        let id2 = generate_client_id();
        assert_eq!(id1, id2, "client_id should be deterministic");
    }

    #[test]
    fn test_client_id_hash_computation() {
        // Verify the hash is computed correctly for known input
        let hash = Sha256::digest(b"nori_salt:testhost:testuser:abc123");
        let mut bytes = [0_u8; 16];
        bytes.copy_from_slice(&hash[..16]);
        let expected = uuid::Builder::from_custom_bytes(bytes).into_uuid();

        assert_eq!(
            client_id_from("testhost", "testuser", Some("abc123")),
            expected.to_string()
        );
        assert_eq!(expected.get_version_num(), 8);
        assert_eq!(expected.get_variant(), uuid::Variant::RFC4122);
        let id = Uuid::parse_str(&generate_client_id()).expect("client id is a UUID");
        assert_eq!(id.get_version_num(), 8);
        assert_eq!(id.get_variant(), uuid::Variant::RFC4122);
    }

    #[test]
    fn test_client_id_without_os_install_id_keeps_legacy_input() {
        let hash = Sha256::digest(b"nori_salt:testhost:testuser");
        let mut bytes = [0_u8; 16];
        bytes.copy_from_slice(&hash[..16]);
        let expected = uuid::Builder::from_custom_bytes(bytes).into_uuid();

        assert_eq!(
            client_id_from("testhost", "testuser", None),
            expected.to_string()
        );
    }

    #[test]
    fn test_os_install_id_separates_same_host_and_user() {
        assert_ne!(
            client_id_from("ubuntu", "root", Some("a")),
            client_id_from("ubuntu", "root", Some("b"))
        );
    }

    #[test]
    fn test_normalize_os_install_id() {
        assert_eq!(
            normalize_os_install_id(" 4E1F0C2B9A\n"),
            Some("4e1f0c2b9a".to_string())
        );
        assert_eq!(normalize_os_install_id(""), None);
        assert_eq!(normalize_os_install_id("uninitialized\n"), None);
        assert_eq!(
            normalize_os_install_id("00000000000000000000000000000000"),
            None
        );
    }

    fn restore_env(key: &str, value: Option<String>) {
        // SAFETY: Callers hold ENV_TEST_LOCK while restoring mutated env vars.
        unsafe {
            match value {
                Some(v) => env::set_var(key, v),
                None => env::remove_var(key),
            }
        }
    }

    fn lock_env() -> MutexGuard<'static, ()> {
        ENV_TEST_LOCK.lock().expect("env test lock poisoned")
    }
}
