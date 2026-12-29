//! The target `mergus_manifest` of TST-2.13.
#![no_main]

libfuzzer_sys::fuzz_target!(|input: &[u8]| accipiter_fuzz::mergus_manifest(input));
