//! What may be deleted, what is only pointed out, and why.
//!
//! Anything the app can delete is on a fixed list of things a tool makes again by itself. A folder in a
//! project also has to be next to the file that makes it, and git has to be ignoring it.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::SystemTime;

use crate::disk::{self, Kind};

/// Smaller finds are left out, to keep the list short.
pub const SMALLEST: u64 = 200_000_000;
const DEEPEST: usize = 9;
/// Projects left alone this many days are ticked.
const QUIET: u64 = 14;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Find {
    pub path: PathBuf,
    pub name: String,
    pub note: String,
    /// The app can delete it. Otherwise it only shows where it is.
    pub deletable: bool,
    /// Ticked when the popup opens.
    pub ticked: bool,
    pub bytes: u64,
    /// The project it belongs to, for the project folders.
    pub project: Option<Project>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub root: PathBuf,
    pub what: String,
    /// Days since someone worked there.
    pub idle: u64,
    /// It can hold something a person made, such as an APK.
    pub care: bool,
}

struct Known {
    path: &'static str,
    name: &'static str,
    note: &'static str,
    ticked: bool,
}

const fn known(path: &'static str, name: &'static str, note: &'static str, ticked: bool) -> Known {
    Known { path, name, note, ticked }
}

/// Folders in the home folder that tools fill again when they need them.
const CACHES: &[Known] = &[
    known("Library/Developer/Xcode/DerivedData", "Xcode build files", "The next build makes them again.", true),
    known(".gradle/caches", "Gradle downloads", "Downloaded again when needed.", true),
    known(".npm/_cacache", "npm downloads", "Downloaded again when needed.", true),
    known("Library/pnpm/store", "pnpm downloads", "Downloaded again when needed.", false),
    known(".cargo/registry", "Rust downloads", "Downloaded again when needed.", true),
    known("Library/Caches/org.swift.swiftpm", "Swift package downloads", "Downloaded again when needed.", true),
    known("Library/Caches/CocoaPods", "CocoaPods downloads", "Downloaded again when needed.", true),
    known("Library/Caches/Homebrew", "Homebrew downloads", "Downloaded again when needed.", true),
    known("Library/Caches/composer", "Composer downloads", "Downloaded again when needed.", true),
    known("Library/Caches/ReactNative", "React Native downloads", "Downloaded again when needed.", true),
    known("Library/Caches/node-gyp", "Node build headers", "Downloaded again when needed.", true),
    known("Library/Caches/electron", "Electron downloads", "Downloaded again when needed.", true),
    known("Library/Caches/electron-builder", "Electron build tools", "Downloaded again when needed.", true),
    known("Library/Caches/Google", "Chrome cache", "Quit Chrome before you delete it.", false),
];

/// Big things that hold work or data, so they are only pointed out.
const LOOK: &[Known] = &[
    known("Library/Developer/CoreSimulator/Devices", "iPhone simulators", "Remove unused ones in Xcode, under Devices and Simulators.", false),
    known("Library/Developer/Xcode/Archives", "App Store builds", "Remove old ones in Xcode, under Organizer.", false),
    known("Library/Containers/com.docker.docker", "Docker", "Holds databases too. Clean up inside Docker.", false),
    known(".android/avd", "Android emulators", "Remove unused ones in Android Studio, under Device Manager.", false),
    known("Library/Android/sdk", "Android SDK", "Remove old versions in Android Studio, under SDK Manager.", false),
    known(".Trash", "Trash", "Empty it in Finder.", false),
];

/// Folders whose own contents are listed one by one.
const LOOK_INSIDE: &[(&str, &str)] = &[
    ("Downloads", "In Downloads. Open it before you decide."),
    (".cache", "Kept by a command line tool. Some hold large models."),
    ("Movies", "In Movies. Open it before you decide."),
];

/// Home folders that never hold projects, or that macOS guards with a question.
const NOT_PROJECTS: &[&str] = &["Library", "Applications", "Music", "Pictures", "Movies", "Desktop", "Documents", "Downloads", "Public"];

struct Made {
    what: &'static str,
    /// Old ones are ticked. Off for folders that can hold something a person made.
    tickable: bool,
}

