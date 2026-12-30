//! The context that the client of a request sends in `traceparent` (REC-3.3), in the form of the
//! W3C Trace Context.

use opentelemetry::trace::{SpanContext, SpanId, TraceFlags, TraceId, TraceState};
use tracing::field::{Field, Visit};

/// The field of a span whose value names its remote parent. It is read here and never exported.
pub const TRACEPARENT: &str = "traceparent";

/// The version of the form that Accipiter knows, and the one that is never valid.
const KNOWN_VERSION: &str = "00";
const INVALID_VERSION: &str = "ff";

/// The characters of a value of the known version.
const KNOWN_LENGTH: usize = 55;

/// The context that `text` names, as a remote one; `None` when its form is not that of the W3C
/// Trace Context. A later version may add parts after those of the known one.
pub fn remote_context(text: &str) -> Option<SpanContext> {
    let mut parts = text.splitn(5, '-');
    let version = hexadecimal(parts.next()?, 2)?;
    let trace = hexadecimal(parts.next()?, 32)?;
    let span = hexadecimal(parts.next()?, 16)?;
    let flags = hexadecimal(parts.next()?, 2)?;
    if version == INVALID_VERSION || (version == KNOWN_VERSION && text.len() != KNOWN_LENGTH) {
        return None;
    }
    let context = SpanContext::new(
        TraceId::from_hex(trace).ok()?,
        SpanId::from_hex(span).ok()?,
        TraceFlags::new(u8::from_str_radix(flags, 16).ok()?),
        true,
        TraceState::NONE,
    );
    context.is_valid().then_some(context)
}

/// `text`, if it is `length` lower-case hexadecimal digits.
fn hexadecimal(text: &str, length: usize) -> Option<&str> {
    let digits = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    (text.len() == length && text.bytes().all(digits)).then_some(text)
}

/// Reads the remote parent that the field [`TRACEPARENT`] of a span names.
#[derive(Debug, Default)]
pub struct RemoteParent(pub Option<SpanContext>);

impl Visit for RemoteParent {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == TRACEPARENT {
            self.0 = remote_context(value);
        }
    }

    fn record_debug(&mut self, _field: &Field, _value: &dyn std::fmt::Debug) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACE: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
    const SPAN: &str = "00f067aa0ba902b7";

    /// A trace identifier without its first digit.
    const SHORT: &str = "bf92f3577b34da6a3ce929d0e0e4736";

    #[test]
    fn rec_3_3_a_value_of_the_w3c_form_is_read_whatever_its_flags() {
        for flags in ["00", "01", "ff"] {
            let context = remote_context(&format!("00-{TRACE}-{SPAN}-{flags}")).unwrap();
            assert_eq!(context.trace_id().to_string(), TRACE);
            assert_eq!(context.span_id().to_string(), SPAN);
            assert!(context.is_remote());
        }
        for later in ["cc-{}-01", "01-{}-01-what-the-future-has"] {
            let text = later.replace("{}", &format!("{TRACE}-{SPAN}"));
            assert!(remote_context(&text).is_some(), "{text}");
        }
    }

    #[test]
    fn rec_3_3_a_value_that_the_w3c_form_does_not_allow_is_ignored() {
        let zeros = |length| "0".repeat(length);
        for text in [
            String::new(),
            "00".to_owned(),
            format!("00-{TRACE}-{SPAN}"),
            format!("ff-{TRACE}-{SPAN}-01"),
            format!("00-{TRACE}-{SPAN}-01-more"),
            format!("00-{TRACE}-{SPAN}-01-"),
            format!("01-{TRACE}-{SPAN}-01more"),
            format!("00-{}-{SPAN}-01", zeros(32)),
            format!("00-{TRACE}-{}-01", zeros(16)),
            format!("00-{}-{SPAN}-01", TRACE.to_uppercase()),
            format!("00-{SHORT}-{SPAN}-01"),
            format!("00-+{SHORT}-{SPAN}-01"),
            format!(" 00-{TRACE}-{SPAN}-01"),
            format!("00-{TRACE}-{SPAN}-1"),
            format!("00-{TRACE}-{SPAN}-é"),
        ] {
            assert_eq!(remote_context(&text), None, "{text}");
        }
    }
}
