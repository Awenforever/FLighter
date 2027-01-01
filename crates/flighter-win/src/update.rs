//! Minimal HTTPS client for GitHub release checks and one-click updates.
//!
//! Uses WinHTTP with the system proxy configuration and the automatic redirect
//! policy (HTTPS -> HTTPS is followed, HTTPS -> HTTP is not). All parsing,
//! version ordering and SHA-256 live in `flighter-core::update`; this module
//! only performs the network/file operations and never runs anything it has
//! not verified against the release's SHA256SUMS.txt.

use std::path::{Path, PathBuf};

use flighter_core::update::{
    RELEASES_LATEST_URL, UpdateRelease, parse_checksum, parse_release_json, sha256_hex,
};
use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_OPEN_REQUEST_FLAGS, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
    WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts,
};
use windows::core::PCWSTR;

const MAX_JSON_BYTES: usize = 2 * 1024 * 1024;
const MAX_SUMS_BYTES: usize = 1024 * 1024;
const MAX_INSTALLER_BYTES: usize = 256 * 1024 * 1024;
const WINHTTP_QUERY_STATUS_CODE_NUMBER: u32 = 19 | 0x2000_0000;

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Handle(*mut core::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: handle was returned by WinHTTP and is closed once here.
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn parse_url(url: &str) -> Result<(bool, String, u16, String), String> {
    let (secure, rest) = if let Some(rest) = url.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = url.strip_prefix("http://") {
        (false, rest)
    } else {
        return Err(format!("unsupported update URL: {url}"));
    };
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return Err(format!("invalid update URL: {url}"));
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if port.chars().all(|ch| ch.is_ascii_digit()) && !port.is_empty() => {
            let parsed = port
                .parse::<u16>()
                .map_err(|_| format!("invalid port in update URL: {url}"))?;
            (host, parsed)
        }
        _ => (authority, if secure { 443 } else { 80 }),
    };
    Ok((secure, host.to_string(), port, path.to_string()))
}

/// GET `url` and return the response body (only HTTP 200 is accepted).
pub fn http_get(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let (secure, host, port, path) = parse_url(url)?;
    let agent = wide(&format!("FLighter/{}", env!("CARGO_PKG_VERSION")));
    // SAFETY: all pointers are valid for the duration of the calls; handles are
    // wrapped in `Handle` so they are closed on every exit path.
    unsafe {
        let mut session = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            session = WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
        }
        if session.is_null() {
            return Err("cannot open WinHTTP session".to_string());
        }
        let session = Handle(session);
        let _ = WinHttpSetTimeouts(session.0, 5000, 10000, 15000, 30000);
        let host_wide = wide(&host);
        let connection = WinHttpConnect(session.0, PCWSTR(host_wide.as_ptr()), port, 0);
        if connection.is_null() {
            return Err(format!("cannot connect to {host}"));
        }
        let connection = Handle(connection);
        let verb = wide("GET");
        let object = wide(&path);
        let flags = if secure {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let request = WinHttpOpenRequest(
            connection.0,
            PCWSTR(verb.as_ptr()),
            PCWSTR(object.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if request.is_null() {
            return Err(format!("cannot create request for {url}"));
        }
        let request = Handle(request);
        let headers = wide(
            "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\nAccept-Encoding: identity\r\n",
        );
        let headers = &headers[..headers.len().saturating_sub(1)];
        WinHttpSendRequest(request.0, Some(headers), None, 0, 0, 0)
            .map_err(|error| format!("request failed: {error}"))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())
            .map_err(|error| format!("response failed: {error}"))?;
        let mut status = 0_u32;
        let mut status_len = 4_u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut status_len,
            std::ptr::null_mut(),
        )
        .map_err(|error| format!("status query failed: {error}"))?;
        if status != 200 {
            return Err(format!("HTTP {status} for {url}"));
        }
        let mut body = Vec::new();
        let mut buffer = [0_u8; 16 * 1024];
        loop {
            let mut read = 0_u32;
            WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
            )
            .map_err(|error| format!("read failed: {error}"))?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buffer[..read as usize]);
            if body.len() > max_bytes {
                return Err(format!("response exceeds {max_bytes} bytes"));
            }
        }
        Ok(body)
    }
}

