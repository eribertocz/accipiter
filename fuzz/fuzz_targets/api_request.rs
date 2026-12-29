//! The target `api_request` of TST-2.13.
#![no_main]

libfuzzer_sys::fuzz_target!(|input: &[u8]| accipiter_fuzz::api_request(input));
