//! The Windows half of the crash report (CrashHandler_win.cpp): a structured-exception
//! filter where Linux has signal handlers, RtlCaptureStackBackTrace and the loader's
//! module table where it has backtrace_symbols_fd. Nothing on the report path allocates;
//! the crash file's path is made UTF-16 when it is set.

const SIGILL: i32 = 4;
const SIGFPE: i32 = 8;
const SIGSEGV: i32 = 11;
const SIGABRT: i32 = 22;

/// The signal a structured exception stands for on the "signal:" line; 0 for the rest.
fn signal_for(code: u32) -> i32 {
    match code {
        // Access violation, in-page error, stack overflow, array bounds, misalignment.
        0xC000_0005 | 0xC000_0006 | 0xC000_00FD | 0xC000_008C | 0x8000_0002 => SIGSEGV,
        // Illegal and privileged instruction.
        0xC000_001D | 0xC000_0096 => SIGILL,
        // The float faults, integer divide by zero and integer overflow.
        0xC000_008D..=0xC000_0095 => SIGFPE,
        _ => 0,
    }
}

fn name(signal: i32) -> &'static str {
    match signal {
        SIGSEGV => "SIGSEGV (invalid memory access)",
        SIGABRT => "SIGABRT (abort, usually a panic that could not unwind or a failed assertion in C code)",
        SIGFPE => "SIGFPE (arithmetic fault)",
        SIGILL => "SIGILL (illegal instruction)",
        _ => "unknown signal",
    }
}

fn number(out: &mut impl FnMut(&[u8]), mut value: usize, base: usize) {
    let mut buf = [0u8; 24];
    let mut at = buf.len();
    loop {
        at -= 1;
        buf[at] = b"0123456789abcdef"[value % base];
        value /= base;
        if value == 0 {
            break;
        }
    }
    out(&buf[at..]);
}

/// What `module` is asked for a frame: it fills the buffer with the path of the module
/// holding the address and answers the path's length and the module's load address.
type Path = [u8; 260];

/// The block crash.rs writes on Linux, with the exception code on its own line and each
/// frame as "  unisic.exe+0x1a2b3c": the module's base name and the offset into it.
fn report(out: &mut impl FnMut(&[u8]), header: &str, when: usize, signal: i32, code: u32, address: usize, frames: &[usize], module: impl Fn(usize, &mut Path) -> Option<(usize, usize)>) {
    out(b"\n=== unisic crash report ===\n");
    out(header.as_bytes());
    out(b"\nwhen: unix ");
    number(out, when, 10);
    out(b"\nsignal: ");
    number(out, signal as usize, 10);
    out(b" ");
    out(name(signal).as_bytes());
    if code != 0 {
        out(b"\nexception: 0x");
        number(out, code as usize, 16);
    }
    if address != 0 {
        out(b"\nfault address: 0x");
        number(out, address, 16);
    }
    out(b"\nthread: crashing thread only; other threads and variable values\n        are not recoverable from a crash handler.\n");
    out(b"backtrace (module+offset; run addr2line against a matching build):\n");
    if frames.is_empty() {
        out(b"  (no frames: the unwinder could not walk this stack)\n");
    }
    for &frame in frames {
        out(b"  ");
        let mut path = [0u8; 260];
        match module(frame, &mut path) {
            Some((len, base)) => {
                let path = &path[..len.min(260)];
                let name = path.iter().rposition(|&c| c == b'\\' || c == b'/').map_or(0, |at| at + 1);
                out(&path[name..]);
                out(b"+0x");
                number(out, frame.wrapping_sub(base), 16);
            }
            None => {
                out(b"0x");
                number(out, frame, 16);
            }
        }
        out(b"\n");
    }
    out(b"=== end crash report ===\n");
}

#[cfg(windows)]
pub(crate) use sys::{LOG, STDERR, install, synthetic};

