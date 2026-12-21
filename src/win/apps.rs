//! The installed apps, as the Start menu lists them, with their icons.

use std::collections::HashMap;
use std::sync::Arc;

use windows::Win32::Foundation::{PROPERTYKEY, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;
use windows::core::{GUID, Interface, PWSTR, Result};

use crate::app::model::{AppEntry, Image};

/// Where a desktop shortcut points.
const TARGET_PATH: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xB9B4B3FC_2B51_4A42_B5D8_324146AFCF25),
    pid: 2,
};

/// Takes over a string the shell allocated.
fn take(text: Result<PWSTR>) -> Option<String> {
    let text = text.ok()?;
    // SAFETY: the shell returned a terminated string that is ours to free.
    unsafe {
        let owned = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const _));
        owned
    }
}

/// Blends each colour with its transparency, as drawing expects. The shell
/// mostly returns them unblended, which leaves bright, ragged edges. A picture
/// already blended has no colour above its alpha, and is left alone.
fn blend_alpha(pixels: &mut [u8]) {
    if pixels.chunks(4).all(|p| p[..3].iter().all(|&c| c <= p[3])) {
        return;
    }
    for p in pixels.chunks_mut(4) {
        let alpha = u16::from(p[3]);
        for colour in &mut p[..3] {
            *colour = ((u16::from(*colour) * alpha + 127) / 255) as u8;
        }
    }
}

/// The pixels of a shell icon, as premultiplied BGRA.
fn pixels_of(bitmap: HBITMAP) -> Option<Image> {
    let mut details = BITMAP::default();
    // SAFETY: `details` is the structure GetObjectW fills for a bitmap.
    let read = unsafe {
        GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&raw mut details).cast()),
        )
    };
    let (width, height) = (details.bmWidth, details.bmHeight.abs());
    if read == 0 || !(1..=256).contains(&width) || !(1..=256).contains(&height) {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    // SAFETY: `pixels` has room for the rows and format `info` asks for.
    let rows = unsafe {
        let dc = CreateCompatibleDC(None);
        let rows = GetDIBits(
            dc,
            bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        rows
    };
    if rows != height {
        return None;
    }
    // Icons without an alpha channel come back fully transparent.
    if pixels.chunks(4).all(|p| p[3] == 0) {
        pixels.chunks_mut(4).for_each(|p| p[3] = 255);
    }
    blend_alpha(&mut pixels);
    Some(Image::new(width as u32, height as u32, pixels))
}

fn icon_of(item: &IShellItem, size: u32) -> Option<Image> {
    let factory: IShellItemImageFactory = item.cast().ok()?;
    // Asked for at the size it is drawn: asking for anything over 48 makes the
    // shell hold some 40 MB more, for no sharper a result.
    let size = SIZE {
        cx: size as i32,
        cy: size as i32,
    };
    // SAFETY: the returned bitmap is ours and is deleted after reading.
    unsafe {
        let bitmap = factory.GetImage(size, SIIGBF_ICONONLY).ok()?;
        let image = pixels_of(bitmap);
        let _ = DeleteObject(bitmap.into());
        image
    }
}

/// Icons already read, by app id and size.
pub type Icons = HashMap<(String, u32), Option<Arc<Image>>>;

/// Reads the Start menu. `publish` gets the list as soon as the names are
/// known, and again once the icons not seen before have been read.
pub fn scan(
    icons: &mut Icons,
    icon_size: u32,
    publish: &mut dyn FnMut(Vec<AppEntry>),
) -> Result<()> {
    // SAFETY: COM is initialised on this thread; every out value is checked.
    let items: IEnumShellItems = unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        folder.BindToHandler(None, &BHID_EnumItems)?
    };
    let mut apps = Vec::new();
    loop {
        let mut next = [None];
        let mut fetched = 0;
        // SAFETY: `next` has room for the one item asked for.
        unsafe { items.Next(&mut next, Some(&mut fetched))? };
        let Some(item) = next[0].take().filter(|_| fetched == 1) else {
            break;
        };
        // SAFETY: `item` is a live shell item.
        let (name, id) = unsafe {
            (
                take(item.GetDisplayName(SIGDN_NORMALDISPLAY)),
                take(item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING)),
            )
        };
        let (Some(name), Some(id)) = (name, id) else {
            continue;
        };
        let path = item
            .cast::<IShellItem2>()
            .ok()
            // SAFETY: `item` is live and the key is a complete PROPERTYKEY.
            .and_then(|item| take(unsafe { item.GetString(&TARGET_PATH) }))
            .filter(|p| p.contains('\\'));
        // The program's own name also finds it: "cmd", "regedit".
        let keywords = path
            .as_ref()
            .and_then(|p| std::path::Path::new(p).file_stem())
            .map(|stem| stem.to_string_lossy().to_lowercase())
            .into_iter()
            .collect();
        let icon = icons.get(&(id.clone(), icon_size)).cloned().flatten();
        let app = AppEntry {
            id,
            name,
            detail: String::new(),
            keywords,
            path,
            icon,
        };
        apps.push((app, item));
    }
    apps.sort_by_cached_key(|(app, _)| app.name.to_lowercase());
    let unread = |icons: &Icons, app: &AppEntry| !icons.contains_key(&(app.id.clone(), icon_size));
    let waiting = apps.iter().any(|(app, _)| unread(icons, app));
    publish(apps.iter().map(|(app, _)| app.clone()).collect());
    if waiting {
        for (app, item) in &mut apps {
            app.icon = icons
                .entry((app.id.clone(), icon_size))
                .or_insert_with(|| icon_of(item, icon_size).map(Arc::new))
                .clone();
        }
        publish(apps.into_iter().map(|(app, _)| app).collect());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_blended_once() {
        let mut edge = [79, 162, 48, 58];
        blend_alpha(&mut edge);
        assert_eq!(edge, [18, 37, 11, 58]);
        blend_alpha(&mut edge);
        assert_eq!(edge, [18, 37, 11, 58]);
    }
}
