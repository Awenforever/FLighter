//! Local IPC over a current-user-only Windows named pipe.
//!
//! Wire format: 4-byte little-endian payload length followed by UTF-8 JSON.
//! Messages are small and strictly bounded; invalid lengths close the
//! connection. The pipe DACL grants full control to the creating user (OW) and
//! LocalSystem (SY) only.

use std::fmt;
use std::mem::size_of;
use std::thread;
use std::time::{Duration, Instant};

use flighter_core::ipc::{MAX_MESSAGE_BYTES, Request, Response};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HLOCAL, LocalFree,
};
use windows::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_NONE,
    FlushFileBuffers, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::PCWSTR;

pub const PIPE_NAME: &str = r"\\.\pipe\FLighter-v1";
pub const SINGLE_INSTANCE_MUTEX: &str = r"Local\FLighter-v1-single";

/// Held for the daemon lifetime so only one engine can own the device.
pub struct SingleInstance {
    handle: HANDLE,
}

// SAFETY: the mutex handle is owned by this guard and closed on drop.
unsafe impl Send for SingleInstance {}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.handle) };
    }
}

/// Acquire the per-session single-instance mutex.
pub fn acquire_single_instance() -> Result<Option<SingleInstance>, PipeError> {
    let name: Vec<u16> = SINGLE_INSTANCE_MUTEX
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }
        .map_err(|error| PipeError::Io(format!("create single-instance mutex: {error}")))?;
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already {
        let _ = unsafe { CloseHandle(handle) };
        return Ok(None);
    }
    Ok(Some(SingleInstance { handle }))
}

/// Pipe transport error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipeError {
    Io(String),
    Protocol(String),
    Disconnected,
}

impl fmt::Display for PipeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => write!(f, "IPC transport error: {message}"),
            Self::Protocol(message) => write!(f, "IPC protocol error: {message}"),
            Self::Disconnected => f.write_str("IPC peer disconnected"),
        }
    }
}

impl std::error::Error for PipeError {}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

struct PipeHandle(HANDLE);

// SAFETY: the handle is owned by one endpoint and may be moved to its owning
// thread. It is not shared across threads (no Sync implementation).
unsafe impl Send for PipeHandle {}

impl Drop for PipeHandle {
    fn drop(&mut self) {
        // SAFETY: the handle is owned exclusively by this wrapper.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Server-side pipe endpoint. One client is served at a time.
pub struct PipeServer {
    handle: PipeHandle,
}

impl PipeServer {
    /// Create the pipe instance with an explicit user/system-only DACL.
    pub fn bind() -> Result<Self, PipeError> {
        let sddl = wide("D:P(A;;GA;;;OW)(A;;GA;;;SY)");
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: both strings are valid NUL-terminated UTF-16 buffers alive for
        // the duration of the call, and descriptor is a valid out pointer.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR::from_raw(sddl.as_ptr()),
                1,
                &mut descriptor,
                None,
            )
        }
        .map_err(|error| PipeError::Io(format!("build pipe security descriptor: {error}")))?;

        let security = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let pipe_path = wide(PIPE_NAME);
        let created = unsafe {
            CreateNamedPipeW(
                PCWSTR::from_raw(pipe_path.as_ptr()),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                Some(&security),
            )
        };
        // SAFETY: descriptor was allocated by the security descriptor API.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        }
        if created.0.is_null() || created.0 as isize == -1 {
            return Err(PipeError::Io(format!(
                "create named pipe: {}",
                std::io::Error::last_os_error()
            )));
        }
        Ok(Self {
            handle: PipeHandle(created),
        })
    }

    /// Block until a client connects.
    pub fn wait_for_client(&self) -> Result<(), PipeError> {
        // SAFETY: handle is a valid server pipe instance.
        match unsafe { ConnectNamedPipe(self.handle.0, None) } {
            Ok(()) => Ok(()),
            // ERROR_PIPE_CONNECTED (535) means a client connected between
            // CreateNamedPipeW and ConnectNamedPipe; the pipe is ready.
            Err(error) if error.code().0 == 0x8007_0217_u32 as i32 => Ok(()),
            Err(error) => Err(PipeError::Io(format!("wait for IPC client: {error}"))),
        }
    }

