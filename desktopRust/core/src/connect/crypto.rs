//! How two devices know each other: a key agreed on once, with a code to compare, and every message sealed with it.
use crate::Res;
use hmac::{Hmac, Mac};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::agreement::{agree_ephemeral, EphemeralPrivateKey, UnparsedPublicKey, ECDH_P256};
use ring::rand::{SecureRandom, SystemRandom};
use sha2::{Digest, Sha256};

pub const NONCE: usize = 16;
const COUNTER: usize = 8;

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    SystemRandom::new().fill(&mut b).expect("random numbers");
    b
}
fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut m = Hmac::<Sha256>::new_from_slice(key).expect("a key of any length");
    for p in parts { m.update(p) }
    m.finalize().into_bytes().into()
}
fn hkdf<const N: usize>(ikm: &[u8], salt: &[u8], info: &str) -> [u8; N] {
    let prk = hmac(salt, &[ikm]);
    let (mut out, mut last) = ([0; N], vec![]);
    for (i, part) in out.chunks_mut(32).enumerate() {
        last = hmac(&prk, &[&last, info.as_bytes(), &[i as u8 + 1]]).to_vec();
        part.copy_from_slice(&last[..part.len()]);
    }
    out
}

/// This side's half of a pairing.
pub struct Mine { key: EphemeralPrivateKey, pub public: Vec<u8> }
impl Mine {
    pub fn new() -> Res<Mine> {
        let key = EphemeralPrivateKey::generate(&ECDH_P256, &SystemRandom::new()).map_err(|_| "No key could be made")?;
        let public = key.compute_public_key().map_err(|_| "No key could be made")?.as_ref().to_vec();
        Ok(Mine { key, public })
    }
    pub fn agree(self, theirs: &[u8]) -> Res<Vec<u8>> {
        agree_ephemeral(self.key, &UnparsedPublicKey::new(&ECDH_P256, theirs), |s| s.to_vec()).map_err(|_| "Not a key".into())
    }
}
/// Everything both sides saw, so neither can be made to see something else.
pub fn transcript(client: &str, server: &str, client_nonce: &[u8], server_nonce: &[u8], client_pub: &[u8], server_pub: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    for text in ["bitchord-connect/v1 pair", client, server] { h.update(text); h.update([0]) }
    for part in [client_nonce, server_nonce, client_pub, server_pub] { h.update(part) }
    h.finalize().into()
}
/// The six digits both devices show.
pub fn code(shared: &[u8], script: &[u8]) -> String {
    let m = hmac(shared, &[script]);
    format!("{:06}", (u32::from_be_bytes([m[0], m[1], m[2], m[3]]) & 0x7fff_ffff) % 1_000_000)
}
pub fn pairing_key(shared: &[u8], script: &[u8]) -> [u8; 32] { hkdf(shared, script, "bitchord-connect/v1 key") }
/// The key for what the dialling side sends, and the one for what it hears.
pub fn session_keys(key: &[u8], client_nonce: &[u8], server_nonce: &[u8]) -> ([u8; 32], [u8; 32]) {
    let both: [u8; 64] = hkdf(key, &[client_nonce, server_nonce].concat(), "bitchord-connect/v1 session");
    (both[..32].try_into().unwrap(), both[32..].try_into().unwrap())
}

