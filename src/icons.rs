use std::collections::HashSet;
use std::fs;
use std::io;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use windows::core::Interface;
use windows::Win32::{
    Foundation::SIZE,
    Graphics::Gdi::*,
    UI::Shell::{IShellItem, IShellItemImageFactory, SIIGBF_ICONONLY},
};

pub fn shell_icon(item: &IShellItem) -> Option<Vec<u8>> {
    unsafe {
        let factory: IShellItemImageFactory = item.cast().ok()?;
        let bitmap = factory
            .GetImage(SIZE { cx: 48, cy: 48 }, SIIGBF_ICONONLY)
            .ok()?;
        let result = bitmap_png(bitmap);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        result
    }
}

unsafe fn bitmap_png(bitmap: HBITMAP) -> Option<Vec<u8>> {
    let mut desc = BITMAP::default();
    if GetObjectW(
        HGDIOBJ(bitmap.0),
        size_of::<BITMAP>() as i32,
        Some((&mut desc as *mut BITMAP).cast()),
    ) == 0
    {
        return None;
    }
    let (w, h) = (desc.bmWidth, desc.bmHeight.abs());
    if !(1..=256).contains(&w) || !(1..=256).contains(&h) {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    let dc = GetDC(None);
    let rows = GetDIBits(
        dc,
        bitmap,
        0,
        h as u32,
        Some(pixels.as_mut_ptr().cast()),
        &mut info,
        DIB_RGB_COLORS,
    );
    ReleaseDC(None, dc);
    if rows != h {
        return None;
    }
    let opaque = pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        if opaque {
            pixel[3] = 255;
        } else if pixel[3] > 0 && pixel[3] < 255 {
            let alpha = pixel[3] as u16;
            for c in &mut pixel[..3] {
                *c = ((*c as u16 * 255 / alpha).min(255)) as u8;
            }
        }
    }
    let mut output = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut output, w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder
            .write_header()
            .ok()?
            .write_image_data(&pixels)
            .ok()?;
    }
    Some(output)
}

pub fn icon_key(app_id: &str) -> String {
    let mut hash: u128 = 0x6c62272e07bb014262b821756295c58d;
    for &byte in app_id.as_bytes() {
        hash ^= byte as u128;
        hash = hash.wrapping_mul(0x0000000001000000000000000000013b);
    }
    format!("{hash:032x}")
}

pub fn is_valid_icon_key(key: &str) -> bool {
    key.len() == 32 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn icon_url(key: &str, version: u64) -> String {
    if version == 0 {
        format!("/icon/{key}")
    } else {
        format!("/icon/{key}?v={version}")
    }
}

pub fn icon_file_path(icons_dir: &Path, key: &str) -> PathBuf {
    icons_dir.join(format!("{key}.png"))
}

pub fn fresh(location: &str, icon: &Path) -> bool {
    let source = Path::new(location);
    if !source.is_absolute() {
        return true;
    }
    let modified = |path: &Path| fs::metadata(path).ok()?.modified().ok();
    match (modified(source), modified(icon)) {
        (Some(app), Some(image)) => app <= image,
        _ => true,
    }
}

pub fn file_version(time: std::time::SystemTime) -> u64 {
    if !crate::runtime::OPTIONS.icon_version {
        return 0;
    }
    time.duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
}

pub fn available_keys(dir: &Path) -> std::collections::HashMap<String, u64> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let key = path.file_name()?.to_str()?.strip_suffix(".png")?;
            let meta = entry.metadata().ok()?;
            (is_valid_icon_key(key) && meta.is_file() && meta.len() > 0).then(|| {
                (
                    key.to_owned(),
                    meta.modified().map(file_version).unwrap_or(0),
                )
            })
        })
        .collect()
}

// A retiring generation must finish sweeping before a new scan can inspect or publish icons.
pub static ICON_IO: std::sync::RwLock<()> = std::sync::RwLock::new(());

pub fn write_icon(icons_dir: &Path, key: &str, bytes: &[u8], generation: u64) -> io::Result<()> {
    fs::create_dir_all(icons_dir)?;
    let tmp = icons_dir.join(format!("{key}.{}.{generation}.tmp", std::process::id()));
    let dest = icon_file_path(icons_dir, key);
    if let Err(error) = fs::write(&tmp, bytes).and_then(|()| fs::rename(&tmp, &dest)) {
        let _ = fs::remove_file(&tmp);
        return Err(error);
    }
    Ok(())
}

pub fn prune_icons(icons_dir: &Path, valid_keys: &HashSet<String>) {
    let Ok(entries) = fs::read_dir(icons_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(key) = path
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_suffix(".png"))
        else {
            continue;
        };
        if is_valid_icon_key(key) && !valid_keys.contains(key) {
            let _ = fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn validates_icon_keys_and_urls() {
        let key = icon_key("vscode-id");
        assert_eq!(key.len(), 32);
        assert!(is_valid_icon_key(&key));
        assert!(!is_valid_icon_key(&key.to_ascii_uppercase()));
        assert!(!is_valid_icon_key("short"));
        assert!(!is_valid_icon_key("../0123456789abcdef0123456789abc"));
        assert_eq!(icon_url(&key, 0), format!("/icon/{key}"));
        assert_eq!(icon_url(&key, 3), format!("/icon/{key}?v=3"));
    }

    #[test]
    fn writes_and_prunes_icon_files() -> io::Result<()> {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("flow-icons-{}-{timestamp}", std::process::id()));
        let keep_key = icon_key("keep");
        let drop_key = icon_key("drop");

        write_icon(&dir, &keep_key, b"png-a", 1)?;
        write_icon(&dir, &drop_key, b"png-b", 1)?;
        fs::write(dir.join("stale.1.tmp"), b"tmp")?;

        let valid = HashSet::from([keep_key.clone()]);
        prune_icons(&dir, &valid);

        assert!(icon_file_path(&dir, &keep_key).is_file());
        assert!(!icon_file_path(&dir, &drop_key).exists());
        assert!(dir.join("stale.1.tmp").exists());
        fs::remove_file(dir.join("stale.1.tmp"))?;

        fs::remove_file(icon_file_path(&dir, &keep_key))?;
        fs::remove_dir(dir)
    }
}
