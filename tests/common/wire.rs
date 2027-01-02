//! Shared black-box RustDesk wire framing, minimal protobuf encoding, and v1 stream-cipher helpers
//! used by both `tests/web_remote.rs` and `tests/rendezvous_and_relay.rs`.

#![allow(dead_code)]

use blake2::{Blake2bMac, digest::Mac, digest::Update, digest::consts::U32};
use crypto_box::aead::Aead;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use xsalsa20poly1305::{KeyInit, XSalsa20Poly1305};

pub async fn write_frame(stream: &mut TcpStream, payload: &[u8]) {
    let len = payload.len();
    let mut hdr = Vec::with_capacity(4);
    if len <= 0x3F {
        hdr.push((len as u8) << 2);
    } else if len <= 0x3FFF {
        let v = ((len as u16) << 2) | 0x01;
        hdr.extend_from_slice(&v.to_le_bytes());
    } else if len <= 0x3F_FFFF {
        let v = ((len as u32) << 2) | 0x02;
        hdr.extend_from_slice(&v.to_le_bytes()[..3]);
    } else {
        let v = ((len as u32) << 2) | 0x03;
        hdr.extend_from_slice(&v.to_le_bytes());
    }
    stream.write_all(&hdr).await.unwrap();
    stream.write_all(payload).await.unwrap();
    stream.flush().await.unwrap();
}

pub async fn read_frame_opt(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut first = [0u8; 1];
    if stream.read_exact(&mut first).await.is_err() {
        return None;
    }
    let head_len = ((first[0] & 0x03) + 1) as usize;
    let mut hdr = [0u8; 4];
    hdr[0] = first[0];
    if head_len > 1 && stream.read_exact(&mut hdr[1..head_len]).await.is_err() {
        return None;
    }
    let len = (u32::from_le_bytes(hdr) >> 2) as usize;
    let mut buf = vec![0u8; len];
    if len > 0 && stream.read_exact(&mut buf).await.is_err() {
        return None;
    }
    Some(buf)
}

pub async fn read_frame(stream: &mut TcpStream) -> Vec<u8> {
    read_frame_opt(stream)
        .await
        .expect("read wire frame before EOF")
}

pub fn pb_varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7F) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

pub fn pb_bytes(field: u32, data: &[u8], out: &mut Vec<u8>) {
    pb_varint(((field as u64) << 3) | 2, out);
    pb_varint(data.len() as u64, out);
    out.extend_from_slice(data);
}

pub fn pb_str(field: u32, s: &str, out: &mut Vec<u8>) {
    pb_bytes(field, s.as_bytes(), out);
}

pub fn pb_u64(field: u32, v: u64, out: &mut Vec<u8>) {
    pb_varint((field as u64) << 3, out);
    pb_varint(v, out);
}

pub fn pb_read_varint(buf: &[u8], pos: &mut usize) -> u64 {
    let mut out = 0u64;
    let mut shift = 0u32;
    while *pos < buf.len() {
        let b = buf[*pos];
        *pos += 1;
        out |= ((b & 0x7F) as u64) << shift;
        if (b & 0x80) == 0 {
            return out;
        }
        shift += 7;
    }
    panic!("truncated varint")
}

pub fn derive_v1_key(
    shared: &[u8; 32],
    dir: u8,
    advertised: u32,
    picked: u32,
    init_pk: &[u8; 32],
    resp_pk: &[u8; 32],
) -> [u8; 32] {
    let mut mac = <Blake2bMac<U32> as Mac>::new_from_slice(shared).unwrap();
    Update::update(&mut mac, b"rdkx-spl");
    Update::update(&mut mac, &[dir]);
    Update::update(&mut mac, &advertised.to_le_bytes());
    Update::update(&mut mac, &picked.to_le_bytes());
    Update::update(&mut mac, init_pk);
    Update::update(&mut mac, resp_pk);
    let mut out = [0u8; 32];
    out.copy_from_slice(&mac.finalize().into_bytes());
    out
}

pub struct TestStreamCipher {
    cipher: XSalsa20Poly1305,
    seq: u64,
}

impl TestStreamCipher {
    pub fn new(key: &[u8; 32]) -> Self {
        Self {
            cipher: XSalsa20Poly1305::new(key.into()),
            seq: 0,
        }
    }

    pub fn encrypt(&mut self, pt: &[u8]) -> Vec<u8> {
        if pt.is_empty() {
            return Vec::new();
        }
        self.seq += 1;
        let mut nonce = [0u8; 24];
        nonce[..8].copy_from_slice(&self.seq.to_le_bytes());
        self.cipher.encrypt(&nonce.into(), pt).expect("encrypt")
    }

    pub fn decrypt(&mut self, ct: &[u8]) -> Vec<u8> {
        if ct.len() <= 1 {
            return ct.to_vec();
        }
        self.seq += 1;
        let mut nonce = [0u8; 24];
        nonce[..8].copy_from_slice(&self.seq.to_le_bytes());
        self.cipher.decrypt(&nonce.into(), ct).expect("decrypt")
    }
}
