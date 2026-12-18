//! The app's icon in the Dock: the default (the bundle's own, from `assets/AppIcon.icon`)
//! or one of the alternates picked in Settings › Appearance. An alternate is the Dock icon
//! while Nimbra runs, and the Dock tile plug-in (macos/DockTile) keeps it there while it is
//! closed; Finder shows the bundle's own (changing that would mean writing into the signed
//! app). The choice is kept next to the window's frame and put back at launch.
//!
//! The alternates are designed in Figma (🎨 Brand · App icon › Alternate app icons). Each
//! is a picture from there, rendered through Icon Composer to a 512 px PNG with the Dock's
//! margin, `assets/app-icons/<key>.png`, by `scripts/app-icons.py`.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};

/// An icon to choose: its key (kept in `app-icon.json`, and naming its message
/// `settings-app-icon-<key>`, its name in Settings) and its picture for the Dock (none for
/// the default, the bundle's own), which Settings shows too.
pub struct Choice {
    pub key: &'static str,
    png: Option<&'static [u8]>,
}

macro_rules! alternate {
    ($key:literal) => {
        Choice {
            key: $key,
            png: Some(include_bytes!(concat!(
                "../assets/app-icons/",
                $key,
                ".png"
            ))),
        }
    };
}

/// Every icon, the default first, in the order Settings shows them.
pub const CHOICES: [Choice; 15] = [
    Choice {
        key: DEFAULT,
        png: None,
    },
    alternate!("daybreak"),
    alternate!("borealis"),
    alternate!("ember"),
    alternate!("tide"),
    alternate!("graphite"),
    alternate!("paper"),
    alternate!("full-moon"),
    alternate!("synthwave"),
    alternate!("sakura"),
    alternate!("spectrum"),
    alternate!("luxe"),
    alternate!("blue-moon"),
    alternate!("lunar-tide"),
    alternate!("starlight"),
];

pub const DEFAULT: &str = "nimbra";

/// The size Settings shows an icon at, in points.
pub const THUMB: f32 = 64.;

/// The default icon in each appearance, as the alternates are made (`scripts/app-icons.py`).
const DEFAULT_LIGHT: &[u8] = include_bytes!("../assets/app-icons/nimbra.png");
const DEFAULT_DARK: &[u8] = include_bytes!("../assets/app-icons/nimbra-dark.png");

/// Thumbnails by icon, appearance (the default's) and pixels.
type Thumbs = std::collections::HashMap<(&'static str, bool, u32), Arc<gpui::Image>>;

/// Thumbnails made so far (`make_thumbnails`).
static THUMBS: LazyLock<Mutex<Thumbs>> = LazyLock::new(Default::default);

impl Choice {
    /// What Settings shows, `pixels` wide: the default in the appearance in use (`dark`), as
    /// the Dock does. `None` until `make_thumbnails` has made it.
    pub fn thumbnail(&self, dark: bool, pixels: u32) -> Option<Arc<gpui::Image>> {
        let thumbs = THUMBS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        thumbs.get(&self.thumb_key(dark, pixels)).cloned()
    }

    fn thumb_key(&self, dark: bool, pixels: u32) -> (&'static str, bool, u32) {
        (self.key, dark && self.png.is_none(), pixels.clamp(16, 512))
    }
}

/// Makes every icon's thumbnail `pixels` wide that isn't made yet, from its 512 px picture
/// at exactly the pixels it is drawn at: the GPU draws a picture shrunk or grown with jagged
/// or soft edges. Blocking (a few tens of milliseconds): call it off the main thread.
pub fn make_thumbnails(dark: bool, pixels: u32) {
    for choice in &CHOICES {
        let key = choice.thumb_key(dark, pixels);
        let made = THUMBS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(&key);
        if made {
            continue;
        }
        let source = match choice.png {
            Some(png) => png,
            None if key.1 => DEFAULT_DARK,
            None => DEFAULT_LIGHT,
        };
        let image = Arc::new(gpui::Image::from_bytes(
            gpui::ImageFormat::Png,
            shrunk(source, key.2).unwrap_or_else(|| source.to_vec()),
        ));
        THUMBS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key, image);
    }
}

/// `png` as a PNG `pixels` wide, smoothed (Lanczos), or `None` if it can't be read.
fn shrunk(png: &[u8], pixels: u32) -> Option<Vec<u8>> {
    let picture = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?;
    let small = picture.resize_exact(pixels, pixels, image::imageops::FilterType::Lanczos3);
    let mut out = Vec::new();
    small
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .ok()?;
    Some(out)
}

thread_local! {
    /// The icon in use (main thread).
    static CURRENT: Cell<&'static str> = const { Cell::new(DEFAULT) };
}

/// The key of the icon in use.
pub fn current() -> &'static str {
    CURRENT.with(Cell::get)
}

/// At launch: the kept choice goes back on the Dock. Main thread.
pub fn restore() {
    if let Some(choice) = load().and_then(|key| find(&key)) {
        CURRENT.with(|current| current.set(choice.key));
        show(choice);
        // For the Dock tile plug-in, also when the choice was kept before it came.
        tell_dock(choice.key);
    }
}

