use std::{
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    path::{Path, PathBuf},
    ptr,
    sync::Arc,
    thread,
};

use super::files::c_path;

const STOP: usize = 1;

pub struct Watch {
    queue: Arc<OwnedFd>,
}

impl Watch {
    pub fn new(path: &Path, on_change: impl Fn() + Send + 'static) -> Option<Self> {
        let queue = unsafe { libc::kqueue() };
        if queue < 0 {
            return None;
        }
        let queue = Arc::new(unsafe { OwnedFd::from_raw_fd(queue) });
        let stop = event(STOP, libc::EVFILT_USER, libc::EV_ADD | libc::EV_CLEAR, 0);
        if !register(&queue, stop) {
            return None;
        }
        let path = path.to_owned();
        let thread_queue = queue.clone();
        thread::Builder::new()
            .name("file watch".to_owned())
            .stack_size(128 << 10)
            .spawn(move || run(&thread_queue, &path, on_change))
            .ok()?;
        Some(Self { queue })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        register(&self.queue, event(STOP, libc::EVFILT_USER, 0, libc::NOTE_TRIGGER));
    }
}

fn run(queue: &OwnedFd, path: &Path, on_change: impl Fn()) {
    let folder = match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder.to_owned(),
        _ => PathBuf::from("."),
    };
    let watched_folder = watch(queue, &folder);
    let mut watched_file = watch(queue, path);
    loop {
        let mut happened: libc::kevent = unsafe { std::mem::zeroed() };
        let count = unsafe { libc::kevent(queue.as_raw_fd(), ptr::null(), 0, &mut happened, 1, ptr::null()) };
        if count < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        if count < 1 || happened.filter == libc::EVFILT_USER {
            break;
        }
        drop(watched_file.take());
        watched_file = watch(queue, path);
        on_change();
    }
    drop(watched_folder);
}

fn watch(queue: &OwnedFd, path: &Path) -> Option<OwnedFd> {
    let path = c_path(path)?;
    let file: RawFd = unsafe { libc::open(path.as_ptr(), libc::O_EVTONLY | libc::O_CLOEXEC) };
    if file < 0 {
        return None;
    }
    let file = unsafe { OwnedFd::from_raw_fd(file) };
    let changes = libc::NOTE_WRITE | libc::NOTE_EXTEND | libc::NOTE_DELETE | libc::NOTE_RENAME;
    let flags = libc::EV_ADD | libc::EV_CLEAR;
    let change = event(file.as_raw_fd() as usize, libc::EVFILT_VNODE, flags, changes);
    register(queue, change).then_some(file)
}

fn event(ident: usize, filter: i16, flags: u16, fflags: u32) -> libc::kevent {
    libc::kevent {
        ident,
        filter,
        flags,
        fflags,
        data: 0,
        udata: ptr::null_mut(),
    }
}

fn register(queue: &OwnedFd, change: libc::kevent) -> bool {
    unsafe { libc::kevent(queue.as_raw_fd(), &change, 1, ptr::null_mut(), 0, ptr::null()) == 0 }
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::mpsc, time::Duration};

    use super::*;
    use crate::core::files;

    #[test]
    fn notices_plain_and_atomic_writes() {
        let folder = std::env::temp_dir().join(format!("mdv-watch-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("a.md");
        fs::write(&path, "1").unwrap();
        let (sender, receiver) = mpsc::channel();
        let watch = Watch::new(&path, move || {
            let _ = sender.send(());
        });
        thread::sleep(Duration::from_millis(100));
        let changed = || {
            let is_changed = receiver.recv_timeout(Duration::from_secs(10)).is_ok();
            thread::sleep(Duration::from_millis(50));
            while receiver.try_recv().is_ok() {}
            is_changed
        };
        fs::write(&path, "22").unwrap();
        assert!(changed(), "a plain write");
        files::write(&path, "333").unwrap();
        assert!(changed(), "an atomic write");
        fs::write(&path, "4444").unwrap();
        assert!(changed(), "a write after the file was replaced");
        drop(watch);
        let ended = receiver.recv_timeout(Duration::from_secs(10));
        assert_eq!(
            ended,
            Err(mpsc::RecvTimeoutError::Disconnected),
            "the thread ends"
        );
        fs::remove_dir_all(folder).unwrap();
    }
}
