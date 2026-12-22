//! TEC-4.3: the Signature Version 4 of Accipiter's own S3 client, against the examples of the
//! AWS documentation ("Signature Calculations for the Authorization Header: Transferring
//! Payload in a Single Chunk", Amazon S3 API Reference). The client against the real server is
//! tested in `object_storage.rs`. Through the storage interface, a place sends only reads and
//! conditional writes, so credentials that allow only append and read suffice (OPS-2.2).

#![cfg(test)]

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use accipiter_ports::{Clock, ConditionalWrite, ObjectKey, ObjectStore, TestClock, UtcTimestamp};
use accipiter_storage::places::{
    BucketName, LocalDeclaration, MaxBytes, PlaceDeclaration, PlaceKind, PlaceLocation, S3Endpoint,
    StorageDeclaration, Transport, open_place,
};
use accipiter_storage::s3::{
    AmzDate, BucketAddress, EMPTY_PAYLOAD_SHA256, PutCondition, PutOutcome, S3Bucket, S3Error,
    SignedRequest, SigningCredentials, authorization, canonical_request, payload_sha256,
};
use accipiter_storage::secrets::{S3Credentials, SecretReader, SecretReference};

/// The example credentials of the AWS documentation.
const CREDENTIALS: SigningCredentials<'static> = SigningCredentials {
    access_key_id: "AKIAIOSFODNN7EXAMPLE",
    secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
};

const HOST: &str = "examplebucket.s3.amazonaws.com";
const REGION: &str = "us-east-1";
const DATE: &str = "20130524T000000Z";

/// 2013-05-24T00:00:00Z.
fn date() -> AmzDate {
    AmzDate::from_timestamp(UtcTimestamp::from_unix_nanoseconds(
        1_369_353_600 * 1_000_000_000,
    ))
    .unwrap()
}

fn expected(signed_headers: &str, signature: &str) -> String {
    format!(
        "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request,\
         SignedHeaders={signed_headers},Signature={signature}"
    )
}

#[test]
fn tec_4_3_the_date_is_formatted_as_the_documentation_shows() {
    let date = date();
    assert_eq!(date.timestamp(), DATE);
    assert_eq!(date.day(), "20130524");
    let leap = AmzDate::from_timestamp(UtcTimestamp::from_unix_nanoseconds(
        1_709_251_199 * 1_000_000_000 + 999_999_999,
    ))
    .unwrap();
    assert_eq!(leap.timestamp(), "20240229T235959Z");
    assert_eq!(
        AmzDate::from_timestamp(UtcTimestamp::from_unix_nanoseconds(-1)),
        None
    );
}

