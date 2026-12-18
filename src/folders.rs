//! Where the app keeps its files on each system: Application Support and Caches on a Mac,
//! `%APPDATA%` and `%LOCALAPPDATA%` on Windows, the XDG folders elsewhere. The engine is
//! told the same folders when the app starts (`install`), so everything Nimbra writes is
//! in one place.

use std::path::PathBuf;

/// The tests' own folders, made once a run, with `data` and `cache` in them; the engine is
/// told them too, and keeps its secrets in a keychain in memory (`nimbra_core::testing`).
/// No test reads or writes the user's settings, mail, pictures or keychain.
#[cfg(test)]
pub fn sandbox() -> &'static std::path::Path {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("nimbra-tests-{}", std::process::id()));
        let (data, cache) = (dir.join("data"), dir.join("cache"));
        std::fs::create_dir_all(&data).expect("the tests' data folder");
        std::fs::create_dir_all(&cache).expect("the tests' cache folder");
        nimbra_core::paths::set(&data, &cache).expect("the engine's folders, for the tests");
        nimbra_core::testing::keychain_in_memory();
        dir
    })
}

/// The folder for settings and the encrypted stores.
pub fn data() -> Option<PathBuf> {
    #[cfg(test)]
    return Some(sandbox().join("data"));
    #[cfg(all(not(test), target_os = "macos"))]
    return home().map(|home| home.join("Library/Application Support/Nimbra"));
    #[cfg(all(not(test), target_os = "windows"))]
    return std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("Nimbra"));
    #[cfg(all(not(test), not(any(target_os = "macos", target_os = "windows"))))]
    return xdg("XDG_DATA_HOME", ".local/share");
}

/// The folder for what can be downloaded again (updates, pictures).
pub fn cache() -> Option<PathBuf> {
    #[cfg(test)]
    return Some(sandbox().join("cache"));
    #[cfg(all(not(test), target_os = "macos"))]
    return home().map(|home| home.join("Library/Caches/Nimbra"));
    #[cfg(all(not(test), target_os = "windows"))]
    return std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Nimbra/Cache"));
    #[cfg(all(not(test), not(any(target_os = "macos", target_os = "windows"))))]
    return xdg("XDG_CACHE_HOME", ".cache");
}

/// The folder for the debug log (`logging::keep_in_file`): Logs on a Mac, the cache
/// folder elsewhere.
pub fn logs() -> Option<PathBuf> {
    #[cfg(all(not(test), target_os = "macos"))]
    return home().map(|home| home.join("Library/Logs/Nimbra"));
    #[cfg(any(test, not(target_os = "macos")))]
    return cache();
}

/// A file of the app's own, in `data()`.
pub fn data_file(name: &str) -> Option<PathBuf> {
    data().map(|dir| dir.join(name))
}

/// Writes `bytes` to `path` whole or not at all: into `<path>.partial`, then renamed over
/// it, its folder made first. Blocking: call it off the main thread.
pub fn write_whole(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    // One write at a time: two at once into the same `.partial` would mix.
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = WRITING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut partial = path.as_os_str().to_owned();
    partial.push(".partial");
    path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
    std::fs::write(&partial, bytes)?;
    std::fs::rename(&partial, path)
}

/// A setting saved off the main thread, so the last change is the one on disk: each change
/// is set here in the order it is made (`set`, on the caller's thread), and each save
/// writes the newest one there when it runs (`write`). Saves that finish out of order then
/// still leave the newest value, where writing the value each save was started with would
/// leave whichever finished last.
pub struct Latest<T> {
    value: std::sync::Mutex<Option<T>>,
    writing: std::sync::Mutex<()>,
}

impl<T: Clone> Latest<T> {
    pub const fn new() -> Self {
        Latest {
            value: std::sync::Mutex::new(None),
            writing: std::sync::Mutex::new(()),
        }
    }

    /// The change just made: what the next `write` saves.
    pub fn set(&self, value: T) {
        *self
            .value
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(value);
    }

    /// Writes the newest value to `path` (as `encode` makes it), whole; nothing when none
    /// was set. Blocking: call it off the main thread.
    pub fn write(
        &self,
        path: &std::path::Path,
        encode: impl FnOnce(&T) -> serde_json::Result<Vec<u8>>,
    ) -> std::io::Result<()> {
        let _one = self
            .writing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let newest = self
            .value
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let Some(newest) = newest else {
            return Ok(());
        };
        let bytes = encode(&newest).map_err(std::io::Error::other)?;
        write_whole(path, &bytes)
    }
}

/// Where saved attachments go: the user's Downloads folder.
pub fn downloads() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    #[cfg(not(target_os = "windows"))]
    let home = home();
    home.map(|home| home.join("Downloads"))
}

/// Tells the engine the same folders, off a Mac (on a Mac it already uses them), and to
/// remember Gmail's slow-downs there over a relaunch.
pub fn install() {
    nimbra_core::quota::keep_slow_downs();
    #[cfg(not(target_os = "macos"))]
    if let (Some(data), Some(cache)) = (data(), cache())
        && let Err(error) = nimbra_core::paths::set(&data, &cache)
    {
        eprintln!("nimbra: {error:#}");
    }
}

#[cfg(not(target_os = "windows"))]
fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

#[cfg(all(not(test), not(any(target_os = "macos", target_os = "windows"))))]
fn xdg(variable: &str, fallback: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .or_else(|| home().map(|home| home.join(fallback)))
        .map(|dir| dir.join("nimbra"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_file_is_written_whole_in_its_new_folder_and_written_over_again() {
        let path = super::data_file("written-whole/one.json").expect("the tests' data folder");
        super::write_whole(&path, b"first").expect("written");
        super::write_whole(&path, b"second").expect("written over");
        assert_eq!(std::fs::read(&path).expect("read back"), b"second");
        assert!(
            !path.with_extension("json.partial").exists(),
            "nothing left half written"
        );
    }

    #[test]
    fn a_save_that_runs_late_still_writes_the_last_change() {
        let path = super::data_file("latest/one.json").expect("the tests' data folder");
        let latest = super::Latest::new();
        let encode = |v: &&str| Ok(v.as_bytes().to_vec());
        latest.set("first");
        latest.set("second");
        // The save started for the second change runs first...
        latest.write(&path, encode).expect("written");
        // ...and the one started for the first change runs after it.
        latest.write(&path, encode).expect("written");
        assert_eq!(std::fs::read(&path).expect("read back"), b"second");
    }

    #[test]
    fn a_save_held_up_with_an_older_change_does_not_write_over_a_newer_one() {
        use std::sync::mpsc::channel;
        static LATEST: super::Latest<&str> = super::Latest::new();
        let path = super::data_file("latest/two.json").expect("the tests' data folder");
        LATEST.set("first");
        let (reading, read) = channel();
        let (release, released) = channel::<()>();
        let older = {
            let path = path.clone();
            std::thread::spawn(move || {
                LATEST.write(&path, move |v| {
                    reading.send(()).unwrap();
                    released.recv().unwrap();
                    Ok(v.as_bytes().to_vec())
                })
            })
        };
        // The older save has the first change in hand when the second is made and saved.
        read.recv().unwrap();
        LATEST.set("second");
        let newer = {
            let path = path.clone();
            std::thread::spawn(move || LATEST.write(&path, |v| Ok(v.as_bytes().to_vec())))
        };
        std::thread::sleep(std::time::Duration::from_millis(50));
        release.send(()).unwrap();
        older.join().unwrap().expect("written");
        newer.join().unwrap().expect("written");
        assert_eq!(std::fs::read(&path).expect("read back"), b"second");
    }
}
