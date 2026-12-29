//! A Mac program file ("Mach-O") under Peeg's name: the same program with a new signature.
//!
//! Peeg changes the app around Mozilla's `firefox` (name, icon, settings), and Mozilla's signature
//! has permissions in it that macOS grants to Mozilla's own app only. So Peeg runs a copy with a
//! plain "ad-hoc" signature: checksums that show the file is undamaged, and no permissions. Apple's
//! own tool for this needs its developer tools, which most Macs don't have, so it's done here.
//! The program itself isn't changed, and the new signature goes where the old one was.

use crate::Result;
use sha2::{Digest, Sha256};

const PAGE: usize = 4096;

fn be32(d: &[u8], at: usize) -> Option<usize> {
    d.get(at..at + 4).map(|b| u32::from_be_bytes(b.try_into().unwrap()) as usize)
}
fn le32(d: &[u8], at: usize) -> Option<usize> {
    d.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize)
}
fn le64(d: &[u8], at: usize) -> Option<u64> {
    d.get(at..at + 8).map(|b| u64::from_le_bytes(b.try_into().unwrap()))
}

/// The programs in a file, as (start, length): one for each processor type.
fn slices(file: &[u8]) -> Option<Vec<(usize, usize)>> {
    match be32(file, 0)? {
        0xCAFEBABE => (0..be32(file, 4)?.min(16)).map(|i| Some((be32(file, 16 + 20 * i)?, be32(file, 20 + 20 * i)?))).collect(),
        _ => Some(vec![(0, file.len())]),
    }
}

/// Where things are in one program: its code (start, length) and its signature (start, room).
struct Parts {
    text: (u64, u64),
    signature: (usize, usize),
}

fn parts(program: &[u8]) -> Option<Parts> {
    if le32(program, 0)? != 0xFEEDFACF {
        return None; // not a 64-bit program
    }
    let (mut text, mut signature) = (None, None);
    let mut at = 32;
    for _ in 0..le32(program, 16)? {
        let (kind, size) = (le32(program, at)?, le32(program, at + 4)?);
        match kind {
            0x19 if program.get(at + 8..at + 24)? == b"__TEXT\0\0\0\0\0\0\0\0\0\0" => text = Some((le64(program, at + 40)?, le64(program, at + 48)?)),
            0x1D => signature = Some((le32(program, at + 8)?, le32(program, at + 12)?)),
            _ => {}
        }
        at += size.max(8);
    }
    let (start, room) = signature?;
    (start.checked_add(room)? <= program.len()).then_some(Parts { text: text?, signature: (start, room) })
}

/// Checksums of everything up to the signature, page by page.
fn page_hashes(signed: &[u8]) -> impl Iterator<Item = [u8; 32]> + '_ {
    signed.chunks(PAGE).map(|p| Sha256::digest(p).into())
}

/// The new signature: a "code directory" with the checksums, no requirements, no certificate.
fn signature(program: &[u8], p: &Parts, name: &str) -> Vec<u8> {
    fn put(out: &mut Vec<u8>, values: &[u32]) {
        out.extend(values.iter().flat_map(|v| v.to_be_bytes()));
    }
    let end = p.signature.0;
    let requirements = [0xFADE0C01u32, 12, 0].map(u32::to_be_bytes).concat();
    let pages: Vec<[u8; 32]> = page_hashes(&program[..end]).collect();

    const HEAD: usize = 88;
    let hashes_at = HEAD + name.len() + 1 + 2 * 32;
    let length = hashes_at + 32 * pages.len();
    let mut dir = Vec::with_capacity(length);
    //          magic, length, version, flags: ad-hoc, checksums at, name at, special ones, pages, signed length
    put(&mut dir, &[0xFADE0C02, length as u32, 0x20400, 2, hashes_at as u32, HEAD as u32, 2, pages.len() as u32, end as u32]);
    dir.extend([32, 2, 0, PAGE.ilog2() as u8]); // SHA-256
    put(&mut dir, &[0, 0, 0, 0, 0, 0]); // no scatter, no team, 64-bit length only for huge files
    for v in [p.text.0, p.text.1, 1] {
        dir.extend(v.to_be_bytes()); // the code's place, and "this is a main program"
    }
    dir.extend(name.as_bytes());
    dir.push(0);
    dir.extend(Sha256::digest(&requirements)); // special 2: requirements
    dir.extend([0; 32]); // special 1: the app's Info.plist, not tied to it
    dir.extend(pages.concat());

    let blobs: [(u32, Vec<u8>); 3] = [(0, dir), (2, requirements), (0x10000, [0xFADE0B01u32, 8].map(u32::to_be_bytes).concat())];
    let mut at = 12 + 8 * blobs.len();
    let mut out = Vec::new();
    put(&mut out, &[0xFADE0CC0, (at + blobs.iter().map(|b| b.1.len()).sum::<usize>()) as u32, blobs.len() as u32]);
    for (kind, blob) in &blobs {
        put(&mut out, &[*kind, at as u32]);
        at += blob.len();
    }
    out.extend(blobs.iter().flat_map(|b| &b.1));
    out
}