fn aes(key: &[u8; 32]) -> LessSafeKey { LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).expect("32 bytes")) }
fn iv(counter: u64) -> Nonce {
    let mut n = [0; 12];
    n[4..].copy_from_slice(&counter.to_be_bytes());
    Nonce::assume_unique_for_key(n)
}
/// Seals what is sent. Every message has a number, and none is used twice.
pub struct Sealer { key: LessSafeKey, n: u64 }
impl Sealer {
    pub fn new(key: &[u8; 32]) -> Sealer { Sealer { key: aes(key), n: 0 } }
    pub fn seal(&mut self, plain: &[u8]) -> Res<Vec<u8>> {
        self.n += 1;
        let mut out = plain.to_vec();
        self.key.seal_in_place_append_tag(iv(self.n), Aad::empty(), &mut out).map_err(|_| "Too long to seal")?;
        out.splice(0..0, self.n.to_be_bytes());
        Ok(out)
    }
}
/// Opens what is heard: only what was sealed with the key, and only once.
pub struct Opener { key: LessSafeKey, last: u64 }
impl Opener {
    pub fn new(key: &[u8; 32]) -> Opener { Opener { key: aes(key), last: 0 } }
    pub fn open(&mut self, frame: &[u8]) -> Option<Vec<u8>> {
        let n = u64::from_be_bytes(frame.get(..COUNTER)?.try_into().ok()?);
        if n <= self.last { return None }
        let mut body = frame[COUNTER..].to_vec();
        let len = self.key.open_in_place(iv(n), Aad::empty(), &mut body).ok()?.len();
        body.truncate(len);
        self.last = n;
        Some(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn un(s: &str) -> Vec<u8> { (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect() }
    fn hex(b: &[u8]) -> String { b.iter().map(|b| format!("{b:02x}")).collect() }
    const CLIENT: &str = "040217e617f0b6443928278f96999e69a23a4f2c152bdf6d6cdf66e5b80282d4ed194a7debcb97712d2dda3ca85aa8765a56f45fc758599652f2897c65306e5794";
    const SHARED: &str = "ccfc261f58193c98ca4ad4a53bbac6f0ee29bc4d48438090446908622ca79af6";

    /// The numbers the phone's own test expects, so that both sides come to the same code and keys.
    #[test]
    fn it_agrees_with_the_phone() {
        use p256::elliptic_curve::sec1::ToEncodedPoint;
        let (a, b) = (p256::SecretKey::from_slice(&[0x11; 32]).unwrap(), p256::SecretKey::from_slice(&[0x22; 32]).unwrap());
        let public = |k: &p256::SecretKey| k.public_key().to_encoded_point(false).as_bytes().to_vec();
        let (client, server) = (public(&a), public(&b));
        assert_eq!(hex(&client), CLIENT);
        let shared = p256::ecdh::diffie_hellman(a.to_nonzero_scalar(), b.public_key().as_affine()).raw_secret_bytes().to_vec();
        assert_eq!(hex(&shared), SHARED);
        let (cn, sn): (Vec<u8>, Vec<u8>) = ((0..16).collect(), (16..32).collect());
        let script = transcript("pc-1", "phone-1", &cn, &sn, &client, &server);
        assert_eq!(hex(&script), "917f3df64a233368e3e6fd15c9a0299a88097a7e5f5c85373af37c212eb2cecd");
        assert_eq!(code(&shared, &script), "015679");
        let key = pairing_key(&shared, &script);
        assert_eq!(hex(&key), "4395c41fe2edb50476682d294cc441beb83c3721cb756b86afe3a516db84d6bb");
        let (up, down) = session_keys(&key, &cn, &sn);
        assert_eq!(hex(&up), "5a1cc364da8fec0cff7e5e1e14bab99412c950ea5b07f52ebad3144feed8c4cd");
        assert_eq!(hex(&down), "5e0773202f352971f0ee9669dadf26d312e69dcb487e563f048af3bf45471565");
        let sealed = Sealer::new(&up).seal(br#"{"t":"ready"}"#).unwrap();
        assert_eq!(hex(&sealed), "0000000000000001127adc3851297a36a8a24bdb9988b8f379cba30a0503bff86b86cd81b0");
        let mut o = Opener::new(&up);
        assert_eq!(o.open(&sealed).unwrap(), br#"{"t":"ready"}"#);
        assert!(o.open(&sealed).is_none(), "heard twice");
    }
    /// The curve the app itself uses gives what the other one does.
    #[test]
    fn its_own_keys_are_the_same_kind() {
        use p256::elliptic_curve::sec1::ToEncodedPoint;
        let mine = Mine::new().unwrap();
        let theirs = p256::SecretKey::from_slice(&[0x22; 32]).unwrap();
        let point = p256::PublicKey::from_sec1_bytes(&mine.public).unwrap();
        let shared = p256::ecdh::diffie_hellman(theirs.to_nonzero_scalar(), point.as_affine()).raw_secret_bytes().to_vec();
        assert_eq!(mine.public.len(), 65);
        assert_eq!(mine.agree(theirs.public_key().to_encoded_point(false).as_bytes()).unwrap(), shared);
        assert!(Mine::new().unwrap().agree(&un("0400")).is_err());
    }
    #[test]
    fn what_was_touched_does_not_open() {
        let mut s = Sealer::new(&[7; 32]);
        let mut a = s.seal(b"one").unwrap();
        let b = s.seal(b"two").unwrap();
        a[10] ^= 1;
        let mut o = Opener::new(&[7; 32]);
        assert!(o.open(&a).is_none() && o.open(b"").is_none() && o.open(&[0; 9]).is_none());
        assert_eq!(o.open(&b).unwrap(), b"two");
    }
}
