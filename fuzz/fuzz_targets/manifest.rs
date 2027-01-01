//! Feeds broken `app.toml` files to `Manifest::from_str`.
//!
//! Besides not crashing, every manifest it accepts must keep the rules in
//! `docs/application-format.md`, since the rest of omnirt relies on them.

#![no_main]

use libfuzzer_sys::{Corpus, fuzz_mutator, fuzz_target};
use omnirt_manifest::{
    MAX_MEMORY_MB, MAX_STORAGE_KB, MAX_TIMEOUT_MS, Manifest, ManifestError, check_name,
};

fuzz_target!(|data: &[u8]| -> Corpus {
    let Ok(text) = std::str::from_utf8(data) else {
        assert!(matches!(
            Manifest::from_slice(data),
            Err(ManifestError::Utf8(_))
        ));
        return Corpus::Reject;
    };

    match text.parse::<Manifest>() {
        Ok(manifest) => {
            check(&manifest);
            // A bundle's manifest is read with `from_slice`, so the two must agree.
            assert_eq!(Manifest::from_slice(data).unwrap(), manifest);
        }
        Err(error) => {
            if let ManifestError::Invalid(problems) = &error {
                assert!(!problems.is_empty(), "refused without saying why");
            }
            assert!(!error.to_string().is_empty());
        }
    }
    Corpus::Keep
});

fuzz_mutator!(|data: &mut [u8], size: usize, max_size: usize, seed: u32| {
    omnirt_fuzz::mutate_manifest(data, size, max_size, seed)
});

fn check(manifest: &Manifest) {
    assert_eq!(check_name(&manifest.name), Ok(()));

    let entry = &manifest.entry;
    assert!(entry.ends_with(".wasm"), "{entry:?}");
    assert!(!entry.contains(['\\', ':']), "{entry:?}");
    assert!(
        entry
            .split('/')
            .all(|part| !matches!(part, "" | "." | "..")),
        "{entry:?}"
    );

    if let Some(build) = &manifest.build {
        assert!(!build.command[0].trim().is_empty());
    }

    let limits = manifest.limits;
    assert!((1..=MAX_MEMORY_MB).contains(&limits.memory_mb));
    assert!((1..=MAX_TIMEOUT_MS).contains(&limits.timeout_ms));
    assert!((1..=MAX_STORAGE_KB).contains(&limits.storage_kb));
    assert!(limits.fuel >= 1);
}