/// Picked in Settings: shown in the Dock at once, and kept. Main thread.
pub fn choose(key: &str) {
    let Some(choice) = find(key) else {
        return;
    };
    if current() == choice.key {
        return;
    }
    CURRENT.with(|current| current.set(choice.key));
    show(choice);
    tell_dock(choice.key);
    if crate::window_frame::kept() {
        SAVING.set(choice.key);
        std::thread::spawn(save);
    }
}

/// The Dock tile plug-in (macos/DockTile) keeps the icon on the Dock while Nimbra is
/// closed: it reads the choice from the app's preferences (`DockIcon`) and shows it again
/// when told it changed. Only for a kept choice: sample mail and screenshots change nothing.
#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
fn tell_dock(key: &str) {
    use objc::runtime::{BOOL, Object, YES};
    use objc::{class, msg_send, sel, sel_impl};
    if !crate::window_frame::kept() {
        return;
    }
    // SAFETY: main thread. The strings are made here and autoreleased; the defaults and the
    // notification centre are the shared ones, checked for nil before use.
    unsafe {
        let string = |text: &str| -> *mut Object {
            let text = std::ffi::CString::new(text).unwrap_or_default();
            msg_send![class!(NSString), stringWithUTF8String: text.as_ptr()]
        };
        let defaults: *mut Object = msg_send![class!(NSUserDefaults), standardUserDefaults];
        if !defaults.is_null() {
            let _: () = msg_send![defaults, setObject: string(key) forKey: string("DockIcon")];
            let _: BOOL = msg_send![defaults, synchronize];
        }
        let center: *mut Object = msg_send![class!(NSDistributedNotificationCenter), defaultCenter];
        if !center.is_null() {
            let nil: *mut Object = std::ptr::null_mut();
            let _: () = msg_send![center,
                postNotificationName: string("com.riangle.nimbra.DockIconChanged")
                object: nil
                userInfo: nil
                deliverImmediately: YES];
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn tell_dock(_: &str) {}

fn find(key: &str) -> Option<&'static Choice> {
    CHOICES.iter().find(|choice| choice.key == key)
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
fn show(choice: &Choice) {
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};
    // SAFETY: main thread. The NSData copies the bytes; the NSImage made from it is handed
    // to NSApp, which keeps it, and released here. Nil puts the bundle's own icon back.
    unsafe {
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return;
        }
        let image: *mut Object = match choice.png {
            Some(png) => {
                let data: *mut Object =
                    msg_send![class!(NSData), dataWithBytes: png.as_ptr() length: png.len()];
                let image: *mut Object = msg_send![class!(NSImage), alloc];
                msg_send![image, initWithData: data]
            }
            None => std::ptr::null_mut(),
        };
        if choice.png.is_some() && image.is_null() {
            return;
        }
        let _: () = msg_send![app, setApplicationIconImage: image];
        if !image.is_null() {
            let _: () = msg_send![image, release];
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn show(_: &Choice) {}

fn path() -> Option<PathBuf> {
    crate::folders::data_file("app-icon.json")
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Kept {
    icon: String,
}

fn load() -> Option<String> {
    if !crate::window_frame::kept() {
        return None;
    }
    let bytes = std::fs::read(path()?).ok()?;
    serde_json::from_slice::<Kept>(&bytes)
        .ok()
        .map(|kept| kept.icon)
}

/// The choice to keep: the last pick wins, whichever save finishes last.
static SAVING: crate::folders::Latest<&'static str> = crate::folders::Latest::new();

/// Keeps the newest choice. Blocking: off the main thread.
fn save() {
    let Some(path) = path() else {
        return;
    };
    let written = SAVING.write(&path, |key| {
        serde_json::to_vec(&Kept {
            icon: key.to_string(),
        })
    });
    if written.is_err() {
        eprintln!("nimbra: could not save the app icon");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique_and_every_alternate_has_a_picture() {
        let mut keys: Vec<&str> = CHOICES.iter().map(|c| c.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), CHOICES.len());
        assert_eq!(CHOICES[0].key, DEFAULT);
        assert!(CHOICES[0].png.is_none());
        assert!(CHOICES[1..].iter().all(|c| c.png.is_some()));
    }

    #[test]
    fn every_icon_has_a_name_in_english() {
        for choice in &CHOICES {
            let key = format!("settings-app-icon-{}", choice.key);
            assert_ne!(crate::i18n::lookup(&key, None).as_ref(), key);
        }
    }

    #[test]
    fn thumbnails_are_made_at_the_pixels_they_are_drawn_at() {
        for source in CHOICES
            .iter()
            .filter_map(|c| c.png)
            .chain([DEFAULT_LIGHT, DEFAULT_DARK])
        {
            for pixels in [58, 64, 128, 160] {
                let png = shrunk(source, pixels).unwrap();
                let made = image::load_from_memory(&png).unwrap();
                assert_eq!((made.width(), made.height()), (pixels, pixels));
            }
        }
    }

    #[test]
    fn an_unknown_key_is_no_choice() {
        assert!(find("no-such-icon").is_none());
        assert_eq!(find("full-moon").map(|c| c.key), Some("full-moon"));
    }
}
