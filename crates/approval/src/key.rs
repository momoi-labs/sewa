use std::fmt;

use aws_lc_rs::signature::{ECDSA_P384_SHA384_ASN1, ParsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
use der::asn1::{AnyRef, BitStringRef, ObjectIdentifier, UintRef};
use der::{Decode, Encode};
use ml_dsa::{EncodedVerifyingKey, MlDsa44, MlDsa65, MlDsa87, MlDsaParams, Signature};
use p256::ecdsa::signature::Verifier;
use p256::pkcs8::DecodePublicKey;
use pkcs1::RsaPublicKeyRef;
use serde::{Deserialize, Serialize};
use spki::{AlgorithmIdentifierRef, SubjectPublicKeyInfoRef};

use crate::Rejection;

pub const ES256: i64 = -7;
pub const ES384: i64 = -35;
pub const RS256: i64 = -257;
pub const ML_DSA_44: i64 = -48;
pub const ML_DSA_65: i64 = -49;
pub const ML_DSA_87: i64 = -50;

pub const OFFERED: [i64; 5] = [ML_DSA_65, ML_DSA_87, ML_DSA_44, ES384, RS256];

const ID_EC_PUBLIC_KEY: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
const SECP384R1: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.132.0.34");

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "i64", into = "i64")]
pub enum Algorithm {
    #[default]
    Es256,
    Es384,
    Rs256,
    MlDsa44,
    MlDsa65,
    MlDsa87,
}

impl Algorithm {
    pub fn cose(self) -> i64 {
        match self {
            Self::Es256 => ES256,
            Self::Es384 => ES384,
            Self::Rs256 => RS256,
            Self::MlDsa44 => ML_DSA_44,
            Self::MlDsa65 => ML_DSA_65,
            Self::MlDsa87 => ML_DSA_87,
        }
    }

    pub fn offered(self) -> bool {
        OFFERED.contains(&self.cose())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownAlgorithm(pub i64);

impl fmt::Display for UnknownAlgorithm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown COSE algorithm {}", self.0)
    }
}

impl std::error::Error for UnknownAlgorithm {}

impl TryFrom<i64> for Algorithm {
    type Error = UnknownAlgorithm;

    fn try_from(value: i64) -> Result<Self, Self::Error> {
        Ok(match value {
            ES256 => Self::Es256,
            ES384 => Self::Es384,
            RS256 => Self::Rs256,
            ML_DSA_44 => Self::MlDsa44,
            ML_DSA_65 => Self::MlDsa65,
            ML_DSA_87 => Self::MlDsa87,
            other => return Err(UnknownAlgorithm(other)),
        })
    }
}

impl From<Algorithm> for i64 {
    fn from(algorithm: Algorithm) -> Self {
        algorithm.cose()
    }
}

impl fmt::Display for Algorithm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Es256 => "ES256",
            Self::Es384 => "ES384",
            Self::Rs256 => "RS256",
            Self::MlDsa44 => "ML-DSA-44",
            Self::MlDsa65 => "ML-DSA-65",
            Self::MlDsa87 => "ML-DSA-87",
        })
    }
}

pub enum PublicKey {
    Es256(p256::ecdsa::VerifyingKey),
    Es384(ParsedPublicKey),
    Rs256(ParsedPublicKey),
    MlDsa44(Box<ml_dsa::VerifyingKey<MlDsa44>>),
    MlDsa65(Box<ml_dsa::VerifyingKey<MlDsa65>>),
    MlDsa87(Box<ml_dsa::VerifyingKey<MlDsa87>>),
}

pub fn public_key(algorithm: Algorithm, stored: &[u8]) -> Result<PublicKey, Rejection> {
    match algorithm {
        Algorithm::Es256 => p256::ecdsa::VerifyingKey::from_public_key_der(stored)
            .map(PublicKey::Es256)
            .map_err(|_| Rejection::Malformed),
        Algorithm::Es384 => es384(stored).map(PublicKey::Es384),
        Algorithm::Rs256 => rs256(stored).map(PublicKey::Rs256),
        Algorithm::MlDsa44 => ml_dsa_key(stored).map(PublicKey::MlDsa44),
        Algorithm::MlDsa65 => ml_dsa_key(stored).map(PublicKey::MlDsa65),
        Algorithm::MlDsa87 => ml_dsa_key(stored).map(PublicKey::MlDsa87),
    }
}

fn es384(spki: &[u8]) -> Result<ParsedPublicKey, Rejection> {
    let info = SubjectPublicKeyInfoRef::from_der(spki).map_err(|_| Rejection::Malformed)?;
    let curve = info
        .algorithm
        .parameters
        .and_then(|parameters| parameters.decode_as::<ObjectIdentifier>().ok());
    if info.algorithm.oid != ID_EC_PUBLIC_KEY || curve != Some(SECP384R1) {
        return Err(Rejection::Malformed);
    }
    let point = info
        .subject_public_key
        .as_bytes()
        .ok_or(Rejection::Malformed)?;
    if point.len() != 97 || point[0] != 0x04 {
        return Err(Rejection::Malformed);
    }
    ParsedPublicKey::new(&ECDSA_P384_SHA384_ASN1, point).map_err(|_| Rejection::Malformed)
}