#[test]
fn tec_4_3_get_object_example() {
    let headers = [
        ("host", HOST),
        ("range", "bytes=0-9"),
        ("x-amz-content-sha256", EMPTY_PAYLOAD_SHA256),
        ("x-amz-date", DATE),
    ];
    let request = SignedRequest {
        method: "GET",
        path: "/test.txt",
        query: &[],
        headers: &headers,
        payload_sha256: EMPTY_PAYLOAD_SHA256,
    };
    assert_eq!(
        canonical_request(&request),
        "GET\n/test.txt\n\nhost:examplebucket.s3.amazonaws.com\nrange:bytes=0-9\n\
         x-amz-content-sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\n\
         x-amz-date:20130524T000000Z\n\nhost;range;x-amz-content-sha256;x-amz-date\n\
         e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        authorization(&request, &CREDENTIALS, &date(), REGION),
        expected(
            "host;range;x-amz-content-sha256;x-amz-date",
            "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        )
    );
}

#[test]
fn tec_4_3_put_object_example() {
    let payload = payload_sha256(b"Welcome to Amazon S3.");
    assert_eq!(
        payload,
        "44ce7dd67c959e0d3524ffac1771dfbba87d2b6b4b4e99e42034a8b803f8b072"
    );
    let headers = [
        ("date", "Fri, 24 May 2013 00:00:00 GMT"),
        ("host", HOST),
        ("x-amz-content-sha256", payload.as_str()),
        ("x-amz-date", DATE),
        ("x-amz-storage-class", "REDUCED_REDUNDANCY"),
    ];
    let request = SignedRequest {
        method: "PUT",
        path: "/test$file.text",
        query: &[],
        headers: &headers,
        payload_sha256: &payload,
    };
    assert!(canonical_request(&request).starts_with("PUT\n/test%24file.text\n\n"));
    assert_eq!(
        authorization(&request, &CREDENTIALS, &date(), REGION),
        expected(
            "date;host;x-amz-content-sha256;x-amz-date;x-amz-storage-class",
            "98ad721746da40c64f1a55b78f14c238d841ea1380cd77a1b5971af0ece108bd"
        )
    );
}

#[test]
fn tec_4_3_get_bucket_lifecycle_example() {
    let headers = [
        ("host", HOST),
        ("x-amz-content-sha256", EMPTY_PAYLOAD_SHA256),
        ("x-amz-date", DATE),
    ];
    let request = SignedRequest {
        method: "GET",
        path: "/",
        query: &[("lifecycle", "")],
        headers: &headers,
        payload_sha256: EMPTY_PAYLOAD_SHA256,
    };
    assert!(canonical_request(&request).starts_with("GET\n/\nlifecycle=\n"));
    assert_eq!(
        authorization(&request, &CREDENTIALS, &date(), REGION),
        expected(
            "host;x-amz-content-sha256;x-amz-date",
            "fea454ca298b7da1c68078a5d1bdbfbbe0d65c699e0f91ac7a200a0136783543"
        )
    );
}

#[test]
fn tec_4_3_get_bucket_list_objects_example() {
    let headers = [
        ("host", HOST),
        ("x-amz-content-sha256", EMPTY_PAYLOAD_SHA256),
        ("x-amz-date", DATE),
    ];
    let request = SignedRequest {
        method: "GET",
        path: "/",
        query: &[("prefix", "J"), ("max-keys", "2")],
        headers: &headers,
        payload_sha256: EMPTY_PAYLOAD_SHA256,
    };
    assert!(canonical_request(&request).starts_with("GET\n/\nmax-keys=2&prefix=J\n"));
    assert_eq!(
        authorization(&request, &CREDENTIALS, &date(), REGION),
        expected(
            "host;x-amz-content-sha256;x-amz-date",
            "34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7"
        )
    );
}

#[test]
fn tec_4_3_keys_and_query_values_are_uri_encoded_once() {
    let headers = [("host", HOST)];
    let request = SignedRequest {
        method: "GET",
        path: "/audit/2026 11/ñ+~_-.",
        query: &[("prefix", "a/b c"), ("continuation-token", "x=y")],
        headers: &headers,
        payload_sha256: EMPTY_PAYLOAD_SHA256,
    };
    let canonical = canonical_request(&request);
    assert!(
        canonical.starts_with(
            "GET\n/audit/2026%2011/%C3%B1%2B~_-.\ncontinuation-token=x%3Dy&prefix=a%2Fb%20c\n"
        ),
        "{canonical}"
    );
}

/// One request as the fake server received it: the request line, the headers and the body.
#[derive(Debug, Clone)]
struct Received {
    line: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Received {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header == name)
            .map(|(_, value)| value.as_str())
    }
}

