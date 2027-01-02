//! Feeds broken `.omni` files to `Bundle::read`.
//!
//! Besides not crashing, every bundle it accepts must have safe paths, and must be the
//! same bundle after packing it again in either format.

#![no_main]

use libfuzzer_sys::{fuzz_mutator, fuzz_target};
use omnirt_bundle::{
    Bundle, BundleFormat, INDEX_PATH, MANIFEST_PATH, MAX_BUNDLE_BYTES, SIGNATURE_PATH,
};

fuzz_target!(|data: &[u8]| {
    match Bundle::read(data) {
        Ok(bundle) => check(&bundle),
        Err(error) => assert!(!error.to_string().is_empty()),
    }
});

// Nearly every random change breaks a checksum or a hash. This makes most of them consistent
// again, so they get as far as the rules behind those checks.
fuzz_mutator!(|data: &mut [u8], size: usize, max_size: usize, seed: u32| {
    omnirt_fuzz::mutate_bundle(data, size, max_size, seed)
});

fn check(bundle: &Bundle) {
    let files = bundle.files();
    for path in files.keys() {
        // `extract_to` joins these to a folder.
        assert!(!path.contains(['\\', ':', '\0']), "{path:?}");
        assert!(
            path.split('/').all(|part| !matches!(part, "" | "." | "..")),
            "{path:?}"
        );
        assert!(path != INDEX_PATH && path != SIGNATURE_PATH, "{path:?}");
        for (at, _) in path.match_indices('/') {
            let folder = &path[..at];
            assert!(!files.contains_key(folder), "{folder:?} is also a file");
        }
    }
    assert!(files.contains_key(MANIFEST_PATH));
    assert_eq!(bundle.wasm(), files[&bundle.manifest().entry]);
    let total: u64 = files.values().map(|data| data.len() as u64).sum();
    assert!(total <= MAX_BUNDLE_BYTES);

    for format in [BundleFormat::V1, BundleFormat::V2] {
        let bytes = bundle.to_bytes_with_format(format).unwrap();
        let again = Bundle::read(bytes.as_slice()).expect("can't read back what it packed");
        assert_eq!(again.files(), files);
        assert_eq!(again.manifest(), bundle.manifest());
        assert_eq!(again.digest(), bundle.digest());
        assert_eq!(again.signature(), bundle.signature());
        assert_eq!(again.format(), Some(format));
        assert_eq!(again.to_bytes_with_format(format).unwrap(), bytes);
    }
}