#[cfg(windows)]
mod sys {
    use super::{Path, SIGSEGV, report, signal_for};
    use std::{
        ffi::{c_int, c_void},
        os::windows::ffi::OsStrExt,
        ptr::{null, null_mut},
        sync::{
            OnceLock,
            atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed},
        },
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{CREATE_ALWAYS, CreateFileW, FILE_ATTRIBUTE_NORMAL, FlushFileBuffers, WriteFile},
        System::{
            Console::{GetStdHandle, STD_ERROR_HANDLE},
            Diagnostics::Debug::{EXCEPTION_CONTINUE_SEARCH, EXCEPTION_EXECUTE_HANDLER, EXCEPTION_POINTERS, RtlCaptureStackBackTrace, SetUnhandledExceptionFilter},
            LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameA, GetModuleHandleExW},
            Threading::{GetCurrentProcess, SetThreadStackGuarantee, TerminateProcess},
        },
    };

    /// The open log's handle; the log owns and closes it.
    pub(crate) static LOG: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
    /// The stderr the process started with, once lib.rs has put its pipe in its place.
    pub(crate) static STDERR: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
    static CRASH_PATH: OnceLock<Vec<u16>> = OnceLock::new();
    static HEADER: OnceLock<String> = OnceLock::new();
    static IN: AtomicBool = AtomicBool::new(false);
    const FRAMES: usize = 64;

    /// The filter for every unhandled structured exception, a SIGABRT handler for the C
    /// runtime's abort, and 64 KiB of stack kept back on the calling thread (main, where
    /// the app runs), so a stack overflow there can still report.
    pub(crate) fn install(crash_path: &std::path::Path, header: String) {
        let _ = CRASH_PATH.set(crash_path.as_os_str().encode_wide().chain([0]).collect());
        let _ = HEADER.set(header);
        let mut guarantee = 64 * 1024;
        // SAFETY: plain calls with valid arguments; both handlers live as long as the process.
        unsafe {
            SetThreadStackGuarantee(&mut guarantee);
            SetUnhandledExceptionFilter(Some(on_exception));
            libc::signal(libc::SIGABRT, on_abort as *const () as usize);
        }
    }

    fn put(to: HANDLE, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let mut written = 0;
            // SAFETY: WriteFile from a live slice to a handle checked by the caller.
            if unsafe { WriteFile(to, bytes.as_ptr(), bytes.len() as u32, &mut written, null_mut()) } == 0 || written == 0 {
                return;
            }
            bytes = &bytes[written as usize..];
        }
    }

    /// Reads the loader's tables only; neither call allocates.
    fn module(address: usize, path: &mut Path) -> Option<(usize, usize)> {
        let mut module = null_mut();
        let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        // SAFETY: with FROM_ADDRESS the name is an address to look up, never read as text.
        unsafe {
            if GetModuleHandleExW(flags, address as *const u16, &mut module) == 0 || module.is_null() {
                return None;
            }
            let len = GetModuleFileNameA(module, path.as_mut_ptr(), path.len() as u32) as usize;
            (len > 0).then_some((len, module as usize))
        }
    }

    fn write(to: HANDLE, signal: i32, code: u32, address: usize, frames: &[usize]) {
        if to.is_null() || to == INVALID_HANDLE_VALUE {
            return;
        }
        // SAFETY: time() with no output pointer.
        let when = unsafe { libc::time(null_mut()) }.max(0) as usize;
        report(&mut |bytes| put(to, bytes), HEADER.get().map_or("", String::as_str), when, signal, code, address, frames, module);
    }

    fn frames(into: &mut [usize; FRAMES]) -> &[usize] {
        // SAFETY: a buffer of the length passed; an address is as wide as a usize.
        let count = unsafe { RtlCaptureStackBackTrace(0, FRAMES as u32, into.as_mut_ptr().cast(), null_mut()) };
        &into[..usize::from(count).min(FRAMES)]
    }

    /// To stderr, the log and `last-crash.log`.
    fn everywhere(signal: i32, code: u32, address: usize) {
        let mut buf = [0; FRAMES];
        let frames = frames(&mut buf);
        // SAFETY: handles this process owns; the crash file's is closed here.
        unsafe {
            let stderr = STDERR.load(Relaxed);
            write(if stderr.is_null() { GetStdHandle(STD_ERROR_HANDLE) } else { stderr }, signal, code, address, frames);
            let log = LOG.load(Relaxed);
            if !log.is_null() {
                write(log, signal, code, address, frames);
                FlushFileBuffers(log);
            }
            if let Some(path) = CRASH_PATH.get() {
                let file = CreateFileW(path.as_ptr(), GENERIC_WRITE, 0, null(), CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, null_mut());
                if file != INVALID_HANDLE_VALUE {
                    write(file, signal, code, address, frames);
                    CloseHandle(file);
                }
            }
        }
    }

    unsafe extern "system" fn on_exception(info: *const EXCEPTION_POINTERS) -> i32 {
        // A second fault while reporting must not loop.
        if IN.swap(true, Relaxed) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        // SAFETY: the pointers are the system's, checked before use.
        unsafe {
            let record = if info.is_null() { null_mut() } else { (*info).ExceptionRecord };
            let (mut code, mut address) = (0, 0);
            if !record.is_null() {
                code = (*record).ExceptionCode as u32;
                // An access violation says which address was touched; the rest say where.
                address = if code == 0xC000_0005 && (*record).NumberParameters >= 2 { (*record).ExceptionInformation[1] } else { (*record).ExceptionAddress as usize };
            }
            everywhere(signal_for(code), code, address);
            // Windows Error Reporting keeps no local dump unless the user set one up, and
            // handing it the crash holds the process for most of a minute: end now, the
            // exception code as the exit status.
            TerminateProcess(GetCurrentProcess(), code);
        }
        EXCEPTION_EXECUTE_HANDLER
    }

    extern "C" fn on_abort(signal: c_int) {
        if !IN.swap(true, Relaxed) {
            everywhere(signal, 0, 0);
        }
        // SAFETY: back to the C runtime's own abort.
        unsafe {
            libc::signal(signal, libc::SIG_DFL);
            libc::raise(signal);
            libc::_exit(128 + signal)
        }
    }

    /// CrashHandler::devWriteSyntheticReport: the report for a SIGSEGV here, raising nothing.
    pub(crate) fn synthetic(file: &std::fs::File) {
        let mut buf = [0; FRAMES];
        write(std::os::windows::io::AsRawHandle::as_raw_handle(file), SIGSEGV, 0, 0, frames(&mut buf));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_exception_reads_as_its_signal_and_a_frame_as_module_plus_offset() {
        assert_eq!([0xC000_0005, 0xC000_00FD, 0xC000_001D, 0xC000_0094, 0xC000_008E, 0xE06D_7363].map(signal_for), [SIGSEGV, SIGSEGV, SIGILL, SIGFPE, SIGFPE, 0]);
        let mut text = Vec::new();
        report(&mut |bytes| text.extend_from_slice(bytes), "unisic-gpui 1.0 pid=7", 1700000000, SIGSEGV, 0xC000_0005, 0x10, &[0x7ff6_0000_1a2b, 0x99], |frame, path| {
            let name = br"C:\Program Files\Unisic\unisic-gpui.exe";
            path[..name.len()].copy_from_slice(name);
            (frame > 0x1000).then_some((name.len(), 0x7ff6_0000_0000))
        });
        assert_eq!(
            String::from_utf8(text).unwrap(),
            "\n=== unisic crash report ===\nunisic-gpui 1.0 pid=7\nwhen: unix 1700000000\nsignal: 11 SIGSEGV (invalid memory access)\nexception: 0xc0000005\nfault address: 0x10\n\
             thread: crashing thread only; other threads and variable values\n        are not recoverable from a crash handler.\n\
             backtrace (module+offset; run addr2line against a matching build):\n  unisic-gpui.exe+0x1a2b\n  0x99\n=== end crash report ===\n"
        );
        let mut none = Vec::new();
        report(&mut |bytes| none.extend_from_slice(bytes), "", 0, SIGABRT, 0, 0, &[], |_, _| None);
        let none = String::from_utf8(none).unwrap();
        assert!(none.contains("signal: 22 SIGABRT") && none.contains("(no frames") && !none.contains("exception:") && !none.contains("fault address"), "{none}");
    }
}
