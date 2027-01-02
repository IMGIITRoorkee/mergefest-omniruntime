//! Changes `app.toml` files and bundles in ways that get past the first checks.

use std::io::{Cursor, Read};

use libfuzzer_sys::fuzzer_mutate;
use omnirt_bundle::{INDEX_PATH, MANIFEST_PATH};
use serde_json::{Value, json};
use tar::Header;

const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];
const ZSTD_LEVEL: i32 = 3;
const BLOCK: usize = 512;
/// The length of the name field in a tar header.
const NAME: usize = 100;
/// The most a bundle or one of its files may grow to while it's being changed.
const MAX_UNPACKED: usize = 1024 * 1024;

/// Text that rules for paths, names and numbers often get wrong.
const AWKWARD: [&str; 12] = [
    "../",
    "./",
    "/",
    "\\",
    ":",
    " ",
    "0",
    "-",
    "99999",
    "4294967296",
    "é",
    "\0",
];

/// One file in the tar, with whatever header it came with.
struct Entry {
    header: Header,
    data: Vec<u8>,
}

impl Entry {
    fn path(&self) -> String {
        String::from_utf8_lossy(&self.header.path_bytes()).into_owned()
    }
}

/// Changes the `app.toml` in `data[..size]` and returns its new size, as `fuzz_mutator!`
/// expects.
///
/// Half the time it changes any byte, which mostly tests the TOML parser. Otherwise it changes
/// one value, which tests the rules for it.
pub fn mutate_manifest(data: &mut [u8], size: usize, max_size: usize, seed: u32) -> usize {
    if seed % 2 == 1
        && let Some(changed) = mutate_value(&data[..size], (seed / 2) as usize)
        && changed.len() <= max_size
    {
        data[..changed.len()].copy_from_slice(&changed);
        return changed.len();
    }
    fuzzer_mutate(data, size, max_size)
}

/// Changes what's after the `=` on one line, or inside the quotes if it's a string.
fn mutate_value(toml: &[u8], which: usize) -> Option<Vec<u8>> {
    let mut lines: Vec<_> = toml
        .split(|&byte| byte == b'\n')
        .map(<[u8]>::to_vec)
        .collect();
    let mut with_values: Vec<_> = lines
        .iter_mut()
        .filter(|line| line.contains(&b'='))
        .collect();
    let count = with_values.len();
    let line = &mut with_values[which.checked_rem(count)?];

    let equals = line.iter().position(|&byte| byte == b'=')?;
    let spaces = line[equals + 1..].iter().take_while(|&&byte| byte == b' ');
    let start = equals + 1 + spaces.count();
    let quotes = (
        line.iter().position(|&byte| byte == b'"'),
        line.iter().rposition(|&byte| byte == b'"'),
    );
    let value = match quotes {
        (Some(first), Some(last)) if start <= first && first < last => first + 1..last,
        _ => start..line.len(),
    };
    let mut changed = line[value.clone()].to_vec();
    let most = changed.len() * 2 + 16;
    mutate_text(&mut changed, most, which / count);
    line.splice(value, changed);
    Some(lines.join(&b'\n'))
}

/// What to change about one file.
enum Part {
    Header,
    Path,
    Contents,
}

/// Changes the bundle in `data[..size]` and returns its new size, as `fuzz_mutator!` expects.
///
/// Sometimes it changes any byte. Otherwise it changes one file's tar header, path or
/// contents, then corrects the sizes, checksums and hashes.
pub fn mutate_bundle(data: &mut [u8], size: usize, max_size: usize, seed: u32) -> usize {
    let part = match seed % 8 {
        0 => return fuzzer_mutate(data, size, max_size),
        1 => Part::Header,
        2..=4 => Part::Path,
        _ => Part::Contents,
    };
    if let Some(changed) = mutate_entry(&data[..size], part, (seed / 8) as usize)
        && changed.len() <= max_size
    {
        data[..changed.len()].copy_from_slice(&changed);
        return changed.len();
    }
    fuzzer_mutate(data, size, max_size)
}

