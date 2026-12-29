//! An input that is signed before it is presented, so that the checks after the signature, which
//! garbage alone never reaches, are reached too.

use accipiter_contracts::base64;

/// The first byte of an input that is signed; any other input is presented as it is.
const SIGNED: u8 = b'!';

/// The compact text that `input` presents: `!<header>\n<claims>` is both parts encoded and signed
/// by `sign`; anything else is the text itself. `None` when it is not UTF-8, which no header of
/// a request that reaches the parser holds.
pub(crate) fn presented(input: &[u8], sign: impl Fn(&[u8]) -> Vec<u8>) -> Option<String> {
    let Some((&SIGNED, parts)) = input.split_first() else {
        return String::from_utf8(input.to_vec()).ok();
    };
    let end = parts.iter().position(|byte| *byte == b'\n')?;
    let (header, claims) = parts.split_at(end);
    let signed = format!(
        "{}.{}",
        base64::encode_url(header),
        base64::encode_url(&claims[1..])
    );
    let signature = base64::encode_url(&sign(signed.as_bytes()));
    Some(format!("{signed}.{signature}"))
}