/// Give every program in the file an ad-hoc signature with this name.
pub fn sign(mut file: Vec<u8>, name: &str) -> Result<Vec<u8>> {
    let odd = || "Firefox's program file has an unexpected format".to_string();
    for (start, len) in slices(&file).ok_or_else(odd)? {
        let program = start.checked_add(len).and_then(|end| file.get_mut(start..end)).ok_or_else(odd)?;
        let p = parts(program).ok_or_else(odd)?;
        let new = signature(program, &p, name);
        let (at, room) = p.signature;
        if new.len() > room {
            return Err("no room for the signature in Firefox's program file".into());
        }
        program[at..at + room].fill(0);
        program[at..at + new.len()].copy_from_slice(&new);
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Page checksums listed in a signature's code directory.
    fn listed(program: &[u8]) -> Vec<Vec<u8>> {
        let s = parts(program).unwrap().signature.0;
        let dir = &program[s + be32(program, s + 16).unwrap()..];
        assert_eq!(be32(dir, 0), Some(0xFADE0C02));
        let (at, n) = (be32(dir, 16).unwrap(), be32(dir, 28).unwrap());
        assert_eq!(be32(dir, 32), Some(s));
        (0..n).map(|i| dir[at + 32 * i..at + 32 * i + 32].to_vec()).collect()
    }

    fn program(room: u32) -> Vec<u8> {
        let mut p = vec![7u8; 10_000];
        p[..32].fill(0);
        p[..4].copy_from_slice(&0xFEEDFACFu32.to_le_bytes());
        p[16] = 2;
        p[32..104].fill(0);
        p[32] = 0x19;
        p[36] = 72;
        p[40..46].copy_from_slice(b"__TEXT");
        p[80..88].copy_from_slice(&8192u64.to_le_bytes());
        for (i, v) in [0x1D, 16, 9000, room].iter().enumerate() {
            p[104 + 4 * i..108 + 4 * i].copy_from_slice(&u32::to_le_bytes(*v));
        }
        p
    }

    #[test]
    fn signs_a_program() {
        let before = program(1000);
        let after = sign(before.clone(), "x.y").unwrap();
        assert_eq!(after.len(), before.len());
        assert_eq!(after[..9000], before[..9000]);
        let hashes = listed(&after);
        assert_eq!(hashes.len(), 3);
        assert_eq!(hashes[2], Sha256::digest(&before[8192..9000]).to_vec());
        assert_eq!(sign(after.clone(), "x.y").unwrap(), after);
        assert!(sign(program(100), "x.y").is_err());
        assert!(sign(b"#!/bin/sh\necho no program at all, but long enough".to_vec(), "x.y").is_err());
    }

    /// With Mozilla's real file: our checksums must be the ones Mozilla's own signature lists.
    /// `PEEG_TEST_MACHO=.../Firefox.app/Contents/MacOS/firefox cargo test -- --ignored`
    #[test]
    #[ignore]
    fn agrees_with_mozillas_signature() {
        let file = std::fs::read(std::env::var("PEEG_TEST_MACHO").unwrap()).unwrap();
        let signed = sign(file.clone(), "x.y").unwrap();
        for (start, len) in slices(&file).unwrap() {
            let (old, new) = (&file[start..start + len], &signed[start..start + len]);
            assert_eq!(listed(old), listed(new));
            assert_ne!(old, new);
        }
        if let Some(out) = std::env::var_os("PEEG_TEST_MACHO_OUT") {
            std::fs::write(out, signed).unwrap();
        }
    }
}
