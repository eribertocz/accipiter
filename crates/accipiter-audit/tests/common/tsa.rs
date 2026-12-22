//! A time-stamp service of the tests (TST-3): it reads the `TimeStampReq` it receives and
//! answers a `TimeStampResp` whose token is a CMS `SignedData` over a `TSTInfo`, signed with RSA
//! (PKCS #1 v1.5, SHA-256) or ECDSA (P-256, SHA-256) through `aws-lc-rs`. Every key and
//! certificate is invented; the certificate holds the public key and is never verified as a
//! chain. A test can make it fail, answer another nonce, sign with another key or refuse.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_audit::{
    DeclaredService, ExchangeFailed, PinnedCertificate, ServiceName, TimestampAuthority,
    TimestampExchange,
};
use accipiter_ports::{Clock, PortFuture};
use aws_lc_rs::digest::{SHA256 as DIGEST_SHA256, digest};
use aws_lc_rs::rsa::{KeyPair as RsaKeyPair, KeySize};
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair, RSA_PKCS1_SHA256,
};
use cms::cert::IssuerAndSerialNumber;
use cms::content_info::{CmsVersion, ContentInfo};
use cms::signed_data::{
    EncapsulatedContentInfo, SignedData, SignerIdentifier, SignerInfo, SignerInfos,
};
use der::asn1::{
    BitString, GeneralizedTime, Int, ObjectIdentifier, OctetString, SetOfVec, Uint, UtcTime,
};
use der::{Any, Decode, Encode, Sequence};
use x509_cert::attr::Attribute;
use x509_cert::certificate::{Certificate, TbsCertificate, Version};
use x509_cert::name::Name;
use x509_cert::serial_number::SerialNumber;
use x509_cert::spki::{AlgorithmIdentifierOwned, SubjectPublicKeyInfoOwned};
use x509_cert::time::{Time as CertificateTime, Validity};

use super::Time;

const SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.1");
const SIGNED_DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.2");
const TST_INFO: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.16.1.4");
const CONTENT_TYPE: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.3");
const MESSAGE_DIGEST: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.4");
const RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
const RSA_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.11");
const EC: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
const P256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.3.1.7");
const ECDSA_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.4.3.2");
const POLICY: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.6.1.4.1.99999.1");

#[derive(Clone, Debug, Eq, PartialEq, Sequence)]
pub struct MessageImprint {
    pub hash_algorithm: AlgorithmIdentifierOwned,
    pub hashed_message: OctetString,
}

#[derive(Clone, Debug, Eq, PartialEq, Sequence)]
pub struct TimeStampReq {
    pub version: u8,
    pub message_imprint: MessageImprint,
    pub req_policy: Option<ObjectIdentifier>,
    pub nonce: Option<Uint>,
    #[asn1(default = "Default::default")]
    pub cert_req: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Sequence)]
struct PkiStatusInfo {
    status: u8,
}

#[derive(Clone, Debug, Eq, PartialEq, Sequence)]
struct TimeStampResp {
    status: PkiStatusInfo,
    time_stamp_token: Option<ContentInfo>,
}

#[derive(Clone, Debug, Eq, PartialEq, Sequence)]
struct TstInfo {
    version: u8,
    policy: ObjectIdentifier,
    message_imprint: MessageImprint,
    serial_number: Int,
    gen_time: GeneralizedTime,
    nonce: Option<Uint>,
}

/// A key the service signs with.
pub enum Signer {
    Rsa(RsaKeyPair),
    Ecdsa(EcdsaKeyPair),
}

impl Signer {
    pub fn rsa() -> Self {
        Self::Rsa(RsaKeyPair::generate(KeySize::Rsa2048).unwrap())
    }

    pub fn ecdsa() -> Self {
        Self::Ecdsa(EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap())
    }

