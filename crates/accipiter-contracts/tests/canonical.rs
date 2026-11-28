//! TEC-4: canonical JSON gives exactly the bytes of the examples of RFC 8785 (technology.md
//! case 7).

#![cfg(test)]

use accipiter_contracts::canonical::canonical_json;
use serde_json::{Number, Value, json};

fn canonical(text: &str) -> String {
    canonical_json(&serde_json::from_str(text).unwrap()).unwrap()
}

/// RFC 8785, Appendix B: the IEEE 754 bit pattern of a double and its serialization.
const NUMBER_SAMPLES: [(u64, &str); 25] = [
    (0x0000_0000_0000_0000, "0"),
    (0x8000_0000_0000_0000, "0"),
    (0x0000_0000_0000_0001, "5e-324"),
    (0x8000_0000_0000_0001, "-5e-324"),
    (0x7fef_ffff_ffff_ffff, "1.7976931348623157e+308"),
    (0xffef_ffff_ffff_ffff, "-1.7976931348623157e+308"),
    (0x4340_0000_0000_0000, "9007199254740992"),
    (0xc340_0000_0000_0000, "-9007199254740992"),
    (0x4430_0000_0000_0000, "295147905179352830000"),
    (0x44b5_2d02_c7e1_4af5, "9.999999999999997e+22"),
    (0x44b5_2d02_c7e1_4af6, "1e+23"),
    (0x44b5_2d02_c7e1_4af7, "1.0000000000000001e+23"),
    (0x444b_1ae4_d6e2_ef4e, "999999999999999700000"),
    (0x444b_1ae4_d6e2_ef4f, "999999999999999900000"),
    (0x444b_1ae4_d6e2_ef50, "1e+21"),
    (0x3eb0_c6f7_a0b5_ed8c, "9.999999999999997e-7"),
    (0x3eb0_c6f7_a0b5_ed8d, "0.000001"),
    (0x41b3_de43_5555_5553, "333333333.3333332"),
    (0x41b3_de43_5555_5554, "333333333.33333325"),
    (0x41b3_de43_5555_5555, "333333333.3333333"),
    (0x41b3_de43_5555_5556, "333333333.3333334"),
    (0x41b3_de43_5555_5557, "333333333.33333343"),
    (0xbecb_f647_612f_3696, "-0.0000033333333333333333"),
    (0x4314_3ff3_c1cb_0959, "1424953923781206.2"),
    (0x3ff0_0000_0000_0000, "1"),
];

#[test]
fn tec_4_number_samples_of_rfc_8785() {
    for (bits, expected) in NUMBER_SAMPLES {
        let number = Number::from_f64(f64::from_bits(bits)).unwrap();
        assert_eq!(
            canonical_json(&Value::Number(number)).unwrap(),
            expected,
            "{bits:#018x}"
        );
    }
}

#[test]
fn tec_4_nan_and_infinity_have_no_json_number() {
    for bits in [0x7fff_ffff_ffff_ffff_u64, 0x7ff0_0000_0000_0000] {
        assert!(Number::from_f64(f64::from_bits(bits)).is_none());
    }
}

/// The input of an example, with `ESC` standing for the backslash of a `\\u` escape, so that
/// the source holds the escapes of the RFC as they are written there.
fn with_escapes(text: &str) -> String {
    text.replace("ESC", "\\")
}

#[test]
fn tec_4_example_of_section_3_2_4() {
    let input = with_escapes(concat!(
        r#"{"numbers": [333333333.33333329, 1E30, 4.50, 2e-3, 0.000000000000000000000000001],"#,
        r#""string": "ESCu20ac$ESCu000FESCu000aA'ESCu0042ESCu0022ESCu005c\\\"\/","#,
        r#""literals": [null, true, false]}"#
    ));
    let expected = concat!(
        r#"{"literals":[null,true,false],"numbers":[333333333.3333333,1e+30,4.5,0.002,1e-27],"#,
        "\"string\":\"\u{20ac}$\\u000f\\nA'B\\\"\\\\\\\\\\\"/\"}"
    );
    assert_eq!(canonical(&input), expected);
}

#[test]
fn tec_4_sorting_example_of_section_3_2_3() {
    let input = with_escapes(concat!(
        r#"{"ESCu20ac": "Euro Sign", "ESCr": "Carriage Return", "#,
        r#""ESCufb33": "Hebrew Letter Dalet With Dagesh", "1": "One", "#,
        r#""ESCud83dESCude00": "Emoji: Grinning Face", "ESCu0080": "Control", "#,
        r#""ESCu00f6": "Latin Small Letter O With Diaeresis"}"#
    ));
    let expected = concat!(
        "{\"\\r\":\"Carriage Return\",\"1\":\"One\",\"\u{80}\":\"Control\",",
        "\"\u{f6}\":\"Latin Small Letter O With Diaeresis\",\"\u{20ac}\":\"Euro Sign\",",
        "\"\u{1f600}\":\"Emoji: Grinning Face\",",
        "\"\u{fb33}\":\"Hebrew Letter Dalet With Dagesh\"}"
    );
    assert_eq!(canonical(&input), expected);
}

#[test]
fn tec_4_strings_escape_only_what_the_rfc_escapes() {
    let value = json!("\u{8}\t\n\u{b}\u{c}\r\u{1f}\u{7f}\u{2028}/<");
    assert_eq!(
        canonical_json(&value).unwrap(),
        "\"\\b\\t\\n\\u000b\\f\\r\\u001f\u{7f}\u{2028}/<\""
    );
}

#[test]
fn tec_4_nested_objects_are_sorted_and_compact() {
    assert_eq!(
        canonical(r#"{ "b": [ { "z": 1, "a": 2 } ], "a": { } , "c": [] }"#),
        r#"{"a":{},"b":[{"a":2,"z":1}],"c":[]}"#
    );
}

#[test]
fn tec_4_integers_are_written_as_doubles() {
    assert_eq!(
        canonical("[-0, 0.0, 100, -7, 1e2, 12345678901234567890]"),
        "[0,0,100,-7,100,12345678901234567000]"
    );
}