    /// Read and parse one request from the connected client.
    pub fn read_request(&self) -> Result<Request, PipeError> {
        let payload = read_frame(self.handle.0)?;
        serde_json::from_slice(&payload)
            .map_err(|error| PipeError::Protocol(format!("decode request: {error}")))
    }

    /// Write one response to the connected client and flush it.
    pub fn write_response(&self, response: &Response) -> Result<(), PipeError> {
        let payload = serde_json::to_vec(response)
            .map_err(|error| PipeError::Protocol(format!("encode response: {error}")))?;
        if payload.len() > MAX_MESSAGE_BYTES {
            return Err(PipeError::Protocol("response exceeds maximum size".into()));
        }
        write_frame(self.handle.0, &payload)
    }

    /// Disconnect the current client so the next wait_for_client can accept a new one.
    pub fn disconnect(&self) {
        // SAFETY: handle is a valid server pipe; errors are harmless during cleanup.
        unsafe {
            let _ = FlushFileBuffers(self.handle.0);
            let _ = DisconnectNamedPipe(self.handle.0);
        }
    }
}

/// Client-side pipe endpoint.
pub struct PipeClient {
    handle: PipeHandle,
}

/// CreateFileW error code for ERROR_PIPE_BUSY (all pipe instances are busy).
const HRESULT_PIPE_BUSY: i32 = 0x8007_00E7_u32 as i32;

impl PipeClient {
    /// Connect to a running daemon, retrying briefly while the single-client
    /// pipe is transitioning between clients (ERROR_PIPE_BUSY). An absent
    /// daemon still fails immediately with ERROR_FILE_NOT_FOUND.
    pub fn connect() -> Result<Self, PipeError> {
        Self::connect_with_timeout(Duration::from_millis(400))
    }

    /// Connect with an explicit busy-retry budget (used by tests and the UI).
    pub fn connect_with_timeout(timeout: Duration) -> Result<Self, PipeError> {
        let name = wide(PIPE_NAME);
        let deadline = Instant::now() + timeout;
        loop {
            let attempt = unsafe {
                CreateFileW(
                    PCWSTR::from_raw(name.as_ptr()),
                    FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                )
            };
            match attempt {
                Ok(handle) => {
                    return Ok(Self {
                        handle: PipeHandle(handle),
                    });
                }
                Err(error) if error.code().0 == HRESULT_PIPE_BUSY && Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => {
                    return Err(PipeError::Io(format!("connect to daemon: {error}")));
                }
            }
        }
    }

    /// Send one request and wait for its response.
    pub fn request(&self, request: &Request) -> Result<Response, PipeError> {
        let payload = serde_json::to_vec(request)
            .map_err(|error| PipeError::Protocol(format!("encode request: {error}")))?;
        if payload.len() > MAX_MESSAGE_BYTES {
            return Err(PipeError::Protocol("request exceeds maximum size".into()));
        }
        write_frame(self.handle.0, &payload)?;
        let response = read_frame(self.handle.0)?;
        serde_json::from_slice(&response)
            .map_err(|error| PipeError::Protocol(format!("decode response: {error}")))
    }
}

fn is_disconnected_error(error: &windows::core::Error) -> bool {
    // ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_PIPE_NOT_CONNECTED
    let code = error.code().0;
    code == 0x8007_006D_u32 as i32
        || code == 0x8007_00E8_u32 as i32
        || code == 0x8007_00ED_u32 as i32
}

fn write_exact(handle: HANDLE, mut data: &[u8]) -> Result<(), PipeError> {
    while !data.is_empty() {
        let mut written = 0_u32;
        // SAFETY: handle is a valid sync pipe and data stays alive across the call.
        match unsafe { WriteFile(handle, Some(data), Some(&mut written), None) } {
            Ok(()) => {}
            Err(error) if is_disconnected_error(&error) => return Err(PipeError::Disconnected),
            Err(error) => return Err(PipeError::Io(format!("write to pipe: {error}"))),
        }
        if written == 0 {
            return Err(PipeError::Disconnected);
        }
        data = &data[written as usize..];
    }
    Ok(())
}

