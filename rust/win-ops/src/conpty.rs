//! ConPTY (`CreatePseudoConsole`) session broker for Windows.
//! Eliminates `EnumWindows` guessing, focus stealing, and clipboard clobbering for brokered CLIs.

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile};
    use windows_sys::Win32::System::Console::{
        COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
        InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
        PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW, TerminateProcess,
        UpdateProcThreadAttribute, WaitForSingleObject,
    };

    pub struct ConPtySession {
        hpc: HPCON,
        pty_in_write: HANDLE,
        pub pty_out_read: HANDLE,
        process_handle: HANDLE,
        thread_handle: HANDLE,
        pub pid: u32,
        attr_buf: Vec<u8>,
    }

    // SAFETY: Win32 handles stored in `ConPtySession` are thread-safe kernel objects synchronized by caller.
    unsafe impl Send for ConPtySession {}

    impl ConPtySession {
        pub fn spawn(command_line: &str, cols: i16, rows: i16) -> Result<Self, String> {
            let mut pty_in_read: HANDLE = INVALID_HANDLE_VALUE;
            let mut pty_in_write: HANDLE = INVALID_HANDLE_VALUE;
            let mut pty_out_read: HANDLE = INVALID_HANDLE_VALUE;
            let mut pty_out_write: HANDLE = INVALID_HANDLE_VALUE;

            // SAFETY: Valid pointers for Win32 pipe creation.
            unsafe {
                if CreatePipe(&mut pty_in_read, &mut pty_in_write, null(), 0) == 0 {
                    return Err("CreatePipe(in) failed".into());
                }
                if CreatePipe(&mut pty_out_read, &mut pty_out_write, null(), 0) == 0 {
                    CloseHandle(pty_in_read);
                    CloseHandle(pty_in_write);
                    return Err("CreatePipe(out) failed".into());
                }
            }

            let mut hpc: HPCON = 0;
            let size = COORD { X: cols, Y: rows };
            // SAFETY: Pipe ends `pty_in_read` and `pty_out_write` are valid open handles.
            let hr = unsafe { CreatePseudoConsole(size, pty_in_read, pty_out_write, 0, &mut hpc) };
            // Close the child-side pipe ends in parent immediately after CreatePseudoConsole duplicates them.
            // SAFETY: Handles were created above.
            unsafe {
                CloseHandle(pty_in_read);
                CloseHandle(pty_out_write);
            }
            if hr != 0 {
                // SAFETY: Clean up remaining handles on failure.
                unsafe {
                    CloseHandle(pty_in_write);
                    CloseHandle(pty_out_read);
                }
                return Err(format!("CreatePseudoConsole failed: HRESULT 0x{hr:08x}"));
            }

            let mut attr_size: usize = 0;
            // SAFETY: First call queries required attribute list byte size.
            unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut attr_size) };
            let mut attr_buf = vec![0u8; attr_size];
            // SAFETY: `attr_buf` has `attr_size` bytes allocated for the attribute list.
            let init_ok = unsafe {
                InitializeProcThreadAttributeList(
                    attr_buf.as_mut_ptr() as *mut c_void,
                    1,
                    0,
                    &mut attr_size,
                )
            };
            if init_ok == 0 {
                // SAFETY: Clean up created resources.
                unsafe {
                    ClosePseudoConsole(hpc);
                    CloseHandle(pty_in_write);
                    CloseHandle(pty_out_read);
                }
                return Err("InitializeProcThreadAttributeList failed".into());
            }

            // SAFETY: Attach `hpc` (`HPCON`) as `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`.
            let upd_ok = unsafe {
                UpdateProcThreadAttribute(
                    attr_buf.as_mut_ptr() as *mut c_void,
                    0,
                    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                    hpc as *const c_void,
                    size_of::<HPCON>(),
                    null_mut(),
                    null(),
                )
            };
            if upd_ok == 0 {
                // SAFETY: Clean up attribute list and handles.
                unsafe {
                    DeleteProcThreadAttributeList(attr_buf.as_mut_ptr() as *mut c_void);
                    ClosePseudoConsole(hpc);
                    CloseHandle(pty_in_write);
                    CloseHandle(pty_out_read);
                }
                return Err("UpdateProcThreadAttribute(PSEUDOCONSOLE) failed".into());
            }

            let si = STARTUPINFOEXW {
                StartupInfo: STARTUPINFOW {
                    cb: size_of::<STARTUPINFOEXW>() as u32,
                    dwFlags: STARTF_USESTDHANDLES,
                    hStdInput: INVALID_HANDLE_VALUE,
                    hStdOutput: INVALID_HANDLE_VALUE,
                    hStdError: INVALID_HANDLE_VALUE,
                    ..unsafe { std::mem::zeroed() }
                },
                lpAttributeList: attr_buf.as_mut_ptr() as *mut c_void,
            };
            let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
            let mut cmd_utf16: Vec<u16> = command_line.encode_utf16().chain(Some(0)).collect();

            // SAFETY: `cmd_utf16` is mutable NUL-terminated UTF-16 buffer as required by `CreateProcessW`.
            let created = unsafe {
                CreateProcessW(
                    null(),
                    cmd_utf16.as_mut_ptr(),
                    null(),
                    null(),
                    0,
                    EXTENDED_STARTUPINFO_PRESENT,
                    null(),
                    null(),
                    &si.StartupInfo,
                    &mut pi,
                )
            };
            if created == 0 {
                // SAFETY: Clean up attribute list and ConPTY on spawn failure.
                unsafe {
                    DeleteProcThreadAttributeList(attr_buf.as_mut_ptr() as *mut c_void);
                    ClosePseudoConsole(hpc);
                    CloseHandle(pty_in_write);
                    CloseHandle(pty_out_read);
                }
                return Err(format!("CreateProcessW failed for `{command_line}`"));
            }

            Ok(Self {
                hpc,
                pty_in_write,
                pty_out_read,
                process_handle: pi.hProcess,
                thread_handle: pi.hThread,
                pid: pi.dwProcessId,
                attr_buf,
            })
        }

        pub fn write_reply(&self, text: &str) -> Result<usize, String> {
            let mut payload = text.as_bytes().to_vec();
            if !payload.ends_with(b"\r") && !payload.ends_with(b"\n") {
                payload.push(b'\r');
            }
            let mut written: u32 = 0;
            // SAFETY: `pty_in_write` is a valid open pipe handle and `payload` is initialized bytes.
            let ok = unsafe {
                WriteFile(
                    self.pty_in_write,
                    payload.as_ptr(),
                    payload.len() as u32,
                    &mut written,
                    null_mut(),
                )
            };
            if ok == 0 {
                return Err("WriteFile to ConPTY failed".into());
            }
            Ok(written as usize)
        }

        pub fn resize(&self, cols: i16, rows: i16) -> Result<(), String> {
            // SAFETY: `hpc` is open while `self` is alive.
            let hr = unsafe { ResizePseudoConsole(self.hpc, COORD { X: cols, Y: rows }) };
            if hr != 0 {
                return Err(format!("ResizePseudoConsole failed: 0x{hr:08x}"));
            }
            Ok(())
        }

        pub fn wait_exit(&self, timeout_ms: u32) -> u32 {
            // SAFETY: `process_handle` is valid while `self` is alive.
            unsafe { WaitForSingleObject(self.process_handle, timeout_ms) }
        }

        pub fn terminate(&self) {
            // SAFETY: `process_handle` is valid while `self` is alive.
            unsafe {
                TerminateProcess(self.process_handle, 1);
            }
        }

        pub fn exit_code(&self) -> Option<u32> {
            use windows_sys::Win32::System::Threading::GetExitCodeProcess;
            let mut code: u32 = 0;
            // SAFETY: `process_handle` is valid while `self` is alive.
            let ok = unsafe { GetExitCodeProcess(self.process_handle, &mut code) };
            if ok != 0 { Some(code) } else { None }
        }
    }

    pub fn run_interactive(command_line: &str) -> Result<u32, String> {
        use std::io::{BufRead, Write};
        use std::sync::mpsc;
        let session = ConPtySession::spawn(command_line, 120, 32)?;
        let read_raw = session.pty_out_read as usize;
        let reader = std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            let mut out = std::io::stdout().lock();
            loop {
                let mut n: u32 = 0;
                // SAFETY: `read_raw` remains open until `session` drops below after child exit.
                let ok = unsafe {
                    ReadFile(
                        read_raw as HANDLE,
                        buf.as_mut_ptr(),
                        buf.len() as u32,
                        &mut n,
                        null_mut(),
                    )
                };
                if ok == 0 || n == 0 {
                    break;
                }
                let _ = out.write_all(&buf[..n as usize]);
                let _ = out.flush();
            }
        });

        let (tx, rx) = mpsc::channel::<String>();
        let _stdin_pump = std::thread::spawn(move || {
            let stdin = std::io::stdin();
            for line in stdin.lock().lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });

        loop {
            match rx.recv_timeout(std::time::Duration::from_millis(15)) {
                Ok(line) => {
                    let _ = session.write_reply(&line);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let _ = session.wait_exit(u32::MAX);
                    break;
                }
            }
            if session.wait_exit(0) == 0 {
                break;
            }
        }
        let code = session.exit_code().unwrap_or(0);
        drop(session);
        let _ = reader.join();
        Ok(code)
    }

    impl Drop for ConPtySession {
        fn drop(&mut self) {
            // SAFETY: Every handle and attribute list is closed exactly once on drop.
            unsafe {
                DeleteProcThreadAttributeList(self.attr_buf.as_mut_ptr() as *mut c_void);
                ClosePseudoConsole(self.hpc);
                CloseHandle(self.pty_in_write);
                CloseHandle(self.pty_out_read);
                CloseHandle(self.thread_handle);
                CloseHandle(self.process_handle);
            }
        }
    }
}