fn mutate_entry(bundle: &[u8], part: Part, which: usize) -> Option<Vec<u8>> {
    let compressed = bundle.starts_with(&ZSTD_MAGIC);
    let mut entries = if compressed {
        let mut tar = Vec::new();
        zstd::Decoder::new(Cursor::new(bundle))
            .ok()?
            .take(MAX_UNPACKED as u64)
            .read_to_end(&mut tar)
            .ok()?;
        unpack(&tar)
    } else {
        unpack(bundle)
    };
    let paths: Vec<_> = entries.iter().map(Entry::path).collect();
    let changed = which.checked_rem(entries.len())?;
    let entry = &mut entries[changed];
    match part {
        Part::Header => {
            fuzzer_mutate(entry.header.as_mut_bytes(), BLOCK, BLOCK);
        }
        Part::Path => {
            let mut path = entry.header.path_bytes().into_owned();
            mutate_text(&mut path, NAME, which / paths.len());
            let old = entry.header.as_old_mut();
            old.name = [0; NAME];
            old.name[..path.len()].copy_from_slice(&path);
            if let Some(ustar) = entry.header.as_ustar_mut() {
                ustar.prefix.fill(0);
            }
        }
        Part::Contents => {
            let most = (entry.data.len() * 2 + 64).min(MAX_UNPACKED);
            if paths[changed] == MANIFEST_PATH
                && let Some(toml) = mutate_value(&entry.data, which / paths.len())
            {
                entry.data = toml;
            } else {
                mutate_vec(&mut entry.data, most);
            }
            entry.header.set_size(entry.data.len() as u64);
        }
    }
    // Leave a changed index as it is: it's what's being tested.
    if changed != 0 {
        correct_index(&mut entries, &paths);
    }
    let tar = pack(entries);
    if compressed {
        zstd::encode_all(tar.as_slice(), ZSTD_LEVEL).ok()
    } else {
        Some(tar)
    }
}

/// Changes a path or a value: puts something awkward in it, cuts it short, or leaves it to
/// libFuzzer.
fn mutate_text(text: &mut Vec<u8>, most: usize, which: usize) {
    let (how, which) = (which % 4, which / 4);
    let (awkward, at) = (AWKWARD[which % AWKWARD.len()], which / AWKWARD.len());
    let at = at % (text.len() + 1);
    match how {
        // The start is where these matter most.
        0 if text.len() + awkward.len() <= most => {
            text.splice(..0, awkward.bytes());
        }
        1 if text.len() + awkward.len() <= most => {
            text.splice(at..at, awkward.bytes());
        }
        2 => text.truncate(at.min(most)),
        _ => mutate_vec(text, most),
    }
}

/// Changes `bytes`, leaving at most `most` of them.
fn mutate_vec(bytes: &mut Vec<u8>, most: usize) {
    let size = bytes.len().min(most);
    bytes.resize(most, 0);
    let size = fuzzer_mutate(bytes, size, most);
    bytes.truncate(size);
}

/// Splits a tar into files without checking it. Stops at the first part that isn't one.
fn unpack(mut tar: &[u8]) -> Vec<Entry> {
    let mut entries = Vec::new();
    while let Some((block, rest)) = tar.split_at_checked(BLOCK) {
        let mut header = Header::new_old();
        header.as_mut_bytes().copy_from_slice(block);
        let size = header
            .size()
            .ok()
            .and_then(|size| usize::try_from(size).ok());
        let Some(data) = size.and_then(|size| rest.get(..size)) else {
            break;
        };
        if block.iter().all(|&byte| byte == 0) {
            break;
        }
        entries.push(Entry {
            header,
            data: data.to_vec(),
        });
        tar = rest
            .get(data.len().next_multiple_of(BLOCK)..)
            .unwrap_or(&[]);
    }
    entries
}

fn pack(entries: Vec<Entry>) -> Vec<u8> {
    let mut tar = Vec::new();
    for Entry { mut header, data } in entries {
        header.set_cksum();
        tar.extend_from_slice(header.as_bytes());
        tar.extend_from_slice(&data);
        tar.resize(tar.len().next_multiple_of(BLOCK), 0);
    }
    // Two empty blocks end a tar.
    tar.resize(tar.len() + 2 * BLOCK, 0);
    tar
}

/// Gives every file in the index its current path, size and hash. `paths` are the paths the
/// entries had before the change.
fn correct_index(entries: &mut [Entry], paths: &[String]) {
    if paths[0] != INDEX_PATH {
        return;
    }
    let Ok(mut index) = serde_json::from_slice::<Value>(&entries[0].data) else {
        return;
    };
    let Some(files) = index.get_mut("files").and_then(Value::as_array_mut) else {
        return;
    };
    for listed in files.iter_mut().filter_map(Value::as_object_mut) {
        let path = listed.get("path").and_then(Value::as_str);
        let Some(at) = paths.iter().position(|old| Some(old.as_str()) == path) else {
            continue;
        };
        let file = &entries[at];
        listed.insert("path".to_owned(), json!(file.path()));
        listed.insert("size".to_owned(), json!(file.data.len()));
        let hash = blake3::hash(&file.data).to_hex();
        listed.insert("blake3".to_owned(), json!(hash.as_str()));
    }
    entries[0].data = index.to_string().into_bytes();
    let size = entries[0].data.len() as u64;
    entries[0].header.set_size(size);
}