/// Whether `name` inside `parent` is made by a tool, going by the files beside it.
fn made(parent: &Path, name: &str) -> Option<Made> {
    let beside = |file: &str| parent.join(file).exists();
    let make = |what, tickable| Some(Made { what, tickable });
    match name {
        "node_modules" if beside("package.json") => make("packages", true),
        "target" if beside("Cargo.toml") => make("Rust build", true),
        "vendor" if beside("composer.json") => make("PHP packages", true),
        "Pods" if beside("Podfile") => make("iOS packages", true),
        ".next" if beside("package.json") => make("Next.js build", true),
        ".venv" if beside("pyproject.toml") || beside("requirements.txt") => make("Python packages", false),
        "build" if beside("build.gradle") || beside("build.gradle.kts") => make("Android build", false),
        "build" if beside("pubspec.yaml") => make("Flutter build", false),
        "build" if beside("Podfile") || has_xcode_project(parent) => make("iOS build", false),
        _ => None,
    }
}

fn has_xcode_project(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|entries| entries.flatten().any(|one| one.path().extension().is_some_and(|end| end == "xcodeproj")))
}

/// Git ignores the folder and keeps nothing in it. Without git, only the two names that are never anything else pass.
fn is_ignored(parent: &Path, name: &str) -> bool {
    let git = |args: &[&str]| {
        Command::new("/usr/bin/git").arg("-C").arg(parent).args(args).arg(name).stdin(Stdio::null()).stderr(Stdio::null()).output()
    };
    match git(&["check-ignore", "-q", "--"]).map(|output| output.status.code()) {
        Ok(Some(0)) => git(&["ls-files", "--"]).is_ok_and(|output| output.status.success() && output.stdout.is_empty()),
        Ok(Some(128)) => !parent.ancestors().any(|folder| folder.join(".git").exists()) && matches!(name, "node_modules" | "target"),
        _ => false,
    }
}

/// When someone last worked beside this folder: the newest file next to it, or git's own record.
fn last_used(parent: &Path, name: &str) -> Option<SystemTime> {
    let beside = std::fs::read_dir(parent).ok()?.flatten().filter(|one| one.file_name() != name).filter_map(|one| one.metadata().ok()?.modified().ok());
    let root = parent.ancestors().find(|folder| folder.join(".git").exists());
    let git = root.and_then(|root| std::fs::metadata(root.join(".git/index")).ok()?.modified().ok());
    beside.chain(git).max()
}

fn idle(when: Option<SystemTime>, now: SystemTime) -> u64 {
    when.map_or(0, |when| now.duration_since(when).unwrap_or_default().as_secs() / 86_400)
}

fn used(days: u64) -> String {
    match days {
        0 => "Used today".into(),
        1 => "Used yesterday".into(),
        2..=60 => format!("Not used for {days} days"),
        _ => format!("Not used for {} months", days / 30),
    }
}

/// Every made folder under the project folders, without going inside them.
fn project_folders(home: &Path) -> Vec<(PathBuf, String)> {
    let roots = std::fs::read_dir(home).into_iter().flatten().flatten().filter(|one| one.file_type().is_ok_and(|kind| kind.is_dir()));
    let roots = roots.filter(|one| one.file_name().to_str().is_some_and(|name| !name.starts_with('.') && !NOT_PROJECTS.contains(&name)));
    let found = Mutex::new(Vec::new());
    disk::spread(roots.map(|one| (one.path(), 1)).collect(), |(folder, depth): (PathBuf, usize), buffer, more| {
        for one in disk::list(&folder, buffer).unwrap_or_default() {
            let Some(name) = one.name.to_str().filter(|_| one.kind == Kind::Folder) else { continue };
            if made(&folder, name).is_some() {
                found.lock().unwrap().push((folder.clone(), name.to_owned()));
            } else if depth < DEEPEST && !matches!(name, ".git" | "node_modules" | "target" | "Pods") {
                more.push((folder.join(name), depth + 1));
            }
        }
    });
    found.into_inner().unwrap()
}

/// The project a folder is part of. Copies made under `.claude/worktrees` count as the project itself.
fn root(parent: &Path) -> PathBuf {
    let own = parent.ancestors().find(|folder| folder.file_name().is_some_and(|name| name == "worktrees") && folder.parent().is_some_and(|up| up.ends_with(".claude")));
    if let Some(project) = own.and_then(|folder| folder.parent()?.parent()) {
        return project.to_owned();
    }
    parent.ancestors().find(|folder| folder.join(".git").exists()).unwrap_or(parent).to_owned()
}