    fn algorithms(&self) -> (AlgorithmIdentifierOwned, AlgorithmIdentifierOwned) {
        match self {
            Self::Rsa(_) => (
                AlgorithmIdentifierOwned {
                    oid: RSA,
                    parameters: Some(Any::null()),
                },
                AlgorithmIdentifierOwned {
                    oid: RSA_SHA256,
                    parameters: Some(Any::null()),
                },
            ),
            Self::Ecdsa(_) => (
                AlgorithmIdentifierOwned {
                    oid: EC,
                    parameters: Some(Any::encode_from(&P256).unwrap()),
                },
                AlgorithmIdentifierOwned {
                    oid: ECDSA_SHA256,
                    parameters: None,
                },
            ),
        }
    }

    fn public_key(&self) -> Vec<u8> {
        match self {
            Self::Rsa(pair) => pair.public_key().as_ref().to_vec(),
            Self::Ecdsa(pair) => pair.public_key().as_ref().to_vec(),
        }
    }

    fn sign(&self, message: &[u8]) -> Vec<u8> {
        let hashed = digest(&DIGEST_SHA256, message);
        match self {
            Self::Rsa(pair) => {
                let mut signature = vec![0; pair.public_modulus_len()];
                pair.sign_digest(&RSA_PKCS1_SHA256, &hashed, &mut signature)
                    .unwrap();
                signature
            }
            Self::Ecdsa(pair) => pair.sign_digest(&hashed).unwrap().as_ref().to_vec(),
        }
    }

    /// An invented certificate holding the public key of this signer.
    pub fn certificate(&self) -> Vec<u8> {
        let (key_algorithm, signature_algorithm) = self.algorithms();
        let time = |seconds| {
            CertificateTime::UtcTime(
                UtcTime::from_unix_duration(Duration::from_secs(seconds)).unwrap(),
            )
        };
        let tbs = TbsCertificate {
            version: Version::V3,
            serial_number: SerialNumber::new(&[1]).unwrap(),
            signature: signature_algorithm.clone(),
            issuer: Name::default(),
            validity: Validity {
                not_before: time(1_700_000_000),
                not_after: time(2_400_000_000),
            },
            subject: Name::default(),
            subject_public_key_info: SubjectPublicKeyInfoOwned {
                algorithm: key_algorithm,
                subject_public_key: BitString::from_bytes(&self.public_key()).unwrap(),
            },
            issuer_unique_id: None,
            subject_unique_id: None,
            extensions: None,
        };
        Certificate {
            tbs_certificate: tbs,
            signature_algorithm,
            signature: BitString::from_bytes(&[0]).unwrap(),
        }
        .to_der()
        .unwrap()
    }
}

/// How the service answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Behavior {
    Grant,
    Down,
    OtherNonce,
    OtherSigner,
    Refuse,
    Late,
}

pub struct TestTsa {
    signer: Signer,
    other: Signer,
    time: Time,
    pub behavior: Mutex<Behavior>,
    pub requests: Mutex<Vec<Vec<u8>>>,
}

impl TestTsa {
    pub fn new(signer: Signer, time: Time) -> Arc<Self> {
        Arc::new(Self {
            signer,
            other: Signer::ecdsa(),
            time,
            behavior: Mutex::new(Behavior::Grant),
            requests: Mutex::new(Vec::new()),
        })
    }

    pub fn set(&self, behavior: Behavior) {
        *self.behavior.lock().unwrap() = behavior;
    }

    /// The service named `name`, reached through this test service.
    pub fn authority(self: &Arc<Self>, name: &str) -> TimestampAuthority {
        TimestampAuthority {
            declared: self.declared(name),
            exchange: Arc::new(Exchange(Arc::clone(self))),
        }
    }

    pub fn declared(&self, name: &str) -> DeclaredService {
        DeclaredService {
            name: ServiceName::new(name).unwrap(),
            certificate: PinnedCertificate::from_der(&self.signer.certificate()).unwrap(),
        }
    }

