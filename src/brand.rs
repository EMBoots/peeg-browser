//! `engine\peeg.exe`: a copy of the engine's firefox.exe with Peeg's name and icon in it, so Task
//! Manager, the volume mixer and the like say "Peeg Browser". The engine starts all its other
//! processes from the same file. Mozilla's firefox.exe stays as it is: copy-protected video
//! checks it against firefox.exe.sig.

use crate::{ctx, engine, Layout, Result, ICON, VERSION};
use std::fs;
use std::path::Path;
use windows_sys::Win32::System::LibraryLoader::{BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const EN_US: u16 = 0x409;
/// The engine's app icon: the first one (shown by Windows) and IDI_APPLICATION (its windows).
const APP_ICONS: [u16; 2] = [1, 32512];
/// Our images go after the engine's own.
const FIRST_IMAGE: u16 = 2001;

/// Make or refresh `peeg.exe`. Does nothing when it's up to date.
pub fn apply(layout: &Layout) -> Result<bool> {
    let target = layout.peeg_exe();
    let label = version_info(&engine::installed_version(layout).unwrap_or_default());
    if fs::read(&target).map(|d| contains(&d, &label)).unwrap_or(false) {
        return Ok(false);
    }
    let original = ctx(fs::read(layout.firefox_exe()), || "can't read firefox.exe".into())?;
    let tmp = layout.engine().join(format!("peeg-{}.tmp", std::process::id()));
    let made = ctx(fs::write(&tmp, without_signature(original)?), || "can't write peeg.exe".into())
        .and_then(|_| relabel(&tmp, &label))
        .and_then(|_| ctx(fs::rename(&tmp, &target), || "can't replace peeg.exe".into()));
    if made.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    made.map(|_| true)
}

fn contains(data: &[u8], part: &[u8]) -> bool {
    data.windows(part.len()).any(|w| w == part)
}

/// Mozilla's signature doesn't fit the changed file, so leave it out. It's the last thing in the file.
fn without_signature(mut exe: Vec<u8>) -> Result<Vec<u8>> {
    let u32_at = |d: &[u8], at: usize| d.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
    let entry = (|| {
        let pe = u32_at(&exe, 0x3c)?;
        // "PE\0\0", then a 64-bit optional header: the signature is data directory 4
        (exe.get(pe..pe + 4)? == b"PE\0\0" && exe.get(pe + 24..pe + 26)? == [0x0b, 0x02]).then_some(pe + 24 + 112 + 4 * 8)
    })()
    .ok_or("firefox.exe isn't a 64-bit program")?;
    let (at, size) = (u32_at(&exe, entry).unwrap_or(0), u32_at(&exe, entry + 4).unwrap_or(0));
    if at != 0 {
        if at + size != exe.len() {
            return Err("firefox.exe has something after its signature".into());
        }
        exe[entry..entry + 8].fill(0);
        exe.truncate(at);
    }
    Ok(exe)
}

fn relabel(exe: &Path, label: &[u8]) -> Result<()> {
    let (images, group) = icon_parts(ICON).ok_or("peeg.ico is damaged")?;
    let path: Vec<u16> = exe.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
    let failed = |what: &str| format!("can't {what} peeg.exe: {}", std::io::Error::last_os_error());
    unsafe {
        let h = BeginUpdateResourceW(path.as_ptr(), 0);
        if h.is_null() {
            return Err(failed("open"));
        }
        let put = |kind: u16, id: u16, data: &[u8]| {
            UpdateResourceW(h, kind as usize as *const u16, id as usize as *const u16, EN_US, data.as_ptr().cast(), data.len() as u32) != 0
        };
        let ok = images.iter().zip(FIRST_IMAGE..).all(|(img, id)| put(RT_ICON, id, img))
            && APP_ICONS.iter().all(|&id| put(RT_GROUP_ICON, id, &group))
            && put(RT_VERSION, 1, label);
        let e = failed("label");
        if EndUpdateResourceW(h, !ok as i32) == 0 {
            return Err(failed("save"));
        }
        if ok { Ok(()) } else { Err(e) }
    }
}

/// Split an .ico file into its images and the matching RT_GROUP_ICON data.
fn icon_parts(ico: &[u8]) -> Option<(Vec<&[u8]>, Vec<u8>)> {
    let count = u16::from_le_bytes(ico.get(4..6)?.try_into().ok()?);
    let mut group = ico[..6].to_vec();
    let mut images = Vec::new();
    for i in 0..count {
        let e = ico.get(6 + 16 * i as usize..22 + 16 * i as usize)?;
        let size = u32::from_le_bytes(e[8..12].try_into().ok()?) as usize;
        let at = u32::from_le_bytes(e[12..16].try_into().ok()?) as usize;
        images.push(ico.get(at..at + size)?);
        group.extend_from_slice(&e[..12]); // same as in the file, except that it ends in an ID, not an offset
        group.extend_from_slice(&(FIRST_IMAGE + i).to_le_bytes());
    }
    Some((images, group))
}

/// One VS_VERSIONINFO block: length, value length, type, name, value, children (all 4-byte aligned).
fn block(name: &str, value: &[u8], value_len: u16, text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    fn align(b: &mut Vec<u8>) {
        b.resize(b.len().next_multiple_of(4), 0);
    }
    let mut b = vec![0, 0];
    b.extend_from_slice(&value_len.to_le_bytes());
    b.extend_from_slice(&(text as u16).to_le_bytes());
    b.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    align(&mut b);
    b.extend_from_slice(value);
    for c in children {
        align(&mut b);
        b.extend_from_slice(c);
    }
    let len = b.len() as u16;
    b[..2].copy_from_slice(&len.to_le_bytes());
    b
}

fn version_info(engine: &str) -> Vec<u8> {
    let text = |name: &str, value: &str| {
        let v: Vec<u16> = value.encode_utf16().chain([0]).collect();
        let bytes: Vec<u8> = v.iter().flat_map(|c| c.to_le_bytes()).collect();
        block(name, &bytes, v.len() as u16, true, &[])
    };
    let strings = [
        text("CompanyName", "EMBoots"),
        text("FileDescription", "Peeg Browser"),
        text("FileVersion", engine),
        text("InternalName", "peeg"),
        text("LegalCopyright", "Mozilla Firefox's engine, ©Firefox and Mozilla Developers, available under the MPL 2 license. Relabelled by Peeg Browser."),
        text("OriginalFilename", "firefox.exe"),
        text("ProductName", "Peeg Browser"),
        text("ProductVersion", VERSION),
    ];
    let number = |v: &str| {
        let mut n = v.split('.').map(|p| p.parse::<u16>().unwrap_or(0) as u32).chain([0; 4]);
        let mut next = || n.next().unwrap_or(0);
        [next() << 16 | next(), next() << 16 | next()]
    };
    let ([f1, f2], [p1, p2]) = (number(engine), number(VERSION));
    let fixed: Vec<u8> = [0xFEEF04BD, 0x10000, f1, f2, p1, p2, 0x3f, 0, 0x40004, 1, 0, 0, 0u32].iter().flat_map(|v| v.to_le_bytes()).collect();
    block("VS_VERSION_INFO", &fixed, fixed.len() as u16, false, &[
        block("StringFileInfo", &[], 0, true, &[block("040904B0", &[], 0, true, &strings)]),
        block("VarFileInfo", &[], 0, true, &[block("Translation", &[0x09, 0x04, 0xb0, 0x04], 4, false, &[])]),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_splits() {
        let (images, group) = icon_parts(ICON).unwrap();
        assert!(!images.is_empty());
        assert_eq!(group.len(), 6 + 14 * images.len());
        assert!(icon_parts(&ICON[..40]).is_none());
    }

    #[test]
    fn signature_is_left_out() {
        let mut exe = vec![0u8; 600];
        exe[0x3c] = 0x80;
        exe[0x80..0x84].copy_from_slice(b"PE\0\0");
        exe[0x98..0x9a].copy_from_slice(&[0x0b, 0x02]);
        let dir = 0x98 + 112 + 32;
        exe[dir..dir + 4].copy_from_slice(&500u32.to_le_bytes());
        exe[dir + 4..dir + 8].copy_from_slice(&100u32.to_le_bytes());
        let mut longer = exe.clone();
        longer.push(1);
        let out = without_signature(exe).unwrap();
        assert_eq!(out.len(), 500);
        assert_eq!(out[dir..dir + 8], [0; 8]);
        assert!(without_signature(longer).is_err());
        assert!(without_signature(b"not a program".to_vec()).is_err());
    }
}