fn read_exact(handle: HANDLE, mut buffer: &mut [u8]) -> Result<(), PipeError> {
    while !buffer.is_empty() {
        let mut read = 0_u32;
        // SAFETY: handle is a valid sync pipe and buffer is valid writable memory.
        match unsafe { ReadFile(handle, Some(buffer), Some(&mut read), None) } {
            Ok(()) => {}
            Err(error) if is_disconnected_error(&error) => {
                return Err(PipeError::Disconnected);
            }
            Err(error) => return Err(PipeError::Io(format!("read from pipe: {error}"))),
        }
        if read == 0 {
            return Err(PipeError::Disconnected);
        }
        buffer = &mut buffer[read as usize..];
    }
    Ok(())
}

fn write_frame(handle: HANDLE, payload: &[u8]) -> Result<(), PipeError> {
    let length = u32::try_from(payload.len())
        .map_err(|_| PipeError::Protocol("message too large".into()))?;
    write_exact(handle, &length.to_le_bytes())?;
    write_exact(handle, payload)
}

fn read_frame(handle: HANDLE) -> Result<Vec<u8>, PipeError> {
    let mut header = [0_u8; 4];
    read_exact(handle, &mut header)?;
    let length = u32::from_le_bytes(header) as usize;
    if length == 0 || length > MAX_MESSAGE_BYTES {
        return Err(PipeError::Protocol(format!(
            "invalid message length: {length} bytes"
        )));
    }
    let mut payload = vec![0_u8; length];
    read_exact(handle, &mut payload)?;
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flighter_core::ipc::StateSnapshot;
    use std::sync::Mutex;
    use std::thread;

    // All tests share the single production pipe name; serialize them.
    static PIPE_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn client_connect_retries_while_pipe_is_busy() {
        let _guard = PIPE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let server = PipeServer::bind().expect("bind test pipe");
        let join = thread::spawn(move || {
            // First client is served while the second connect starts and hits
            // ERROR_PIPE_BUSY until the server disconnects and re-listens.
            server.wait_for_client().expect("accept first client");
            let _ = server.read_request().expect("read first request");
            server
                .write_response(&Response::state(StateSnapshot::empty()))
                .expect("write first response");
            thread::sleep(Duration::from_millis(90));
            server.disconnect();
            server.wait_for_client().expect("accept second client");
            let request = server.read_request().expect("read second request");
            assert_eq!(request, Request::GetState);
            server
                .write_response(&Response::state(StateSnapshot::empty()))
                .expect("write second response");
            server.disconnect();
        });
        let first =
            PipeClient::connect_with_timeout(Duration::from_millis(400)).expect("first connect");
        let _ = first.request(&Request::GetState).expect("first request");
        let second = thread::spawn(move || {
            PipeClient::connect_with_timeout(Duration::from_millis(600))
                .expect("second connect retries through busy")
        });
        let second = second.join().expect("second connect thread");
        let _ = second.request(&Request::GetState).expect("second request");
        drop(first);
        join.join().expect("server thread");
    }

    #[test]
    fn pipe_roundtrips_a_request_and_response() {
        let _guard = PIPE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let server = PipeServer::bind().expect("bind test pipe");
        let join = thread::spawn(move || {
            server.wait_for_client().expect("accept client");
            let request = server.read_request().expect("read request");
            assert_eq!(request, Request::GetState);
            let mut state = StateSnapshot::empty();
            state.revision = 7;
            server
                .write_response(&Response::state(state))
                .expect("write response");
            server.disconnect();
        });
        let client = PipeClient::connect().expect("connect to test pipe");
        let response = client.request(&Request::GetState).expect("roundtrip");
        match response {
            Response::State { state, notice } => {
                assert!(notice.is_none());
                assert_eq!(state.revision, 7);
            }
            Response::Error { message } => panic!("unexpected error: {message}"),
        }
        drop(client);
        join.join().expect("server thread");
    }
}
