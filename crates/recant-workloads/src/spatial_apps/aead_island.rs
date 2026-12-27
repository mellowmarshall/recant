use super::run::{Error, Link, Run, Stage, execute};
use crate::spatial_pipelines::{Schedule, SpatialPipelineError as Fault};
use crate::{aead, chacha20, poly1305};
use alloc::vec::Vec;

#[doc = "Ciphertext and the 16-byte Poly1305 tag."]
pub type SealedPacket = (Vec<u8>, [u8; 16]);

#[doc = "Encrypt one nonempty RFC 8439 packet. The authenticator receives ciphertext"]
#[doc = "bytes in order. The tag is published only after the ChaCha20 inverse check."]
pub fn aead_island(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    plaintext: &[u8],
    schedule: Schedule,
) -> Result<Run<SealedPacket>, Error> {
    let n = plaintext.len();
    if n == 0 || n.div_ceil(64) > u32::MAX as usize {
        return Err(Fault::InvalidInput.into());
    }
    let crypt = |bytes: &[u8]| chacha20::encrypt(key, 1, nonce, bytes);
    execute(
        plaintext,
        &[Stage {
            reads: n,
            writes: n,
            link: Link::Wire,
            compute: &crypt,
            inverse: Some(&crypt),
        }],
        n,
        schedule,
        |ciphertext| {
            let one_time = poly1305::key_gen(key, nonce);
            let tag = poly1305::mac(&one_time, &aead::mac_data(aad, ciphertext));
            (ciphertext.to_vec(), tag)
        },
    )
}