/// One row for each project, and one more for its folders that need care. Ticked ones come first, then the biggest.
pub fn rows(finds: &HashMap<PathBuf, Find>) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let mut projects: HashMap<(&Path, bool), Vec<&Find>> = HashMap::new();
    for find in finds.values() {
        match &find.project {
            Some(project) => projects.entry((&project.root, project.care)).or_default().push(find),
            None => rows.push(Row { key: find.path.clone().into_os_string().to_string_lossy().into_owned(), name: find.name.clone(), note: find.note.clone(), deletable: find.deletable, ticked: find.ticked, bytes: find.bytes, paths: vec![find.path.clone()], show: find.path.clone() }),
        }
    }
    for ((root, care), mut group) in projects {
        group.sort_by(|a, b| (b.bytes, &a.path).cmp(&(a.bytes, &b.path)));
        let parts = || group.iter().filter_map(|find| find.project.as_ref());
        let idle = parts().map(|part| part.idle).min().unwrap_or(0);
        let mut kinds: Vec<&str> = Vec::new();
        for part in parts() {
            if !kinds.contains(&part.what.as_str()) {
                kinds.push(&part.what);
            }
        }
        let kinds = match kinds.as_slice() {
            [first, second, _, ..] => format!("{first}, {second} and more"),
            some => some.join(" and "),
        };
        let kinds = format!("{}{}", kinds[..1].to_uppercase(), &kinds[1..]);
        let kinds = if group.len() > 1 { format!("{kinds} ({} folders)", group.len()) } else { kinds };
        let after = if care { ". Check for anything to keep" } else { "" };
        rows.push(Row {
            key: format!("{}|{care}", root.display()),
            name: root.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            note: format!("{}. {kinds}{after}.", used(idle)),
            deletable: true,
            ticked: idle >= QUIET && !care,
            bytes: group.iter().map(|find| find.bytes).sum(),
            paths: group.iter().map(|find| find.path.clone()).collect(),
            show: group[0].path.clone(),
        });
    }
    rows.sort_by(|a, b| (b.ticked, b.bytes, &a.key).cmp(&(a.ticked, a.bytes, &b.key)));
    rows
}

/// A line in the popup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: String,
    pub name: String,
    pub note: String,
    pub deletable: bool,
    pub ticked: bool,
    pub bytes: u64,
    pub paths: Vec<PathBuf>,
    pub show: PathBuf,
}

/// Looks through the home folder and hands over each find as soon as it is measured.
pub fn scan(home: &Path, tell: impl Fn(Find) + Sync) {
    let now = SystemTime::now();
    let mut finds = Vec::new();
    for one in CACHES.iter().chain(LOOK) {
        let deletable = CACHES.iter().any(|cache| cache.path == one.path);
        finds.push(Find { path: home.join(one.path), name: one.name.into(), note: one.note.into(), deletable, ticked: deletable && one.ticked, bytes: 0, project: None });
    }
    std::thread::scope(|scope| {
        // macOS may ask before these folders are read, so nothing else waits for the answer.
        for (folder, note) in LOOK_INSIDE {
            let tell = &tell;
            scope.spawn(move || {
                let inside: Vec<PathBuf> = std::fs::read_dir(home.join(folder)).into_iter().flatten().flatten().map(|one| one.path()).collect();
                disk::measure(&inside, |at, bytes| {
                    if bytes >= SMALLEST * 2 {
                        let name = inside[at].file_name().unwrap_or_default().to_string_lossy().into_owned();
                        tell(Find { path: inside[at].clone(), name, note: (*note).into(), deletable: false, ticked: false, bytes, project: None });
                    }
                });
            });
        }
        let tell = &tell;
        scope.spawn(move || {
            let paths: Vec<PathBuf> = finds.iter().map(|one| one.path.clone()).collect();
            disk::measure(&paths, |at, bytes| {
                if bytes >= SMALLEST {
                    tell(Find { bytes, ..finds[at].clone() });
                }
            });
        });
        let folders = project_folders(home);
        let paths: Vec<PathBuf> = folders.iter().map(|(parent, name)| parent.join(name)).collect();
        disk::measure(&paths, |at, bytes| {
            let (parent, name) = &folders[at];
            let Some(made) = made(parent, name).filter(|_| bytes >= SMALLEST && is_ignored(parent, name)) else { return };
            let idle = idle(last_used(parent, name), now);
            let project = Project { root: root(parent), what: made.what.into(), idle, care: !made.tickable };
            tell(Find { path: paths[at].clone(), name: String::new(), note: String::new(), deletable: true, ticked: false, bytes, project: Some(project) });
        });
    });
}

