use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use headroom::{disk, rules};

struct Home(PathBuf);

impl Home {
    fn new() -> Home {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!("headroom-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(&path).unwrap();
        Home(path.canonicalize().unwrap())
    }

    fn file(&self, path: &str, bytes: usize) -> PathBuf {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![7; bytes]).unwrap();
        path
    }

    fn git(&self, folder: &str, args: &[&str]) {
        let done = Command::new("git").arg("-C").arg(self.0.join(folder)).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    }

    /// A project whose `node_modules` git ignores.
    fn project(&self) -> PathBuf {
        self.file("work/shop/package.json", 2);
        let kept = self.file("work/shop/node_modules/a/index.js", 10);
        fs::write(self.0.join("work/shop/.gitignore"), "node_modules\n").unwrap();
        self.git("work/shop", &["init", "-q"]);
        kept.parent().unwrap().parent().unwrap().to_owned()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn size(path: &Path) -> u64 {
    let total = Mutex::new(0);
    disk::measure(&[path.to_owned()], |_, bytes| *total.lock().unwrap() = bytes);
    total.into_inner().unwrap()
}

fn du(path: &Path) -> u64 {
    let out = Command::new("du").arg("-sk").arg(path).output().unwrap();
    String::from_utf8(out.stdout).unwrap().split_whitespace().next().unwrap().parse::<u64>().unwrap() * 1024
}

#[test]
fn deletes_an_ignored_project_folder() {
    let home = Home::new();
    let modules = home.project();
    rules::delete(&home.0, &modules).unwrap();
    assert!(!modules.exists() && home.0.join("work/shop/package.json").exists());
}

#[test]
fn keeps_a_folder_git_tracks() {
    let home = Home::new();
    let modules = home.project();
    home.git("work/shop", &["add", "-f", "node_modules/a/index.js"]);
    assert!(rules::delete(&home.0, &modules).is_err() && modules.exists());
}

#[test]
fn keeps_a_folder_git_does_not_ignore() {
    let home = Home::new();
    let modules = home.project();
    fs::write(home.0.join("work/shop/.gitignore"), "").unwrap();
    assert!(rules::delete(&home.0, &modules).is_err() && modules.exists());
}

#[test]
fn keeps_a_folder_with_the_right_name_in_the_wrong_place() {
    let home = Home::new();
    let target = home.file("work/photos/target/me.jpg", 10).parent().unwrap().to_owned();
    assert!(rules::delete(&home.0, &target).is_err() && target.exists());
}

#[test]
fn a_php_vendor_folder_outside_git_is_kept() {
    let home = Home::new();
    home.file("work/site/composer.json", 2);
    let vendor = home.file("work/site/vendor/a.php", 10).parent().unwrap().to_owned();
    assert!(rules::delete(&home.0, &vendor).is_err() && vendor.exists());
}

#[test]
fn keeps_everything_else() {
    let home = Home::new();
    home.project();
    for path in ["", "work", "work/shop", "Documents/a.txt", "Library", "Library/Containers/com.docker.docker/x"] {
        let path = if path.contains('.') { home.file(path, 1) } else { home.0.join(path) };
        assert!(rules::delete(&home.0, &path).is_err(), "{}", path.display());
    }
    assert!(!rules::may_delete(&home.0, Path::new("/System")));
    assert!(!rules::may_delete(&home.0, &home.0.join("work/shop/node_modules/../../shop")));
}

#[test]
fn never_follows_a_link() {
    let home = Home::new();
    let precious = home.file("Documents/book.txt", 10);
    let modules = home.project();
    std::os::unix::fs::symlink(home.0.join("Documents"), modules.join("link")).unwrap();
    rules::delete(&home.0, &modules).unwrap();
    assert!(precious.exists());

    fs::create_dir_all(home.0.join("Library/Developer/Xcode")).unwrap();
    let cache = home.0.join("Library/Developer/Xcode/DerivedData");
    std::os::unix::fs::symlink(home.0.join("Documents"), &cache).unwrap();
    assert!(rules::delete(&home.0, &cache).is_err() && precious.exists());
}

#[test]
fn measures_what_du_measures() {
    let home = Home::new();
    for at in 0..700 {
        home.file(&format!("big/{}/file-with-a-longish-name-{at}", at % 9), at * 37);
    }
    fs::hard_link(home.0.join("big/1/file-with-a-longish-name-694"), home.0.join("big/again")).unwrap();
    std::os::unix::fs::symlink("/usr", home.0.join("big/link")).unwrap();
    assert_eq!(size(&home.0.join("big")), du(&home.0.join("big")));
    assert_eq!(size(&home.0.join("nothing")), 0);
}