fn rs256(spki: &[u8]) -> Result<ParsedPublicKey, Rejection> {
    let info = SubjectPublicKeyInfoRef::from_der(spki).map_err(|_| Rejection::Malformed)?;
    if info.algorithm != pkcs1::ALGORITHM_ID {
        return Err(Rejection::Malformed);
    }
    let pkcs1 = info
        .subject_public_key
        .as_bytes()
        .ok_or(Rejection::Malformed)?;
    let key = RsaPublicKeyRef::from_der(pkcs1).map_err(|_| Rejection::Malformed)?;
    check_rsa(key.modulus.as_bytes(), key.public_exponent.as_bytes())?;
    ParsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, pkcs1).map_err(|_| Rejection::WeakKey)
}

fn bits(magnitude: &[u8]) -> usize {
    match magnitude.first() {
        None => 0,
        Some(first) => magnitude.len() * 8 - first.leading_zeros() as usize,
    }
}

fn check_rsa(modulus: &[u8], exponent: &[u8]) -> Result<(), Rejection> {
    if !(2048..=8192).contains(&bits(modulus)) {
        return Err(Rejection::WeakKey);
    }
    let exponent_bits = bits(exponent);
    let odd = exponent.last().is_some_and(|byte| byte & 1 == 1);
    let at_least_65537 = exponent_bits > 17 || (exponent_bits == 17 && odd);
    if exponent_bits > 33 || !odd || !at_least_65537 {
        return Err(Rejection::WeakKey);
    }
    Ok(())
}

fn ml_dsa_key<P: MlDsaParams>(raw: &[u8]) -> Result<Box<ml_dsa::VerifyingKey<P>>, Rejection> {
    let encoded = EncodedVerifyingKey::<P>::try_from(raw).map_err(|_| Rejection::Malformed)?;
    Ok(Box::new(ml_dsa::VerifyingKey::<P>::decode(&encoded)))
}

pub fn ml_dsa_key_length(algorithm: Algorithm) -> Option<usize> {
    match algorithm {
        Algorithm::MlDsa44 => Some(1312),
        Algorithm::MlDsa65 => Some(1952),
        Algorithm::MlDsa87 => Some(2592),
        _ => None,
    }
}

pub fn es384_spki(x: &[u8], y: &[u8]) -> Result<Vec<u8>, Rejection> {
    if x.len() != 48 || y.len() != 48 {
        return Err(Rejection::Malformed);
    }
    let mut point = vec![0x04];
    point.extend_from_slice(x);
    point.extend_from_slice(y);
    let curve = AnyRef::from(&SECP384R1);
    spki_der(
        AlgorithmIdentifierRef {
            oid: ID_EC_PUBLIC_KEY,
            parameters: Some(curve),
        },
        &point,
    )
}

pub fn rs256_spki(modulus: &[u8], exponent: &[u8]) -> Result<Vec<u8>, Rejection> {
    if modulus.first() == Some(&0) || exponent.first() == Some(&0) {
        return Err(Rejection::Malformed);
    }
    check_rsa(modulus, exponent)?;
    let key = RsaPublicKeyRef {
        modulus: UintRef::new(modulus).map_err(|_| Rejection::Malformed)?,
        public_exponent: UintRef::new(exponent).map_err(|_| Rejection::Malformed)?,
    };
    let pkcs1 = key.to_der().map_err(|_| Rejection::Malformed)?;
    spki_der(pkcs1::ALGORITHM_ID, &pkcs1)
}

fn spki_der(algorithm: AlgorithmIdentifierRef<'_>, key: &[u8]) -> Result<Vec<u8>, Rejection> {
    SubjectPublicKeyInfoRef {
        algorithm,
        subject_public_key: BitStringRef::from_bytes(key).map_err(|_| Rejection::Malformed)?,
    }
    .to_der()
    .map_err(|_| Rejection::Malformed)
}

impl PublicKey {
    pub fn verify(&self, message: &[u8], signature: &[u8]) -> Result<(), Rejection> {
        let verified = match self {
            Self::Es256(key) => p256::ecdsa::Signature::from_der(signature)
                .is_ok_and(|signature| key.verify(message, &signature).is_ok()),
            Self::Es384(key) | Self::Rs256(key) => key.verify_sig(message, signature).is_ok(),
            Self::MlDsa44(key) => ml_dsa_verify(key, message, signature),
            Self::MlDsa65(key) => ml_dsa_verify(key, message, signature),
            Self::MlDsa87(key) => ml_dsa_verify(key, message, signature),
        };
        if verified {
            Ok(())
        } else {
            Err(Rejection::BadSignature)
        }
    }
}

fn ml_dsa_verify<P: MlDsaParams>(
    key: &ml_dsa::VerifyingKey<P>,
    message: &[u8],
    signature: &[u8],
) -> bool {
    Signature::<P>::try_from(signature)
        .is_ok_and(|signature| key.verify_with_context(message, &[], &signature))
}
