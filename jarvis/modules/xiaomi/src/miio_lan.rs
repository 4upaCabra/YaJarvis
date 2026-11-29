//! Локальный UDP-протокол Xiaomi miIO (порт 54321): AES-128-CBC + MD5 envelope.

use aes::{
    Aes128,
    cipher::{BlockDecrypt, BlockEncrypt, KeyInit, generic_array::GenericArray},
};
use md5::{Digest, Md5};
use serde_json::{Value, json};
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};
use tokio::net::UdpSocket;
use zeroize::Zeroizing;

const MIIO_PORT: u16 = 54321;
const MIIO_MAGIC: u16 = 0x2131;

static MSG_ID: AtomicU32 = AtomicU32::new(1);

fn md5_16(parts: &[&[u8]]) -> [u8; 16] {
    let mut h = Md5::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

fn key_iv(token: &[u8; 16]) -> ([u8; 16], [u8; 16]) {
    let key = md5_16(&[token]);
    let iv = md5_16(&[&key, token]);
    (key, iv)
}

fn cbc_encrypt(key: &[u8; 16], iv: &[u8; 16], plain: &[u8]) -> Vec<u8> {
    let cipher = Aes128::new_from_slice(key).expect("aes128 key");
    let pad = 16 - (plain.len() % 16);
    let mut buf = plain.to_vec();
    buf.resize(buf.len() + pad, pad as u8);
    let mut prev = *iv;
    for chunk in buf.chunks_exact_mut(16) {
        for (b, p) in chunk.iter_mut().zip(prev.iter()) {
            *b ^= *p;
        }
        let block = GenericArray::from_mut_slice(chunk);
        cipher.encrypt_block(block);
        prev.copy_from_slice(chunk);
    }
    buf
}

fn cbc_decrypt(key: &[u8; 16], iv: &[u8; 16], cipher_bytes: &[u8]) -> Result<Vec<u8>, String> {
    if cipher_bytes.is_empty() || cipher_bytes.len() % 16 != 0 {
        return Err("неверная длина блока miIO".into());
    }
    let cipher = Aes128::new_from_slice(key).map_err(|_| "ошибка ключа miIO".to_string())?;
    let mut out = cipher_bytes.to_vec();
    let mut prev = *iv;
    for chunk in out.chunks_exact_mut(16) {
        let mut next_iv = [0u8; 16];
        next_iv.copy_from_slice(chunk);
        let block = GenericArray::from_mut_slice(chunk);
        cipher.decrypt_block(block);
        for (b, p) in chunk.iter_mut().zip(prev.iter()) {
            *b ^= *p;
        }
        prev = next_iv;
    }
    let pad = *out.last().unwrap_or(&0) as usize;
    if pad == 0 || pad > 16 || pad > out.len() || !out[out.len() - pad..].iter().all(|b| *b as usize == pad) {
        return Err("неверный PKCS7 miIO".into());
    }
    out.truncate(out.len() - pad);
    while out.last() == Some(&0) {
        out.pop();
    }
    Ok(out)
}

pub fn hello_packet() -> [u8; 32] {
    let mut p = [0xffu8; 32];
    p[0] = 0x21;
    p[1] = 0x31;
    p[2] = 0x00;
    p[3] = 0x20;
    p
}

pub fn parse_hello(pkt: &[u8]) -> Option<(u32, u32)> {
    if pkt.len() < 32 || u16::from_be_bytes([pkt[0], pkt[1]]) != MIIO_MAGIC {
        return None;
    }
    let did = u32::from_be_bytes([pkt[8], pkt[9], pkt[10], pkt[11]]);
    let stamp = u32::from_be_bytes([pkt[12], pkt[13], pkt[14], pkt[15]]);
    Some((did, stamp))
}

pub fn encrypt_packet(device_id: u32, stamp: u32, token: &[u8; 16], payload: &[u8]) -> Vec<u8> {
    let (key, iv) = key_iv(token);
    let ct = cbc_encrypt(&key, &iv, payload);
    let total = 32 + ct.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&MIIO_MAGIC.to_be_bytes());
    out.extend_from_slice(&(total as u16).to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&device_id.to_be_bytes());
    out.extend_from_slice(&stamp.to_be_bytes());
    let sum = md5_16(&[&out[..16], token, &ct]);
    out.extend_from_slice(&sum);
    out.extend_from_slice(&ct);
    out
}

