// The single instance on Windows: a named pipe in place of the local socket, as
// QLocalServer's there. One pipe instance with FILE_FLAG_FIRST_PIPE_INSTANCE is the
// lock as well: a second process cannot create the name while the first holds it.

use super::{Command, Guard, Start, name, reply};
use std::{
    io::{BufRead, BufReader, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0},
    Security::{
        Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FlushFileBuffers, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, WriteFile},
    System::{
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE},
        Threading::{CreateEventW, GetCurrentProcess, INFINITE, OpenProcessToken, SetEvent, WaitForMultipleObjects},
    },
    UI::WindowsAndMessaging::AllowSetForegroundWindow,
};

fn path() -> String {
    format!(r"\\.\pipe\{}", name())
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// One line to the running instance and its one line back, None when nobody answers
/// within the 2 s the socket's read timeout gives a peer.
pub(super) fn ask(line: String) -> Option<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    // A pipe opened through std reads without a timeout, so the wait is on the channel.
    std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(2);
        let pipe = loop {
            // Identification only: the instance may learn who we are, never act as us.
            match std::fs::OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(path()) {
                Ok(pipe) => break pipe,
                // The one pipe instance is answering another launch.
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
                Err(_) => return,
            }
        };
        // Only the process the user started may put a window in front: pass that on.
        let mut pid = 0;
        unsafe {
            if GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) != 0 {
                AllowSetForegroundWindow(pid);
            }
        }
        let mut answer = String::new();
        if writeln!(&pipe, "{line}").is_ok() && BufReader::new(&pipe).read_line(&mut answer).is_ok() {
            let _ = tx.send(answer.trim().to_string());
        }
    });
    rx.recv_timeout(Duration::from_secs(4)).ok()
}

/// A descriptor that lets the current user in and nobody else, None when the token
/// cannot be read. The caller frees it with LocalFree.
unsafe fn owner_only() -> Option<PSECURITY_DESCRIPTOR> {
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        // TOKEN_USER and the SID behind it, 68 bytes at most.
        let mut user = [0u64; 32];
        let mut size = 0;
        let read = GetTokenInformation(token, TokenUser, user.as_mut_ptr().cast(), size_of_val(&user) as u32, &mut size);
        CloseHandle(token);
        let mut sid = null_mut();
        if read == 0 || ConvertSidToStringSidW((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut sid) == 0 {
            return None;
        }
        let length = (0..).take_while(|i| *sid.add(*i) != 0).count();
        let sddl = wide(&format!("D:P(A;;GA;;;{})", String::from_utf16_lossy(std::slice::from_raw_parts(sid, length))));
        LocalFree(sid.cast());
        let mut descriptor = null_mut();
        (ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, null_mut()) != 0).then_some(descriptor)
    }
}

/// Runs one overlapped call on the pipe to its end. None when it fails, when `ms` pass
/// first (the call is then cancelled) or when `stop` is set.
unsafe fn finish(pipe: HANDLE, events: [HANDLE; 2], ms: u32, start: impl FnOnce(*mut OVERLAPPED) -> i32) -> Option<u32> {
    unsafe {
        let mut state: OVERLAPPED = std::mem::zeroed();
        state.hEvent = events[0];
        let mut stopped = false;
        if start(&mut state) == 0 {
            match GetLastError() {
                ERROR_IO_PENDING => {}
                ERROR_PIPE_CONNECTED => return Some(0),
                _ => return None,
            }
            if WaitForMultipleObjects(2, events.as_ptr(), 0, ms) != WAIT_OBJECT_0 {
                stopped = true;
                CancelIoEx(pipe, &state);
            }
        }
        // Waits for a cancelled call too: `state` must outlive it.
        let mut done = 0;
        (GetOverlappedResult(pipe, &state, &mut done, 1) != 0 && !stopped).then_some(done)
    }
}

/// Answers launches one at a time until `stop` is set, then closes the pipe and both events.
unsafe fn serve(pipe: HANDLE, stop: HANDLE) {
    unsafe {
        let ready = CreateEventW(null(), 1, 0, null());
        let events = [ready, stop];
        let stopping = || WaitForMultipleObjects(1, &stop, 0, 0) == WAIT_OBJECT_0;
        while !ready.is_null() && !stopping() {
            if finish(pipe, events, INFINITE, |state| ConnectNamedPipe(pipe, state)).is_none() {
                DisconnectNamedPipe(pipe);
                // A pipe that cannot listen must not spin the thread.
                WaitForMultipleObjects(1, &stop, 0, 200);
                continue;
            }
            // A peer that connects and says nothing must not stall the next launch.
            let mut line = Vec::new();
            let mut chunk = [0u8; 512];
            while !line.contains(&b'\n') && line.len() < 4096 {
                match finish(pipe, events, 2000, |state| ReadFile(pipe, chunk.as_mut_ptr(), chunk.len() as u32, null_mut(), state)) {
                    Some(read) if read > 0 => line.extend_from_slice(&chunk[..read as usize]),
                    _ => break,
                }
            }
            let answer = format!("{}\n", reply(&String::from_utf8_lossy(&line)));
            if finish(pipe, events, 2000, |state| WriteFile(pipe, answer.as_ptr(), answer.len() as u32, null_mut(), state)).is_some() {
                FlushFileBuffers(pipe);
            }
            DisconnectNamedPipe(pipe);
        }
        CloseHandle(pipe);
        CloseHandle(ready);
        CloseHandle(stop);
    }
}

pub(super) fn start(command: &Command) -> Start {
    if !crate::desktop_enabled("instance") {
        return Start::Primary(Guard(None, 0));
    }
    let handoff = || ask(command.wire()).map(|reply| if reply == "ok" { 0 } else { 1 });
    if let Some(code) = handoff() {
        return Start::Forwarded(code);
    }
    let (pipe, stop) = unsafe {
        let descriptor = owner_only();
        let security = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descriptor.unwrap_or(null_mut()), bInheritHandle: 0 };
        // Without the descriptor the default one stands, which lets other users read
        // but not write: nothing of theirs reaches us.
        let pipe = CreateNamedPipeW(
            wide(&path()).as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            512,
            512,
            0,
            if descriptor.is_some() { &security } else { null() },
        );
        if let Some(descriptor) = descriptor {
            LocalFree(descriptor);
        }
        (pipe, CreateEventW(null(), 1, 0, null()))
    };
    if pipe == INVALID_HANDLE_VALUE {
        let error = std::io::Error::last_os_error();
        unsafe { CloseHandle(stop) };
        // A launch a moment ahead of us holds the name by now: hand off rather than
        // run as a duplicate with duplicate hotkey registrations.
        if let Some(code) = handoff() {
            return Start::Forwarded(code);
        }
        eprintln!("unisic-gpui: single instance pipe {}: {error}", path());
        return Start::Primary(Guard(None, 0));
    }
    let (pipe, stop) = (pipe as usize, stop as usize);
    std::thread::spawn(move || unsafe { serve(pipe as HANDLE, stop as HANDLE) });
    Start::Primary(Guard(None, stop))
}

/// Tells the serving thread to close the pipe.
pub(super) fn stop(event: usize) {
    if event != 0 {
        unsafe { SetEvent(event as HANDLE) };
    }
}
