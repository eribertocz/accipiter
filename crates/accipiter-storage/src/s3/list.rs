//! The response of `ListObjectsV2`: the keys, sizes and instants of one page, and the token of the next.
//!
//! Only the elements the client reads are parsed; they carry no attribute in the response of
//! S3.

use accipiter_ports::{UtcTimestamp, parse_instant};

/// One object of a listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedObject {
    /// The key.
    pub key: String,
    /// The size in bytes.
    pub size: u64,
    /// When it was last written, if the store says so.
    pub written_at: Option<UtcTimestamp>,
}

/// One page of a listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ListPage {
    pub(super) objects: Vec<ListedObject>,
    /// The continuation token of the next page, when the listing is truncated.
    pub(super) next: Option<String>,
}

/// The page of the `ListBucketResult` document `xml`, or `None` when it is not one.
pub(super) fn parse_page(xml: &str) -> Option<ListPage> {
    let result = element(xml, "ListBucketResult")?;
    let mut objects = Vec::new();
    let mut rest = result;
    while let Some((contents, after)) = element_and_rest(rest, "Contents") {
        let key = unescape(element(contents, "Key")?)?;
        let size = element(contents, "Size")?.trim().parse().ok()?;
        let written_at =
            element(contents, "LastModified").and_then(|text| parse_instant(text.trim()));
        objects.push(ListedObject {
            key,
            size,
            written_at,
        });
        rest = after;
    }
    let truncated = element(result, "IsTruncated").is_some_and(|text| text.trim() == "true");
    let next = if truncated {
        Some(unescape(element(result, "NextContinuationToken")?)?)
    } else {
        None
    };
    Some(ListPage { objects, next })
}

/// The text inside the first `<name …>…</name>` of `xml`.
fn element<'xml>(xml: &'xml str, name: &str) -> Option<&'xml str> {
    element_and_rest(xml, name).map(|(inner, _)| inner)
}

/// The text inside the first `<name …>…</name>` of `xml`, and what follows it. The opening
/// tag may carry attributes, such as the namespace of `ListBucketResult`.
fn element_and_rest<'xml>(xml: &'xml str, name: &str) -> Option<(&'xml str, &'xml str)> {
    let open = format!("<{name}");
    let close = format!("</{name}>");
    let mut search = 0;
    let start = loop {
        let tag = xml.get(search..)?.find(&open)? + search + open.len();
        let next = xml.get(tag..)?.chars().next()?;
        if next == '>' || next.is_whitespace() {
            break xml.get(tag..)?.find('>')? + tag + 1;
        }
        search = tag;
    };
    let length = xml.get(start..)?.find(&close)?;
    let inner = xml.get(start..start + length)?;
    let rest = xml.get(start + length + close.len()..)?;
    Some((inner, rest))
}

/// `text` with its XML character and entity references replaced, or `None` for an unknown
/// one.
fn unescape(text: &str) -> Option<String> {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        result.push_str(rest.get(..start)?);
        let end = rest.get(start..)?.find(';')? + start;
        let reference = rest.get(start + 1..end)?;
        result.push(match reference {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => character(reference)?,
        });
        rest = rest.get(end + 1..)?;
    }
    result.push_str(rest);
    Some(result)
}

/// The character of a numeric reference `#NN` or `#xHH`.
fn character(reference: &str) -> Option<char> {
    let number = reference.strip_prefix('#')?;
    let code = match number.strip_prefix('x') {
        Some(hexadecimal) => u32::from_str_radix(hexadecimal, 16).ok()?,
        None => number.parse().ok()?,
    };
    char::from_u32(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tec_4_3_a_truncated_page_gives_its_objects_and_the_next_token() {
        let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
            <ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">\
            <Name>accipiter-durable</Name><Prefix>audit/</Prefix><KeyCount>2</KeyCount>\
            <MaxKeys>2</MaxKeys><IsTruncated>true</IsTruncated>\
            <Contents><Key>audit/1</Key><LastModified>2026-11-28T00:00:00.000Z</LastModified>\
            <ETag>&quot;abc&quot;</ETag><Size>30</Size><StorageClass>STANDARD</StorageClass>\
            </Contents>\
            <Contents><Key>audit/a&amp;b &#233;</Key><Size>0</Size></Contents>\
            <NextContinuationToken>1ueGcxLPRx1Tr/XYExHnhbYLgveDs2J/wm36Hy4vbOwM=\
            </NextContinuationToken></ListBucketResult>";
        let page = parse_page(xml).unwrap();
        assert_eq!(
            page.objects,
            [
                ListedObject {
                    key: "audit/1".to_owned(),
                    size: 30,
                    written_at: parse_instant("2026-11-28T00:00:00Z"),
                },
                ListedObject {
                    key: "audit/a&b é".to_owned(),
                    size: 0,
                    written_at: None,
                },
            ]
        );
        assert_eq!(
            page.next.as_deref(),
            Some("1ueGcxLPRx1Tr/XYExHnhbYLgveDs2J/wm36Hy4vbOwM=")
        );
    }

    #[test]
    fn tec_4_3_an_empty_last_page_and_malformed_documents() {
        let empty = "<ListBucketResult><IsTruncated>false</IsTruncated></ListBucketResult>";
        assert_eq!(
            parse_page(empty),
            Some(ListPage {
                objects: Vec::new(),
                next: None
            })
        );
        for malformed in [
            "<Error><Code>AccessDenied</Code></Error>",
            "<ListBucketResult><Contents><Key>a</Key></Contents></ListBucketResult>",
            "<ListBucketResult><Contents><Key>a</Key><Size>x</Size></Contents></ListBucketResult>",
            "<ListBucketResult><IsTruncated>true</IsTruncated></ListBucketResult>",
            "<ListBucketResult><Contents><Key>a&bogus;</Key><Size>1</Size></Contents></ListBucketResult>",
        ] {
            assert_eq!(parse_page(malformed), None, "{malformed}");
        }
    }
}
