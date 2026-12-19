//! Agent v3 client proof on a channel the provider has already independently
//! verified. An Agent hello or successful client proof never attests the peer.

use crate::agent_identity::DeviceScope;
use crate::agent_read::parse_hello;
use crate::agent_trusted_session::{Authenticated, AuthenticatedChannel, ProviderError};
use crate::response::strict_json;
use hmac::{Hmac, Mac};
use sha2::Sha256;

pub const MAX_AUTH_LINE: usize = 4096;
const FRAME_LEN: usize = 88;
const FRAME_PREFIX: &[u8] = b"{\"t\":\"auth\",\"proof\":\"";
const FRAME_SUFFIX: &[u8] = b"\"}\n";
const HEX: &[u8; 16] = b"0123456789abcdef";

/// A provider-issued, unconsumed channel phase. Its implementation must
/// borrow the frame only for one send and consume exactly one bounded reply
/// from the same logical stream, retaining any prefetched bytes in Ready. It
/// must honor the shared absolute deadline throughout I/O and close on failure;
/// it must not retry/reconnect, log the proof or return a different stream.
pub trait PendingProofChannel {
    type Ready: AuthenticatedChannel;

    fn exchange(
        self,
        frame: &[u8],
        max_reply_bytes: usize,
        deadline_ms: u64,
    ) -> Result<(Self::Ready, Vec<u8>), ProviderError>;
}

/// Owned client key bytes; not an attestation, and not a peer authenticator.
/// The caller is responsible for other copies, e.g. its provisioning input.
pub struct ClientToken {
    scope: DeviceScope,
    generation: u64,
    bytes: [u8; 32],
}

impl ClientToken {
    pub fn from_owned_bytes(scope: DeviceScope, generation: u64, bytes: [u8; 32]) -> Self {
        Self { scope, generation, bytes }
    }
}

fn wipe(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: byte is the uniquely borrowed, live byte being cleared.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
}

impl Drop for ClientToken {
    fn drop(&mut self) {
        wipe(&mut self.bytes);
    }
}

struct ProofFrame([u8; FRAME_LEN]);

impl Drop for ProofFrame {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

fn proof(token: &ClientToken, nonce: &[u8; 32]) -> ProofFrame {
    let mut mac = Hmac::<Sha256>::new_from_slice(&token.bytes).expect("HMAC accepts a 32-byte key");
    mac.update(nonce);
    let mut digest = mac.finalize().into_bytes();
    let mut frame = ProofFrame([0; FRAME_LEN]);
    frame.0[..FRAME_PREFIX.len()].copy_from_slice(FRAME_PREFIX);
    for (out, byte) in frame.0[FRAME_PREFIX.len()..FRAME_PREFIX.len() + 64]
        .chunks_exact_mut(2)
        .zip(digest.iter().copied())
    {
        out.copy_from_slice(&[HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]]);
    }
    wipe(&mut digest);
    frame.0[FRAME_PREFIX.len() + 64..].copy_from_slice(FRAME_SUFFIX);
    frame
}

fn json_line(wire: &[u8]) -> Result<serde_json::Value, ProviderError> {
    let invalid = ProviderError::AuthenticationFailed;
    if wire.len() > MAX_AUTH_LINE {
        return Err(invalid);
    }
    let body = wire.strip_suffix(b"\n").ok_or(invalid)?;
    if body.contains(&b'\n') {
        return Err(invalid);
    }
    strict_json(body).map_err(|_| invalid)
}

fn nonce(wire: &[u8], selected: &DeviceScope) -> Result<[u8; 32], ProviderError> {
    let invalid = ProviderError::AuthenticationFailed;
    let value = json_line(wire)?;
    parse_hello(Some(selected.device_id.as_str()), wire, true).map_err(|_| invalid)?;
    let hex = value.get("nonce").and_then(serde_json::Value::as_str).ok_or(invalid)?;
    let nibble = |b| match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        _ => Err(invalid),
    };
    let mut bytes = [0; 32];
    for (out, pair) in bytes.iter_mut().zip(hex.as_bytes().chunks_exact(2)) {
        *out = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Ok(bytes)
}

