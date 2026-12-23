//! Which language the texts of a catalog are given in (DIS-10.2a): the ranges of
//! `Accept-Language` (RFC 9110, section 12.5.4), in order of preference, looked up among the
//! tags of the translations (RFC 4647, section 3.4).

/// The language of the original text, which the model does not declare.
pub(crate) const ORIGINAL: &str = "und";

/// The most characters of a subtag (RFC 4647, section 2.1).
const SUBTAG_MAX: usize = 8;

/// The language ranges a user accepts, the preferred first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LanguagePreference {
    ranges: Vec<String>,
}

impl LanguagePreference {
    /// The ranges of the header value `text`: those with a weight of 0 are out, and those of
    /// equal weight keep their order. No range at all if any part of `text` is not valid.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let weighted: Option<Vec<(u16, String)>> = text
            .split(',')
            .map(trim)
            .filter(|element| !element.is_empty())
            .map(weighted_range)
            .collect();
        let mut weighted = weighted.unwrap_or_default();
        weighted.retain(|(weight, _)| *weight > 0);
        weighted.sort_by_key(|(weight, _)| std::cmp::Reverse(*weight));
        Self {
            ranges: weighted.into_iter().map(|(_, range)| range).collect(),
        }
    }

    /// The first of `tags` that the ranges find. The range `*` finds none, because it says
    /// nothing of a language; `und` is the original text and never one of the translations.
    pub fn choose<'t, I>(&self, tags: I) -> Option<&'t str>
    where
        I: IntoIterator<Item = &'t str> + Clone,
    {
        self.ranges
            .iter()
            .filter(|range| *range != "*")
            .find_map(|range| look_up(range, &tags))
    }
}

/// The tag of `tags` that `range` finds, from the whole range to its first subtag: each step
/// drops the last subtag, and a single letter or digit that would then be the last.
fn look_up<'t, I>(range: &str, tags: &I) -> Option<&'t str>
where
    I: IntoIterator<Item = &'t str> + Clone,
{
    let mut range = range;
    loop {
        let found = tags
            .clone()
            .into_iter()
            .find(|tag| tag.eq_ignore_ascii_case(range) && !is_original(tag));
        if found.is_some() {
            return found;
        }
        range = range.rsplit_once('-')?.0;
        while let Some((shorter, last)) = range.rsplit_once('-')
            && last.len() == 1
        {
            range = shorter;
        }
    }
}

/// Whether `tag` is that of the original text.
pub(crate) const fn is_original(tag: &str) -> bool {
    tag.eq_ignore_ascii_case(ORIGINAL)
}

/// `element` without the spaces and tabs around it (RFC 9110, section 5.6.3).
fn trim(element: &str) -> &str {
    element.trim_matches([' ', '\t'])
}

/// One range with its weight in thousandths; `None` if it is not valid.
fn weighted_range(element: &str) -> Option<(u16, String)> {
    let (range, weight) = match element.split_once(';') {
        None => (element, 1000),
        Some((range, parameter)) => (trim(range), weight(trim(parameter))?),
    };
    is_range(range).then(|| (weight, range.to_owned()))
}

/// The thousandths of `q=0.5`: 0 to 1, with at most three decimals (RFC 9110, section 12.4.2).
fn weight(parameter: &str) -> Option<u16> {
    let value = parameter
        .strip_prefix("q=")
        .or_else(|| parameter.strip_prefix("Q="))?;
    let (whole, decimals) = value.split_once('.').unwrap_or((value, ""));
    let valid = decimals.len() <= 3 && decimals.bytes().all(|byte| byte.is_ascii_digit());
    let thousandths: u16 = format!("{decimals:0<3}").parse().ok().filter(|_| valid)?;
    match whole {
        "0" => Some(thousandths),
        "1" if thousandths == 0 => Some(1000),
        _ => None,
    }
}

/// Whether `text` is a basic language range (RFC 4647, section 2.1).
fn is_range(text: &str) -> bool {
    let subtag = |subtag: &str, allowed: fn(&u8) -> bool| {
        (1..=SUBTAG_MAX).contains(&subtag.len()) && subtag.as_bytes().iter().all(allowed)
    };
    let mut subtags = text.split('-');
    text == "*"
        || (subtags
            .next()
            .is_some_and(|first| subtag(first, u8::is_ascii_alphabetic))
            && subtags.all(|rest| subtag(rest, u8::is_ascii_alphanumeric)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen<'t>(header: &str, tags: &[&'t str]) -> Option<&'t str> {
        LanguagePreference::parse(header).choose(tags.iter().copied())
    }

    #[test]
    fn dis_10_2a_the_ranges_are_tried_by_weight_and_then_by_place() {
        let tags = ["de", "en", "fr"];
        for (header, expected) in [
            ("fr", Some("fr")),
            ("fr;q=0.3, en;q=0.7", Some("en")),
            ("fr;q=0.5, en;q=0.5", Some("fr")),
            ("fr;q=0.5 , en ;\tq=0.501", Some("en")),
            ("fr;q=0, en;q=0.001", Some("en")),
            ("fr;Q=1.000", Some("fr")),
            ("es, pt;q=0.9", None),
            (", ,fr,", Some("fr")),
            ("", None),
        ] {
            assert_eq!(chosen(header, &tags), expected, "{header}");
        }
    }

    #[test]
    fn dis_10_2a_a_range_is_shortened_until_it_finds_a_tag() {
        assert_eq!(chosen("de-CH", &["de"]), Some("de"));
        assert_eq!(chosen("DE-ch", &["de-CH", "de"]), Some("de-CH"));
        assert_eq!(chosen("de", &["de-CH"]), None);
        assert_eq!(chosen("zh-Hant-CN-x-a-b", &["zh-Hant-CN-x"]), None);
        assert_eq!(
            chosen("zh-Hant-CN-x-a-b", &["zh-Hant-CN"]),
            Some("zh-Hant-CN")
        );
        assert_eq!(chosen("de-CH, fr", &["de", "fr"]), Some("de"));
    }

    #[test]
    fn dis_10_2a_any_language_and_the_original_choose_no_translation() {
        assert_eq!(chosen("*", &["de"]), None);
        assert_eq!(chosen("*, de;q=0.1", &["de"]), Some("de"));
        assert_eq!(chosen("und", &["und"]), None);
    }

    #[test]
    fn dis_10_2a_an_invalid_header_is_as_none() {
        for header in [
            "de;q=2",
            "de;q=1.001",
            "de;q=0.1234",
            "de;q=",
            "de;q=.5",
            "de;q=0.5;x=1",
            "de;x=1",
            "d3",
            "de_CH",
            "de-",
            "-de",
            "abcdefghi",
            "de-abcdefghi",
            "de fr",
            "*-CH",
            "dé",
            "de;q=+0.5",
        ] {
            let header = format!("fr, {header}");
            assert_eq!(chosen(&header, &["de", "fr"]), None, "{header}");
        }
    }
}
