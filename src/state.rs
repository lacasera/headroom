use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use headroom::alert::{self, GB, Last, Next};
use headroom::rules::{self, Find, Row};
use headroom::disk;
use rune::{Align, AppHandle, DisplayTarget, OverlayPlacement, ScreenEdge, Tray};

use crate::home;

pub const LIMITS: [u64; 4] = [15, 30, 50, 75];
const LOOK_EVERY: Duration = Duration::from_secs(30);
const FRESH: Duration = Duration::from_secs(10 * 60);

fn folder() -> PathBuf {
    home().join("Library/Application Support/Headroom")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// Written beside the old copy and moved over it, so a full disk never leaves half a file.
fn write(name: &str, words: &str) {
    let (new, old) = (folder().join(format!("{name}.new")), folder().join(name));
    let _ = std::fs::create_dir_all(folder()).and_then(|()| std::fs::write(&new, words)).and_then(|()| std::fs::rename(&new, &old));
}

pub struct Settings {
    pub limit: u64,
    pub last: Option<Last>,
    pub finds: HashMap<PathBuf, Find>,
}

impl Settings {
    pub fn load() -> Settings {
        let words = std::fs::read_to_string(folder().join("settings")).unwrap_or_default();
        let number = |name: &str| words.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('=')?.parse::<u64>().ok());
        let limit = number("limit").filter(|limit| LIMITS.contains(limit)).unwrap_or(30);
        let last = number("shown_free").zip(number("shown_at")).map(|(free, at)| Last { free, at });
        let finds = rules::read(&std::fs::read_to_string(folder().join("last scan")).unwrap_or_default());
        Settings { limit, last, finds }
    }

    pub fn sample() -> Settings {
        Settings { limit: 30, last: None, finds: HashMap::new() }
    }

    fn save(limit: u64, last: Option<Last>) {
        let shown = last.map(|last| format!("shown_free={}\nshown_at={}\n", last.free, last.at)).unwrap_or_default();
        write("settings", &format!("limit={limit}\n{shown}"));
    }
}

pub struct S {
    pub me: AppHandle<S>,
    pub ask: Option<Sender<()>>,
    pub tray: Option<Tray>,
    pub free: u64,
    pub total: u64,
    pub limit: u64,
    pub last: Option<Last>,
    pub finds: HashMap<PathBuf, Find>,
    pub rows: Vec<Row>,
    /// Ticks the person changed, by row.
    pub ticks: HashMap<String, bool>,
    pub scanning: bool,
    pub scanned: Option<Instant>,
    pub sure: bool,
    /// How many folders are done, out of how many.
    pub deleting: Option<(usize, usize)>,
    pub message: Option<String>,
    pub visible: bool,
    pub clicked: bool,
    pub at_login: bool,
}

impl S {
    pub fn new(settings: Settings, me: AppHandle<S>) -> S {
        let rows = rules::rows(&settings.finds);
        S {
            me,
            ask: None,
            tray: None,
            free: 0,
            total: 0,
            limit: settings.limit,
            last: settings.last,
            finds: settings.finds,
            rows,
            ticks: HashMap::new(),
            scanning: false,
            scanned: None,
            sure: false,
            deleting: None,
            message: None,
            visible: false,
            clicked: false,
            at_login: false,
        }
    }

    pub fn ticked(&self, row: &Row) -> bool {
        row.deletable && self.ticks.get(&row.key).copied().unwrap_or(row.ticked)
    }

    pub fn tick(&mut self, key: &str) {
        if let Some(row) = self.rows.iter().find(|row| row.key == key) {
            self.ticks.insert(key.to_owned(), !self.ticked(row));
            self.sure = false;
        }
    }

