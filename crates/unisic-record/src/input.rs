// Pointer buttons and keys of the whole session, for the click ripples and the keystroke
// badge, after unisic/src/record/ClickCapture.cpp, KeyCapture.cpp and InputPermission.cpp.
// The devices are opened plainly, never grabbed: this watches input and takes none of it.
//
// The original reads through libinput; this reads the evdev devices themselves, which
// carry the same button and key codes with the same clock. libinput would be a link-time
// dependency for nothing more than that.
// shortcut: a device plugged in during a recording is not picked up, watch /dev/input to add them.

use std::{
    fs::File,
    io::Read,
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Left, right or middle button.
    Button { pressed: bool, t_ns: i64 },
    /// An evdev key code.
    Key { code: u32, pressed: bool, t_ns: i64 },
}

const EV_KEY: u16 = 1;
const BTN_LEFT: u16 = 0x110;
const BTN_MIDDLE: u16 = 0x112;
/// struct input_event on a 64-bit kernel: a timeval, type, code, value.
const RECORD: usize = 24;

/// One input_event; None for what is neither a button nor a key, and for key repeats.
fn parse(record: &[u8]) -> Option<Event> {
    let int = |at: usize| i64::from_ne_bytes(record[at..at + 8].try_into().expect("8 bytes"));
    let (kind, code) = (u16::from_ne_bytes([record[16], record[17]]), u16::from_ne_bytes([record[18], record[19]]));
    let value = i32::from_ne_bytes(record[20..24].try_into().expect("4 bytes"));
    // 2 is the kernel's auto-repeat, which libinput does not report either.
    if kind != EV_KEY || !(0..=1).contains(&value) {
        return None;
    }
    let (pressed, t_ns) = (value == 1, int(0) * 1_000_000_000 + int(8) * 1_000);
    match code {
        BTN_LEFT..=BTN_MIDDLE => Some(Event::Button { pressed, t_ns }),
        // Above the keyboard range are buttons of mice, pads and touch devices.
        0..0x100 => Some(Event::Key { code: code.into(), pressed, t_ns }),
        _ => None,
    }
}

/// Every input device this user may read, switched to the monotonic clock the frames use.
fn devices() -> Vec<File> {
    let Ok(dir) = std::fs::read_dir("/dev/input") else { return Vec::new() };
    dir.flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("event"))
        .filter_map(|e| std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC).open(e.path()).ok())
        .inspect(|file| {
            // EVIOCSCLOCKID = _IOW('E', 0xa0, int)
            let clock: libc::c_int = libc::CLOCK_MONOTONIC;
            // SAFETY: the ioctl reads one int from a valid pointer.
            unsafe { libc::ioctl(file.as_raw_fd(), 0x4004_45a0, &clock) };
        })
        .collect()
}

/// InputPermission::probe: whether any input device can be read. Usually only for
/// members of the `input` group; without it there are no ripples and no badge.
pub fn available() -> bool {
    !devices().is_empty()
}

/// The command that gives access, for the settings to show.
pub const FIX_HINT: &str = "sudo usermod -aG input $USER";

pub struct Capture {
    events: Receiver<Event>,
    stop: File,
    thread: Option<thread::JoinHandle<()>>,
}

impl Capture {
    /// None when no device can be read.
    pub fn start() -> Option<Self> {
        let devices = devices();
        if devices.is_empty() {
            return None;
        }
        // SAFETY: eventfd has no preconditions; the result is checked and owned by the File.
        let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC) };
        if fd < 0 {
            return None;
        }
        // SAFETY: fd is a fresh descriptor nobody else owns.
        let stop = unsafe { <File as std::os::fd::FromRawFd>::from_raw_fd(fd) };
        let woken = stop.try_clone().ok()?;
        let (tx, events) = channel();
        let thread = thread::spawn(move || watch(devices, woken, tx));
        Some(Self { events, stop, thread: Some(thread) })
    }

    /// What happened since the last call.
    pub fn take(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: writes 8 bytes from a valid u64 to an eventfd.
        unsafe { libc::write(self.stop.as_raw_fd(), (&1u64 as *const u64).cast(), 8) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn watch(mut devices: Vec<File>, stop: File, tx: Sender<Event>) {
    let mut fds: Vec<libc::pollfd> = devices.iter().chain([&stop]).map(|f| libc::pollfd { fd: f.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
    let mut buf = [0u8; RECORD * 64];
    loop {
        // SAFETY: fds is a valid array of its own length.
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
        if ready < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        if fds[devices.len()].revents != 0 {
            return;
        }
        for (i, device) in devices.iter_mut().enumerate() {
            if fds[i].revents & (libc::POLLERR | libc::POLLHUP) != 0 {
                // Unplugged: never ask about it again, or poll would spin.
                fds[i].fd = -1;
            } else if fds[i].revents & libc::POLLIN != 0 {
                let got = device.read(&mut buf).unwrap_or(0);
                for event in buf[..got].chunks_exact(RECORD).filter_map(parse) {
                    if tx.send(event).is_err() {
                        return;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(secs: i64, usecs: i64, kind: u16, code: u16, value: i32) -> Vec<u8> {
        [&secs.to_ne_bytes()[..], &usecs.to_ne_bytes(), &kind.to_ne_bytes(), &code.to_ne_bytes(), &value.to_ne_bytes()].concat()
    }

    #[test]
    fn buttons_and_keys_are_read_repeats_and_the_rest_are_not() {
        assert_eq!(parse(&record(2, 5, EV_KEY, BTN_LEFT, 1)), Some(Event::Button { pressed: true, t_ns: 2_000_005_000 }));
        assert_eq!(parse(&record(0, 0, EV_KEY, BTN_MIDDLE, 0)), Some(Event::Button { pressed: false, t_ns: 0 }));
        assert_eq!(parse(&record(1, 0, EV_KEY, 30, 1)), Some(Event::Key { code: 30, pressed: true, t_ns: 1_000_000_000 }));
        assert_eq!(parse(&record(1, 0, EV_KEY, 30, 2)), None, "auto-repeat");
        assert_eq!(parse(&record(1, 0, EV_KEY, 0x113, 1)), None, "a side button");
        assert_eq!(parse(&record(1, 0, 2, 0, 5)), None, "relative motion");
        assert_eq!(record(0, 0, 0, 0, 0).len(), RECORD);
    }
}
