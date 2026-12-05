use std::collections::BTreeMap;

use ciborium::Value;
use sha2::{Digest, Sha256};

use crate::Rejection;
use crate::key::{self, Algorithm};

pub const USER_PRESENT: u8 = 0x01;
pub const USER_VERIFIED: u8 = 0x04;
pub const ATTESTED_CREDENTIAL: u8 = 0x40;
pub const EXTENSIONS: u8 = 0x80;

const KTY: i64 = 1;
const ALG: i64 = 3;
const KTY_EC2: i64 = 2;
const KTY_RSA: i64 = 3;
const KTY_AKP: i64 = 7;
const CRV_P384: i64 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registered {
    pub algorithm: Algorithm,
    pub public_key: Vec<u8>,
}

pub fn registered_key(
    rp_id: &str,
    authenticator_data: &[u8],
    credential_id: &[u8],
    claimed_algorithm: i64,
) -> Result<Registered, Rejection> {
    if authenticator_data.len() < 37 {
        return Err(Rejection::Malformed);
    }
    if authenticator_data[..32] != Sha256::digest(rp_id.as_bytes())[..] {
        return Err(Rejection::WrongRpId);
    }
    let flags = authenticator_data[32];
    if flags & USER_PRESENT == 0 {
        return Err(Rejection::NotPresent);
    }
    if flags & USER_VERIFIED == 0 {
        return Err(Rejection::NotVerified);
    }
    if flags & ATTESTED_CREDENTIAL == 0 {
        return Err(Rejection::NoCredential);
    }
    let attested = &authenticator_data[37..];
    if attested.len() < 18 {
        return Err(Rejection::Malformed);
    }
    let id_length = usize::from(u16::from_be_bytes([attested[16], attested[17]]));
    let id = attested
        .get(18..18 + id_length)
        .ok_or(Rejection::Malformed)?;
    if id != credential_id {
        return Err(Rejection::WrongCredential);
    }
    let mut rest = &attested[18 + id_length..];
    let cose: Value = ciborium::from_reader(&mut rest).map_err(|_| Rejection::Malformed)?;
    if flags & EXTENSIONS != 0 {
        let extensions: Value =
            ciborium::from_reader(&mut rest).map_err(|_| Rejection::Malformed)?;
        if !extensions.is_map() {
            return Err(Rejection::Malformed);
        }
    }
    if !rest.is_empty() {
        return Err(Rejection::Malformed);
    }
    let registered = cose_key(&cose, claimed_algorithm)?;
    key::public_key(registered.algorithm, &registered.public_key)?;
    Ok(registered)
}

fn cose_key(cose: &Value, claimed_algorithm: i64) -> Result<Registered, Rejection> {
    let entries = cose.as_map().ok_or(Rejection::Malformed)?;
    let mut labels = BTreeMap::new();
    for (label, value) in entries {
        let label = label
            .as_integer()
            .and_then(|label| i64::try_from(label).ok())
            .ok_or(Rejection::Malformed)?;
        if labels.insert(label, value).is_some() {
            return Err(Rejection::Malformed);
        }
    }
    let integer = |label: i64| {
        labels
            .get(&label)
            .and_then(|value| value.as_integer())
            .and_then(|value| i64::try_from(value).ok())
    };
    let bytes = |label: i64| {
        labels
            .get(&label)
            .and_then(|value| value.as_bytes())
            .map(Vec::as_slice)
            .ok_or(Rejection::Malformed)
    };
    let alg = integer(ALG).ok_or(Rejection::Malformed)?;
    let algorithm = Algorithm::try_from(alg)
        .ok()
        .filter(|algorithm| algorithm.offered())
        .ok_or(Rejection::UnsupportedAlgorithm)?;
    if claimed_algorithm != 0 && claimed_algorithm != alg {
        return Err(Rejection::WrongAlgorithm);
    }
    let (kty, allowed): (i64, &[i64]) = match algorithm {
        Algorithm::MlDsa44 | Algorithm::MlDsa65 | Algorithm::MlDsa87 => (KTY_AKP, &[KTY, ALG, -1]),
        Algorithm::Es384 => (KTY_EC2, &[KTY, ALG, -1, -2, -3]),
        Algorithm::Rs256 => (KTY_RSA, &[KTY, ALG, -1, -2]),
        Algorithm::Es256 => return Err(Rejection::UnsupportedAlgorithm),
    };
    if integer(KTY) != Some(kty) || labels.keys().any(|label| !allowed.contains(label)) {
        return Err(Rejection::Malformed);
    }
    let public_key = match algorithm {
        Algorithm::Es384 => {
            if integer(-1) != Some(CRV_P384) {
                return Err(Rejection::Malformed);
            }
            key::es384_spki(bytes(-2)?, bytes(-3)?)?
        }
        Algorithm::Rs256 => key::rs256_spki(bytes(-1)?, bytes(-2)?)?,
        _ => {
            let public = bytes(-1)?;
            if Some(public.len()) != key::ml_dsa_key_length(algorithm) {
                return Err(Rejection::Malformed);
            }
            public.to_vec()
        }
    };
    Ok(Registered {
        algorithm,
        public_key,
    })
}