    pub fn chosen(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|row| self.ticked(row))
    }

    pub fn is_low(&self) -> bool {
        self.free < self.limit * GB
    }

    /// Takes the latest free space, and pops up if it is time to.
    pub fn space(&mut self, free: u64, total: u64) {
        (self.free, self.total) = (free, total);
        if let Some(tray) = &self.tray {
            tray.set_title(if self.is_low() { size(free) } else { String::new() });
            tray.set_tooltip(format!("{} free", size(free)));
        }
        if self.deleting.is_some() {
            return;
        }
        match alert::next(free, self.limit * GB, now(), self.last) {
            Next::Show(last) => {
                self.last = Some(last);
                Settings::save(self.limit, self.last);
                if !self.visible {
                    self.open(false);
                }
            }
            Next::Forget => {
                self.last = None;
                Settings::save(self.limit, None);
            }
            Next::Wait => {}
        }
    }

    pub fn toggle(&mut self) {
        if self.visible {
            self.closed();
            self.me.close();
        } else {
            self.open(true);
        }
    }

    pub fn open(&mut self, clicked: bool) {
        (self.visible, self.clicked, self.sure, self.message) = (true, clicked, false, None);
        self.at_login = rune::login_item_status().is_enabled();
        self.me.place(DisplayTarget::Primary, OverlayPlacement::Edge { edge: ScreenEdge::Top, margin: 34.0, align: Align::End, inset: 10.0 });
        if clicked { self.me.open() } else { self.me.show() }
        if let Some(ask) = &self.ask {
            let _ = ask.send(());
        }
        if self.scanned.is_none_or(|at| at.elapsed() > FRESH) {
            self.scan();
        }
    }

    pub fn closed(&mut self) {
        (self.visible, self.sure) = (false, false);
        self.ticks.clear();
    }

    /// Looks again in the background. New finds replace old ones as they come in.
    pub fn scan(&mut self) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        let me = self.me.clone();
        std::thread::spawn(move || {
            let seen = std::sync::Mutex::new(HashMap::new());
            rules::scan(&home(), |find| {
                seen.lock().unwrap().insert(find.path.clone(), find.clone());
                me.update(move |s, _| {
                    s.finds.insert(find.path.clone(), find);
                    s.rows = rules::rows(&s.finds);
                });
            });
            let seen = seen.into_inner().unwrap();
            write("last scan", &rules::save(&seen));
            me.update(move |s, _| {
                (s.finds, s.scanning, s.scanned) = (seen, false, Some(Instant::now()));
                // Whatever was deleted while it looked is gone all the same.
                s.finds.retain(|path, _| path.symlink_metadata().is_ok());
                s.rows = rules::rows(&s.finds);
            });
        });
    }

    pub fn delete(&mut self) {
        let paths: Vec<PathBuf> = self.chosen().flat_map(|row| row.paths.clone()).collect();
        if paths.is_empty() || self.deleting.is_some() {
            return;
        }
        (self.sure, self.message, self.deleting) = (false, None, Some((0, paths.len())));
        let me = self.me.clone();
        std::thread::spawn(move || {
            let before = disk::free(&home()).map_or(0, |(free, _)| free);
            let (all, next, failed) = (paths.len(), std::sync::atomic::AtomicUsize::new(0), std::sync::Mutex::new(Vec::new()));
            std::thread::scope(|scope| {
                for _ in 0..4 {
                    scope.spawn(|| {
                        while let Some(path) = paths.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                            if let Err(error) = rules::delete(&home(), path) {
                                eprintln!("{}: {error}", path.display());
                                failed.lock().unwrap().push(path.clone());
                            }
                            let gone = path.symlink_metadata().is_err();
                            let path = path.clone();
                            me.update(move |s, _| {
                                if gone {
                                    s.finds.remove(&path);
                                    s.rows = rules::rows(&s.finds);
                                }
                                s.deleting = s.deleting.map(|(done, all)| (done + 1, all));
                            });
                        }
                    });
                }
            });
            let failed = failed.into_inner().unwrap();
            let after = disk::free(&home());
            me.update(move |s, _| {
                s.deleting = None;
                s.ticks.clear();
                write("last scan", &rules::save(&s.finds));
                if let Ok((free, total)) = after {
                    let freed = size(free.saturating_sub(before));
                    s.message = Some(match failed.len() {
                        0 => format!("Freed {freed}."),
                        some => format!("Freed {freed}. {some} of {all} folders couldn't be deleted. An app may be using them."),
                    });
                    s.space(free, total);
                }
            });
        });
    }

    pub fn set_limit(&mut self, limit: u64) {
        (self.limit, self.last) = (limit, None);
        // Raising it above what is free is a choice, not a new shortage.
        if self.is_low() {
            self.last = Some(Last { free: self.free, at: now() });
        }
        Settings::save(self.limit, self.last);
        self.space(self.free, self.total);
    }

    pub fn set_at_login(&mut self) {
        match rune::set_login_item(!self.at_login) {
            Ok(status) => self.at_login = status.is_enabled(),
            Err(_) => self.message = Some("macOS didn't allow that. Move Headroom to Applications and try again.".into()),
        }
    }
}

/// Reads the free space twice a minute, and at once when asked.
pub fn watch(me: AppHandle<S>) -> Sender<()> {
    let (ask, asked) = channel();
    std::thread::spawn(move || {
        let mut last = 0;
        loop {
            let now = match asked.recv_timeout(LOOK_EVERY) {
                Ok(()) => true,
                Err(RecvTimeoutError::Timeout) => false,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let Ok((free, total)) = disk::free(&home()) else { continue };
            // Small changes don't wake the window.
            if now || free / (GB / 10) != last {
                last = free / (GB / 10);
                me.update(move |s, _| s.space(free, total));
            }
        }
    });
    ask
}

pub fn size(bytes: u64) -> String {
    match bytes {
        GB.. => {
            let tenths = bytes / (GB / 10);
            if tenths >= 100 || tenths.is_multiple_of(10) { format!("{} GB", tenths / 10) } else { format!("{}.{} GB", tenths / 10, tenths % 10) }
        }
        _ => format!("{} MB", bytes / 1_000_000),
    }
}

/// `headroom report`: the same list in a terminal. It deletes nothing.
pub fn report() {
    let begun = Instant::now();
    let finds = std::sync::Mutex::new(HashMap::new());
    rules::scan(&home(), |find| {
        finds.lock().unwrap().insert(find.path.clone(), find);
    });
    let rows = rules::rows(&finds.into_inner().unwrap());
    for deletable in [true, false] {
        println!("{}", if deletable { "Safe to delete" } else { "\nLook first" });
        for row in rows.iter().filter(|row| row.deletable == deletable) {
            println!("{:>8}  {} {}. {}", size(row.bytes), if row.ticked { "✓" } else { " " }, row.name, row.note);
        }
    }
    if let Ok((free, _)) = disk::free(&home()) {
        println!("\n{} free. Looked in {:.1} s.", size(free), begun.elapsed().as_secs_f64());
    }
}
