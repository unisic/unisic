//! The signal half of the crash report (CrashHandler.cpp). Once a signal is in, only
//! async-signal-safe calls: bytes go out through write(2), numbers are formatted by
//! hand, and backtrace_symbols_fd is used because backtrace_symbols allocates.

use std::{
    ffi::{CString, c_int, c_void},
    os::unix::ffi::OsStrExt,
    path::Path,
    ptr::null_mut,
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicI32, Ordering::Relaxed},
    },
};

pub(crate) static LOG_FD: AtomicI32 = AtomicI32::new(-1);
pub(crate) static STDERR_FD: AtomicI32 = AtomicI32::new(2);
static CRASH_PATH: OnceLock<CString> = OnceLock::new();
static HEADER: OnceLock<String> = OnceLock::new();
const ALT_STACK: usize = 64 * 1024;
const FRAMES: usize = 64;

/// A 64 KiB alternate stack, so a stack overflow can still report, and handlers for
/// SIGSEGV, SIGABRT, SIGBUS, SIGFPE and SIGILL that reset themselves, so a fault in
/// the handler ends the process.
pub(crate) fn install(crash_path: &Path, header: String) {
    let _ = CRASH_PATH.set(CString::new(crash_path.as_os_str().as_bytes()).unwrap_or_default());
    let _ = HEADER.set(header);
    let stack = Box::leak(vec![0u8; ALT_STACK].into_boxed_slice());
    // SAFETY: plain libc calls with valid arguments; the stack is leaked, so it lives
    // as long as the process.
    unsafe {
        // The first backtrace() loads libgcc_s, which must not happen inside the handler.
        let mut warm = [null_mut(); 1];
        libc::backtrace(warm.as_mut_ptr(), 1);
        let alt = libc::stack_t { ss_sp: stack.as_mut_ptr().cast(), ss_flags: 0, ss_size: ALT_STACK };
        libc::sigaltstack(&alt, null_mut());
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_signal as *const () as usize;
        action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK | libc::SA_RESETHAND;
        libc::sigemptyset(&mut action.sa_mask);
        for signal in [libc::SIGSEGV, libc::SIGABRT, libc::SIGBUS, libc::SIGFPE, libc::SIGILL] {
            libc::sigaction(signal, &action, null_mut());
        }
    }
}

extern "C" fn on_signal(signal: c_int, info: *mut libc::siginfo_t, _: *mut c_void) {
    static IN: AtomicBool = AtomicBool::new(false);
    // SAFETY: async-signal-safe calls only, on descriptors and buffers this module owns.
    unsafe {
        if IN.swap(true, Relaxed) {
            libc::_exit(128 + signal);
        }
        // A handler stuck on a lock the faulting thread held still ends with a core.
        libc::alarm(5);
        let mut frames = [null_mut(); FRAMES];
        let count = libc::backtrace(frames.as_mut_ptr(), FRAMES as c_int).max(0) as usize;
        let address = if info.is_null() { 0 } else { (*info).si_addr() as usize };
        let frames = &frames[..count];
        report(STDERR_FD.load(Relaxed), signal, address, frames);
        report(LOG_FD.load(Relaxed), signal, address, frames);
        if let Some(path) = CRASH_PATH.get().filter(|p| !p.is_empty()) {
            let fd = libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_CLOEXEC, 0o600);
            if fd >= 0 {
                report(fd, signal, address, frames);
                libc::close(fd);
            }
        }
        // Back to the kernel with the same signal, so systemd-coredump still keeps a core.
        libc::signal(signal, libc::SIG_DFL);
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, signal);
        libc::sigprocmask(libc::SIG_UNBLOCK, &set, null_mut());
        libc::raise(signal);
        libc::_exit(128 + signal);
    }
}

fn name(signal: c_int) -> &'static str {
    match signal {
        libc::SIGSEGV => "SIGSEGV (invalid memory access)",
        libc::SIGABRT => "SIGABRT (abort, usually a panic that could not unwind or a failed assertion in C code)",
        libc::SIGBUS => "SIGBUS (bad memory alignment or a truncated mapped file)",
        libc::SIGFPE => "SIGFPE (arithmetic fault)",
        libc::SIGILL => "SIGILL (illegal instruction)",
        _ => "unknown signal",
    }
}

fn put(fd: c_int, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        // SAFETY: write(2) from a live slice.
        let written = unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) };
        if written < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        if written <= 0 {
            return;
        }
        bytes = &bytes[written as usize..];
    }
}

fn number(fd: c_int, mut value: usize, base: usize) {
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
    put(fd, &buf[at..]);
}

/// The block the handler writes, the same shape as the original's.
pub(crate) fn report(fd: c_int, signal: c_int, address: usize, frames: &[*mut c_void]) {
    if fd < 0 {
        return;
    }
    put(fd, b"\n=== unisic crash report ===\n");
    put(fd, HEADER.get().map_or("", String::as_str).as_bytes());
    put(fd, b"\nwhen: unix ");
    // SAFETY: time(2) with no output pointer.
    number(fd, unsafe { libc::time(null_mut()) }.max(0) as usize, 10);
    put(fd, b"\nsignal: ");
    number(fd, signal as usize, 10);
    put(fd, b" ");
    put(fd, name(signal).as_bytes());
    if address != 0 {
        put(fd, b"\nfault address: 0x");
        number(fd, address, 16);
    }
    put(fd, b"\nthread: crashing thread only; other threads and variable values\n        are not recoverable from a signal handler.\n");
    put(fd, b"backtrace (module+offset; run addr2line against a matching build):\n");
    if frames.is_empty() {
        put(fd, b"  (no frames: the unwinder could not walk this stack)\n");
    } else {
        // SAFETY: the frames came from backtrace(); this variant writes without allocating.
        unsafe { libc::backtrace_symbols_fd(frames.as_ptr(), frames.len() as c_int, fd) };
    }
    put(fd, b"=== end crash report ===\n");
}
