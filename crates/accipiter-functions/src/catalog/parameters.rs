//! The parameters of a page of the catalog (DIS-2.4a): `view`, `limit` and `cursor`.

use accipiter_contracts::discover::DiscoverRejection;
use accipiter_core::{CatalogPageRequest, CatalogView, KnownVersions, PageLimit};

/// The page that the parameters `given` ask for, for a client that has the versions `known`.
///
/// The parameters are checked in the order of DIS-2.4a, first what each one is and then the
/// range of `limit` (DIS-3.1c). A parameter given twice is invalid.
pub(super) fn page(
    given: &[(String, String)],
    known: KnownVersions,
) -> Result<CatalogPageRequest, DiscoverRejection> {
    let view = match one(given, "view")? {
        None | Some("full") => CatalogView::Full,
        Some("list") => CatalogView::List,
        Some(_) => return Err(DiscoverRejection::on("view")),
    };
    let limit = one(given, "limit")?;
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if limit.is_some_and(|text| !is_number(text)) {
        return Err(DiscoverRejection::on("limit"));
    }
    let cursor = one(given, "cursor")?.map(str::to_owned);
    let limit = match limit {
        None => PageLimit::default(),
        Some(text) => text
            .parse()
            .ok()
            .and_then(PageLimit::new)
            .ok_or_else(|| DiscoverRejection::on("limit"))?,
    };
    Ok(CatalogPageRequest {
        view,
        limit,
        cursor,
        known,
    })
}

/// The value of the parameter `name` of `given`, if it has one.
fn one<'a>(
    given: &'a [(String, String)],
    name: &str,
) -> Result<Option<&'a str>, DiscoverRejection> {
    let mut values = given.iter().filter(|(given, _)| given == name);
    match (values.next(), values.next()) {
        (value, None) => Ok(value.map(|(_, value)| value.as_str())),
        _ => Err(DiscoverRejection::on(name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page of the parameters of `text`, written as `name=value` and separated by `&`.
    fn read(text: &str) -> Result<CatalogPageRequest, DiscoverRejection> {
        let given: Vec<(String, String)> = text
            .split('&')
            .filter_map(|parameter| parameter.split_once('='))
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        page(&given, KnownVersions::Any)
    }

    #[test]
    fn dis_2_4a_the_parameters_have_their_defaults_and_their_limits() {
        let default = page(&[], KnownVersions::Any).unwrap();
        assert_eq!(default.view, CatalogView::Full);
        assert_eq!((default.limit.get(), default.cursor), (100, None));
        let asked = read("view=list&limit=500&cursor=a+b").unwrap();
        assert_eq!(asked.view, CatalogView::List);
        assert_eq!(asked.limit.get(), 500);
        assert_eq!(asked.cursor.as_deref(), Some("a+b"));
        assert_eq!(read("limit=1").unwrap().limit.get(), 1);
        assert_eq!(read("cursor=").unwrap().cursor.as_deref(), Some(""));
    }

    #[test]
    fn dis_3_1c_the_first_parameter_that_fails_answers() {
        for (query, name) in [
            ("view=both&limit=x", "view"),
            ("view=", "view"),
            ("limit=0&view=both", "view"),
            ("limit=0", "limit"),
            ("limit=501", "limit"),
            ("limit=99999999999999999999999", "limit"),
            ("limit=-1", "limit"),
            ("limit=+1", "limit"),
            ("limit=1.0", "limit"),
            ("limit=", "limit"),
            ("limit=2&limit=2", "limit"),
            ("cursor=a&cursor=a", "cursor"),
            ("cursor=a&cursor=a&limit=0", "cursor"),
            ("cursor=a&cursor=a&limit=x", "limit"),
        ] {
            assert_eq!(read(query), Err(DiscoverRejection::on(name)), "{query}");
        }
    }
}