/// A server on loopback that answers each request with the next of `responses`, closing the
/// connection after each, and returns the requests it received. It checks how the client
/// speaks HTTP, not S3: the conditional writes are tested against a real server.
async fn serve(responses: Vec<String>) -> (String, tokio::task::JoinHandle<Vec<Received>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move {
        let mut received = Vec::new();
        for response in responses {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            let mut buffer = [0_u8; 4096];
            let header_end = loop {
                let read = stream.read(&mut buffer).await.unwrap();
                data.extend_from_slice(&buffer[..read]);
                if let Some(end) = data.windows(4).position(|window| window == b"\r\n\r\n") {
                    break end;
                }
            };
            let head = String::from_utf8(data[..header_end].to_vec()).unwrap();
            let mut lines = head.split("\r\n");
            let line = lines.next().unwrap().to_owned();
            let headers: Vec<(String, String)> = lines
                .map(|header| {
                    let (name, value) = header.split_once(':').unwrap();
                    (name.to_ascii_lowercase(), value.trim().to_owned())
                })
                .collect();
            let length: usize = headers
                .iter()
                .find(|(name, _)| name == "content-length")
                .map_or(0, |(_, value)| value.parse().unwrap());
            while data.len() < header_end + 4 + length {
                let read = stream.read(&mut buffer).await.unwrap();
                data.extend_from_slice(&buffer[..read]);
            }
            let body = data[header_end + 4..header_end + 4 + length].to_vec();
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.shutdown().await.unwrap();
            received.push(Received {
                line,
                headers,
                body,
            });
        }
        received
    });
    (address, handle)
}

fn response(status: &str, headers: &[&str], body: &str) -> String {
    let mut text = format!("HTTP/1.1 {status}\r\nconnection: close\r\n");
    for header in headers {
        text.push_str(header);
        text.push_str("\r\n");
    }
    let _ = write!(text, "content-length: {}\r\n\r\n{body}", body.len());
    text
}