#[cfg(windows)]
pub use platform::{ConPtySession, run_interactive};

#[cfg(not(windows))]
pub fn run_interactive(_command_line: &str) -> Result<u32, String> {
    Err("ConPTY is only supported on Windows".into())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::ptr::null_mut;
    use windows_sys::Win32::Storage::FileSystem::ReadFile;

    #[test]
    fn conpty_spawns_and_receives_reply_without_focus_or_clipboard() {
        let session = ConPtySession::spawn("cmd.exe", 80, 25).expect("ConPTY spawn");
        let read_raw = session.pty_out_read as usize;
        let reader = std::thread::spawn(move || {
            let mut captured = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let mut read_bytes: u32 = 0;
                // SAFETY: `read_raw` is the valid `pty_out_read` pipe handle until `session` drops.
                let ok = unsafe {
                    ReadFile(
                        read_raw as windows_sys::Win32::Foundation::HANDLE,
                        buf.as_mut_ptr(),
                        buf.len() as u32,
                        &mut read_bytes,
                        null_mut(),
                    )
                };
                if ok == 0 || read_bytes == 0 {
                    break;
                }
                captured.extend_from_slice(&buf[..read_bytes as usize]);
            }
            String::from_utf8_lossy(&captured).into_owned()
        });

        session
            .write_reply("echo WINSUR_PTY_PASS && exit")
            .expect("write reply");
        let wait_status = session.wait_exit(5000);
        if wait_status != 0 {
            session.terminate();
        }
        drop(session);
        let text = reader.join().expect("reader thread");
        assert!(
            text.contains("WINSUR_PTY_PASS"),
            "wait_status={wait_status} got output: {text:?}"
        );
    }
}
