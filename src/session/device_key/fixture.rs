//! A synthetic visitor that signs as the host page does.
use super::*;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};

pub(crate) struct Browser {
    pair: EcdsaKeyPair,
    random: SystemRandom,
}

impl Browser {
    pub(crate) fn new() -> Self {
        let random = SystemRandom::new();
        let algorithm = &ECDSA_P256_SHA256_FIXED_SIGNING;
        let document = EcdsaKeyPair::generate_pkcs8(algorithm, &random).unwrap();
        let pair = EcdsaKeyPair::from_pkcs8(algorithm, document.as_ref(), &random).unwrap();
        Self { pair, random }
    }

    pub(crate) fn key(&self) -> String {
        encode_hex(self.pair.public_key().as_ref())
    }

    pub(crate) fn device(&self) -> DeviceKey {
        DeviceKey::parse(&self.key()).unwrap()
    }

    pub(crate) fn sign_text(&self, text: &str) -> String {
        encode_hex(
            self.pair
                .sign(&self.random, text.as_bytes())
                .unwrap()
                .as_ref(),
        )
    }

    /// The signed text is written out, so that a change of the format fails.
    pub(crate) fn sign(&self, origin: &str, challenge: &str) -> String {
        self.sign_text(&format!(
            "between continue-session v1\n{origin}\n{challenge}"
        ))
    }
}
