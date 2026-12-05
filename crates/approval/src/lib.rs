use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

mod key;
mod registration;

pub use key::{
    Algorithm, ES256, ES384, ML_DSA_44, ML_DSA_65, ML_DSA_87, OFFERED, PublicKey, RS256,
    UnknownAlgorithm, public_key,
};
pub use registration::{Registered, registered_key};

pub const CAPABILITY: &str = "io.sewa.approval";
pub const APPROVAL_TYPE: &str = "approval";
pub const RESULT_TYPE: &str = "result";
pub const PROGRESS_TYPE: &str = "progress";

const HEADER: &str = "sewa approval v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostPlan {
    pub host_id: Uuid,
    pub instance_uid: Uuid,
    pub config_hash: String,
    pub plan_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    pub approval_id: Uuid,
    pub change_id: Uuid,
    pub hosts: Vec<HostPlan>,
}

impl Approval {
    pub fn signed_text(&self) -> String {
        let mut hosts: Vec<&HostPlan> = self.hosts.iter().collect();
        hosts.sort_by_key(|host| host.host_id);
        let mut text = format!(
            "{HEADER}\napproval {}\nchange {}\n",
            self.approval_id, self.change_id
        );
        for host in hosts {
            text.push_str(&format!(
                "host {} instance {} config {} plan {}\n",
                host.host_id, host.instance_uid, host.config_hash, host.plan_hash
            ));
        }
        text
    }

    pub fn challenge(&self) -> [u8; 32] {
        Sha256::digest(self.signed_text().as_bytes()).into()
    }