    fn answer(&self, request: &[u8]) -> Result<Vec<u8>, ExchangeFailed> {
        self.requests.lock().unwrap().push(request.to_vec());
        let behavior = *self.behavior.lock().unwrap();
        let request = TimeStampReq::from_der(request).map_err(|_| ExchangeFailed)?;
        match behavior {
            Behavior::Down => return Err(ExchangeFailed),
            Behavior::Refuse => {
                let response = TimeStampResp {
                    status: PkiStatusInfo { status: 2 },
                    time_stamp_token: None,
                };
                return Ok(response.to_der().unwrap());
            }
            _ => {}
        }
        let mut nonce = request.nonce.clone();
        if behavior == Behavior::OtherNonce {
            nonce = Some(Uint::new(&[9, 9, 9]).unwrap());
        }
        let mut seconds =
            u64::try_from(self.time.now_utc().unix_nanoseconds() / 1_000_000_000).unwrap();
        if behavior == Behavior::Late {
            seconds += 301;
        }
        let info = TstInfo {
            version: 1,
            policy: POLICY,
            message_imprint: request.message_imprint,
            serial_number: Int::new(&[7]).unwrap(),
            gen_time: GeneralizedTime::from_unix_duration(Duration::from_secs(seconds)).unwrap(),
            nonce,
        };
        let signer = if behavior == Behavior::OtherSigner {
            &self.other
        } else {
            &self.signer
        };
        Ok(token_response(&info.to_der().unwrap(), signer))
    }
}

fn attribute(oid: ObjectIdentifier, value: Any) -> Attribute {
    Attribute {
        oid,
        values: SetOfVec::try_from(vec![value]).unwrap(),
    }
}

/// The `TimeStampResp` `granted` with the token over `content`, signed by `signer`.
fn token_response(content: &[u8], signer: &Signer) -> Vec<u8> {
    let sha256 = AlgorithmIdentifierOwned {
        oid: SHA256,
        parameters: None,
    };
    let attributes = SetOfVec::try_from(vec![
        attribute(CONTENT_TYPE, Any::encode_from(&TST_INFO).unwrap()),
        attribute(
            MESSAGE_DIGEST,
            Any::encode_from(&OctetString::new(digest(&DIGEST_SHA256, content).as_ref()).unwrap())
                .unwrap(),
        ),
    ])
    .unwrap();
    let signature = signer.sign(&attributes.to_der().unwrap());
    let info = SignerInfo {
        version: CmsVersion::V1,
        sid: SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
            issuer: Name::default(),
            serial_number: SerialNumber::new(&[1]).unwrap(),
        }),
        digest_alg: sha256.clone(),
        signed_attrs: Some(attributes),
        signature_algorithm: signer.algorithms().1,
        signature: OctetString::new(signature).unwrap(),
        unsigned_attrs: None,
    };
    let data = SignedData {
        version: CmsVersion::V3,
        digest_algorithms: SetOfVec::try_from(vec![sha256]).unwrap(),
        encap_content_info: EncapsulatedContentInfo {
            econtent_type: TST_INFO,
            econtent: Some(Any::encode_from(&OctetString::new(content).unwrap()).unwrap()),
        },
        certificates: None,
        crls: None,
        signer_infos: SignerInfos(SetOfVec::try_from(vec![info]).unwrap()),
    };
    TimeStampResp {
        status: PkiStatusInfo { status: 0 },
        time_stamp_token: Some(ContentInfo {
            content_type: SIGNED_DATA,
            content: Any::encode_from(&data).unwrap(),
        }),
    }
    .to_der()
    .unwrap()
}

struct Exchange(Arc<TestTsa>);

impl TimestampExchange for Exchange {
    fn exchange<'a>(
        &'a self,
        request: &'a [u8],
    ) -> PortFuture<'a, Result<Vec<u8>, ExchangeFailed>> {
        Box::pin(std::future::ready(self.0.answer(request)))
    }
}

/// The time stamps of the seals place of `places`: the key text of each `.tsr`, in order.
pub fn stamps(store: &super::MemoryStore) -> Vec<String> {
    store
        .stored()
        .into_iter()
        .map(|(key, _)| key.as_str().to_owned())
        .filter(|key| key.rsplit('.').next() == Some("tsr"))
        .collect()
}

/// The `TimeStampReq` of `bytes`, as the test service reads it.
pub fn read_request(bytes: &[u8]) -> TimeStampReq {
    TimeStampReq::from_der(bytes).unwrap()
}