fn http_get_text(url: &str, max_bytes: usize) -> Result<String, String> {
    let bytes = http_get(url, max_bytes)?;
    String::from_utf8(bytes).map_err(|_| "response is not UTF-8".to_string())
}

/// Query the GitHub Releases API for the newest published release.
pub fn check_latest() -> Result<UpdateRelease, String> {
    let body = http_get_text(RELEASES_LATEST_URL, MAX_JSON_BYTES)?;
    parse_release_json(&body)
}

/// A downloaded installer whose SHA-256 matched the release checksum.
#[derive(Debug, Clone)]
pub struct DownloadedUpdate {
    pub path: PathBuf,
    pub sha256: String,
}

/// Download the Windows installer and `SHA256SUMS.txt`, verify the hash and
/// only then write the installer into `dir`.
pub fn download_and_verify(
    release: &UpdateRelease,
    dir: &Path,
) -> Result<DownloadedUpdate, String> {
    let installer = http_get(&release.installer_url, MAX_INSTALLER_BYTES)?;
    let sums = http_get_text(&release.sums_url, MAX_SUMS_BYTES)?;
    let expected = parse_checksum(&sums, &release.installer_name)
        .ok_or_else(|| format!("checksum not found for {}", release.installer_name))?;
    let actual = sha256_hex(&installer);
    if actual != expected {
        return Err(format!(
            "SHA-256 mismatch for {} (expected {expected}, got {actual})",
            release.installer_name
        ));
    }
    std::fs::create_dir_all(dir).map_err(|error| format!("create update folder: {error}"))?;
    let path = dir.join(&release.installer_name);
    std::fs::write(&path, &installer).map_err(|error| format!("write installer: {error}"))?;
    Ok(DownloadedUpdate {
        path,
        sha256: actual,
    })
}

/// Folder used for downloaded installers (inside the user's temp directory).
#[must_use]
pub fn update_staging_dir() -> PathBuf {
    std::env::temp_dir().join("FLighter-update")
}

/// Return the sibling `unins000.exe` path when FLighter is an installed copy.
#[must_use]
pub fn uninstaller_path_for(exe_dir: &Path) -> Option<PathBuf> {
    let candidate = exe_dir.join("unins000.exe");
    candidate.is_file().then_some(candidate)
}

/// Whether the running UI is an installed copy (has a sibling uninstaller).
#[must_use]
pub fn installed_uninstaller() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    uninstaller_path_for(exe.parent()?)
}

/// Path of the current UI executable (used to relaunch after an update).
fn current_exe_string() -> String {
    std::env::current_exe()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| "flighter-ui.exe".to_string())
}

/// Start an installed-copy silent update in a detached helper that updates
/// FLighter and then relaunches the UI. The caller should exit the UI right
/// after this returns `Ok(())` so the installer can replace locked files.
pub fn launch_silent_update(installer: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let batch_path = update_staging_dir().join("apply-update.cmd");
    let ui_exe = current_exe_string();
    let script = format!(
        "@echo off\r\nstart /wait \"\" \"{}\" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER /CLOSEAPPLICATIONS\r\nstart \"\" \"{}\"\r\n",
        installer.display(),
        ui_exe
    );
    std::fs::create_dir_all(update_staging_dir())
        .map_err(|error| format!("create update staging folder: {error}"))?;
    std::fs::write(&batch_path, script).map_err(|error| format!("write update helper: {error}"))?;
    std::process::Command::new("cmd.exe")
        .arg("/C")
        .arg(&batch_path)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("start update helper: {error}"))
}