    pub fn host(&self, instance_uid: Uuid) -> Option<&HostPlan> {
        self.hosts
            .iter()
            .find(|host| host.instance_uid == instance_uid)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assertion {
    pub credential_id: String,
    pub authenticator_data: String,
    pub client_data_json: String,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    #[serde(flatten)]
    pub approval: Approval,
    pub assertion: Assertion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub approval_id: Uuid,
    pub change_id: Uuid,
    pub status: String,
    pub plan_hash: Option<String>,
    pub log: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub approval_id: Uuid,
    pub change_id: Uuid,
    pub step: String,
    pub started_at: i64,
    pub at: i64,
    pub log: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approver {
    pub id: String,
    pub public_key: String,
    pub login: String,
    #[serde(default)]
    pub algorithm: Algorithm,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pinned {
    pub rp_id: String,
    pub origin: String,
    pub keys: Vec<Approver>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    NoKeys,
    UnknownKey,
    Malformed,
    WrongType,
    WrongChallenge,
    WrongOrigin,
    WrongRpId,
    NotPresent,
    NotVerified,
    BadSignature,
    NoCredential,
    WrongCredential,
    UnsupportedAlgorithm,
    WrongAlgorithm,
    WeakKey,
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoKeys => "no approver key is pinned",
            Self::UnknownKey => "the key is not a pinned approver key",
            Self::Malformed => "the assertion does not decode",
            Self::WrongType => "the client data is not of the expected type",
            Self::WrongChallenge => "the challenge does not match",
            Self::WrongOrigin => "the origin does not match",
            Self::WrongRpId => "the relying party does not match",
            Self::NotPresent => "the authenticator saw no user",
            Self::NotVerified => "the authenticator did not verify the user",
            Self::BadSignature => "the signature does not verify",
            Self::NoCredential => "the authenticator data has no attested credential",
            Self::WrongCredential => "the attested credential is not the registered one",
            Self::UnsupportedAlgorithm => "the key algorithm is not supported",
            Self::WrongAlgorithm => "the key algorithm is not the one the client reported",
            Self::WeakKey => "the key is too weak",
        })
    }
}

pub fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn decode(text: &str) -> Result<Vec<u8>, Rejection> {
    URL_SAFE_NO_PAD
        .decode(text.trim_end_matches('='))
        .map_err(|_| Rejection::Malformed)
}

pub fn approver_key(approver: &Approver) -> Result<PublicKey, Rejection> {
    public_key(approver.algorithm, &decode(&approver.public_key)?)
}

pub fn check_client_data(
    client_data_json: &[u8],
    kind: &str,
    challenge: &[u8],
    origin: &str,
) -> Result<(), Rejection> {
    #[derive(Deserialize)]
    struct ClientData {
        #[serde(rename = "type")]
        kind: String,
        challenge: String,
        origin: String,
        #[serde(rename = "crossOrigin", default)]
        cross_origin: bool,
    }
    let data: ClientData =
        serde_json::from_slice(client_data_json).map_err(|_| Rejection::Malformed)?;
    if data.kind != kind {
        return Err(Rejection::WrongType);
    }
    if decode(&data.challenge)? != challenge {
        return Err(Rejection::WrongChallenge);
    }
    if data.origin != origin || data.cross_origin {
        return Err(Rejection::WrongOrigin);
    }
    Ok(())
}

pub fn verify<'a>(
    pinned: &'a Pinned,
    assertion: &Assertion,
    challenge: &[u8],
) -> Result<&'a Approver, Rejection> {
    if pinned.keys.is_empty() {
        return Err(Rejection::NoKeys);
    }
    let approver = pinned
        .keys
        .iter()
        .find(|key| key.id == assertion.credential_id.trim_end_matches('='))
        .ok_or(Rejection::UnknownKey)?;
    let key = approver_key(approver)?;
    let client_data = decode(&assertion.client_data_json)?;
    check_client_data(&client_data, "webauthn.get", challenge, &pinned.origin)?;
    let authenticator_data = decode(&assertion.authenticator_data)?;
    if authenticator_data.len() < 37 {
        return Err(Rejection::Malformed);
    }
    let rp_id_hash = Sha256::digest(pinned.rp_id.as_bytes());
    if authenticator_data[..32] != rp_id_hash[..] {
        return Err(Rejection::WrongRpId);
    }
    let flags = authenticator_data[32];
    if flags & 0x01 == 0 {
        return Err(Rejection::NotPresent);
    }
    if flags & 0x04 == 0 {
        return Err(Rejection::NotVerified);
    }
    let signature = decode(&assertion.signature)?;
    let mut signed = authenticator_data;
    signed.extend_from_slice(&Sha256::digest(&client_data));
    key.verify(&signed, &signature)?;
    Ok(approver)
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    use aws_lc_rs::rand::{SecureRandom, SystemRandom};
    use aws_lc_rs::rsa::KeySize;
    use aws_lc_rs::signature::{
        ECDSA_P384_SHA384_ASN1_SIGNING, EcdsaKeyPair, KeyPair, RSA_PKCS1_SHA256, RsaKeyPair,
    };
    use ciborium::Value;
    use der::Decode;
    use ml_dsa::{MlDsa44, MlDsa65, MlDsa87, MlDsaParams, Signer};
    use p256::ecdsa::Signature;
    use p256::pkcs8::EncodePublicKey;
    use pkcs1::RsaPublicKeyRef;
    use sha2::{Digest, Sha256};

    use super::{Algorithm, Approver, Assertion, encode};

    enum Key {
        Es256(p256::ecdsa::SigningKey),
        Es384(EcdsaKeyPair),
        Rs256(RsaKeyPair),
        MlDsa44(Box<ml_dsa::SigningKey<MlDsa44>>),
        MlDsa65(Box<ml_dsa::SigningKey<MlDsa65>>),
        MlDsa87(Box<ml_dsa::SigningKey<MlDsa87>>),
    }

    pub struct Authenticator {
        pub id: Vec<u8>,
        key: Key,
    }

    fn random<const N: usize>() -> [u8; N] {
        let mut bytes = [0; N];
        SystemRandom::new().fill(&mut bytes).expect("random bytes");
        bytes
    }

    fn ml_dsa<P: MlDsaParams>() -> Box<ml_dsa::SigningKey<P>> {
        Box::new(ml_dsa::SigningKey::from_seed(&random::<32>().into()))
    }

    fn ml_dsa_public<P: MlDsaParams>(key: &ml_dsa::SigningKey<P>) -> Vec<u8> {
        key.expanded_key().verifying_key().encode().to_vec()
    }

    fn ml_dsa_sign<P: MlDsaParams>(key: &ml_dsa::SigningKey<P>, message: &[u8]) -> Vec<u8> {
        key.sign(message).encode().to_vec()
    }

    impl Authenticator {
        pub fn new(seed: u8) -> Self {
            Self {
                id: vec![seed; 16],
                key: Key::Es256(
                    p256::ecdsa::SigningKey::from_slice(&[seed; 32]).expect("a valid scalar"),
                ),
            }
        }

        pub fn generate(algorithm: Algorithm, seed: u8) -> Self {
            let key = match algorithm {
                Algorithm::Es256 => Key::Es256(
                    p256::ecdsa::SigningKey::from_slice(&random::<32>()).expect("a valid scalar"),
                ),
                Algorithm::Es384 => Key::Es384(
                    EcdsaKeyPair::generate(&ECDSA_P384_SHA384_ASN1_SIGNING).expect("a P-384 key"),
                ),
                Algorithm::Rs256 => {
                    Key::Rs256(RsaKeyPair::generate(KeySize::Rsa2048).expect("an RSA key"))
                }
                Algorithm::MlDsa44 => Key::MlDsa44(ml_dsa()),
                Algorithm::MlDsa65 => Key::MlDsa65(ml_dsa()),
                Algorithm::MlDsa87 => Key::MlDsa87(ml_dsa()),
            };
            Self {
                id: vec![seed; 16],
                key,
            }
        }

        pub fn algorithm(&self) -> Algorithm {
            match self.key {
                Key::Es256(_) => Algorithm::Es256,
                Key::Es384(_) => Algorithm::Es384,
                Key::Rs256(_) => Algorithm::Rs256,
                Key::MlDsa44(_) => Algorithm::MlDsa44,
                Key::MlDsa65(_) => Algorithm::MlDsa65,
                Key::MlDsa87(_) => Algorithm::MlDsa87,
            }
        }

        pub fn stored_key(&self) -> Vec<u8> {
            match &self.key {
                Key::Es256(key) => key
                    .verifying_key()
                    .to_public_key_der()
                    .expect("a P-256 key encodes")
                    .as_bytes()
                    .to_vec(),
                Key::Es384(key) => {
                    let point = key.public_key().as_ref();
                    crate::key::es384_spki(&point[1..49], &point[49..]).expect("a P-384 point")
                }
                Key::Rs256(key) => {
                    let (modulus, exponent) = self.rsa_components(key);
                    crate::key::rs256_spki(&modulus, &exponent).expect("an RSA key")
                }
                Key::MlDsa44(key) => ml_dsa_public(key),
                Key::MlDsa65(key) => ml_dsa_public(key),
                Key::MlDsa87(key) => ml_dsa_public(key),
            }
        }

        fn rsa_components(&self, key: &RsaKeyPair) -> (Vec<u8>, Vec<u8>) {
            let parsed =
                RsaPublicKeyRef::from_der(key.public_key().as_ref()).expect("a PKCS#1 key");
            (
                parsed.modulus.as_bytes().to_vec(),
                parsed.public_exponent.as_bytes().to_vec(),
            )
        }

        pub fn public_key(&self) -> String {
            encode(&self.stored_key())
        }

        pub fn approver(&self, login: &str) -> Approver {
            Approver {
                id: encode(&self.id),
                public_key: self.public_key(),
                login: login.to_owned(),
                algorithm: self.algorithm(),
            }
        }

        pub fn cose_key(&self) -> Vec<(Value, Value)> {
            let int = |value: i64| Value::Integer(value.into());
            let bytes = |value: &[u8]| Value::Bytes(value.to_vec());
            let alg = (int(3), int(self.algorithm().cose()));
            match &self.key {
                Key::Es256(_) => panic!("sewa does not register new ES256 keys"),
                Key::Es384(key) => {
                    let point = key.public_key().as_ref();
                    vec![
                        (int(1), int(2)),
                        alg,
                        (int(-1), int(2)),
                        (int(-2), bytes(&point[1..49])),
                        (int(-3), bytes(&point[49..])),
                    ]
                }
                Key::Rs256(key) => {
                    let (modulus, exponent) = self.rsa_components(key);
                    vec![
                        (int(1), int(3)),
                        alg,
                        (int(-1), bytes(&modulus)),
                        (int(-2), bytes(&exponent)),
                    ]
                }
                Key::MlDsa44(_) | Key::MlDsa65(_) | Key::MlDsa87(_) => {
                    vec![(int(1), int(7)), alg, (int(-1), bytes(&self.stored_key()))]
                }
            }
        }

        pub fn cbor(value: &Value) -> Vec<u8> {
            let mut bytes = Vec::new();
            ciborium::into_writer(value, &mut bytes).expect("CBOR encodes");
            bytes
        }

        pub fn attested_data(&self, rp_id: &str, flags: u8, tail: &[u8]) -> Vec<u8> {
            let mut data = Sha256::digest(rp_id.as_bytes()).to_vec();
            data.push(flags);
            data.extend_from_slice(&[0, 0, 0, 0]);
            data.extend_from_slice(&[0; 16]);
            let length = u16::try_from(self.id.len()).expect("a short credential ID");
            data.extend_from_slice(&length.to_be_bytes());
            data.extend_from_slice(&self.id);
            data.extend_from_slice(tail);
            data
        }

        pub fn registration_data(&self, rp_id: &str) -> Vec<u8> {
            let cose = Self::cbor(&Value::Map(self.cose_key()));
            self.attested_data(rp_id, 0x45, &cose)
        }

        pub fn sign(&self, message: &[u8]) -> Vec<u8> {
            let rng = SystemRandom::new();
            match &self.key {
                Key::Es256(key) => {
                    let signature: Signature = key.sign(message);
                    signature.to_der().as_bytes().to_vec()
                }
                Key::Es384(key) => key.sign(&rng, message).expect("signs").as_ref().to_vec(),
                Key::Rs256(key) => {
                    let mut signature = vec![0; key.public_modulus_len()];
                    key.sign(&RSA_PKCS1_SHA256, &rng, message, &mut signature)
                        .expect("signs");
                    signature
                }
                Key::MlDsa44(key) => ml_dsa_sign(key, message),
                Key::MlDsa65(key) => ml_dsa_sign(key, message),
                Key::MlDsa87(key) => ml_dsa_sign(key, message),
            }
        }

        pub fn client_data(kind: &str, challenge: &[u8], origin: &str) -> Vec<u8> {
            serde_json::json!({
                "type": kind,
                "challenge": encode(challenge),
                "origin": origin,
                "crossOrigin": false,
            })
            .to_string()
            .into_bytes()
        }

        pub fn assert(&self, rp_id: &str, origin: &str, challenge: &[u8]) -> Assertion {
            let client_data = Self::client_data("webauthn.get", challenge, origin);
            let mut authenticator_data = Sha256::digest(rp_id.as_bytes()).to_vec();
            authenticator_data.push(0x05);
            authenticator_data.extend_from_slice(&[0, 0, 0, 1]);
            let mut signed = authenticator_data.clone();
            signed.extend_from_slice(&Sha256::digest(&client_data));
            Assertion {
                credential_id: encode(&self.id),
                authenticator_data: encode(&authenticator_data),
                client_data_json: encode(&client_data),
                signature: encode(&self.sign(&signed)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::Authenticator;
    use super::*;

    const RP_ID: &str = "sewa.example.com";
    const ORIGIN: &str = "https://sewa.example.com";

    fn approval() -> Approval {
        Approval {
            approval_id: Uuid::from_u128(4),
            change_id: Uuid::from_u128(1),
            hosts: vec![
                HostPlan {
                    host_id: Uuid::from_u128(3),
                    instance_uid: Uuid::from_u128(30),
                    config_hash: "c3".to_owned(),
                    plan_hash: "p3".to_owned(),
                },
                HostPlan {
                    host_id: Uuid::from_u128(2),
                    instance_uid: Uuid::from_u128(20),
                    config_hash: "c2".to_owned(),
                    plan_hash: "p2".to_owned(),
                },
            ],
        }
    }

    fn pinned(authenticator: &Authenticator) -> Pinned {
        Pinned {
            rp_id: RP_ID.to_owned(),
            origin: ORIGIN.to_owned(),
            keys: vec![authenticator.approver("admin@example.com")],
        }
    }

    #[test]
    fn the_signed_text_lists_hosts_in_order() {
        assert_eq!(
            approval().signed_text(),
            "sewa approval v1\n\
             approval 00000000-0000-0000-0000-000000000004\n\
             change 00000000-0000-0000-0000-000000000001\n\
             host 00000000-0000-0000-0000-000000000002 instance 00000000-0000-0000-0000-000000000014 config c2 plan p2\n\
             host 00000000-0000-0000-0000-000000000003 instance 00000000-0000-0000-0000-00000000001e config c3 plan p3\n"
        );
    }

    #[test]
    fn a_signed_approval_verifies() {
        let authenticator = Authenticator::new(7);
        let challenge = approval().challenge();
        let assertion = authenticator.assert(RP_ID, ORIGIN, &challenge);
        let pinned = pinned(&authenticator);
        let approver = verify(&pinned, &assertion, &challenge).unwrap();
        assert_eq!(approver.login, "admin@example.com");
    }

    #[test]
    fn refuses_what_does_not_match() {
        let authenticator = Authenticator::new(7);
        let pinned = pinned(&authenticator);
        let challenge = approval().challenge();
        let good = authenticator.assert(RP_ID, ORIGIN, &challenge);

        assert_eq!(
            verify(&Pinned::default(), &good, &challenge),
            Err(Rejection::NoKeys)
        );
        let other = Authenticator::new(9).assert(RP_ID, ORIGIN, &challenge);
        assert_eq!(
            verify(&pinned, &other, &challenge),
            Err(Rejection::UnknownKey)
        );
        let forged = Assertion {
            credential_id: good.credential_id.clone(),
            ..other
        };
        assert_eq!(
            verify(&pinned, &forged, &challenge),
            Err(Rejection::BadSignature)
        );
        assert_eq!(
            verify(&pinned, &good, &[0; 32]),
            Err(Rejection::WrongChallenge)
        );
        let wrong_rp = authenticator.assert("other.example.com", ORIGIN, &challenge);
        assert_eq!(
            verify(&pinned, &wrong_rp, &challenge),
            Err(Rejection::WrongRpId)
        );
        let wrong_origin = authenticator.assert(RP_ID, "https://other.example.com", &challenge);
        assert_eq!(
            verify(&pinned, &wrong_origin, &challenge),
            Err(Rejection::WrongOrigin)
        );
        let swapped = Assertion {
            client_data_json: encode(&Authenticator::client_data(
                "webauthn.get",
                &challenge,
                ORIGIN,
            )),
            ..authenticator.assert(RP_ID, ORIGIN, &[1; 32])
        };
        assert_eq!(
            verify(&pinned, &swapped, &challenge),
            Err(Rejection::BadSignature)
        );
        let mut flags = decode(&good.authenticator_data).unwrap();
        flags[32] = 0x01;
        let unverified = Assertion {
            authenticator_data: encode(&flags),
            ..good.clone()
        };
        assert_eq!(
            verify(&pinned, &unverified, &challenge),
            Err(Rejection::NotVerified)
        );
    }

    const ALGORITHMS: [Algorithm; 6] = [
        Algorithm::MlDsa65,
        Algorithm::MlDsa87,
        Algorithm::MlDsa44,
        Algorithm::Es384,
        Algorithm::Rs256,
        Algorithm::Es256,
    ];

    fn pinned_keys(keys: &[&Authenticator]) -> Pinned {
        Pinned {
            rp_id: RP_ID.to_owned(),
            origin: ORIGIN.to_owned(),
            keys: keys
                .iter()
                .map(|key| key.approver("admin@example.com"))
                .collect(),
        }
    }

    #[test]
    fn every_algorithm_verifies_and_refuses_changed_data() {
        let challenge = approval().challenge();
        for algorithm in ALGORITHMS {
            let key = Authenticator::generate(algorithm, 7);
            let pinned = pinned_keys(&[&key]);
            let good = key.assert(RP_ID, ORIGIN, &challenge);
            assert_eq!(
                verify(&pinned, &good, &challenge).map(|approver| approver.algorithm),
                Ok(algorithm)
            );

            let other = Authenticator::generate(algorithm, 7).assert(RP_ID, ORIGIN, &challenge);
            assert_eq!(
                verify(&pinned, &other, &challenge),
                Err(Rejection::BadSignature),
                "{algorithm}: a wrong key"
            );

            let mut authenticator_data = decode(&good.authenticator_data).unwrap();
            authenticator_data[36] ^= 1;
            let changed = Assertion {
                authenticator_data: encode(&authenticator_data),
                ..good.clone()
            };
            assert_eq!(
                verify(&pinned, &changed, &challenge),
                Err(Rejection::BadSignature),
                "{algorithm}: a changed authenticator data byte"
            );

            let client_data = String::from_utf8(decode(&good.client_data_json).unwrap()).unwrap();
            let changed = Assertion {
                client_data_json: encode(
                    client_data.replace("crossOrigin", "crossOrigiN").as_bytes(),
                ),
                ..good.clone()
            };
            assert_eq!(
                verify(&pinned, &changed, &challenge),
                Err(Rejection::BadSignature),
                "{algorithm}: a changed client data byte"
            );

            for other in ALGORITHMS.into_iter().filter(|other| *other != algorithm) {
                let foreign = Assertion {
                    credential_id: good.credential_id.clone(),
                    ..Authenticator::generate(other, 7).assert(RP_ID, ORIGIN, &challenge)
                };
                assert_eq!(
                    verify(&pinned, &foreign, &challenge),
                    Err(Rejection::BadSignature),
                    "{algorithm}: a signature of {other}"
                );
            }
        }
    }

    #[test]
    fn an_old_pinned_file_reads_as_es256() {
        let key = Authenticator::new(7);
        let old = serde_json::json!({
            "rp_id": RP_ID,
            "origin": ORIGIN,
            "keys": [{
                "id": encode(&key.id),
                "public_key": key.public_key(),
                "login": "admin@example.com",
            }],
        });
        let pinned: Pinned = serde_json::from_value(old).unwrap();
        assert_eq!(pinned.keys[0].algorithm, Algorithm::Es256);
        let challenge = approval().challenge();
        let assertion = key.assert(RP_ID, ORIGIN, &challenge);
        assert!(verify(&pinned, &assertion, &challenge).is_ok());
    }

    #[test]
    fn a_mixed_pinned_file_round_trips() {
        let legacy = Authenticator::new(1);
        let post_quantum = Authenticator::generate(Algorithm::MlDsa65, 2);
        let pinned = pinned_keys(&[&legacy, &post_quantum]);
        let json = serde_json::to_value(&pinned).unwrap();
        assert_eq!(json["keys"][0]["algorithm"], -7);
        assert_eq!(json["keys"][1]["algorithm"], -49);
        let read: Pinned = serde_json::from_value(json).unwrap();
        let challenge = approval().challenge();
        for key in [&legacy, &post_quantum] {
            let assertion = key.assert(RP_ID, ORIGIN, &challenge);
            assert_eq!(
                verify(&read, &assertion, &challenge).unwrap().algorithm,
                key.algorithm()
            );
        }
    }

    fn register(key: &Authenticator, data: &[u8], claimed: i64) -> Result<Registered, Rejection> {
        registered_key(RP_ID, data, &key.id, claimed)
    }

    fn with_cose(key: &Authenticator, cose: Vec<(ciborium::Value, ciborium::Value)>) -> Vec<u8> {
        key.attested_data(
            RP_ID,
            0x45,
            &Authenticator::cbor(&ciborium::Value::Map(cose)),
        )
    }

    #[test]
    fn registration_reads_the_key_from_the_authenticator_data() {
        for algorithm in &ALGORITHMS[..5] {
            let key = Authenticator::generate(*algorithm, 3);
            let data = key.registration_data(RP_ID);
            let expected = Registered {
                algorithm: *algorithm,
                public_key: key.stored_key(),
            };
            assert_eq!(
                register(&key, &data, algorithm.cose()),
                Ok(expected.clone())
            );
            assert_eq!(register(&key, &data, 0), Ok(expected));
        }
        let key = Authenticator::generate(Algorithm::MlDsa87, 3);
        assert_eq!(
            register(&key, &key.registration_data(RP_ID), ML_DSA_87)
                .unwrap()
                .public_key
                .len(),
            2592
        );
    }

    #[test]
    fn registration_accepts_extensions_only_when_flagged() {
        let key = Authenticator::generate(Algorithm::MlDsa65, 3);
        let mut tail = Authenticator::cbor(&ciborium::Value::Map(key.cose_key()));
        tail.extend(Authenticator::cbor(&ciborium::Value::Map(vec![(
            ciborium::Value::Text("credProtect".to_owned()),
            ciborium::Value::Integer(2.into()),
        )])));
        let with_extensions = key.attested_data(RP_ID, 0xc5, &tail);
        assert_eq!(
            register(&key, &with_extensions, ML_DSA_65).map(|key| key.algorithm),
            Ok(Algorithm::MlDsa65)
        );
        let unflagged = key.attested_data(RP_ID, 0x45, &tail);
        assert_eq!(
            register(&key, &unflagged, ML_DSA_65),
            Err(Rejection::Malformed)
        );
        let mut trailing = key.registration_data(RP_ID);
        trailing.push(0);
        assert_eq!(
            register(&key, &trailing, ML_DSA_65),
            Err(Rejection::Malformed)
        );
        let mut not_a_map = Authenticator::cbor(&ciborium::Value::Map(key.cose_key()));
        not_a_map.extend(Authenticator::cbor(&ciborium::Value::Integer(1.into())));
        assert_eq!(
            register(&key, &key.attested_data(RP_ID, 0xc5, &not_a_map), ML_DSA_65),
            Err(Rejection::Malformed)
        );
    }

    #[test]
    fn registration_refuses_what_does_not_match() {
        use ciborium::Value;
        let int = |value: i64| Value::Integer(value.into());
        let key = Authenticator::generate(Algorithm::MlDsa65, 3);
        let data = key.registration_data(RP_ID);

        assert_eq!(
            register(&key, &data, ML_DSA_44),
            Err(Rejection::WrongAlgorithm)
        );
        let mut flags = data.clone();
        flags[32] = 0x05;
        assert_eq!(register(&key, &flags, 0), Err(Rejection::NoCredential));
        flags[32] = 0x41;
        assert_eq!(register(&key, &flags, 0), Err(Rejection::NotVerified));
        flags[32] = 0x44;
        assert_eq!(register(&key, &flags, 0), Err(Rejection::NotPresent));
        assert_eq!(
            registered_key("other.example.com", &data, &key.id, 0),
            Err(Rejection::WrongRpId)
        );
        assert_eq!(
            registered_key(RP_ID, &data, &[9; 16], 0),
            Err(Rejection::WrongCredential)
        );

        let mut duplicate = key.cose_key();
        duplicate.push((int(3), int(ML_DSA_65)));
        assert_eq!(
            register(&key, &with_cose(&key, duplicate), 0),
            Err(Rejection::Malformed)
        );
        for label in [-2, 2, 4, 5, -70000] {
            let mut unknown = key.cose_key();
            unknown.push((int(label), Value::Bytes(vec![0; 32])));
            assert_eq!(
                register(&key, &with_cose(&key, unknown), 0),
                Err(Rejection::Malformed),
                "label {label}"
            );
        }
        let mut text_label = key.cose_key();
        text_label.push((Value::Text("kty".to_owned()), int(7)));
        assert_eq!(
            register(&key, &with_cose(&key, text_label), 0),
            Err(Rejection::Malformed)
        );
        let mut short = key.cose_key();
        short[2].1 = Value::Bytes(vec![0; 1312]);
        assert_eq!(
            register(&key, &with_cose(&key, short), 0),
            Err(Rejection::Malformed)
        );
        let mut wrong_kty = key.cose_key();
        wrong_kty[0].1 = int(2);
        assert_eq!(
            register(&key, &with_cose(&key, wrong_kty), 0),
            Err(Rejection::Malformed)
        );
        for alg in [ES256, -8, -51, 0] {
            let mut unsupported = key.cose_key();
            unsupported[1].1 = int(alg);
            assert_eq!(
                register(&key, &with_cose(&key, unsupported), 0),
                Err(Rejection::UnsupportedAlgorithm),
                "alg {alg}"
            );
        }

        let ec = Authenticator::generate(Algorithm::Es384, 3);
        let mut p256_curve = ec.cose_key();
        p256_curve[2].1 = int(1);
        assert_eq!(
            register(&ec, &with_cose(&ec, p256_curve), 0),
            Err(Rejection::Malformed)
        );
        let mut off_curve = ec.cose_key();
        off_curve[4].1 = Value::Bytes(vec![1; 48]);
        assert_eq!(
            register(&ec, &with_cose(&ec, off_curve), 0),
            Err(Rejection::Malformed)
        );
        let mut private = ec.cose_key();
        private.push((int(-4), Value::Bytes(vec![1; 48])));
        assert_eq!(
            register(&ec, &with_cose(&ec, private), 0),
            Err(Rejection::Malformed)
        );
    }

    #[test]
    fn rsa_keys_need_2048_bits_and_a_sane_exponent() {
        use ciborium::Value;
        let key = Authenticator::generate(Algorithm::Rs256, 3);
        let cose = key.cose_key();
        let modulus = cose[2].1.as_bytes().unwrap().clone();
        let with = |modulus: &[u8], exponent: &[u8]| {
            let mut cose = cose.clone();
            cose[2].1 = Value::Bytes(modulus.to_vec());
            cose[3].1 = Value::Bytes(exponent.to_vec());
            register(&key, &with_cose(&key, cose), RS256)
        };
        assert!(with(&modulus, &[1, 0, 1]).is_ok());
        assert_eq!(with(&modulus[..128], &[1, 0, 1]), Err(Rejection::WeakKey));
        assert_eq!(with(&modulus[..255], &[1, 0, 1]), Err(Rejection::WeakKey));
        assert_eq!(with(&[0xff; 1025], &[1, 0, 1]), Err(Rejection::WeakKey));
        assert_eq!(with(&modulus, &[3]), Err(Rejection::WeakKey));
        assert_eq!(with(&modulus, &[1, 0, 0]), Err(Rejection::WeakKey));
        assert!(with(&modulus, &[1, 0, 0, 0, 1]).is_ok());
        assert_eq!(with(&modulus, &[2, 0, 0, 0, 1]), Err(Rejection::WeakKey));
        assert_eq!(with(&modulus, &[0, 1, 0, 1]), Err(Rejection::Malformed));

        let mut long_exponent = key.approver("admin@example.com");
        let spki = key::rs256_spki(&modulus, &[1, 0, 1]).unwrap();
        let big = spki_with_exponent(&spki, &modulus, &[2, 0, 0, 0, 1]);
        long_exponent.public_key = encode(&big);
        assert_eq!(approver_key(&long_exponent).err(), Some(Rejection::WeakKey));
    }

    fn spki_with_exponent(spki: &[u8], modulus: &[u8], exponent: &[u8]) -> Vec<u8> {
        use der::Encode;
        use der::asn1::{BitStringRef, UintRef};
        let pkcs1 = pkcs1::RsaPublicKeyRef {
            modulus: UintRef::new(modulus).unwrap(),
            public_exponent: UintRef::new(exponent).unwrap(),
        }
        .to_der()
        .unwrap();
        let mut info = <spki::SubjectPublicKeyInfoRef as der::Decode>::from_der(spki).unwrap();
        info.subject_public_key = BitStringRef::from_bytes(&pkcs1).unwrap();
        info.to_der().unwrap()
    }

    #[test]
    fn a_key_with_the_wrong_spki_does_not_load() {
        let ec = Authenticator::generate(Algorithm::Es384, 3);
        let rsa = Authenticator::generate(Algorithm::Rs256, 3);
        let legacy = Authenticator::new(3);
        assert!(public_key(Algorithm::Es384, &legacy.stored_key()).is_err());
        assert!(public_key(Algorithm::Rs256, &ec.stored_key()).is_err());
        assert!(public_key(Algorithm::Es256, &ec.stored_key()).is_err());
        assert!(public_key(Algorithm::Es384, &rsa.stored_key()).is_err());
        assert!(public_key(Algorithm::MlDsa65, &rsa.stored_key()).is_err());
        let mut trailing = ec.stored_key();
        trailing.push(0);
        assert!(public_key(Algorithm::Es384, &trailing).is_err());
    }
}