/// Checks again, right before deleting, that this is still something the app may delete.
pub fn may_delete(home: &Path, path: &Path) -> bool {
    let real = path.is_absolute()
        && std::fs::symlink_metadata(path).is_ok_and(|info| info.is_dir())
        && path.canonicalize().is_ok_and(|real| real == path)
        && path.starts_with(home);
    if !real {
        return false;
    }
    if CACHES.iter().any(|one| home.join(one.path) == path) {
        return true;
    }
    let (Some(parent), Some(name)) = (path.parent(), path.file_name().and_then(|name| name.to_str())) else { return false };
    made(parent, name).is_some() && is_ignored(parent, name)
}

/// Deletes one find for good. Links inside it are removed, never what they point to.
pub fn delete(home: &Path, path: &Path) -> io::Result<()> {
    if !may_delete(home, path) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "it has changed since the scan"));
    }
    std::fs::remove_dir_all(path)
}

/// Keeps the last scan, so the popup has something to show at once.
pub fn save(finds: &HashMap<PathBuf, Find>) -> String {
    let mut lines = String::new();
    for find in finds.values() {
        let (path, flags) = (find.path.to_string_lossy(), [find.deletable, find.ticked]);
        let project = find.project.as_ref().map(|one| (one.root.to_string_lossy(), one.what.as_str(), one.idle, one.care));
        let (root, what, idle, care) = project.unwrap_or_default();
        let line = [&*path, &find.name, &find.note, &flags[0].to_string(), &flags[1].to_string(), &find.bytes.to_string(), &*root, what, &idle.to_string(), &care.to_string()].join("\t");
        if !line.contains('\n') && line.matches('\t').count() == 9 {
            lines += &line;
            lines.push('\n');
        }
    }
    lines
}

pub fn read(lines: &str) -> HashMap<PathBuf, Find> {
    let line = |line: &str| {
        let part: Vec<&str> = line.split('\t').collect();
        let [path, name, note, deletable, ticked, bytes, root, what, idle, care] = part[..] else { return None };
        let project = (!root.is_empty()).then(|| Some(Project { root: root.into(), what: what.into(), idle: idle.parse().ok()?, care: care == "true" }));
        let project = match project {
            Some(None) => return None,
            Some(some) => some,
            None => None,
        };
        Some((path.into(), Find { path: path.into(), name: name.into(), note: note.into(), deletable: deletable == "true", ticked: ticked == "true", bytes: bytes.parse().ok()?, project }))
    };
    lines.lines().filter_map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(path: &str, idle: u64, care: bool, bytes: u64) -> (PathBuf, Find) {
        let project = Project { root: "/h/work/shop".into(), what: "packages".into(), idle, care };
        (path.into(), Find { path: path.into(), name: String::new(), note: String::new(), deletable: true, ticked: false, bytes, project: Some(project) })
    }

    #[test]
    fn a_project_is_ticked_only_when_all_of_it_is_old() {
        let old = rows(&HashMap::from([part("/a", 20, false, 5), part("/b", 30, false, 7)]));
        assert_eq!((old.len(), old[0].ticked, old[0].bytes, old[0].paths.len()), (1, true, 12, 2));
        let mixed = rows(&HashMap::from([part("/a", 20, false, 5), part("/b", 1, false, 7)]));
        assert!(!mixed[0].ticked);
    }

    #[test]
    fn folders_that_need_care_are_apart_and_never_ticked() {
        let rows = rows(&HashMap::from([part("/a", 90, false, 5), part("/b", 90, true, 7)]));
        assert_eq!(rows.iter().map(|row| (row.ticked, row.bytes)).collect::<Vec<_>>(), [(true, 5), (false, 7)]);
    }

    #[test]
    fn a_saved_scan_reads_back() {
        let plain = Find { path: "/c".into(), name: "Docker".into(), note: "Look".into(), deletable: false, ticked: false, bytes: 9, project: None };
        let finds = HashMap::from([part("/a", 20, true, 5), (plain.path.clone(), plain)]);
        assert_eq!(read(&save(&finds)), finds);
        assert!(read("broken\nline\t1").is_empty());
    }

    #[test]
    fn copies_of_a_project_belong_to_it() {
        assert_eq!(root(Path::new("/h/work/shop/.claude/worktrees/new-idea/app")), Path::new("/h/work/shop"));
    }
}