/// Invented S3 credentials, read from a secrets directory of their own.
fn credentials() -> S3Credentials {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let directory = std::env::temp_dir().join(format!(
        "accipiter-s3-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join("storage_durable");
    std::fs::write(&file, "invented-key-id\ninvented-secret\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    SecretReader::open(&directory)
        .unwrap()
        .s3_credentials(&SecretReference::named("storage_durable").unwrap())
        .unwrap()
}

/// The clock at 2026-11-28T00:00:00Z.
fn clock() -> TestClock {
    TestClock::new(UtcTimestamp::from_unix_nanoseconds(
        1_795_824_000 * 1_000_000_000,
    ))
}

/// The client of the bucket `accipiter-durable` at `endpoint`, path-style.
fn bucket(endpoint: &str) -> S3Bucket {
    let address = BucketAddress {
        endpoint,
        region: REGION,
        path_style: true,
        bucket: "accipiter-durable",
        allow_http: true,
    };
    S3Bucket::new(&address, credentials(), Arc::new(clock())).unwrap()
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn tec_4_3_a_conditional_put_is_signed_and_its_outcome_read() {
    block_on(async {
        let (endpoint, server) = serve(vec![
            response("200 OK", &["etag: \"e1\""], ""),
            response("412 Precondition Failed", &[], "<Error/>"),
            response("409 Conflict", &[], "<Error/>"),
            response("501 Not Implemented", &[], "<Error/>"),
        ])
        .await;
        let bucket = bucket(&endpoint);
        let put = |condition| bucket.put("models/active v1", b"model-a".to_vec(), condition);
        assert_eq!(
            put(PutCondition::IfAbsent).await,
            Ok(PutOutcome::Written(Some("\"e1\"".to_owned())))
        );
        assert_eq!(
            put(PutCondition::IfUnchanged("\"e0\"")).await,
            Ok(PutOutcome::PreconditionFailed)
        );
        assert_eq!(
            put(PutCondition::IfAbsent).await,
            Ok(PutOutcome::PreconditionFailed)
        );
        assert_eq!(
            put(PutCondition::IfAbsent).await,
            Err(S3Error::NotImplemented)
        );
        let received = server.await.unwrap();
        let first = &received[0];
        assert_eq!(
            first.line,
            "PUT /accipiter-durable/models/active%20v1 HTTP/1.1"
        );
        assert_eq!(first.body, b"model-a");
        assert_eq!(first.header("if-none-match"), Some("*"));
        assert_eq!(first.header("x-amz-date"), Some("20261128T000000Z"));
        assert_eq!(
            first.header("x-amz-content-sha256"),
            Some(payload_sha256(b"model-a").as_str())
        );
        let host = endpoint.strip_prefix("http://").unwrap();
        assert_eq!(first.header("host"), Some(host));
        assert!(first.header("authorization").unwrap().starts_with(
            "AWS4-HMAC-SHA256 Credential=invented-key-id/20261128/us-east-1/s3/aws4_request,\
                 SignedHeaders=host;if-none-match;x-amz-content-sha256;x-amz-date,Signature="
        ));
        assert_eq!(received[1].header("if-match"), Some("\"e0\""));
        assert_eq!(received[1].header("if-none-match"), None);
    });
}

#[test]
fn tec_4_3_get_head_and_failures() {
    block_on(async {
        let (endpoint, server) = serve(vec![
            response("200 OK", &["etag: \"e2\""], "stored"),
            response("404 Not Found", &[], "<Error/>"),
            response("200 OK", &["etag: \"e2\""], ""),
            response("404 Not Found", &[], ""),
            response("500 Internal Server Error", &[], "secret detail"),
        ])
        .await;
        let bucket = bucket(&endpoint);
        let object = bucket.get("receipts/1").await.unwrap().unwrap();
        assert_eq!(object.bytes, b"stored");
        assert_eq!(object.entity_tag.as_deref(), Some("\"e2\""));
        assert_eq!(bucket.get("receipts/2").await, Ok(None));
        assert_eq!(bucket.head("receipts/1").await, Ok(Some(0)));
        assert_eq!(bucket.head("receipts/2").await, Ok(None));
        assert_eq!(
            bucket.put("x", Vec::new(), PutCondition::None).await,
            Err(S3Error::Unavailable)
        );
        let received = server.await.unwrap();
        assert_eq!(
            received[0].line,
            "GET /accipiter-durable/receipts/1 HTTP/1.1"
        );
        assert_eq!(
            received[2].line,
            "HEAD /accipiter-durable/receipts/1 HTTP/1.1"
        );
        assert_eq!(
            received[0].header("x-amz-content-sha256"),
            Some(EMPTY_PAYLOAD_SHA256)
        );
    });
}

#[test]
fn tec_4_3_a_listing_follows_its_continuation_tokens() {
    block_on(async {
        let first = "<ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">\
            <IsTruncated>true</IsTruncated><Contents><Key>audit/1</Key><Size>3</Size></Contents>\
            <NextContinuationToken>token/=1</NextContinuationToken></ListBucketResult>";
        let second = "<ListBucketResult><IsTruncated>false</IsTruncated>\
            <Contents><Key>audit/2</Key><Size>4</Size></Contents></ListBucketResult>";
        let (endpoint, server) = serve(vec![
            response("200 OK", &[], first),
            response("200 OK", &[], second),
            response("403 Forbidden", &[], "<Error/>"),
        ])
        .await;
        let bucket = bucket(&endpoint);
        let objects = bucket.list("audit/").await.unwrap();
        let listed: Vec<(&str, u64)> = objects
            .iter()
            .map(|object| (object.key.as_str(), object.size))
            .collect();
        assert_eq!(listed, [("audit/1", 3), ("audit/2", 4)]);
        assert_eq!(bucket.list("").await, Err(S3Error::Unavailable));
        let received = server.await.unwrap();
        assert_eq!(
            received[0].line,
            "GET /accipiter-durable/?list-type=2&max-keys=1000&prefix=audit%2F HTTP/1.1"
        );
        assert_eq!(
            received[1].line,
            "GET /accipiter-durable/?list-type=2&max-keys=1000&prefix=audit%2F\
             &continuation-token=token%2F%3D1 HTTP/1.1"
        );
    });
}

#[test]
fn tec_4_3_an_endpoint_is_https_unless_http_is_allowed() {
    for endpoint in [
        "s3.company.example",
        "ftp://s3",
        "https://",
        "https://a/b",
        "https://a b",
    ] {
        let address = BucketAddress {
            endpoint,
            region: REGION,
            path_style: true,
            bucket: "b",
            allow_http: true,
        };
        assert!(
            matches!(
                S3Bucket::new(&address, credentials(), Arc::new(clock())),
                Err(S3Error::Unavailable)
            ),
            "{endpoint}"
        );
    }
    let address = BucketAddress {
        endpoint: "http://127.0.0.1:9",
        region: REGION,
        path_style: false,
        bucket: "b",
        allow_http: false,
    };
    assert!(matches!(
        S3Bucket::new(&address, credentials(), Arc::new(clock())),
        Err(S3Error::Unavailable)
    ));
}

/// The durable place declared on the bucket `accipiter-durable` at `endpoint`, with the
/// invented credentials of [`credentials`]; the other places are local.
fn durable_declaration(endpoint: &str) -> (StorageDeclaration, SecretReader) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!(
        "accipiter-s3-place-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&root);
    let made = |name: &str| {
        let path = root.join(name);
        std::fs::create_dir_all(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        path
    };
    let secrets = made("secrets");
    let file = secrets.join("storage_durable");
    std::fs::write(&file, "invented-key-id\ninvented-secret\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let local = |name: &str| PlaceDeclaration {
        location: PlaceLocation::Local { path: made(name) },
        max_bytes: MaxBytes::new(1 << 20).unwrap(),
    };
    let declaration = StorageDeclaration {
        s3: Some(
            S3Endpoint::new(endpoint, REGION, true, Transport::DevelopmentAllowsHttp).unwrap(),
        ),
        durable: PlaceDeclaration {
            location: PlaceLocation::S3 {
                bucket: BucketName::from_url("s3://accipiter-durable").unwrap(),
                credentials: SecretReference::named("storage_durable").unwrap(),
            },
            max_bytes: MaxBytes::new(1 << 20).unwrap(),
        },
        durable_expiry: None,
        seals: local("seals"),
        work: local("work"),
        local_temporary: LocalDeclaration {
            path: made("local_temp"),
            max_bytes: MaxBytes::new(1 << 20).unwrap(),
        },
        seals_copy: None,
    };
    (declaration, SecretReader::open(secrets).unwrap())
}

#[test]
fn ops_2_2_the_storage_interface_sends_only_reads_and_conditional_writes() {
    block_on(async {
        let empty = "<ListBucketResult><IsTruncated>false</IsTruncated></ListBucketResult>";
        let (endpoint, server) = serve(vec![
            response("200 OK", &[], empty),
            response("200 OK", &["etag: \"e1\""], ""),
            response("200 OK", &["etag: \"e1\""], ""),
            response("200 OK", &["etag: \"e2\""], ""),
            response("200 OK", &["etag: \"e2\""], "stored"),
            response("200 OK", &[], empty),
        ])
        .await;
        let (declaration, secrets) = durable_declaration(&endpoint);
        let clock: Arc<dyn Clock> = Arc::new(clock());
        let place = open_place(PlaceKind::Durable, &declaration, &secrets, clock)
            .await
            .unwrap();
        // The storage interface every component writes and reads through: it offers no
        // deletion and no unconditional write.
        let key = ObjectKey::new("models/active").unwrap();
        let created = ObjectStore::create(&place, &key, b"m".to_vec()).await;
        let Ok(ConditionalWrite::Written(version)) = created else {
            panic!("the first write is confirmed: {created:?}");
        };
        ObjectStore::update(&place, &key, b"n".to_vec(), &version)
            .await
            .unwrap();
        ObjectStore::read(&place, &key).await.unwrap();
        ObjectStore::list(&place, None).await.unwrap();
        let received = server.await.unwrap();
        assert_eq!(received.len(), 6);
        for request in &received {
            let method = request.line.split(' ').next().unwrap();
            match method {
                "GET" | "HEAD" => {}
                "PUT" => assert!(
                    request.header("if-none-match") == Some("*")
                        || request.header("if-match").is_some(),
                    "a write without a condition: {}",
                    request.line
                ),
                other => panic!("{other} is neither a read nor a conditional write"),
            }
        }
        let methods: Vec<&str> = received
            .iter()
            .map(|request| request.line.split(' ').next().unwrap())
            .collect();
        assert_eq!(methods, ["GET", "PUT", "HEAD", "PUT", "GET", "GET"]);
    });
}