pub fn decrypt_packet(token: &[u8; 16], pkt: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if pkt.len() < 32 || u16::from_be_bytes([pkt[0], pkt[1]]) != MIIO_MAGIC {
        return Err("неверный заголовок miIO".into());
    }
    let declared = u16::from_be_bytes([pkt[2], pkt[3]]) as usize;
    if declared != pkt.len() || declared < 32 {
        return Err("неверный размер пакета miIO".into());
    }
    let did = u32::from_be_bytes([pkt[8], pkt[9], pkt[10], pkt[11]]);
    let stamp = u32::from_be_bytes([pkt[12], pkt[13], pkt[14], pkt[15]]);
    if declared == 32 {
        return Ok((did, stamp, vec![]));
    }
    let expected = md5_16(&[&pkt[..16], token, &pkt[32..]]);
    if expected != pkt[16..32] {
        return Err("неверная контрольная сумма miIO".into());
    }
    let (key, iv) = key_iv(token);
    let plain = cbc_decrypt(&key, &iv, &pkt[32..])?;
    Ok((did, stamp, plain))
}

pub fn parse_lan_target(localip: &str, token_hex: &str) -> Option<(Ipv4Addr, Zeroizing<[u8; 16]>)> {
    let ip: Ipv4Addr = localip.trim().parse().ok()?;
    if !(ip.is_private() || ip.is_link_local() || ip.is_loopback()) {
        return None;
    }
    let bytes = hex::decode(token_hex.trim()).ok()?;
    if bytes.len() != 16 {
        return None;
    }
    let mut arr = Zeroizing::new([0u8; 16]);
    arr.copy_from_slice(&bytes);
    Some((ip, arr))
}

pub async fn send_rpc(
    ip: Ipv4Addr,
    token: &[u8; 16],
    method: &str,
    params: Value,
) -> Result<Value, String> {
    let addr = SocketAddr::new(IpAddr::V4(ip), MIIO_PORT);
    let sock = UdpSocket::bind("0.0.0.0:0")
        .await
        .map_err(|_| "не открыть UDP miIO".to_string())?;
    sock.connect(addr)
        .await
        .map_err(|_| "не подключиться к UDP miIO".to_string())?;

    let mut buf = [0u8; 4096];
    let hello = hello_packet();
    let (did, stamp) = tokio::time::timeout(Duration::from_millis(600), async {
        sock.send(&hello).await.map_err(|_| "ошибка отправки hello miIO".to_string())?;
        let n = sock.recv(&mut buf).await.map_err(|_| "нет ответа hello miIO".to_string())?;
        parse_hello(&buf[..n]).ok_or_else(|| "неверный ответ hello miIO".to_string())
    })
    .await
    .map_err(|_| "тайм-аут hello miIO".to_string())??;

    let id = MSG_ID.fetch_add(1, Ordering::Relaxed).max(1);
    let body = json!({"id": id, "method": method, "params": params}).to_string();
    let pkt = encrypt_packet(did, stamp.saturating_add(1), token, body.as_bytes());
    let reply = tokio::time::timeout(Duration::from_millis(900), async {
        sock.send(&pkt).await.map_err(|_| "ошибка отправки команды miIO".to_string())?;
        let n = sock.recv(&mut buf).await.map_err(|_| "нет ответа команды miIO".to_string())?;
        let (_, _, plain) = decrypt_packet(token, &buf[..n])?;
        serde_json::from_slice::<Value>(&plain).map_err(|_| "неверный JSON ответа miIO".to_string())
    })
    .await
    .map_err(|_| "тайм-аут miIO".to_string())??;

    if let Some(err) = reply.get("error").filter(|v| !v.is_null()) {
        return Err(format!("ошибка miIO: {err}"));
    }
    Ok(reply["result"].clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn miio_crypto_roundtrip_and_hello() {
        let token = *b"0123456789abcdef";
        let hello = hello_packet();
        assert_eq!(hello.len(), 32);
        let mut fake_reply = hello;
        fake_reply[8..12].copy_from_slice(&0x12345678u32.to_be_bytes());
        fake_reply[12..16].copy_from_slice(&42u32.to_be_bytes());
        assert_eq!(parse_hello(&fake_reply), Some((0x12345678, 42)));

        let payload = br#"{"id":1,"method":"set_properties","params":[{"did":"1","siid":2,"piid":1,"value":true}]}"#;
        let pkt = encrypt_packet(0x12345678, 43, &token, payload);
        let (did, stamp, plain) = decrypt_packet(&token, &pkt).unwrap();
        assert_eq!((did, stamp), (0x12345678, 43));
        assert_eq!(plain, payload);

        let mut tampered = pkt.clone();
        tampered[20] ^= 1;
        assert!(decrypt_packet(&token, &tampered).is_err());
    }

    #[test]
    fn rejects_public_ips_and_bad_tokens() {
        assert!(parse_lan_target("8.8.8.8", "0123456789abcdef0123456789abcdef").is_none());
        assert!(parse_lan_target("192.168.1.50", "short").is_none());
        assert!(parse_lan_target("192.168.1.50", "0123456789abcdef0123456789abcdef").is_some());
    }
}
