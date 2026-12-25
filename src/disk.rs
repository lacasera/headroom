//! Reading the disk quickly. macOS hands over a whole folder's names and sizes in one call
//! (`getattrlistbulk`), which is several times faster than asking about each file.

use std::collections::HashSet;
use std::ffi::{CString, OsStr, OsString};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    Other,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: OsString,
    pub kind: Kind,
    /// Space it takes on the disk, which is not its length.
    pub bytes: u64,
    pub id: u64,
    pub links: u32,
}

/// Free space for the disk that holds `path`, as apps get it.
pub fn free(path: &Path) -> io::Result<(u64, u64)> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `path` ends in a zero and `info` is written in full when the call succeeds.
    let info = unsafe {
        if libc::statfs(path.as_ptr(), info.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        info.assume_init()
    };
    let block = u64::from(info.f_bsize);
    Ok((info.f_bavail * block, info.f_blocks * block))
}

/// From sys/attr.h; the libc crate leaves it out.
const ATTR_CMN_ERROR: libc::attrgroup_t = 0x2000_0000;
const VREG: u32 = 1;
const VDIR: u32 = 2;

/// Everything directly inside a folder. Links are reported as `Other` and never followed.
pub fn list(folder: &Path, buffer: &mut Vec<u8>) -> io::Result<Vec<Entry>> {
    use std::os::unix::fs::OpenOptionsExt;
    let open = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(folder)?;
    buffer.resize(256 * 1024, 0);
    let mut wanted = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: libc::ATTR_CMN_RETURNED_ATTRS | libc::ATTR_CMN_NAME | ATTR_CMN_ERROR | libc::ATTR_CMN_OBJTYPE | libc::ATTR_CMN_FILEID,
        volattr: 0,
        dirattr: 0,
        fileattr: libc::ATTR_FILE_LINKCOUNT | libc::ATTR_FILE_ALLOCSIZE,
        forkattr: 0,
    };
    let mut found = Vec::new();
    loop {
        // SAFETY: the list and buffer are live and the size given is the buffer's own.
        let count = unsafe {
            libc::getattrlistbulk(open.as_raw_fd(), (&raw mut wanted).cast(), buffer.as_mut_ptr().cast(), buffer.len(), 0)
        };
        if count < 0 {
            return Err(io::Error::last_os_error());
        }
        if count == 0 {
            return Ok(found);
        }
        let mut at = 0;
        for _ in 0..count {
            let Some(length) = number(buffer, at) else { break };
            let end = at + length as usize;
            if length == 0 || end > buffer.len() {
                break;
            }
            found.extend(entry(&buffer[at..end]));
            at = end;
        }
    }
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn long(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_ne_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

/// One record: its length, which attributes it has, then those attributes in a fixed order.
fn entry(record: &[u8]) -> Option<Entry> {
    let (common, file) = (number(record, 4)?, number(record, 16)?);
    let mut at = 24;
    if common & ATTR_CMN_ERROR != 0 {
        if number(record, at)? != 0 {
            return None;
        }
        at += 4;
    }
    if common & libc::ATTR_CMN_NAME == 0 {
        return None;
    }
    let start = at + number(record, at)? as usize;
    let length = (number(record, at + 4)? as usize).checked_sub(1)?;
    let name = OsStr::from_bytes(record.get(start..start + length)?).to_owned();
    at += 8;
    let mut kind = Kind::Other;
    if common & libc::ATTR_CMN_OBJTYPE != 0 {
        kind = match number(record, at)? {
            VREG => Kind::File,
            VDIR => Kind::Folder,
            _ => Kind::Other,
        };
        at += 4;
    }
    let mut id = 0;
    if common & libc::ATTR_CMN_FILEID != 0 {
        id = long(record, at)?;
        at += 8;
    }
    let mut links = 1;
    if file & libc::ATTR_FILE_LINKCOUNT != 0 {
        links = number(record, at)?;
        at += 4;
    }
    let bytes = if file & libc::ATTR_FILE_ALLOCSIZE != 0 { long(record, at)? } else { 0 };
    Some(Entry { name, kind, bytes, id, links })
}

struct Jobs<T> {
    waiting: Mutex<(Vec<T>, usize)>,
    more: Condvar,
}

/// Runs `work` on every job, and on the jobs those make, on several threads.
pub fn spread<T: Send>(first: Vec<T>, work: impl Fn(T, &mut Vec<u8>, &mut Vec<T>) + Sync) {
    if first.is_empty() {
        return;
    }
    let jobs = Jobs { waiting: Mutex::new((first, 0)), more: Condvar::new() };
    let threads = std::thread::available_parallelism().map_or(4, usize::from).min(8);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let (mut buffer, mut made) = (Vec::new(), Vec::new());
                loop {
                    let job = {
                        let mut state = jobs.waiting.lock().unwrap();
                        loop {
                            if let Some(job) = state.0.pop() {
                                state.1 += 1;
                                break job;
                            }
                            if state.1 == 0 {
                                return;
                            }
                            state = jobs.more.wait(state).unwrap();
                        }
                    };
                    work(job, &mut buffer, &mut made);
                    let mut state = jobs.waiting.lock().unwrap();
                    state.0.append(&mut made);
                    state.1 -= 1;
                    drop(state);
                    jobs.more.notify_all();
                }
            });
        }
    });
}

/// Measures every path at once and reports each as soon as it is known.
pub fn measure(paths: &[PathBuf], done: impl Fn(usize, u64) + Sync) {
    struct Tally {
        bytes: AtomicU64,
        left: AtomicUsize,
        // A file with several names takes its space once.
        shared: Mutex<HashSet<u64>>,
    }
    let tallies: Vec<Tally> = paths.iter().map(|_| Tally { bytes: AtomicU64::new(0), left: AtomicUsize::new(1), shared: Mutex::default() }).collect();
    let first = paths.iter().cloned().enumerate().rev().collect();
    spread(first, |(at, folder): (usize, PathBuf), buffer, made| {
        use std::os::unix::fs::MetadataExt;
        let tally = &tallies[at];
        match std::fs::symlink_metadata(&folder) {
            Ok(info) if info.is_file() => {
                tally.bytes.fetch_add(info.blocks() * 512, Ordering::Relaxed);
            }
            Ok(info) if info.is_dir() => {
                let mut bytes = 0;
                for one in list(&folder, buffer).unwrap_or_default() {
                    match one.kind {
                        Kind::Folder => made.push((at, folder.join(&one.name))),
                        _ if one.links > 1 && !tally.shared.lock().unwrap().insert(one.id) => {}
                        _ => bytes += one.bytes,
                    }
                }
                tally.left.fetch_add(made.len(), Ordering::Relaxed);
                tally.bytes.fetch_add(bytes, Ordering::Relaxed);
            }
            _ => {}
        }
        if tally.left.fetch_sub(1, Ordering::AcqRel) == 1 {
            done(at, tally.bytes.load(Ordering::Acquire));
        }
    });
}