/// Start the downloaded installer interactively (portable copies: let the user
/// choose the destination in the normal Inno Setup wizard).
pub fn launch_installer_interactive(installer: &Path) -> Result<(), String> {
    std::process::Command::new(installer)
        .arg("/CURRENTUSER")
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("start installer: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_https_and_http_urls() {
        let (secure, host, port, path) =
            parse_url("https://api.github.com/repos/a/b/releases/latest").unwrap();
        assert!(secure);
        assert_eq!(host, "api.github.com");
        assert_eq!(port, 443);
        assert_eq!(path, "/repos/a/b/releases/latest");
        let (secure, host, port, path) = parse_url("http://127.0.0.1:8080/x").unwrap();
        assert!(!secure);
        assert_eq!(host, "127.0.0.1");
        assert_eq!(port, 8080);
        assert_eq!(path, "/x");
        assert!(parse_url("ftp://example.com/x").is_err());
    }

    #[test]
    fn uninstaller_detection_requires_a_real_file() {
        let dir = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .join("flighter-uninstaller-test-dir");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(uninstaller_path_for(&dir).is_none());
        std::fs::write(dir.join("unins000.exe"), b"stub").unwrap();
        assert!(uninstaller_path_for(&dir).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "loopback HTTP test; run manually with --ignored"]
    fn download_and_verify_over_loopback_http() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        fn serve(
            listener: &TcpListener,
            payload: &[u8],
            hash: &str,
        ) -> std::thread::JoinHandle<()> {
            let addr = listener.local_addr().unwrap();
            let body_release = format!(
                "{{\"tag_name\":\"v9.9.9\",\"html_url\":\"http://example.invalid/release\",\"assets\":[{{\"name\":\"FLighter-9.9.9-win64-setup.exe\",\"browser_download_url\":\"http://{addr}/installer\"}},{{\"name\":\"SHA256SUMS.txt\",\"browser_download_url\":\"http://{addr}/sums\"}}]}}"
            );
            let body_sums = format!("{hash}  FLighter-9.9.9-win64-setup.exe\n");
            let payload = payload.to_vec();
            std::thread::spawn({
                let listener = listener.try_clone().unwrap();
                move || {
                    for _ in 0..2 {
                        let (mut stream, _) = listener.accept().unwrap();
                        let mut request = [0_u8; 2048];
                        let read = stream.read(&mut request).unwrap_or(0);
                        let head = String::from_utf8_lossy(&request[..read]);
                        let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                        let (status, body): (&str, Vec<u8>) = if path == "/release" {
                            ("200 OK", body_release.clone().into_bytes())
                        } else if path == "/installer" {
                            ("200 OK", payload.clone())
                        } else if path == "/sums" {
                            ("200 OK", body_sums.clone().into_bytes())
                        } else {
                            ("404 Not Found", Vec::new())
                        };
                        let header = format!(
                            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(&body);
                        let _ = stream.flush();
                    }
                }
            })
        }

        let payload = b"fake installer bytes for the loopback update test".to_vec();
        let hash = sha256_hex(&payload);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = serve(&listener, &payload, &hash);

        // Build the release through the real GitHub JSON parser.
        let json = format!(
            "{{\"tag_name\":\"v9.9.9\",\"html_url\":\"http://example.invalid/release\",\"assets\":[{{\"name\":\"FLighter-9.9.9-win64-setup.exe\",\"browser_download_url\":\"http://{addr}/installer\"}},{{\"name\":\"SHA256SUMS.txt\",\"browser_download_url\":\"http://{addr}/sums\"}}]}}"
        );
        let release = parse_release_json(&json).unwrap();
        let dir = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .join("flighter-update-loopback-test");
        let _ = std::fs::remove_dir_all(&dir);
        let downloaded = download_and_verify(&release, &dir).expect("verified download");
        assert_eq!(downloaded.sha256, hash);
        assert_eq!(std::fs::read(&downloaded.path).unwrap(), payload);
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        // A tampered checksum must be rejected and nothing written.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = serve(&listener, &payload, &"0".repeat(64));
        let json = format!(
            "{{\"tag_name\":\"v9.9.9\",\"html_url\":\"http://example.invalid/release\",\"assets\":[{{\"name\":\"FLighter-9.9.9-win64-setup.exe\",\"browser_download_url\":\"http://{addr}/installer\"}},{{\"name\":\"SHA256SUMS.txt\",\"browser_download_url\":\"http://{addr}/sums\"}}]}}"
        );
        let release = parse_release_json(&json).unwrap();
        let bad_dir = dir.join("bad");
        assert!(download_and_verify(&release, &bad_dir).is_err());
        assert!(!bad_dir.join(&release.installer_name).exists());
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