/// Execute the pinned client-auth phase over an independently attested,
/// fresh channel. The supplied attestation predates this exchange and must
/// come from the trusted provider, not the hello or proof verdict. The caller
/// must supply the current selected scope/generation and same clock domain.
/// On error the owned pending or ready channel is dropped.
pub fn authenticate_client<C: PendingProofChannel>(
    pending: Authenticated<C>,
    selected: &DeviceScope,
    generation: u64,
    token: ClientToken,
    deadline_ms: u64,
    mut now_ms: impl FnMut() -> u64,
) -> Result<Authenticated<C::Ready>, ProviderError> {
    let invalid = ProviderError::AuthenticationFailed;
    if pending.verified_scope != *selected
        || pending.verified_generation != generation
        || token.scope != *selected
        || token.generation != generation
    {
        return Err(invalid);
    }
    let end = deadline_ms.min(pending.expires_at_ms);
    let started = now_ms();
    if started >= end {
        return Err(ProviderError::Deadline);
    }
    let challenge = nonce(&pending.verified_hello, selected)?;
    let frame = proof(&token, &challenge);
    drop(token);
    let before_send = now_ms();
    if before_send < started || before_send >= end {
        return Err(ProviderError::Deadline);
    }
    let (channel, reply) = pending.channel.exchange(&frame.0, MAX_AUTH_LINE, end)?;
    drop(frame);
    let returned = now_ms();
    if returned < before_send || returned >= end {
        return Err(ProviderError::Deadline);
    }
    if json_line(&reply)?.get("ok") != Some(&serde_json::Value::Bool(true)) {
        return Err(invalid);
    }
    let complete = now_ms();
    if complete < returned || complete >= end {
        return Err(ProviderError::Deadline);
    }
    Ok(Authenticated {
        verified_scope: pending.verified_scope,
        verified_generation: pending.verified_generation,
        expires_at_ms: pending.expires_at_ms,
        verified_hello: pending.verified_hello,
        channel,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_identity::{AgentDeviceId, Endpoint};
    use std::{cell::RefCell, io::Cursor, rc::Rc};

    const ID: &str = "0123456789abcdef0123456789abcdef";
    const NONCE: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    const GOLD: &[u8] = b"{\"t\":\"auth\",\"proof\":\"72769de7f20d73ce35815c4a63afb067ed6ba2829a78ccbb6818cf51a97b4b14\"}\n";

    fn scope(port: u16) -> DeviceScope {
        DeviceScope {
            endpoint: Endpoint::new("fixture.invalid", port).unwrap(),
            device_id: AgentDeviceId::new(ID).unwrap(),
        }
    }

    fn hello() -> Vec<u8> {
        format!("{{\"v\":3,\"deviceId\":\"{ID}\",\"nonce\":\"{NONCE}\"}}\n").into_bytes()
    }

    struct Ready(Cursor<Vec<u8>>);

    impl AuthenticatedChannel for Ready {
        type Input = Cursor<Vec<u8>>;
        fn send_line(&mut self, _: &[u8], _: u64) -> Result<(), ProviderError> {
            panic!("ordinary sends are outside this fixture");
        }
        fn input(&mut self) -> &mut Self::Input {
            &mut self.0
        }
    }

    type Transcript = Rc<RefCell<Vec<(Vec<u8>, usize, u64)>>>;

    struct Pending {
        sent: Transcript,
        reply: Vec<u8>,
        same_stream: Ready,
    }

    impl PendingProofChannel for Pending {
        type Ready = Ready;

        fn exchange(self, frame: &[u8], limit: usize, deadline: u64) -> Result<(Ready, Vec<u8>), ProviderError> {
            self.sent.borrow_mut().push((frame.to_vec(), limit, deadline));
            Ok((self.same_stream, self.reply))
        }
    }

    fn pending(reply: &[u8]) -> (Authenticated<Pending>, Transcript) {
        let sent = Transcript::default();
        (
            Authenticated {
                verified_scope: scope(45800),
                verified_generation: 9,
                expires_at_ms: 88,
                verified_hello: hello(),
                channel: Pending {
                    sent: sent.clone(),
                    reply: reply.to_vec(),
                    same_stream: Ready(Cursor::new(b"prefetched fixture bytes".to_vec())),
                },
            },
            sent,
        )
    }

    fn token() -> ClientToken {
        ClientToken::from_owned_bytes(scope(45800), 9, [0x0b; 32])
    }

    #[test]
    fn matches_pinned_python_golden_frame_once_on_preverified_channel() {
        let (input, sent) = pending(b"{\"ok\":true}\n");
        let out = authenticate_client(input, &scope(45800), 9, token(), 99, || 23).unwrap();
        assert_eq!(&*sent.borrow(), &[(GOLD.to_vec(), MAX_AUTH_LINE, 88)]);
        assert_eq!(out.verified_scope, scope(45800));
        assert_eq!(out.verified_generation, 9);
        assert_eq!(out.expires_at_ms, 88);
        assert_eq!(out.verified_hello, hello());
        assert_eq!(out.channel.0.get_ref(), b"prefetched fixture bytes");
    }

    #[test]
    fn wrong_scope_epoch_or_invalid_hello_never_emits_a_proof() {
        for case in 0..7 {
            let (mut input, sent) = pending(b"{\"ok\":true}\n");
            let requested = scope(if case == 0 { 45801 } else { 45800 });
            let epoch = if case == 1 { 8 } else { 9 };
            match case {
                2 => input.verified_hello = format!("{{\"v\":3,\"deviceId\":\"{ID}\",\"nonce\":\"{}\"}}\n", NONCE.to_ascii_uppercase()).into_bytes(),
                3 => input.verified_hello = format!("{{\"v\":3,\"deviceId\":\"{ID}\",\"nonce\":\"{NONCE}\",\"nonce\":\"{NONCE}\"}}\n").into_bytes(),
                4 => input.verified_hello = vec![b' '; MAX_AUTH_LINE + 1],
                5 => input.verified_hello = b"{\"error\":\"unpaired\"}\n".to_vec(),
                _ => {}
            }
            let key = if case == 6 { ClientToken::from_owned_bytes(scope(45800), 8, [0x0b; 32]) } else { token() };
            assert!(matches!(authenticate_client(input, &requested, epoch, key, 99, || 23), Err(ProviderError::AuthenticationFailed)));
            assert!(sent.borrow().is_empty());
        }
    }

    #[test]
    fn rejects_nonboolean_duplicate_oversize_and_malformed_replies_without_retry() {
        for reply in [
            b"{\"ok\":1}\n".to_vec(),
            b"{\"ok\":false}\n".to_vec(),
            b"{\"ok\":true,\"ok\":true}\n".to_vec(),
            b"{\"ok\":true}".to_vec(),
            b"{\"ok\":true}\n{\"ok\":true}\n".to_vec(),
            vec![b' '; MAX_AUTH_LINE + 1],
        ] {
            let (input, sent) = pending(&reply);
            assert!(matches!(authenticate_client(input, &scope(45800), 9, token(), 99, || 23), Err(ProviderError::AuthenticationFailed)));
            assert_eq!(sent.borrow().len(), 1);
        }
    }

    #[test]
    fn expiry_and_monotonic_floor_are_checked_before_and_after_the_single_exchange() {
        for (samples, writes) in [
            (vec![88], 0),
            (vec![23, 22], 0),
            (vec![23, 88], 0),
            (vec![23, 24, 88], 1),
            (vec![23, 24, 23], 1),
            (vec![23, 24, 25, 88], 1),
        ] {
            let (input, sent) = pending(b"{\"ok\":true}\n");
            let mut clock = samples.into_iter();
            assert!(matches!(authenticate_client(input, &scope(45800), 9, token(), 99, || clock.next().unwrap()), Err(ProviderError::Deadline)));
            assert_eq!(sent.borrow().len(), writes);
        }
    }
}
